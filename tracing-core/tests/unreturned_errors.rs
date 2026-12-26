//! Coverage for subscriber errors that have no caller to return to.
#![cfg(feature = "std")]

#[cfg(test)]
mod tests {
  use parking_lot::Mutex;
  use strict_test_support::ensure;
  use strict_test_support::ensure_eq;
  use tracing_core::Dispatch;
  use tracing_core::Event;
  use tracing_core::Kind;
  use tracing_core::Level;
  use tracing_core::Metadata;
  use tracing_core::callsite::Callsite as _;
  use tracing_core::callsite::DefaultCallsite;
  use tracing_core::callsite::Identifier;
  use tracing_core::dispatcher;
  use tracing_core::dispatcher::Operation;
  use tracing_core::field::FieldSet;
  use tracing_core::metadata::SourceLocation;
  use tracing_core::span::Id;
  use tracing_core::subscriber::SubscriberError;
  use tracing_core::test_util::FailingSubscriber;
  use tracing_core::test_util::NoOpSubscriber;
  use tracing_core::test_util::Primary;

  /// Interest combines every live dispatcher in this process, even for a thread-local default.
  /// Hold this guard until the scenario's dispatchers have all been dropped.
  static DISPATCHERS: Mutex<()> = Mutex::new(());

  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// A boolean expectation failed.
    #[error(transparent)]
    Condition(#[from] strict_test_support::ConditionFailure),
    /// Retains both compared counts.
    #[error(transparent)]
    Count(#[from] strict_test_support::ComparisonFailure<usize, usize>),
    /// The subscriber could not be registered as a dispatcher.
    #[error(transparent)]
    Registration(#[from] SubscriberError),
  }

  /// Callsite registered while a subscriber cannot answer for its interest.
  static UNANSWERED_CALLSITE: DefaultCallsite = {
    /// Metadata for the callsite whose registration fails.
    static META: Metadata<'static> = Metadata::new(
      "unanswered event",
      "unreturned_errors::unanswered",
      Level::INFO,
      &SourceLocation::empty(),
      &FieldSet::new(&[], Identifier(&UNANSWERED_CALLSITE)),
      Kind::EVENT,
    );
    DefaultCallsite::new(&META)
  };

  /// Callsite registered while every subscriber answers for its interest.
  static ANSWERED_CALLSITE: DefaultCallsite = {
    /// Metadata for the callsite whose registration succeeds.
    static META: Metadata<'static> = Metadata::new(
      "answered event",
      "unreturned_errors::answered",
      Level::INFO,
      &SourceLocation::empty(),
      &FieldSet::new(&[], Identifier(&ANSWERED_CALLSITE)),
      Kind::EVENT,
    );
    DefaultCallsite::new(&META)
  };

  #[test]
  fn dispatching_an_event_reports_the_error_its_subscriber_returned() -> Result<(), TestError> {
    let _registry = DISPATCHERS.lock();
    let meta = ANSWERED_CALLSITE.metadata();
    let values = meta.fields().value_set(&[]);

    let failing = Dispatch::new(FailingSubscriber::new([Operation::Event]))?;
    let before = dispatcher::unreturned_count(Operation::Event);
    dispatcher::with_default(&failing, || Event::dispatch(meta, &values));
    dispatcher::with_default(&failing, || Event::child_of(None::<Id>, meta, &values));
    let after_failing = dispatcher::unreturned_count(Operation::Event);
    ensure_eq(after_failing, before.saturating_add(2), "each discarded event error is counted").map(drop)?;

    let working = Dispatch::new(NoOpSubscriber::<Primary>::new())?;
    dispatcher::with_default(&working, || Event::dispatch(meta, &values));
    ensure_eq(
      dispatcher::unreturned_count(Operation::Event),
      after_failing,
      "a recorded event reports nothing",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn a_callsite_whose_registration_failed_is_asked_again_at_each_use() -> Result<(), TestError> {
    let _registry = DISPATCHERS.lock();
    let failing = Dispatch::new(FailingSubscriber::new([Operation::RegisterCallsite]))?;
    let before = dispatcher::unreturned_count(Operation::RegisterCallsite);
    let interest = dispatcher::with_default(&failing, || UNANSWERED_CALLSITE.interest());
    ensure(
      interest.is_sometimes(),
      "a callsite whose subscriber could not answer is not switched off",
    )
    .map(drop)?;
    ensure(
      dispatcher::unreturned_count(Operation::RegisterCallsite) > before,
      "the failed callsite registration is reported",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn a_callsite_whose_registration_succeeded_caches_the_answer() -> Result<(), TestError> {
    let _registry = DISPATCHERS.lock();
    let working = Dispatch::new(FailingSubscriber::new([Operation::Event]))?;
    let interest = dispatcher::with_default(&working, || ANSWERED_CALLSITE.interest());
    ensure(interest.is_always(), "a callsite whose subscriber answered keeps that answer")
      .map(drop)
      .map_err(TestError::from)
  }
}
