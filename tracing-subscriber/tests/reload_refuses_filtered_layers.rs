//! A reloadable value that holds a whole filtered layer cannot be installed.
//!
//! The global default can be set once per process, so this scenario has its own test binary.
#![cfg(all(feature = "registry", feature = "std"))]

#[cfg(test)]
mod tests {
  use std::error::Error as _;

  use strict_test_support::ensure;
  use strict_test_support::ensure_contains;
  use strict_test_support::ensure_eq;
  use strict_test_support::ensure_ok;
  use strict_test_support::ensure_some;
  use tracing_core::Dispatch;
  use tracing_core::Subscriber;
  use tracing_core::subscriber::PerLayerFilterError;
  use tracing_core::subscriber::SubscriberError;
  use tracing_subscriber::Registry;
  use tracing_subscriber::filter::LevelFilter;
  use tracing_subscriber::layer::Identity;
  use tracing_subscriber::layer::Layer;
  use tracing_subscriber::layer::Observer;
  use tracing_subscriber::prelude::*;
  use tracing_subscriber::reload;
  use tracing_subscriber::util::TryInitError;

  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// Retains both compared refusals.
    #[error(transparent)]
    Refusal(#[from] strict_test_support::ComparisonFailure<Option<SubscriberError>, Option<SubscriberError>>),
    /// Retains the failed installation.
    #[error(transparent)]
    Install(#[from] strict_test_support::ResultFailure<TryInitError>),
    /// A boolean expectation failed.
    #[error(transparent)]
    Condition(#[from] strict_test_support::ConditionFailure),
    /// Retains the error text and the words it should contain.
    #[error(transparent)]
    Text(#[from] strict_test_support::SubstringFailure<String, String>),
    /// An installation that should have failed succeeded.
    #[error(transparent)]
    Installed(#[from] strict_test_support::OptionFailure<TryInitError>),
    /// A subscriber that should register could not be registered.
    #[error(transparent)]
    Registration(#[from] SubscriberError),
  }

  /// An observer that ignores everything it is shown.
  #[derive(Debug)]
  struct Quiet;

  impl<S: Subscriber> Observer<S> for Quiet {}

  /// Tries to install a registry with `value` inside a reloadable layer as the global default.
  ///
  /// Returns the subscriber error the attempt failed with, and the refusal that names the type
  /// of `value`.
  fn install_reloadable<L>(value: L) -> (Option<SubscriberError>, Option<SubscriberError>)
  where
    L: Layer<Registry> + Send + Sync,
  {
    let (reloadable, _handle) = reload::Layer::new(value);
    let returned = match tracing_subscriber::registry().with(reloadable).try_init() {
      Err(TryInitError::Register(refusal)) => Some(refusal),
      Ok(()) | Err(TryInitError::AlreadySet(_)) => None,
      #[cfg(feature = "tracing-log")]
      Err(TryInitError::SetLogger(_)) => None,
    };
    (returned, Some(PerLayerFilterError::inside_reloadable::<L>().into()))
  }

  #[test]
  fn installing_a_reloadable_value_that_holds_a_filtered_layer_returns_the_typed_error() -> Result<(), TestError> {
    let (direct, direct_refusal) = install_reloadable(Quiet.with_filter(LevelFilter::INFO));
    ensure_eq(direct, direct_refusal, "a reloadable filtered layer is refused").map(drop)?;

    let (boxed, boxed_refusal) = install_reloadable(Quiet.with_filter(LevelFilter::INFO).boxed());
    ensure_eq(boxed, boxed_refusal, "a reloadable box that holds a filtered layer is refused").map(drop)?;

    let (tree, tree_refusal) = install_reloadable(Identity::new().and_then(Quiet.with_filter(LevelFilter::INFO)));
    ensure_eq(tree, tree_refusal, "a reloadable tree that holds a filtered layer is refused").map(drop)?;

    let (refused_again, _refused_handle) = reload::Layer::new(Quiet.with_filter(LevelFilter::INFO));
    let registration_failure = ensure_some(
      tracing_subscriber::registry().with(refused_again).try_init().err(),
      "a refused subscriber is not installed",
    )?;
    ensure_contains(
      registration_failure.to_string(),
      String::from("could not be registered as a dispatcher"),
      "the error says the subscriber could not be registered",
    )
    .map(drop)?;
    ensure(
      registration_failure.source().is_some(),
      "the subscriber's error is the source of a registration failure",
    )
    .map(drop)?;

    // None of the refused subscribers was installed, so a working one still can be. Its
    // filtered layer is built from parts of the reloadable value.
    let (parts, _handle) = reload::Layer::new((Quiet, LevelFilter::INFO));
    let filtered = parts.part(|pair| &pair.0).with_filter(parts.part(|pair| &pair.1));
    ensure_ok(
      tracing_subscriber::registry().with(filtered).try_init(),
      "a filtered layer built from reloadable parts is installed",
    )?;

    // A dispatch is already registered, so installing one can only fail because a global
    // default is set.
    let later = Dispatch::new(tracing_subscriber::registry())?;
    let already_set = ensure_some(later.try_init().err(), "a second global default is refused")?;
    ensure(
      matches!(already_set, TryInitError::AlreadySet(_)),
      "the second installation fails because a global default is already set",
    )
    .map(drop)?;
    ensure(already_set.source().is_none(), "an already-set failure has no source").map(drop)?;
    ensure_contains(
      already_set.to_string(),
      String::from("already been set"),
      "the error says a global default is already set",
    )
    .map(drop)
    .map_err(TestError::from)
  }
}
