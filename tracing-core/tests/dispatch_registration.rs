//! Coverage for building a dispatch from a subscriber that refuses registration.
#![cfg(feature = "std")]

#[cfg(test)]
mod tests {
  use std::num::NonZeroU64;
  use std::sync::Arc;
  use std::sync::atomic::AtomicBool;
  use std::sync::atomic::AtomicUsize;
  use std::sync::atomic::Ordering;

  use strict_test_support::ensure;
  use strict_test_support::ensure_eq;
  use tracing_core::Dispatch;
  use tracing_core::Event;
  use tracing_core::Kind;
  use tracing_core::Level;
  use tracing_core::Metadata;
  use tracing_core::callsite;
  use tracing_core::callsite::DefaultCallsite;
  use tracing_core::callsite::Identifier;
  use tracing_core::dispatcher;
  use tracing_core::dispatcher::TryIntoDispatch as _;
  use tracing_core::field::FieldSet;
  use tracing_core::metadata::SourceLocation;
  use tracing_core::span;
  use tracing_core::subscriber::Interest;
  use tracing_core::subscriber::NoSubscriber;
  use tracing_core::subscriber::Subscriber;
  use tracing_core::subscriber::SubscriberError;
  use tracing_core::subscriber::SubscriberResult;
  use tracing_core::test_util::CallsiteTrackingSubscriber;
  use tracing_core::test_util::FailingSubscriber;
  use tracing_core::test_util::NoOpSubscriber;
  use tracing_core::test_util::Primary;

  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// A boolean expectation failed.
    #[error(transparent)]
    Condition(#[from] strict_test_support::ConditionFailure),
    /// Retains both compared counts.
    #[error(transparent)]
    Count(#[from] strict_test_support::ComparisonFailure<usize, usize>),
    /// Retains both compared registration errors.
    #[error(transparent)]
    Refusal(#[from] strict_test_support::ComparisonFailure<Option<SubscriberError>, Option<SubscriberError>>),
    /// A subscriber that should register could not be registered.
    #[error(transparent)]
    Registration(#[from] SubscriberError),
  }

  /// Callsite that exists before the subscribers under test are registered.
  static EXISTING_CALLSITE: DefaultCallsite = {
    /// Metadata for the callsite that exists before registration.
    static META: Metadata<'static> = Metadata::new(
      "existing event",
      "dispatch_registration::existing",
      Level::INFO,
      &SourceLocation::empty(),
      &FieldSet::new(&[], Identifier(&EXISTING_CALLSITE)),
      Kind::EVENT,
    );
    DefaultCallsite::new(&META)
  };

  /// What a [`Watched`] subscriber was told, shared with the test.
  #[derive(Default)]
  struct Seen {
    /// Times the subscriber was told about its dispatch.
    registrations: AtomicUsize,
    /// Times the subscriber was asked about a callsite.
    callsites:     AtomicUsize,
    /// Whether the subscriber has been dropped.
    dropped:       AtomicBool,
  }

  /// Subscriber that records what it is told and refuses registration on request.
  struct Watched {
    /// Whether `on_register_dispatch` returns an error.
    refuses: bool,
    /// Record shared with the test.
    seen:    Arc<Seen>,
  }

  impl Watched {
    /// Returns a subscriber and the record of what it is told.
    fn new(refuses: bool) -> (Self, Arc<Seen>) {
      let seen = Arc::new(Seen::default());
      let watched = Self {
        refuses,
        seen: Arc::clone(&seen),
      };
      (watched, seen)
    }
  }

  impl Subscriber for Watched {
    fn on_register_dispatch(&self, _subscriber: &Dispatch) -> SubscriberResult {
      let _earlier = self.seen.registrations.fetch_add(1, Ordering::SeqCst);
      if self.refuses {
        return Err(FailingSubscriber::registration_error());
      }
      Ok(())
    }

    fn register_callsite(&self, _metadata: &'static Metadata<'static>) -> SubscriberResult<Interest> {
      let _earlier = self.seen.callsites.fetch_add(1, Ordering::SeqCst);
      Ok(Interest::always())
    }

    fn enabled(&self, _metadata: &Metadata<'_>) -> SubscriberResult<bool> {
      Ok(true)
    }

    fn new_span(&self, _span: &span::Attributes<'_>) -> SubscriberResult<span::Id> {
      Ok(span::Id::from_non_zero_u64(NonZeroU64::MIN))
    }

    fn record(&self, _span: span::Id, _values: &span::Record<'_>) -> SubscriberResult {
      Ok(())
    }

    fn record_follows_from(&self, _span: span::Id, _follows: span::Id) -> SubscriberResult {
      Ok(())
    }

    fn event(&self, _event: &Event<'_>) -> SubscriberResult {
      Ok(())
    }

    fn enter(&self, _span: span::Id) -> SubscriberResult {
      Ok(())
    }

    fn exit(&self, _span: span::Id) -> SubscriberResult {
      Ok(())
    }
  }

  impl Drop for Watched {
    fn drop(&mut self) {
      self.seen.dropped.store(true, Ordering::SeqCst);
    }
  }

  /// Registers [`EXISTING_CALLSITE`] under a working subscriber.
  fn register_existing_callsite() -> Result<(), TestError> {
    let working = Dispatch::new(NoOpSubscriber::<Primary>::new())?;
    let _interest = dispatcher::with_default(&working, || EXISTING_CALLSITE.interest());
    Ok(())
  }

  #[test]
  fn a_subscriber_that_refuses_registration_yields_no_dispatch_and_is_dropped() -> Result<(), TestError> {
    let (watched, seen) = Watched::new(true);
    let refused = Dispatch::new(watched).err();
    ensure_eq(
      refused,
      Some(FailingSubscriber::registration_error()),
      "the subscriber's registration error is returned in place of a dispatch",
    )
    .map(drop)?;
    ensure(
      seen.dropped.load(Ordering::SeqCst),
      "the refused subscriber is dropped before its error is returned",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn a_refused_subscriber_is_never_asked_about_a_callsite() -> Result<(), TestError> {
    register_existing_callsite()?;

    let (refusing, refused_seen) = Watched::new(true);
    let refused = Dispatch::new(refusing).err();
    ensure_eq(
      refused,
      Some(FailingSubscriber::registration_error()),
      "the registration is refused",
    )
    .map(drop)?;
    callsite::rebuild_interest_cache();
    ensure_eq(
      refused_seen.callsites.load(Ordering::SeqCst),
      0,
      "a refused subscriber is not asked about the callsite that already exists",
    )
    .map(drop)?;

    let (accepting, accepted_seen) = Watched::new(false);
    let _accepted = Dispatch::new(accepting)?;
    ensure(
      accepted_seen.callsites.load(Ordering::SeqCst) >= 1,
      "a subscriber that registers is asked about the callsite that already exists",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn a_refused_registration_leaves_the_registered_dispatches_in_place() -> Result<(), TestError> {
    register_existing_callsite()?;
    let first = CallsiteTrackingSubscriber::new();
    let first_handle = first.handle();
    let second = CallsiteTrackingSubscriber::new();
    let second_handle = second.handle();
    let _first_dispatch = Dispatch::new(first)?;
    let _second_dispatch = Dispatch::new(second)?;

    let refused = Dispatch::new(FailingSubscriber::refusing_registration()).err();
    ensure_eq(
      refused,
      Some(FailingSubscriber::registration_error()),
      "the registration is refused",
    )
    .map(drop)?;

    let first_before = first_handle.register_count();
    let second_before = second_handle.register_count();
    callsite::rebuild_interest_cache();
    ensure(
      first_handle.register_count() > first_before,
      "the first registered dispatch is still asked about callsites",
    )
    .map(drop)?;
    ensure(
      second_handle.register_count() > second_before,
      "the second registered dispatch is still asked about callsites",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn a_working_subscriber_can_be_installed_after_a_refused_one() -> Result<(), TestError> {
    let refused = Dispatch::new(FailingSubscriber::refusing_registration()).err();
    ensure_eq(
      refused,
      Some(FailingSubscriber::registration_error()),
      "the registration is refused",
    )
    .map(drop)?;
    dispatcher::get_default(|current| ensure(current.is::<NoSubscriber>(), "the refused registration installed nothing").map(drop))?;

    let working = Dispatch::new(NoOpSubscriber::<Primary>::new())?;
    dispatcher::with_default(&working, || {
      dispatcher::get_default(|current| {
        ensure(
          current.is::<NoOpSubscriber<Primary>>(),
          "a working subscriber built afterwards becomes the default",
        )
        .map(drop)
      })
    })
    .map_err(TestError::from)
  }

  #[test]
  fn a_subscriber_converts_into_a_dispatch_by_registering_once() -> Result<(), TestError> {
    let (watched, seen) = Watched::new(false);
    let dispatch = watched.try_into_dispatch()?;
    ensure_eq(
      seen.registrations.load(Ordering::SeqCst),
      1,
      "converting a subscriber registers it once",
    )
    .map(drop)?;

    // A dispatch is already registered, so its conversion has no error to return.
    let Ok(same) = dispatch.try_into_dispatch();
    ensure(same.is::<Watched>(), "a dispatch converts into itself").map(drop)?;
    ensure_eq(
      seen.registrations.load(Ordering::SeqCst),
      1,
      "converting a dispatch does not register its subscriber again",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn a_subscriber_that_refuses_registration_does_not_convert_into_a_dispatch() -> Result<(), TestError> {
    let refused = FailingSubscriber::refusing_registration().try_into_dispatch().err();
    ensure_eq(
      refused,
      Some(FailingSubscriber::registration_error()),
      "the conversion returns the subscriber's registration error",
    )
    .map(drop)
    .map_err(TestError::from)
  }
}
