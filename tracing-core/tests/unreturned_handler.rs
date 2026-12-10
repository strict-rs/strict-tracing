//! Coverage for the handler that receives subscriber errors with no caller to return to.
//!
//! The handler can be set once per process, so this scenario has its own test binary.

#[cfg(test)]
mod tests {
  use parking_lot::Mutex;
  use strict_test_support::ensure;
  use strict_test_support::ensure_eq;
  use strict_test_support::ensure_ok;
  use tracing_core::dispatcher;
  use tracing_core::dispatcher::Operation;
  use tracing_core::dispatcher::SetUnreturnedHandlerError;
  use tracing_core::subscriber::SubscriberError;

  /// One call the handler received.
  type Received = (Operation, SubscriberError, usize);

  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// A boolean expectation failed.
    #[error(transparent)]
    Condition(#[from] strict_test_support::ConditionFailure),
    /// Retains both compared counts.
    #[error(transparent)]
    Count(#[from] strict_test_support::ComparisonFailure<usize, usize>),
    /// Retains both compared lists of handler calls.
    #[error(transparent)]
    Calls(#[from] strict_test_support::ComparisonFailure<Vec<Received>, Vec<Received>>),
    /// Retains the refused first installation.
    #[error(transparent)]
    Install(#[from] strict_test_support::ResultFailure<SetUnreturnedHandlerError>),
  }

  /// Calls the handler received, in order.
  static RECEIVED: Mutex<Vec<Received>> = Mutex::new(Vec::new());

  /// Records each call, and reports a second error from inside the handler for one operation.
  fn recording_handler(operation: Operation, error: &SubscriberError, count: usize) {
    RECEIVED.lock().push((operation, error.clone(), count));
    if operation == Operation::Enter {
      dispatcher::report_unreturned(Operation::Exit, error);
    }
  }

  /// Returns the calls the handler has received so far.
  fn received() -> Vec<Received> {
    RECEIVED.lock().clone()
  }

  #[test]
  fn the_handler_receives_every_error_with_its_running_count() -> Result<(), TestError> {
    ensure_ok(
      dispatcher::set_unreturned_handler(recording_handler),
      "the first handler is installed",
    )?;
    let reinstall = dispatcher::set_unreturned_handler(recording_handler);
    ensure(reinstall.is_err(), "a second handler is refused").map(drop)?;

    let record_error = SubscriberError::new(format_args!("record store unavailable"));
    let before = dispatcher::unreturned_count(Operation::Record);
    for _attempt in 0..3_usize {
      dispatcher::report_unreturned(Operation::Record, &record_error);
    }
    let expected = Vec::from([
      (Operation::Record, record_error.clone(), before.saturating_add(1)),
      (Operation::Record, record_error.clone(), before.saturating_add(2)),
      (Operation::Record, record_error, before.saturating_add(3)),
    ]);
    ensure_eq(
      received(),
      expected.clone(),
      "the handler receives every failure, not only the ones the notice prints",
    )
    .map(drop)?;

    let enter_error = SubscriberError::new(format_args!("enter failed"));
    let exits_before = dispatcher::unreturned_count(Operation::Exit);
    let enters_before = dispatcher::unreturned_count(Operation::Enter);
    dispatcher::report_unreturned(Operation::Enter, &enter_error);
    ensure_eq(
      dispatcher::unreturned_count(Operation::Exit),
      exits_before.saturating_add(1),
      "an error reported from inside the handler is counted",
    )
    .map(drop)?;
    let mut with_enter = expected;
    with_enter.push((Operation::Enter, enter_error, enters_before.saturating_add(1)));
    ensure_eq(
      received(),
      with_enter,
      "an error reported from inside the handler does not re-enter the handler",
    )
    .map(drop)
    .map_err(TestError::from)
  }
}
