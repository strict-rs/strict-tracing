use core::fmt::Debug;

use strict_test_support::ResultFailure;
use strict_test_support::ensure_ok;
use tracing::Event;
use tracing::Level;
use tracing::Metadata;
use tracing::subscriber::set_default;
use tracing_core::Field;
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
use tracing_core::subscriber::SubscriberResult;
use tracing_mock::expect;
use tracing_mock::layer;
use tracing_subscriber::field::Visit;
use tracing_subscriber::layer::Context;
use tracing_subscriber::layer::Filter;
use tracing_subscriber::prelude::*;

struct FilterEvent;

impl<S> Filter<S> for FilterEvent {
  fn enabled(&self, _meta: &Metadata<'_>, _cx: &Context<'_, S>) -> SubscriberResult<bool> {
    Ok(true)
  }

  fn event_enabled(&self, event: &Event<'_>, _cx: &Context<'_, S>) -> SubscriberResult<bool> {
    struct ShouldEnable(bool);
    impl Visit for ShouldEnable {
      fn record_bool(&mut self, field: &Field, field_value: bool) {
        let is_enable_field = field.name() == "enable";
        let recorded_enabled = is_enable_field.then_some(field_value);
        self.0 = recorded_enabled.unwrap_or(self.0);
      }

      fn record_debug(&mut self, _field: &Field, _value: &dyn Debug) {}
    }
    let mut should_enable = ShouldEnable(false);
    event.record(&mut should_enable);
    Ok(should_enable.0)
  }
}

#[test]
fn per_layer_event_field_filtering() -> Result<(), TestError> {
  let (expect, handle) = layer::mock()
    .event(expect::event().at_level(Level::TRACE))
    .event(expect::event().at_level(Level::INFO))
    .only()
    .run_with_handle();

  let subscriber = tracing_subscriber::registry().with(expect.with_filter(FilterEvent));
  let _subscriber = set_default(subscriber)?;

  tracing::trace!(enable = true, "hello trace");
  tracing::debug!("hello debug");
  tracing::info!(enable = true, "hello info");
  tracing::warn!(enable = false, "hello warn");
  tracing::error!("hello error");

  ensure_ok(handle.finished(), "mock expectations should finish")?;
  Ok(())
}
