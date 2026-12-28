//! Subscriber errors met while forwarding a log record are reported, because `log` gives its
//! loggers no `Result` to return them in.
#![cfg(all(feature = "log-tracer", feature = "std"))]

#[cfg(test)]
mod tests {
  use std::io;

  use parking_lot::Mutex;
  use strict_test_support::ensure;
  use strict_test_support::ensure_eq;
  use strict_test_support::ensure_ok;
  use tracing_core::Dispatch;
  use tracing_core::dispatcher::Operation;
  use tracing_core::dispatcher::unreturned_count;
  use tracing_core::dispatcher::with_default;
  use tracing_core::subscriber::SubscriberError;
  use tracing_core::test_util::FailingSubscriber;
  use tracing_log::LogTracer;
  use tracing_log::log;
  use tracing_log::log::Log as _;

  /// How often the enabled check and the event were reported.
  type Reports = (usize, usize);

  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// The subscriber could not be registered as a dispatcher.
    #[error(transparent)]
    Registration(#[from] SubscriberError),
    /// A boolean expectation failed.
    #[error(transparent)]
    Condition(#[from] strict_test_support::ConditionFailure),
    /// Retains both compared report counts.
    #[error(transparent)]
    Reports(#[from] strict_test_support::ComparisonFailure<Reports, Reports>),
    /// Retains the failed conversion of a log record.
    #[error(transparent)]
    Forward(#[from] strict_test_support::ResultFailure<io::Error>),
  }

  /// Returns how often the enabled check and the event have been reported so far.
  fn reports() -> Reports {
    (unreturned_count(Operation::Enabled), unreturned_count(Operation::Event))
  }

  /// Runs `exercise` under a subscriber that fails `failing`, and returns what `exercise`
  /// returned with how often the enabled check and the event were reported meanwhile.
  fn reported_under<T>(
    failing: impl IntoIterator<Item = Operation>,
    exercise: impl FnOnce() -> T,
  ) -> Result<(T, Reports), SubscriberError> {
    // Enabled and event counts span the process. Keep other tests out of
    // the measurement from registration through dispatcher drop.
    static OBSERVATION: Mutex<()> = Mutex::new(());
    let _observation = OBSERVATION.lock();
    let dispatch = Dispatch::new(FailingSubscriber::new(failing))?;
    let before = reports();
    let outcome = with_default(&dispatch, exercise);
    let after = reports();
    Ok((outcome, (after.0.saturating_sub(before.0), after.1.saturating_sub(before.1))))
  }

  /// Forwards one log record to the current subscriber.
  fn forward_one_record() -> io::Result<()> {
    tracing_log::format_trace(
      &log::Record::builder()
        .level(log::Level::Info)
        .target("unreturned_errors")
        .args(format_args!("a forwarded record"))
        .build(),
    )
  }

  #[test]
  fn a_record_whose_event_fails_is_reported() -> Result<(), TestError> {
    let (forwarded, reported) = reported_under([Operation::Event], forward_one_record)?;

    ensure_ok(forwarded, "the record is converted although the subscriber failed")?;
    ensure_eq(reported, (0, 1), "the subscriber's event error is reported once")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn a_record_whose_enabled_check_fails_is_reported_and_not_forwarded() -> Result<(), TestError> {
    let (forwarded, reported) = reported_under([Operation::Enabled, Operation::Event], forward_one_record)?;

    ensure_ok(forwarded, "the record is converted although the subscriber failed")?;
    ensure_eq(
      reported,
      (1, 0),
      "the failed check is reported once and the record is never offered as an event",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn the_log_tracer_reports_a_failed_enabled_check_and_answers_no() -> Result<(), TestError> {
    let metadata = log::Metadata::builder()
      .level(log::Level::Info)
      .target("unreturned_errors")
      .build();
    let (enabled, reported) = reported_under([Operation::Enabled], || LogTracer::new().enabled(&metadata))?;

    ensure(!enabled, "a subscriber that cannot decide counts as disabled").map(drop)?;
    ensure_eq(reported, (1, 0), "the failed check is reported once")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn a_record_the_subscriber_accepts_reports_nothing() -> Result<(), TestError> {
    let (forwarded, reported) = reported_under([], forward_one_record)?;

    ensure_ok(forwarded, "the record is converted")?;
    ensure_eq(reported, (0, 0), "nothing is reported when nothing fails")
      .map(drop)
      .map_err(TestError::from)
  }
}
