//! Construct expectations for traces which should be received
//!
//! This module contains constructors for expectations defined
//! in the [`event`], [`span`], and [`field`] modules.
//!
//! # Examples
//!
//! ```
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use tracing_mock::expect;
//! use tracing_mock::subscriber;
//!
//! let (subscriber, handle) = subscriber::mock()
//!   // Expect an event with message
//!   .event(expect::event().with_fields(expect::msg("message")))
//!   .only()
//!   .run_with_handle();
//!
//! tracing::subscriber::with_default(subscriber, || {
//!   tracing::info!("message");
//! })?;
//!
//! strict_test_support::ensure_ok(handle.finished(), "mock expectations finished")?;
//! # Ok(())
//! # }
//! ```
use std::fmt;

use tracing_core::Metadata;
use tracing_core::subscriber::SubscriberError;
use tracing_core::subscriber::SubscriberResult;

use crate::ancestry::ExpectedAncestry;
use crate::event::ExpectedEvent;
use crate::field::ExpectedField;
use crate::field::ExpectedFields;
use crate::field::ExpectedValue;
use crate::span::ExpectedId;
use crate::span::ExpectedSpan;
use crate::span::NewSpan;

/// Error type used internally for recorded expectation failures.
pub(crate) type ExpectationError = SubscriberError;

/// Result returned by expectation checks.
pub(crate) type ExpectationResult<T = ()> = SubscriberResult<T>;

/// Formats `tracing::Level` like its historical debug output.
pub(crate) fn display_level(level: tracing::Level) -> &'static str {
  if level == tracing::Level::ERROR {
    "Level(Error)"
  } else if level == tracing::Level::WARN {
    "Level(Warn)"
  } else if level == tracing::Level::INFO {
    "Level(Info)"
  } else if level == tracing::Level::DEBUG {
    "Level(Debug)"
  } else {
    "Level(Trace)"
  }
}

/// Metadata expectations shared by expected spans and events.
#[derive(Clone, Debug, Eq, PartialEq, Default)]
pub(crate) struct ExpectedMetadata {
  /// Expected metadata name.
  pub(super) name:   Option<String>,
  /// Expected metadata level.
  pub(super) level:  Option<tracing::Level>,
  /// Expected metadata target.
  pub(super) target: Option<String>,
}

impl ExpectedMetadata {
  /// Checks the given metadata against this expected metadata and errors if
  /// there is a mismatch.
  ///
  /// The context `ctx` should fit into the followint sentence:
  ///
  /// > expected {ctx} named `expected_name`, but got one named `actual_name`
  ///
  /// Examples could be:
  /// * a new span
  /// * to enter a span
  /// * an event
  pub(super) fn check(&self, actual: &Metadata<'_>, ctx: impl fmt::Display, subscriber_name: &str) -> ExpectationResult {
    if let Some(ref expected_name) = self.name {
      let actual_name = actual.name();
      if expected_name != actual_name {
        return Err(ExpectationError::from_args(format_args!(
          "\n[{subscriber_name}] expected {ctx} named `{expected_name}`,\n[{subscriber_name}] but got one named `{actual_name}` instead."
        )));
      }
    }

    if let Some(ref expected_level) = self.level {
      let actual_level = actual.level();
      if expected_level != actual_level {
        return Err(ExpectationError::from_args(format_args!(
          "\n[{subscriber_name}] expected {ctx} at level `{expected_level}`,\n[{subscriber_name}] but got one at level `{actual_level}` \
           instead.",
          expected_level = display_level(*expected_level),
          actual_level = display_level(*actual_level)
        )));
      }
    }

    if let Some(ref expected_target) = self.target {
      let actual_target = actual.target();
      if expected_target != actual_target {
        return Err(ExpectationError::from_args(format_args!(
          "\n[{subscriber_name}] expected {ctx} with target `{expected_target}`,\n[{subscriber_name}] but got one with target \
           `{actual_target}` instead."
        )));
      }
    }

    Ok(())
  }

  /// Returns `true` when at least one metadata field is constrained.
  pub(super) const fn has_expectations(&self) -> bool {
    self.name.is_some() || self.level.is_some() || self.target.is_some()
  }
}

impl fmt::Display for ExpectedMetadata {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    if let Some(ref name) = self.name {
      write!(f, " named `{name}`")?;
    }

    if let Some(ref level) = self.level {
      write!(f, " at the `{}` level", display_level(*level))?;
    }

    if let Some(ref target) = self.target {
      write!(f, " with target `{target}`")?;
    }

    Ok(())
  }
}

/// An expectation queued by a mock subscriber or layer.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Expect {
  /// Expect an event.
  Event(ExpectedEvent),
  /// Expect one span to follow from another.
  FollowsFrom {
    /// The span expected to follow another span.
    consequence: ExpectedSpan,
    /// The span expected to be followed from.
    cause:       ExpectedSpan,
  },
  /// Expect a span enter.
  Enter(ExpectedSpan),
  /// Expect a span exit.
  Exit(ExpectedSpan),
  /// Expect a span clone.
  CloneSpan(ExpectedSpan),
  /// Expect a span close.
  CloseSpan(ExpectedSpan),
  /// Expect fields to be recorded on a span.
  Visit(ExpectedSpan, ExpectedFields),
  /// Expect a new span.
  NewSpan(NewSpan),
  /// Expect dispatch registration.
  OnRegisterDispatch,
  /// Expect no further observations.
  Nothing,
}

/// Create a new [`ExpectedEvent`].
///
/// For details on how to add additional expectations to the expected
/// event, see the [`event`] module and the [`ExpectedEvent`] struct.
///
/// # Examples
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use tracing_mock::expect;
/// use tracing_mock::subscriber;
///
/// let (subscriber, handle) = subscriber::mock().event(expect::event()).run_with_handle();
///
/// tracing::subscriber::with_default(subscriber, || {
///   tracing::info!(field.name = "field_value");
/// })?;
///
/// strict_test_support::ensure_ok(handle.finished(), "mock expectations finished")?;
/// # Ok(())
/// # }
/// ```
///
/// If we expect an event and instead record something else, the test
/// will fail:
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use tracing_mock::expect;
/// use tracing_mock::subscriber;
///
/// let (subscriber, handle) = subscriber::mock().event(expect::event()).run_with_handle();
///
/// tracing::subscriber::with_default(subscriber, || {
///   let span = tracing::info_span!("span");
///   let _guard = span.enter();
/// })?;
///
/// strict_test_support::ensure(
///   handle.finished().is_err(),
///   "mock expectation mismatch returns an error",
/// )?;
/// # Ok(())
/// # }
/// ```
#[must_use]
pub fn event() -> ExpectedEvent {
  ExpectedEvent::default()
}

/// Construct a new [`ExpectedSpan`].
///
/// For details on how to add additional expectations to the expected
/// span, see the [`span`] module and the [`ExpectedSpan`] and
/// [`NewSpan`] structs.
///
/// # Examples
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use tracing_mock::expect;
/// use tracing_mock::subscriber;
///
/// let (subscriber, handle) = subscriber::mock()
///   .new_span(expect::span())
///   .enter(expect::span())
///   .run_with_handle();
///
/// tracing::subscriber::with_default(subscriber, || {
///   let span = tracing::info_span!("span");
///   let _guard = span.enter();
/// })?;
///
/// strict_test_support::ensure_ok(handle.finished(), "mock expectations finished")?;
/// # Ok(())
/// # }
/// ```
///
/// If we expect to enter a span and instead record something else, the test
/// will fail:
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use tracing_mock::expect;
/// use tracing_mock::subscriber;
///
/// let (subscriber, handle) = subscriber::mock().enter(expect::span()).run_with_handle();
///
/// tracing::subscriber::with_default(subscriber, || {
///   tracing::info!(field.name = "field_value");
/// })?;
///
/// strict_test_support::ensure(
///   handle.finished().is_err(),
///   "mock expectation mismatch returns an error",
/// )?;
/// # Ok(())
/// # }
/// ```
#[must_use]
pub fn span() -> ExpectedSpan {
  ExpectedSpan::default()
}

/// Construct a new [`ExpectedField`].
///
/// For details on how to set the value of the expected field and
/// how to expect multiple fields, see the [`field`] module and the
/// [`ExpectedField`] and [`ExpectedFields`] structs.
/// span, see the [`span`] module and the [`ExpectedSpan`] and
/// [`NewSpan`] structs.
///
/// # Examples
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use tracing_mock::expect;
/// use tracing_mock::subscriber;
///
/// let event = expect::event().with_fields(expect::field("field.name").with_value(&"field_value"));
///
/// let (subscriber, handle) = subscriber::mock().event(event).run_with_handle();
///
/// tracing::subscriber::with_default(subscriber, || {
///   tracing::info!(field.name = "field_value");
/// })?;
///
/// strict_test_support::ensure_ok(handle.finished(), "mock expectations finished")?;
/// # Ok(())
/// # }
/// ```
///
/// A different field value will cause the test to fail:
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use tracing_mock::expect;
/// use tracing_mock::subscriber;
///
/// let event = expect::event().with_fields(expect::field("field.name").with_value(&"field_value"));
///
/// let (subscriber, handle) = subscriber::mock().event(event).run_with_handle();
///
/// tracing::subscriber::with_default(subscriber, || {
///   tracing::info!(field.name = "different_field_value");
/// })?;
///
/// strict_test_support::ensure(
///   handle.finished().is_err(),
///   "mock expectation mismatch returns an error",
/// )?;
/// # Ok(())
/// # }
/// ```
#[must_use]
pub fn field<K>(name: K) -> ExpectedField
where
  String: From<K>,
{
  ExpectedField {
    name:  name.into(),
    value: ExpectedValue::Any,
  }
}

/// Construct a new message [`ExpectedField`].
///
/// For details on how to set the value of the message field and
/// how to expect multiple fields, see the [`field`] module and the
/// [`ExpectedField`] and [`ExpectedFields`] structs.
///
/// This is equivalent to
/// `expect::field("message").with_value(message)`.
///
/// # Examples
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use tracing_mock::expect;
/// use tracing_mock::subscriber;
///
/// let event = expect::event().with_fields(expect::msg("message"));
///
/// let (subscriber, handle) = subscriber::mock().event(event).run_with_handle();
///
/// tracing::subscriber::with_default(subscriber, || {
///   tracing::info!("message");
/// })?;
///
/// strict_test_support::ensure_ok(handle.finished(), "mock expectations finished")?;
/// # Ok(())
/// # }
/// ```
///
/// A different message value will cause the test to fail:
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use tracing_mock::expect;
/// use tracing_mock::subscriber;
///
/// let event = expect::event().with_fields(expect::msg("message"));
///
/// let (subscriber, handle) = subscriber::mock().event(event).run_with_handle();
///
/// tracing::subscriber::with_default(subscriber, || {
///   tracing::info!("different message");
/// })?;
///
/// strict_test_support::ensure(
///   handle.finished().is_err(),
///   "mock expectation mismatch returns an error",
/// )?;
/// # Ok(())
/// # }
/// ```
#[must_use]
pub fn msg(message: impl fmt::Display) -> ExpectedField {
  ExpectedField {
    name:  "message".to_owned(),
    value: ExpectedValue::Debug(message.to_string()),
  }
}

/// Returns a new, unset `ExpectedId`.
///
/// The `ExpectedId` needs to be attached to a [`NewSpan`] or an
/// [`ExpectedSpan`] passed to [`MockSubscriber::new_span`] to
/// ensure that it gets set. When the a clone of the same
/// `ExpectedSpan` is attached to an [`ExpectedSpan`] and passed to
/// any other method on [`MockSubscriber`] that accepts it, it will
/// ensure that it is exactly the same span used across those
/// distinct expectations.
///
/// For more details on how to use this struct, see the documentation
/// on [`ExpectedSpan::with_id`].
///
/// [`MockSubscriber`]: struct@crate::subscriber::MockSubscriber
/// [`MockSubscriber::new_span`]: fn@crate::subscriber::MockSubscriber::new_span
#[must_use]
pub fn id() -> ExpectedId {
  ExpectedId::new_unset()
}

/// Convenience function that returns [`ExpectedAncestry::IsContextualRoot`].
#[must_use]
pub const fn is_contextual_root() -> ExpectedAncestry {
  ExpectedAncestry::IsContextualRoot
}

/// Convenience function that returns [`ExpectedAncestry::HasContextualParent`] with
/// provided name.
#[must_use]
pub fn has_contextual_parent<S: Into<ExpectedSpan>>(span: S) -> ExpectedAncestry {
  ExpectedAncestry::HasContextualParent(span.into())
}

/// Convenience function that returns [`ExpectedAncestry::IsExplicitRoot`].
#[must_use]
pub const fn is_explicit_root() -> ExpectedAncestry {
  ExpectedAncestry::IsExplicitRoot
}

/// Convenience function that returns [`ExpectedAncestry::HasExplicitParent`] with
/// provided name.
#[must_use]
pub fn has_explicit_parent<S: Into<ExpectedSpan>>(span: S) -> ExpectedAncestry {
  ExpectedAncestry::HasExplicitParent(span.into())
}

impl Expect {
  /// Returns the expected span for a pending clone expectation.
  #[allow(
    clippy::single_call_fn,
    reason = "variant accessor keeps clone-span matching readable at the subscriber hook boundary"
  )]
  pub(crate) const fn clone_span(&self) -> Option<&ExpectedSpan> {
    match *self {
      Self::CloneSpan(ref span) => Some(span),
      Self::Event(_)
      | Self::FollowsFrom {
        ..
      }
      | Self::Enter(_)
      | Self::Exit(_)
      | Self::CloseSpan(_)
      | Self::Visit(..)
      | Self::NewSpan(_)
      | Self::OnRegisterDispatch
      | Self::Nothing => None,
    }
  }

  /// Returns the expected span for a pending close expectation.
  pub(crate) const fn close_span(&self) -> Option<&ExpectedSpan> {
    match *self {
      Self::CloseSpan(ref span) => Some(span),
      Self::Event(_)
      | Self::FollowsFrom {
        ..
      }
      | Self::Enter(_)
      | Self::Exit(_)
      | Self::CloneSpan(_)
      | Self::Visit(..)
      | Self::NewSpan(_)
      | Self::OnRegisterDispatch
      | Self::Nothing => None,
    }
  }

  /// Reports that a different observation occurred while this expectation was pending.
  pub(crate) fn bad(&self, subscriber_name: impl AsRef<str>, what: fmt::Arguments<'_>) -> ExpectationResult {
    let name = subscriber_name.as_ref();
    match *self {
      Self::Event(ref event) => Err(ExpectationError::from_args(format_args!(
        "\n[{name}] expected event {event}\n[{name}] but instead {what}",
      ))),
      Self::FollowsFrom {
        ref consequence,
        ref cause,
      } => Err(ExpectationError::from_args(format_args!(
        "\n[{name}] expected consequence {consequence} to follow cause {cause} but instead {what}",
      ))),
      Self::Enter(ref span) => Err(ExpectationError::from_args(format_args!(
        "\n[{name}] expected to enter {span}\n[{name}] but instead {what}",
      ))),
      Self::Exit(ref span) => Err(ExpectationError::from_args(format_args!(
        "\n[{name}] expected to exit {span}\n[{name}] but instead {what}",
      ))),
      Self::CloneSpan(ref span) => Err(ExpectationError::from_args(format_args!(
        "\n[{name}] expected to clone {span}\n[{name}] but instead {what}",
      ))),
      Self::CloseSpan(ref span) => Err(ExpectationError::from_args(format_args!(
        "\n[{name}] expected to close {span}\n[{name}] but instead {what}",
      ))),
      Self::Visit(ref span, ref fields) => Err(ExpectationError::from_args(format_args!(
        "\n[{name}] expected {span} to record {fields}\n[{name}] but instead {what}",
      ))),
      Self::NewSpan(ref span) => Err(ExpectationError::from_args(format_args!(
        "\n[{name}] expected {span}\n[{name}] but instead {what}"
      ))),
      Self::OnRegisterDispatch => Err(ExpectationError::from_args(format_args!(
        "\n[{name}] expected on_register_dispatch to be called\n[{name}] but instead {what}"
      ))),
      Self::Nothing => Err(ExpectationError::from_args(format_args!(
        "\n[{name}] expected nothing else to happen\n[{name}] but {what} instead",
      ))),
    }
  }
}

impl fmt::Display for Expect {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match *self {
      Self::Event(ref event) => write!(f, "event {event}"),
      Self::FollowsFrom {
        ref consequence,
        ref cause,
      } => {
        write!(f, "consequence {consequence} to follow cause {cause}")
      }
      Self::Enter(ref span) => write!(f, "enter {span}"),
      Self::Exit(ref span) => write!(f, "exit {span}"),
      Self::CloneSpan(ref span) => write!(f, "clone {span}"),
      Self::CloseSpan(ref span) => write!(f, "close {span}"),
      Self::Visit(ref span, ref fields) => write!(f, "{span} to record {fields}"),
      Self::NewSpan(ref span) => write!(f, "{span}"),
      Self::OnRegisterDispatch => f.write_str("on_register_dispatch"),
      Self::Nothing => f.write_str("nothing else"),
    }
  }
}

#[cfg(test)]
mod tests {

  use tracing_core::subscriber::SubscriberError;
  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// A boolean expectation failed.
    #[error(transparent)]
    Condition(#[from] strict_test_support::ConditionFailure),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    ResultSubscriberError(#[from] strict_test_support::ResultFailure<SubscriberError>),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    OptionSubscriberError(#[from] strict_test_support::OptionFailure<SubscriberError>),
    /// Retains the searched text and expected substring.
    #[error(transparent)]
    Substring(#[from] strict_test_support::SubstringFailure<String, String>),
  }

  use strict_test_support::ensure;
  use strict_test_support::ensure_contains;
  use strict_test_support::ensure_ok;
  use strict_test_support::ensure_some;
  use tracing_core::Interest;
  use tracing_core::Level;
  use tracing_core::Metadata;
  use tracing_core::callsite::Callsite;
  use tracing_core::metadata;
  use tracing_core::metadata::Kind;

  use super::Expect;
  use super::ExpectedMetadata;
  use crate::expect;

  struct MetadataTestCallsite;

  static METADATA_TEST_CALLSITE: MetadataTestCallsite = MetadataTestCallsite;
  static METADATA_TEST: Metadata<'static> = metadata! {
      name: "metadata_test",
      target: "metadata_target",
      level: Level::INFO,
      fields: &[],
      callsite: &METADATA_TEST_CALLSITE,
      kind: Kind::EVENT
  };

  impl Callsite for MetadataTestCallsite {
    fn set_interest(&self, _: Interest) {}

    fn metadata(&self) -> &Metadata<'_> {
      &METADATA_TEST
    }
  }

  #[test]
  fn metadata_expectations_accept_matching_metadata() -> Result<(), TestError> {
    let expected = ExpectedMetadata {
      name:   Some("metadata_test".to_owned()),
      level:  Some(Level::INFO),
      target: Some("metadata_target".to_owned()),
    };

    ensure_ok(
      expected.check(&METADATA_TEST, "an event", "metadata-test"),
      "matching metadata is accepted",
    )
    .map_err(TestError::from)
  }

  #[test]
  fn metadata_expectations_reject_mismatching_name_level_and_target() -> Result<(), TestError> {
    let wrong_name = ExpectedMetadata {
      name: Some("other_name".to_owned()),
      ..ExpectedMetadata::default()
    };
    let wrong_level = ExpectedMetadata {
      level: Some(Level::ERROR),
      ..ExpectedMetadata::default()
    };
    let wrong_target = ExpectedMetadata {
      target: Some("other_target".to_owned()),
      ..ExpectedMetadata::default()
    };

    ensure(
      wrong_name.check(&METADATA_TEST, "an event", "metadata-test").is_err(),
      "wrong name is rejected",
    )
    .map(drop)?;
    ensure(
      wrong_level.check(&METADATA_TEST, "an event", "metadata-test").is_err(),
      "wrong level is rejected",
    )
    .map(drop)?;
    ensure(
      wrong_target.check(&METADATA_TEST, "an event", "metadata-test").is_err(),
      "wrong target is rejected",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn clone_and_close_span_accessors_only_accept_matching_expectations() -> Result<(), TestError> {
    let copied_reference = Expect::CloneSpan(expect::span().named("cloned_span"));
    let lifecycle_end = Expect::CloseSpan(expect::span().named("closed_span"));
    let event = Expect::Event(expect::event());

    ensure(
      copied_reference.clone_span().is_some(),
      "clone-span accessor exposes clone expectations",
    )
    .map(drop)?;
    ensure(
      copied_reference.close_span().is_none(),
      "clone-span accessor rejects close expectations",
    )
    .map(drop)?;
    ensure(
      lifecycle_end.close_span().is_some(),
      "close-span accessor exposes close expectations",
    )
    .map(drop)?;
    ensure(
      lifecycle_end.clone_span().is_none(),
      "close-span accessor rejects clone expectations",
    )
    .map(drop)?;
    ensure(event.clone_span().is_none(), "clone-span accessor rejects event expectations").map(drop)?;
    ensure(event.close_span().is_none(), "close-span accessor rejects event expectations")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn display_and_mismatch_messages_describe_every_expectation_variant() -> Result<(), TestError> {
    ensure_expectation_text(
      &Expect::Event(expect::event().with_fields(expect::field("message").with_value(&"event message"))),
      &["event"],
      &["expected event", "but instead observed replacement"],
    )?;
    ensure_expectation_text(
      &Expect::FollowsFrom {
        consequence: expect::span().named("consequence_span"),
        cause:       expect::span().named("cause_span"),
      },
      &["consequence", "consequence_span", "follow cause", "cause_span"],
      &["expected consequence", "consequence_span", "cause_span", "observed replacement"],
    )?;
    ensure_expectation_text(&Expect::Enter(expect::span().named("entered_span")), &["enter", "entered_span"], &[
      "expected to enter", "entered_span", "observed replacement",
    ])?;
    ensure_expectation_text(&Expect::Exit(expect::span().named("exited_span")), &["exit", "exited_span"], &[
      "expected to exit", "exited_span", "observed replacement",
    ])?;
    ensure_expectation_text(
      &Expect::CloneSpan(expect::span().named("cloned_span")),
      &["clone", "cloned_span"],
      &["expected to clone", "cloned_span", "observed replacement"],
    )?;
    ensure_expectation_text(
      &Expect::CloseSpan(expect::span().named("closed_span")),
      &["close", "closed_span"],
      &["expected to close", "closed_span", "observed replacement"],
    )?;
    ensure_expectation_text(
      &Expect::Visit(
        expect::span().named("recorded_span"),
        expect::field("answer").with_value(&42_i64).into(),
      ),
      &["recorded_span", "record", "answer"],
      &["expected", "recorded_span", "record", "answer", "observed replacement"],
    )?;
    ensure_expectation_text(
      &Expect::NewSpan(
        expect::span()
          .named("new_span")
          .with_fields(expect::field("mode").with_value(&"fast")),
      ),
      &["new_span", "mode"],
      &["expected", "new_span", "observed replacement"],
    )?;
    ensure_expectation_text(&Expect::OnRegisterDispatch, &["on_register_dispatch"], &[
      "expected on_register_dispatch",
      "observed replacement",
    ])?;
    ensure_expectation_text(&Expect::Nothing, &["nothing else"], &[
      "expected nothing else", "observed replacement",
    ])
  }

  fn ensure_expectation_text(expectation: &Expect, display_fragments: &[&str], error_fragments: &[&str]) -> Result<(), TestError> {
    let display = format!("{expectation}");
    for fragment in display_fragments {
      ensure_contains(
        (display).clone(),
        String::from(*fragment),
        "expectation display includes configured fragment",
      )
      .map(drop)?;
    }

    let expectation_error = ensure_some(
      expectation.bad("expect-tests", format_args!("observed replacement")).err(),
      "mismatch helper returns an error",
    )?;
    let rendered_error = expectation_error.to_string();
    for fragment in error_fragments {
      ensure_contains(
        (rendered_error).clone(),
        String::from(*fragment),
        "mismatch error includes configured fragment",
      )
      .map(drop)?;
    }

    Ok(())
  }
}
