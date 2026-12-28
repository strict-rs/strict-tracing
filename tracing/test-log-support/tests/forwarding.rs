//! Field expressions run once per accepted event and never for rejected events.

#[cfg(test)]
mod tests {
  use std::cell::Cell;

  use strict_test_support::ensure_eq;
  use test_log_support::LogComparisonFailure;
  use test_log_support::Test;
  use tracing::Level;
  use tracing::event;
  use tracing::subscriber::NoSubscriber;
  use tracing::subscriber::SubscriberError;
  use tracing::subscriber::set_default;

  /// Logger installation, dispatcher registration, and forwarding observations.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// The logger could not be installed.
    #[error(transparent)]
    Logger(#[from] strict_test_support::ResultFailure<log::SetLoggerError>),
    /// Installing the subscriber failed.
    #[error(transparent)]
    Subscriber(#[from] SubscriberError),
    /// The actual record differs from the expected output.
    #[error(transparent)]
    Record(#[from] LogComparisonFailure),
    /// Retain the observed and expected evaluation counts.
    #[error(transparent)]
    Evaluations(#[from] strict_test_support::ComparisonFailure<usize, usize>),
  }

  #[test]
  fn evaluate_fields_only_for_an_interested_destination() -> Result<(), TestError> {
    let capture = Test::try_with_filters(&[("accepted", log::LevelFilter::Trace)])?;
    let count = Cell::new(0_usize);
    let next = || {
      let calls = count.get().saturating_add(1);
      count.set(calls);
      calls
    };

    event!(target: "rejected", Level::TRACE, field = next());
    capture.try_assert_not_logged()?;
    ensure_eq(count.get(), 0, "a rejected logger leaves fields unevaluated").map(drop)?;

    event!(target: "accepted", parent: None, Level::TRACE, field = next());
    capture.try_assert_logged("field=1")?;
    ensure_eq(count.get(), 1, "an explicit root event evaluates its fields once").map(drop)?;

    let _guard = set_default(NoSubscriber::default())?;
    event!(target: "accepted", Level::TRACE, field = next());
    if cfg!(feature = "log-always") {
      capture.try_assert_logged("field=2")?;
      ensure_eq(count.get(), 2, "log-always still forwards with a subscriber").map(drop)?;
    } else {
      capture.try_assert_not_logged()?;
      ensure_eq(count.get(), 1, "ordinary logging yields to the installed subscriber").map(drop)?;
    }
    Ok(())
  }
}
