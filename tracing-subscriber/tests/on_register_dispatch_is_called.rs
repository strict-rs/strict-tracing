//! Tests dispatch registration hooks.
#![cfg(all(feature = "registry", feature = "std"))]
//! Test that `on_register_dispatch` is called on both layers when a layered
//! subscriber is set as the default.

#[cfg(test)]
mod tests {

  use strict_test_support::ResultFailure;
  use strict_test_support::ensure_ok;
  use tracing::subscriber::with_default;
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
  }
  use tracing_mock::layer;
  use tracing_subscriber::layer::SubscriberExt as _;

  #[test]
  fn on_register_dispatch_is_called() -> Result<(), TestError> {
    let (inner_layer, inner_handle) = layer::named("inner").on_register_dispatch().run_with_handle();

    let (outer_layer, outer_handle) = layer::named("outer").on_register_dispatch().run_with_handle();

    let subscriber = tracing_subscriber::registry().with(inner_layer).with(outer_layer);

    with_default(subscriber, || {})?;

    // Verify that on_register_dispatch was called on both layers
    ensure_ok(inner_handle.finished(), "mock expectations should finish")?;
    ensure_ok(outer_handle.finished(), "mock expectations should finish")?;
    Ok(())
  }
}
