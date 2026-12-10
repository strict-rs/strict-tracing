//! Coverage for installing or attaching a subscriber that refuses registration.
#![cfg(feature = "std")]

#[cfg(test)]
mod tests {
  use strict_test_support::ensure;
  use strict_test_support::ensure_eq;
  use tracing::Dispatch;
  use tracing::dispatcher;
  use tracing::instrument::WithSubscriber as _;
  use tracing::subscriber;
  use tracing::subscriber::NoSubscriber;
  use tracing::subscriber::SubscriberError;
  use tracing_core::test_util::FailingSubscriber;
  use tracing_core::test_util::NoOpSubscriber;
  use tracing_core::test_util::Primary;

  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// A boolean expectation failed.
    #[error(transparent)]
    Condition(#[from] strict_test_support::ConditionFailure),
    /// Retains both compared registration errors.
    #[error(transparent)]
    Refusal(#[from] strict_test_support::ComparisonFailure<Option<SubscriberError>, Option<SubscriberError>>),
    /// A subscriber that should register could not be registered.
    #[error(transparent)]
    Registration(#[from] SubscriberError),
  }

  /// Returns whether the current default dispatch forwards to a subscriber of type `S`.
  fn default_is<S: 'static>() -> bool {
    dispatcher::get_default(Dispatch::is::<S>)
  }

  #[test]
  fn with_default_returns_the_registration_error_and_does_not_run_the_closure() -> Result<(), TestError> {
    let mut ran = false;
    let refused = subscriber::with_default(FailingSubscriber::refusing_registration(), || ran = true).err();
    ensure_eq(
      refused,
      Some(FailingSubscriber::registration_error()),
      "the subscriber's registration error is returned",
    )
    .map(drop)?;
    ensure(!ran, "the closure does not run under a subscriber that could not be registered").map(drop)?;
    ensure(default_is::<NoSubscriber>(), "the default subscriber is unchanged")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn with_default_runs_the_closure_under_a_subscriber_that_registers() -> Result<(), TestError> {
    let installed = subscriber::with_default(NoOpSubscriber::<Primary>::new(), default_is::<NoOpSubscriber<Primary>>)?;
    ensure(installed, "the closure runs with the subscriber as the default")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn set_default_returns_the_registration_error_and_keeps_the_current_default() -> Result<(), TestError> {
    let _earlier = subscriber::set_default(NoOpSubscriber::<Primary>::new())?;
    let refused = subscriber::set_default(FailingSubscriber::refusing_registration()).err();
    ensure_eq(
      refused,
      Some(FailingSubscriber::registration_error()),
      "the subscriber's registration error is returned in place of a guard",
    )
    .map(drop)?;
    ensure(default_is::<NoOpSubscriber<Primary>>(), "the earlier default stays installed")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn attaching_a_subscriber_that_refuses_registration_returns_its_error() -> Result<(), TestError> {
    let refused = 5_u64.with_subscriber(FailingSubscriber::refusing_registration()).err();
    ensure_eq(
      refused,
      Some(FailingSubscriber::registration_error()),
      "the subscriber's registration error is returned in place of a wrapper",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn attaching_a_dispatch_has_no_error_to_return() -> Result<(), TestError> {
    let dispatch = Dispatch::new(NoOpSubscriber::<Primary>::new())?;
    // A dispatch is already registered, so the error type of attaching it has no values.
    let Ok(attached) = 5_u64.with_subscriber(dispatch);
    ensure(
      attached.dispatcher().is::<NoOpSubscriber<Primary>>(),
      "the wrapper holds the dispatch it was given",
    )
    .map(drop)
    .map_err(TestError::from)
  }
}
