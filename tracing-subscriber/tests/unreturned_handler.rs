//! Errors that a layer stack cannot return to instrumentation reach the handler.
//!
//! The handler can be set once per process, so this scenario has its own test binary.
#![cfg(all(feature = "registry", feature = "std"))]

#[cfg(test)]
mod tests {
  use parking_lot::Mutex;
  use strict_test_support::ensure_eq;
  use strict_test_support::ensure_ok;
  use tracing::subscriber::with_default;
  use tracing_core::Event;
  use tracing_core::Metadata;
  use tracing_core::Subscriber;
  use tracing_core::dispatcher::Operation;
  use tracing_core::dispatcher::SetUnreturnedHandlerError;
  use tracing_core::dispatcher::set_unreturned_handler;
  use tracing_core::subscriber::SubscriberError;
  use tracing_core::subscriber::SubscriberResult;
  use tracing_subscriber::layer::Context;
  use tracing_subscriber::layer::Filter;
  use tracing_subscriber::layer::Observer;
  use tracing_subscriber::prelude::*;

  /// One error the handler received, with the operation it came from.
  type Received = (Operation, SubscriberError);

  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// The subscriber could not be registered as a dispatcher.
    #[error(transparent)]
    Registration(#[from] SubscriberError),
    /// Retains both compared lists of received errors.
    #[error(transparent)]
    Received(#[from] strict_test_support::ComparisonFailure<Vec<Received>, Vec<Received>>),
    /// Retains the refused handler installation.
    #[error(transparent)]
    Install(#[from] strict_test_support::ResultFailure<SetUnreturnedHandlerError>),
  }

  /// Errors the handler received, in order.
  static RECEIVED: Mutex<Vec<Received>> = Mutex::new(Vec::new());

  /// Keeps each error the handler is given.
  #[allow(
    clippy::single_call_fn,
    reason = "a handler is installed as a function pointer, so it has to be a named function"
  )]
  fn keep(operation: Operation, error: &SubscriberError, _count: usize) {
    RECEIVED.lock().push((operation, error.clone()));
  }

  /// Returns the error the failing observer returns for every event.
  fn event_error() -> SubscriberError {
    SubscriberError::new(format_args!("the observer could not record the event"))
  }

  /// Returns the error the failing filter returns for every decision.
  fn filter_error() -> SubscriberError {
    SubscriberError::new(format_args!("the filter could not decide"))
  }

  /// An observer that cannot record any event.
  #[derive(Debug)]
  struct FailsEvents;

  impl<S: Subscriber> Observer<S> for FailsEvents {
    fn on_event(&self, _event: &Event<'_>, _ctx: Context<'_, S>) -> SubscriberResult {
      Err(event_error())
    }
  }

  /// An observer that ignores everything it is shown.
  #[derive(Debug)]
  struct Quiet;

  impl<S: Subscriber> Observer<S> for Quiet {}

  /// A per-layer filter that cannot decide.
  #[derive(Debug)]
  struct CannotDecide;

  impl<S> Filter<S> for CannotDecide {
    fn enabled(&self, _meta: &Metadata<'_>, _cx: &Context<'_, S>) -> SubscriberResult<bool> {
      Err(filter_error())
    }
  }

  #[test]
  fn the_handler_receives_a_per_layer_filter_error_and_a_discarded_event_error() -> Result<(), TestError> {
    ensure_ok(set_unreturned_handler(keep), "the handler is installed")?;
    let subscriber = tracing_subscriber::registry()
      .with(FailsEvents)
      .with(Quiet.with_filter(CannotDecide));

    with_default(subscriber, || tracing::info!("an event two parts of the stack fail on"))?;

    let expected = Vec::from([(Operation::PerLayerFilter, filter_error()), (Operation::Event, event_error())]);
    ensure_eq(
      RECEIVED.lock().clone(),
      expected,
      "the handler receives the filter's error and then the event's error",
    )
    .map(drop)
    .map_err(TestError::from)
  }
}
