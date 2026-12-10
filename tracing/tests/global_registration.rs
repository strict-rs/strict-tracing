//! Coverage for a global default subscriber that refuses registration.
//!
//! The global default can be set once per process, so this scenario has its own test binary and
//! a single test.

#[cfg(test)]
mod tests {
  use std::error::Error as _;

  use strict_test_support::ensure;
  use strict_test_support::ensure_contains;
  use strict_test_support::ensure_eq;
  use tracing::Dispatch;
  use tracing::dispatcher;
  use tracing::subscriber;
  use tracing::subscriber::GlobalDefaultError;
  use tracing::subscriber::NoSubscriber;
  use tracing::subscriber::SubscriberError;
  use tracing_core::test_util::FailingSubscriber;
  use tracing_core::test_util::NoOpSubscriber;
  use tracing_core::test_util::Primary;

  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// A boolean expectation failed.
    #[error(transparent)]
    Condition(#[from] strict_test_support::ConditionFailure),
    /// Retains both compared registration errors.
    #[error(transparent)]
    Refusal(#[from] strict_test_support::ComparisonFailure<Option<SubscriberError>, Option<SubscriberError>>),
    /// Retains the error text and the words it should contain.
    #[error(transparent)]
    Text(#[from] strict_test_support::SubstringFailure<String, String>),
    /// An installation that should have failed succeeded.
    #[error(transparent)]
    Installed(#[from] strict_test_support::OptionFailure<GlobalDefaultError>),
  }

  /// Returns whether the current default dispatch forwards to a subscriber of type `S`.
  fn default_is<S: 'static>() -> bool {
    dispatcher::get_default(Dispatch::is::<S>)
  }

  #[test]
  fn a_refused_subscriber_leaves_the_global_default_free_for_a_working_one() -> Result<(), TestError> {
    let refused = subscriber::set_global_default(FailingSubscriber::refusing_registration()).err();
    let refusal = strict_test_support::ensure_some(refused, "a subscriber that refuses registration is not installed")?;
    ensure_contains(
      refusal.to_string(),
      String::from("could not be registered as a dispatcher"),
      "the error says the subscriber could not be registered",
    )
    .map(drop)?;
    ensure(refusal.source().is_some(), "the subscriber's error is the source").map(drop)?;
    let registration_error = match refusal {
      GlobalDefaultError::Register(error) => Some(error),
      GlobalDefaultError::AlreadySet(_) => None,
    };
    ensure_eq(
      registration_error,
      Some(FailingSubscriber::registration_error()),
      "the subscriber's registration error is returned",
    )
    .map(drop)?;
    ensure(default_is::<NoSubscriber>(), "the refused subscriber installed nothing").map(drop)?;

    let installed = subscriber::set_global_default(NoOpSubscriber::<Primary>::new());
    ensure(installed.is_ok(), "a working subscriber can still be installed").map(drop)?;
    ensure(
      default_is::<NoOpSubscriber<Primary>>(),
      "the working subscriber is the global default",
    )
    .map(drop)?;

    let second = subscriber::set_global_default(NoOpSubscriber::<Primary>::new()).err();
    let already_set = strict_test_support::ensure_some(second, "a second global default is refused")?;
    ensure(
      matches!(already_set, GlobalDefaultError::AlreadySet(_)),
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
