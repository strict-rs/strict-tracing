//! Tests layer filter interest caching.
#![cfg(feature = "registry")]

#[cfg(test)]
mod tests {
  use std::collections::HashMap;
  use std::sync::Arc;

  use parking_lot::Mutex;
  use tracing_core::subscriber::SubscriberError;
  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// The subscriber could not be registered as a dispatcher.
    #[error(transparent)]
    Registration(#[from] SubscriberError),
    /// A boolean expectation failed.
    #[error(transparent)]
    Condition(#[from] strict_test_support::ConditionFailure),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    ResultSubscriberError(#[from] strict_test_support::ResultFailure<SubscriberError>),
  }

  use strict_test_support::ensure;
  use strict_test_support::ensure_ok;
  use tracing::Level;
  use tracing::Subscriber as _;
  use tracing::subscriber::set_default;
  use tracing_mock::expect;
  use tracing_mock::layer;
  use tracing_subscriber::filter;
  use tracing_subscriber::prelude::*;

  fn events() {
    tracing::trace!("hello trace");
    tracing::debug!("hello debug");
    tracing::info!("hello info");
    tracing::warn!("hello warn");
    tracing::error!("hello error");
  }

  #[test]
  fn layer_filter_interests_are_cached() -> Result<(), TestError> {
    let seen = Arc::new(Mutex::new(HashMap::new()));
    let seen_filter = Arc::clone(&seen);
    let filter = filter::filter_fn(move |meta| {
      *seen_filter.lock().entry(meta.callsite()).or_insert(0_usize) += 1;
      meta.level() == &Level::INFO
    });

    let (expect, handle) = layer::mock()
      .event(expect::event().at_level(Level::INFO))
      .event(expect::event().at_level(Level::INFO))
      .only()
      .run_with_handle();

    let subscriber = tracing_subscriber::registry().with(expect.with_filter(filter));
    ensure(
      subscriber.max_level_hint().is_none(),
      "dynamic filter does not provide a max level hint",
    )
    .map(drop)?;

    let _subscriber = set_default(subscriber)?;

    events();
    let first_counts_cached = {
      let seen_counts = seen.lock();
      seen_counts.values().all(|&count| count == 1)
    };
    ensure(first_counts_cached, "each callsite is seen once after the first event set").map(drop)?;

    events();
    let second_counts_cached = {
      let seen_counts = seen.lock();
      seen_counts.values().all(|&count| count == 1)
    };
    ensure(second_counts_cached, "each callsite is still seen once after the second event set").map(drop)?;

    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }
}
