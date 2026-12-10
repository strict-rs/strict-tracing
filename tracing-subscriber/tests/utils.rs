//! Tests subscriber initialization utilities.
#![cfg(feature = "std")]

#[cfg(test)]
mod tests {

  use strict_test_support::ResultFailure;
  #[cfg(feature = "registry")]
  use strict_test_support::ensure_eq;
  use strict_test_support::ensure_ok;
  #[cfg(feature = "registry")]
  use tracing::Dispatch;
  #[cfg(feature = "registry")]
  use tracing::dispatcher;
  #[cfg(feature = "registry")]
  use tracing_core::subscriber::PerLayerFilterError;
  use tracing_core::subscriber::SubscriberError;
  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// The subscriber could not be registered as a dispatcher.
    #[error(transparent)]
    Registration(#[from] SubscriberError),
    /// The mock expectations were not met.
    #[error(transparent)]
    Finished(#[from] ResultFailure<SubscriberError>),
    /// Retains both compared registration errors.
    #[cfg(feature = "registry")]
    #[error(transparent)]
    Refusal(#[from] strict_test_support::ComparisonFailure<Option<SubscriberError>, Option<SubscriberError>>),
    /// Retains both compared level filters of the default subscriber.
    #[cfg(feature = "registry")]
    #[error(transparent)]
    DefaultLevel(#[from] strict_test_support::ComparisonFailure<Option<LevelFilter>, Option<LevelFilter>>),
  }
  use tracing_mock::*;
  #[cfg(all(feature = "fmt", feature = "env-filter"))]
  use tracing_subscriber::EnvFilter;
  #[cfg(feature = "registry")]
  use tracing_subscriber::Registry;
  #[cfg(feature = "registry")]
  use tracing_subscriber::filter::Filtered;
  #[cfg(feature = "registry")]
  use tracing_subscriber::filter::LevelFilter;
  #[cfg(feature = "fmt")]
  use tracing_subscriber::fmt;
  #[cfg(all(feature = "fmt", feature = "env-filter"))]
  use tracing_subscriber::fmt::layer as fmt_layer;
  #[cfg(feature = "registry")]
  use tracing_subscriber::layer::Identity;
  use tracing_subscriber::prelude::*;
  #[cfg(feature = "registry")]
  use tracing_subscriber::registry;
  #[cfg(feature = "registry")]
  use tracing_subscriber::reload;

  // This test target owns `SubscriberInitExt` coverage, including the
  // `tracing-log` side effect. Tests whose subject is filtering or mock ordering
  // use `tracing::subscriber::set_default` so this process-global logger state
  // does not become part of their expected event stream.

  #[test]
  fn init_ext_works() -> Result<(), TestError> {
    let (subscriber, mock_handle) = subscriber::mock()
      .event(expect::event().at_level(tracing::Level::INFO).with_target("init_works"))
      .run_with_handle();

    let _guard = subscriber.set_default()?;
    tracing::info!(target: "init_works", "it worked!");
    ensure_ok(mock_handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  #[test]
  #[cfg(feature = "tracing-log")]
  fn set_default_initializes_log_tracer() -> Result<(), TestError> {
    let (subscriber, mock_handle) = subscriber::mock()
      .event(
        expect::event()
          .at_level(tracing::Level::INFO)
          .with_target("log")
          .with_fields(expect::msg("it worked through log!").and(expect::field("log.target").with_value(&"init_ext_log_bridge"))),
      )
      .only()
      .run_with_handle();

    let _guard = subscriber.set_default()?;
    log::info!(target: "init_ext_log_bridge", "it worked through log!");
    ensure_ok(mock_handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  #[test]
  #[cfg(feature = "fmt")]
  fn builders_are_init_ext() -> Result<(), TestError> {
    let _guard = fmt().set_default()?;
    let _result = fmt().with_target(false).compact().try_init();
    Ok(())
  }

  #[test]
  #[cfg(all(feature = "fmt", feature = "env-filter"))]
  fn layered_is_init_ext() -> Result<(), TestError> {
    let _guard = registry().with(fmt_layer()).with(EnvFilter::new("foo=info")).set_default()?;
    Ok(())
  }

  #[test]
  #[cfg(feature = "registry")]
  fn set_default_returns_the_error_of_a_subscriber_that_cannot_be_registered() -> Result<(), TestError> {
    let _earlier_guard = registry().with(LevelFilter::WARN).set_default()?;

    // A whole filtered layer inside a reloadable value is refused when the subscriber is
    // registered, so no dispatch can be built from this subscriber.
    let filtered: Filtered<Identity, LevelFilter, Registry> = Identity::new().with_filter(LevelFilter::INFO);
    let refusal = SubscriberError::from(PerLayerFilterError::inside_reloadable::<Filtered<Identity, LevelFilter, Registry>>());
    let (reloadable, _handle) = reload::Layer::new(filtered);
    let refused = registry().with(reloadable).set_default().err();
    ensure_eq(
      refused,
      Some(refusal),
      "the subscriber's registration error is returned in place of a guard",
    )
    .map(drop)?;
    ensure_eq(
      default_level_filter(),
      Some(LevelFilter::WARN),
      "the subscriber that was the default before is still the default",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  #[cfg(feature = "registry")]
  fn a_dispatch_is_init_ext_and_has_no_registration_error_to_return() -> Result<(), TestError> {
    let dispatch = Dispatch::new(registry().with(LevelFilter::ERROR))?;
    // A dispatch is already registered, so the error type of installing it has no values.
    let Ok(_guard) = dispatch.set_default();
    ensure_eq(
      default_level_filter(),
      Some(LevelFilter::ERROR),
      "the dispatch became the default subscriber",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  /// Returns the level filter stacked on the current default subscriber, if it has one.
  #[cfg(feature = "registry")]
  fn default_level_filter() -> Option<LevelFilter> {
    dispatcher::get_default(|current| current.downcast_ref::<LevelFilter>().copied())
  }
}
