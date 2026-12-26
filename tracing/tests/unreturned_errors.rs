//! Subscriber errors met by macros and span handles are reported, because their callers have
//! no `Result` to return them in.
#![cfg(feature = "std")]

#[cfg(test)]
mod tests {
  use parking_lot::Mutex;
  use strict_test_support::ensure;
  use strict_test_support::ensure_eq;
  use tracing::Dispatch;
  use tracing::Level;
  use tracing::Span;
  use tracing::dispatcher::Operation;
  use tracing::dispatcher::unreturned_count;
  use tracing::dispatcher::with_default;
  use tracing::field::Empty;
  use tracing_core::subscriber::SubscriberError;
  use tracing_core::test_util::FailingSubscriber;

  /// The operations a span handle or macro can meet an error from, in the order the counts are
  /// compared.
  const WATCHED: [Operation; 9] = [
    Operation::Enabled,
    Operation::NewSpan,
    Operation::Record,
    Operation::FollowsFrom,
    Operation::Enter,
    Operation::Exit,
    Operation::CloneSpan,
    Operation::Close,
    Operation::CurrentSpan,
  ];

  /// How often each watched operation was reported, in the order of [`WATCHED`].
  type Reports = Vec<usize>;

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
  }

  /// Runs `exercise` under a subscriber that fails `failing`, and returns what `exercise`
  /// returned with how often each watched operation was reported meanwhile.
  fn reported_under<T>(
    failing: impl IntoIterator<Item = Operation>,
    exercise: impl FnOnce() -> T,
  ) -> Result<(T, Reports), SubscriberError> {
    // The counters are process-wide. Keep other scenarios out of the interval
    // between the two observations, including registration and handle drops.
    static OBSERVATION: Mutex<()> = Mutex::new(());
    let _observation = OBSERVATION.lock();
    let dispatch = Dispatch::new(FailingSubscriber::new(failing))?;
    let before = WATCHED.map(unreturned_count);
    let outcome = with_default(&dispatch, exercise);
    let reported = WATCHED
      .map(unreturned_count)
      .into_iter()
      .zip(before)
      .map(|(after, earlier)| after.saturating_sub(earlier))
      .collect();
    Ok((outcome, reported))
  }

  /// Creates a span, records a value, links it to itself, enters and exits it, clones it and
  /// drops both handles. Returns whether the span was enabled.
  fn use_a_span() -> bool {
    let span = tracing::info_span!("reported span", recorded = Empty);
    let enabled = !span.is_disabled();
    let _recorded = span.record("recorded", 1);
    let _linked = span.follows_from(span.id());
    span.in_scope(|| {});
    let second_handle = span.clone();
    drop(second_handle);
    drop(span);
    enabled
  }

  #[test]
  fn a_span_handle_reports_each_error_its_subscriber_returns() -> Result<(), TestError> {
    let failing = [
      Operation::Record,
      Operation::FollowsFrom,
      Operation::Enter,
      Operation::Exit,
      Operation::CloneSpan,
      Operation::Close,
    ];
    let (enabled, reported) = reported_under(failing, use_a_span)?;

    ensure(enabled, "the span is created, because creating it did not fail").map(drop)?;
    ensure_eq(
      reported,
      Vec::from([0, 0, 1, 1, 1, 1, 1, 2, 0]),
      "each failed operation is reported once, and both dropped handles report their close",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn a_span_whose_creation_fails_is_disabled_and_the_error_is_reported() -> Result<(), TestError> {
    let (enabled, reported) = reported_under([Operation::NewSpan], use_a_span)?;

    ensure(!enabled, "a span the subscriber could not create is disabled").map(drop)?;
    ensure_eq(
      reported,
      Vec::from([0, 1, 0, 0, 0, 0, 0, 0, 0]),
      "only the failed creation is reported, because a disabled span calls nothing else",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn asking_for_the_current_span_reports_the_error_and_gives_no_span() -> Result<(), TestError> {
    let (current_is_none, reported) = reported_under([Operation::CurrentSpan], || Span::current().is_none())?;

    ensure(current_is_none, "a subscriber that cannot say gives no current span").map(drop)?;
    ensure_eq(
      reported,
      Vec::from([0, 0, 0, 0, 0, 0, 0, 0, 1]),
      "the failed query is reported once",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn asking_whether_a_level_is_enabled_reports_the_error_and_answers_no() -> Result<(), TestError> {
    let (enabled, reported) = reported_under([Operation::Enabled], || tracing::enabled!(Level::INFO))?;

    ensure(!enabled, "a subscriber that cannot decide counts as disabled").map(drop)?;
    ensure_eq(
      reported,
      Vec::from([1, 0, 0, 0, 0, 0, 0, 0, 0]),
      "the failed decision is reported once",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn a_subscriber_that_returns_no_error_reports_nothing() -> Result<(), TestError> {
    let (enabled, reported) = reported_under([], || {
      let enabled = use_a_span() && tracing::enabled!(Level::INFO);
      enabled && Span::current().is_none()
    })?;

    ensure(enabled, "the span and the level are enabled").map(drop)?;
    ensure_eq(reported, Vec::from([0; 9]), "nothing is reported when nothing fails")
      .map(drop)
      .map_err(TestError::from)
  }
}
