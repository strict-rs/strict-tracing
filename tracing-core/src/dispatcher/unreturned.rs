//! The one place that receives subscriber errors with no caller to return to.
//!
//! Instrumentation such as the `tracing` macros, span guards and [`Event::dispatch`] runs inside
//! application code that did not ask for a `Result`. When a [`Subscriber`] returns an error
//! there, the error goes to [`report_unreturned`]. Each [`Operation`] has a count that always
//! runs. With the `std` feature, a notice is written to standard error for failure number 1, 2,
//! 4, 8 and so on of each operation, and [`set_unreturned_handler`] replaces that notice with a
//! handler that receives every error.
//!
//! [`Event::dispatch`]: crate::Event::dispatch
//! [`Subscriber`]: crate::Subscriber

use core::error;
use core::fmt;
use core::sync::atomic::AtomicUsize;
use core::sync::atomic::Ordering;
#[cfg(feature = "std")]
use std::cell::Cell;
#[cfg(feature = "std")]
use std::io;
#[cfg(feature = "std")]
use std::sync::OnceLock;

use crate::subscriber::SubscriberError;

/// The subscriber operation whose error could not be returned to a caller.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Operation {
  /// A callsite asked the subscriber for its interest.
  RegisterCallsite,
  /// The subscriber was asked for the most verbose level it enables.
  MaxLevelHint,
  /// A span or event asked whether its metadata is enabled.
  Enabled,
  /// A span was created.
  NewSpan,
  /// Values were recorded on a span.
  Record,
  /// A span recorded that it follows from another span.
  FollowsFrom,
  /// An event was checked and recorded.
  Event,
  /// A span was entered.
  Enter,
  /// A span was exited.
  Exit,
  /// A span handle was cloned.
  CloneSpan,
  /// A span handle was dropped, or the span was closed.
  Close,
  /// The subscriber was asked for the current span.
  CurrentSpan,
  /// A per-layer filter decided for the layer it filters.
  PerLayerFilter,
}

/// A handler for subscriber errors with no caller to return to.
///
/// The arguments are the operation that failed, its error, and how many times that operation has
/// failed in this process, counting this failure.
pub type UnreturnedHandler = fn(Operation, &SubscriberError, usize);

/// Returned when a handler for unreturned errors has already been set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SetUnreturnedHandlerError {
  /// Prevents constructing this error outside the crate.
  _no_construct: (),
}

/// Failures of [`Operation::RegisterCallsite`].
static REGISTER_CALLSITE: AtomicUsize = AtomicUsize::new(0);
/// Failures of [`Operation::MaxLevelHint`].
static MAX_LEVEL_HINT: AtomicUsize = AtomicUsize::new(0);
/// Failures of [`Operation::Enabled`].
static ENABLED: AtomicUsize = AtomicUsize::new(0);
/// Failures of [`Operation::NewSpan`].
static NEW_SPAN: AtomicUsize = AtomicUsize::new(0);
/// Failures of [`Operation::Record`].
static RECORD: AtomicUsize = AtomicUsize::new(0);
/// Failures of [`Operation::FollowsFrom`].
static FOLLOWS_FROM: AtomicUsize = AtomicUsize::new(0);
/// Failures of [`Operation::Event`].
static EVENT: AtomicUsize = AtomicUsize::new(0);
/// Failures of [`Operation::Enter`].
static ENTER: AtomicUsize = AtomicUsize::new(0);
/// Failures of [`Operation::Exit`].
static EXIT: AtomicUsize = AtomicUsize::new(0);
/// Failures of [`Operation::CloneSpan`].
static CLONE_SPAN: AtomicUsize = AtomicUsize::new(0);
/// Failures of [`Operation::Close`].
static CLOSE: AtomicUsize = AtomicUsize::new(0);
/// Failures of [`Operation::CurrentSpan`].
static CURRENT_SPAN: AtomicUsize = AtomicUsize::new(0);
/// Failures of [`Operation::PerLayerFilter`].
static PER_LAYER_FILTER: AtomicUsize = AtomicUsize::new(0);

/// The handler that replaces the default notice, once set.
#[cfg(feature = "std")]
static HANDLER: OnceLock<UnreturnedHandler> = OnceLock::new();

/// The handler that receives unreturned errors, once set.
#[cfg(not(feature = "std"))]
static HANDLER: spin::Once<UnreturnedHandler> = spin::Once::new();

#[cfg(feature = "std")]
std::thread_local! {
    /// Whether this thread is already reporting an unreturned error.
    static REPORTING: Cell<bool> = const { Cell::new(false) };
}

impl Operation {
  /// Every operation, for code that reads all the counts.
  pub const ALL: [Self; 13] = [
    Self::RegisterCallsite,
    Self::MaxLevelHint,
    Self::Enabled,
    Self::NewSpan,
    Self::Record,
    Self::FollowsFrom,
    Self::Event,
    Self::Enter,
    Self::Exit,
    Self::CloneSpan,
    Self::Close,
    Self::CurrentSpan,
    Self::PerLayerFilter,
  ];

  /// Returns the name of the subscriber operation.
  #[must_use]
  pub const fn name(self) -> &'static str {
    match self {
      Self::RegisterCallsite => "register_callsite",
      Self::MaxLevelHint => "max_level_hint",
      Self::Enabled => "enabled",
      Self::NewSpan => "new_span",
      Self::Record => "record",
      Self::FollowsFrom => "record_follows_from",
      Self::Event => "event",
      Self::Enter => "enter",
      Self::Exit => "exit",
      Self::CloneSpan => "clone_span",
      Self::Close => "try_close",
      Self::CurrentSpan => "current_span",
      Self::PerLayerFilter => "per-layer filter",
    }
  }

  /// Returns the failure count of this operation.
  const fn count(self) -> &'static AtomicUsize {
    match self {
      Self::RegisterCallsite => &REGISTER_CALLSITE,
      Self::MaxLevelHint => &MAX_LEVEL_HINT,
      Self::Enabled => &ENABLED,
      Self::NewSpan => &NEW_SPAN,
      Self::Record => &RECORD,
      Self::FollowsFrom => &FOLLOWS_FROM,
      Self::Event => &EVENT,
      Self::Enter => &ENTER,
      Self::Exit => &EXIT,
      Self::CloneSpan => &CLONE_SPAN,
      Self::Close => &CLOSE,
      Self::CurrentSpan => &CURRENT_SPAN,
      Self::PerLayerFilter => &PER_LAYER_FILTER,
    }
  }
}

impl fmt::Display for Operation {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.pad(self.name())
  }
}

impl fmt::Display for SetUnreturnedHandlerError {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.pad("a handler for unreturned subscriber errors has already been set")
  }
}

impl error::Error for SetUnreturnedHandlerError {}

/// Reports a subscriber error that has no caller to return to.
///
/// Code that calls a [`Subscriber`] on behalf of instrumentation, and whose own signature cannot
/// carry the error, calls this and then continues as it would for a disabled span or event.
///
/// The failure count of `operation` always rises, and stops at [`usize::MAX`]. If a handler was
/// set with [`set_unreturned_handler`], it receives the error. Otherwise, with the `std` feature,
/// failure number 1, 2, 4, 8 and so on of each operation writes one line to standard error, with
/// the error and the number of failures not shown since the previous line.
///
/// With the `std` feature, an error reported while this thread is already inside a handler or
/// the default notice is counted and goes no further, so a handler that causes another
/// subscriber error cannot recurse. Without `std` there is no per-thread state to stop that.
///
/// [`Subscriber`]: crate::Subscriber
pub fn report_unreturned(operation: Operation, error: &SubscriberError) {
  let count = raise(operation.count());
  #[cfg(feature = "std")]
  {
    // If the thread-local is gone, the thread is shutting down and nothing more can be reported.
    let _reported = REPORTING.try_with(|reporting| {
      if reporting.replace(true) {
        return;
      }
      let _reporting_ends = ReportingEnds(reporting);
      match HANDLER.get() {
        Some(handler) => handler(operation, error, count),
        None => write_notice(&mut io::stderr(), operation, error, count),
      }
    });
  }
  #[cfg(not(feature = "std"))]
  if let Some(handler) = HANDLER.get() {
    handler(operation, error, count);
  }
}

/// Returns the value of a subscriber result, or reports its error and returns `None`.
///
/// This is [`report_unreturned`] for a caller that continues with a fallback when the
/// subscriber fails.
#[allow(
  clippy::single_call_fn,
  reason = "`tracing`, `tracing-log` and `tracing-subscriber` call this wherever they discard a subscriber result"
)]
pub fn ok_or_report<T>(operation: Operation, result: Result<T, SubscriberError>) -> Option<T> {
  result.inspect_err(|error| report_unreturned(operation, error)).ok()
}

/// Returns how many times `operation` has failed with an error that could not be returned.
#[must_use]
pub fn unreturned_count(operation: Operation) -> usize {
  operation.count().load(Ordering::Relaxed)
}

/// Sets the handler that receives every subscriber error with no caller to return to.
///
/// The handler replaces the default notice on standard error. It can be set once for the
/// lifetime of the program, like the global default dispatcher.
///
/// The handler runs inside the subscriber call that failed, which may hold locks that belong
/// to `tracing`. It must not emit trace events, create spans or install a subscriber.
///
/// # Errors
///
/// Returns [`SetUnreturnedHandlerError`] if a handler was already set.
pub fn set_unreturned_handler(handler: UnreturnedHandler) -> Result<(), SetUnreturnedHandlerError> {
  #[cfg(feature = "std")]
  let newly_set = HANDLER.set(handler).is_ok();
  #[cfg(not(feature = "std"))]
  let newly_set = {
    let mut stored = false;
    let _handler = HANDLER.call_once(|| {
      stored = true;
      handler
    });
    stored
  };
  newly_set.then_some(()).ok_or(SetUnreturnedHandlerError {
    _no_construct: ()
  })
}

/// Returns how many failures went unreported before failure number `count`, when the default
/// notice reports that failure.
///
/// The default notice reports failure number 1, 2, 4, 8 and so on. Any other failure returns
/// `None`. The gap doubles each time, so a failure that keeps repeating is reported about once
/// per doubling of its count.
///
/// A handler set with [`set_unreturned_handler`] receives every failure with its count, and can
/// call this with that count to report at the same pace.
#[must_use]
#[allow(
  clippy::single_call_fn,
  reason = "the pace of the default notice is public so that a handler can report at the same pace"
)]
pub const fn unreported_before(count: usize) -> Option<usize> {
  if !count.is_power_of_two() {
    return None;
  }
  // The previous reported failure was number `count / 2`, so the failures between the two went
  // unreported. Failure 1 has no earlier failure.
  Some((count >> 1).saturating_sub(1))
}

/// Raises a failure count by one, stopping at [`usize::MAX`], and returns the new count.
#[allow(
  clippy::single_call_fn,
  reason = "the count takes its counter as a parameter so that a counter that starts at the limit can be raised"
)]
fn raise(count: &AtomicUsize) -> usize {
  match count.try_update(Ordering::Relaxed, Ordering::Relaxed, |current| current.checked_add(1)) {
    Ok(previous) => previous.saturating_add(1),
    Err(saturated) => saturated,
  }
}

/// Marks this thread as no longer reporting when the report ends, including when a handler
/// unwinds.
#[cfg(feature = "std")]
struct ReportingEnds<'thread>(&'thread Cell<bool>);

#[cfg(feature = "std")]
impl Drop for ReportingEnds<'_> {
  fn drop(&mut self) {
    self.0.set(false);
  }
}

/// Writes the default notice for failure number `count`, when that failure is one it reports.
#[cfg(feature = "std")]
#[allow(
  clippy::single_call_fn,
  reason = "the notice takes its output as a parameter so that its exact text can be written to a buffer"
)]
fn write_notice(output: &mut impl io::Write, operation: Operation, error: &SubscriberError, count: usize) {
  let Some(unreported) = unreported_before(count) else {
    return;
  };
  // A failed write to standard error has nowhere further to go.
  let _written: io::Result<()> = writeln!(
    output,
    "[tracing] subscriber `{operation}` failed: {error} (failure {count} of this operation, {unreported} not shown since the last notice)"
  );
}

#[cfg(test)]
mod tests {
  use alloc::string::String;
  use alloc::vec::Vec;
  use core::ptr;

  use strict_test_support::ensure;
  use strict_test_support::ensure_eq;

  use super::*;

  /// For each failure in a run, how many earlier failures its notice reports as not shown, or
  /// `None` when that failure writes no notice.
  type Skips = Vec<Option<usize>>;

  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// A boolean expectation failed.
    #[error(transparent)]
    Condition(#[from] strict_test_support::ConditionFailure),
    /// Retains both compared counts.
    #[error(transparent)]
    Count(#[from] strict_test_support::ComparisonFailure<usize, usize>),
    /// Retains both compared skip decisions.
    #[error(transparent)]
    Unreported(#[from] strict_test_support::ComparisonFailure<Skips, Skips>),
    /// Retains both compared notice texts.
    #[error(transparent)]
    Notice(#[from] strict_test_support::ComparisonFailure<String, String>),
  }

  #[test]
  fn notice_rule_reports_powers_of_two_with_the_number_not_shown() -> Result<(), TestError> {
    let decisions = (1..=9_usize).map(unreported_before).collect::<Vec<_>>();
    let expected = Vec::from([Some(0), Some(0), None, Some(1), None, None, None, Some(3), None]);
    ensure_eq(decisions, expected, "failures 1, 2, 4 and 8 are reported and the rest are skipped").map(drop)?;
    ensure(unreported_before(0).is_none(), "a count of zero is not a failure")
      .map(drop)
      .map_err(TestError::from)
  }

  #[cfg(feature = "std")]
  #[test]
  fn default_notice_prints_failures_one_two_four_and_eight() -> Result<(), TestError> {
    let error = SubscriberError::new(format_args!("writer closed"));
    let mut output = Vec::new();
    for count in 1..=8_usize {
      write_notice(&mut output, Operation::Event, &error, count);
    }
    let text = String::from_utf8_lossy(&output).into_owned();
    let expected = String::from(
      "[tracing] subscriber `event` failed: writer closed (failure 1 of this operation, 0 not shown since the last notice)\n[tracing] \
       subscriber `event` failed: writer closed (failure 2 of this operation, 0 not shown since the last notice)\n[tracing] subscriber \
       `event` failed: writer closed (failure 4 of this operation, 1 not shown since the last notice)\n[tracing] subscriber `event` \
       failed: writer closed (failure 8 of this operation, 3 not shown since the last notice)\n",
    );
    ensure_eq(text, expected, "the default notice prints failures 1, 2, 4 and 8")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn raising_a_count_stops_at_the_maximum() -> Result<(), TestError> {
    let count = AtomicUsize::new(usize::MAX.saturating_sub(1));
    ensure_eq(raise(&count), usize::MAX, "the count reaches the maximum").map(drop)?;
    ensure_eq(raise(&count), usize::MAX, "the count stays at the maximum").map(drop)?;
    ensure_eq(count.load(Ordering::Relaxed), usize::MAX, "the stored count stays at the maximum")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn every_operation_has_its_own_count_and_name() -> Result<(), TestError> {
    for (position, operation) in Operation::ALL.into_iter().enumerate() {
      let same_count = Operation::ALL
        .into_iter()
        .filter(|other| ptr::eq(other.count(), operation.count()))
        .count();
      ensure_eq(same_count, 1, "no two operations share a count").map(drop)?;
      let same_name = Operation::ALL
        .into_iter()
        .skip(position.saturating_add(1))
        .filter(|other| other.name() == operation.name())
        .count();
      ensure_eq(same_name, 0, "no two operations share a name").map(drop)?;
    }
    Ok(())
  }

  #[test]
  fn reporting_raises_only_the_count_of_its_operation() -> Result<(), TestError> {
    let error = SubscriberError::new(format_args!("follows-from store unavailable"));
    let before = unreturned_count(Operation::FollowsFrom);
    report_unreturned(Operation::FollowsFrom, &error);
    report_unreturned(Operation::FollowsFrom, &error);
    let after = unreturned_count(Operation::FollowsFrom);
    ensure(after >= before.saturating_add(2), "two reports raise the count by at least two")
      .map(drop)
      .map_err(TestError::from)
  }
}
