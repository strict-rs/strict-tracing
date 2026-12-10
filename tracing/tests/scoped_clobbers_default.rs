#![cfg(feature = "std")]
//! Scoped subscriber override coverage.

#[cfg(test)]
mod tests {

  use tracing::subscriber::GlobalDefaultError;
  use tracing_core::subscriber::SubscriberError;
  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// The subscriber could not be registered as a dispatcher.
    #[error(transparent)]
    Registration(#[from] SubscriberError),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    ResultSubscriberGlobalDefaultError(#[from] strict_test_support::ResultFailure<GlobalDefaultError>),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    ResultSubscriberError(#[from] strict_test_support::ResultFailure<SubscriberError>),
  }

  use strict_test_support::ensure_ok;
  use tracing::Level;
  use tracing::level_filters::STATIC_MAX_LEVEL;
  use tracing::subscriber::set_default;
  use tracing::subscriber::set_global_default;
  use tracing_mock::expect;
  use tracing_mock::subscriber;

  #[test]
  fn scoped_clobbers_global() -> Result<(), TestError> {
    // Reproduces https://github.com/tokio-rs/tracing/issues/2050

    let (scoped, scoped_handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::INFO), |builder| {
        builder
          .event(expect::event().with_fields(expect::msg("before global")))
          .event(expect::event().with_fields(expect::msg("before drop")))
      })
      .only()
      .run_with_handle();

    let (global, global_handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::INFO), |builder| {
        builder.event(expect::event().with_fields(expect::msg("after drop")))
      })
      .only()
      .run_with_handle();

    // Set a scoped default subscriber, returning a guard.
    let guard = set_default(scoped)?;
    tracing::info!("before global");

    // Now, set the global default.
    ensure_ok(set_global_default(global), "global default should not already be set")?;
    // This event should still be collected by the scoped default.
    tracing::info!("before drop");

    // Drop the guard. Now, the global default subscriber should be used.
    drop(guard);
    tracing::info!("after drop");

    ensure_ok(scoped_handle.finished(), "mock expectations should finish")?;
    ensure_ok(global_handle.finished(), "mock expectations should finish")?;
    Ok(())
  }
}
