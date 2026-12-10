//! Updates that finish, or leave their value marked incomplete.
//!
//! A reloadable layer and the data a layer stores on a span are both changed in place while
//! other code can read them. If the code that changes a value unwinds part way through, the
//! value may be half-changed. Values in this crate carry a mark for that case: the mark is set
//! before a change begins and cleared when the change returns. A value whose mark is still set
//! is never handed out as if it were good. Reads return [`IncompleteUpdate`] until the value is
//! replaced or repaired.
//!
//! The mark is stored with the value, so it does not depend on which lock guards the value.
//!
//! A fallible change is split in two so that a returned error never leaves a half-changed
//! value. The first step reads the value and can fail. The second step changes the value and
//! cannot. [`UpdateError::Failed`] means the first step failed and nothing changed.
//!
//! One limit applies: a change that spans two separately stored values is tracked per value, so
//! an unwind between the two leaves both marked ready. Data that must change together belongs
//! in one value.

use core::error::Error;
use core::fmt;
use core::mem;

pub use tracing_core::subscriber::IncompleteUpdate;
use tracing_core::subscriber::SubscriberError;

/// Error returned by a fallible update.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UpdateError<E> {
  /// The step that prepares the update failed. The value is unchanged and ready.
  Failed(E),
  /// An earlier update to the value did not finish, so this update did not run.
  Incomplete(IncompleteUpdate),
}

/// A value that was taken out of span data while its last update was unfinished.
///
/// The value may be half-changed. It is returned so that its owner can inspect or drop it; the
/// place it came from no longer holds it.
pub struct IncompleteValue<T> {
  /// The value as the unfinished update left it.
  value:  T,
  /// The unfinished update.
  update: IncompleteUpdate,
}

/// A value together with the mark that says whether its last update finished.
pub(crate) struct Tracked<T> {
  /// The value. It may be half-changed while `incomplete` is set.
  value:      T,
  /// Set before an update begins and cleared when the update returns.
  incomplete: bool,
}

/// An update in progress.
///
/// The value is marked incomplete from the moment this exists. [`InProgress::finish`] clears the
/// mark. Dropping this without calling it, which is what an unwind does, leaves the mark set.
pub(crate) struct InProgress<'tracked, T> {
  /// The value being updated.
  tracked: &'tracked mut Tracked<T>,
}

// === impl UpdateError ===

impl<E> From<IncompleteUpdate> for UpdateError<E> {
  fn from(incomplete: IncompleteUpdate) -> Self {
    Self::Incomplete(incomplete)
  }
}

impl<E: fmt::Display> fmt::Display for UpdateError<E> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match *self {
      Self::Failed(ref error) => write!(f, "the update was not applied: {error}"),
      Self::Incomplete(ref incomplete) => fmt::Display::fmt(incomplete, f),
    }
  }
}

impl<E: Error + 'static> Error for UpdateError<E> {
  fn source(&self) -> Option<&(dyn Error + 'static)> {
    match *self {
      Self::Failed(ref error) => Some(error),
      Self::Incomplete(ref incomplete) => Some(incomplete),
    }
  }
}

// === impl IncompleteValue ===

impl<T> IncompleteValue<T> {
  /// Returns the unfinished update that left the value incomplete.
  #[must_use]
  pub const fn update(&self) -> IncompleteUpdate {
    self.update
  }

  /// Returns the value as the unfinished update left it.
  #[must_use]
  pub fn into_value(self) -> T {
    self.value
  }
}

impl<T> fmt::Debug for IncompleteValue<T> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("IncompleteValue").field("update", &self.update).finish_non_exhaustive()
  }
}

impl<T> fmt::Display for IncompleteValue<T> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    fmt::Display::fmt(&self.update, f)
  }
}

impl<T> Error for IncompleteValue<T> {}

impl<T> From<IncompleteValue<T>> for SubscriberError {
  /// Keeps the unfinished update and drops the value, so that a layer callback can return the
  /// failure with `?`.
  fn from(incomplete: IncompleteValue<T>) -> Self {
    Self::IncompleteUpdate(incomplete.update)
  }
}

// === impl Tracked ===

impl<T> Tracked<T> {
  /// Returns a ready value.
  pub(crate) const fn new(ready: T) -> Self {
    Self {
      value: ready,
      incomplete: false,
    }
  }

  /// Returns the value, or the unfinished update that left it incomplete.
  pub(crate) fn get(&self) -> Result<&T, IncompleteUpdate> {
    if self.incomplete {
      return Err(IncompleteUpdate::of::<T>());
    }
    Ok(&self.value)
  }

  /// Marks a ready value as being updated.
  pub(crate) fn begin(&mut self) -> Result<InProgress<'_, T>, IncompleteUpdate> {
    let _ready = self.get()?;
    Ok(self.begin_repair())
  }

  /// Marks the value as being updated, whether or not its last update finished.
  pub(crate) const fn begin_repair(&mut self) -> InProgress<'_, T> {
    self.incomplete = true;
    InProgress {
      tracked: self
    }
  }

  /// Leaves the value as an update that began, ran `change` and never finished leaves it.
  ///
  /// This is the state of a value whose update unwound part way. The update begins here and
  /// is never finished, so the mark it set stays. Tests use this because they cannot unwind.
  #[cfg(test)]
  pub(crate) fn abandon_update(&mut self, change: impl FnOnce(&mut T)) {
    let mut never_finished = self.begin_repair();
    change(never_finished.value());
  }

  /// Changes a ready value in place.
  pub(crate) fn update<R>(&mut self, apply: impl FnOnce(&mut T) -> R) -> Result<R, IncompleteUpdate> {
    Ok(self.begin()?.apply(apply))
  }

  /// Changes a ready value in place when `prepare` succeeds.
  ///
  /// `prepare` reads the value and can fail, which leaves the value unchanged and ready. `apply`
  /// receives what `prepare` produced and changes the value.
  pub(crate) fn try_update<P, R, E>(
    &mut self,
    prepare: impl FnOnce(&T) -> Result<P, E>,
    apply: impl FnOnce(&mut T, P) -> R,
  ) -> Result<R, UpdateError<E>> {
    let prepared = prepare(self.get()?).map_err(UpdateError::Failed)?;
    Ok(self.begin()?.apply(|current| apply(current, prepared)))
  }

  /// Changes the value in place whether or not its last update finished, and marks it ready.
  pub(crate) fn repair<R>(&mut self, apply: impl FnOnce(&mut T) -> R) -> R {
    self.begin_repair().apply(apply)
  }

  /// Stores a new ready value and returns the old one with the state it was in.
  pub(crate) fn replace(&mut self, next: T) -> Result<T, IncompleteValue<T>> {
    mem::replace(self, Self::new(next)).into_value()
  }

  /// Returns the value with the state it was in.
  pub(crate) fn into_value(self) -> Result<T, IncompleteValue<T>> {
    if self.incomplete {
      return Err(IncompleteValue {
        value:  self.value,
        update: IncompleteUpdate::of::<T>(),
      });
    }
    Ok(self.value)
  }
}

impl<T: fmt::Debug> fmt::Debug for Tracked<T> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("Tracked")
      .field("value", &self.value)
      .field("incomplete", &self.incomplete)
      .finish()
  }
}

// === impl InProgress ===

impl<T> InProgress<'_, T> {
  /// Returns the value being updated.
  pub(crate) const fn value(&mut self) -> &mut T {
    &mut self.tracked.value
  }

  /// Marks the value ready.
  pub(crate) const fn finish(self) {
    self.tracked.incomplete = false;
  }

  /// Runs `apply` on the value and marks the value ready when `apply` returns.
  fn apply<R>(mut self, apply: impl FnOnce(&mut T) -> R) -> R {
    let result = apply(self.value());
    self.finish();
    result
  }
}

#[cfg(test)]
mod tests {
  use alloc::vec::Vec;
  use core::num::ParseIntError;

  use strict_test_support::ensure_eq;

  use super::*;

  /// What a reader of a tracked byte list sees.
  type Read = Result<Vec<u8>, IncompleteUpdate>;

  /// The outcome of an update that returns a count.
  type Updated = Result<usize, IncompleteUpdate>;

  /// The outcome of a fallible update that returns a count.
  type TryUpdated = Result<usize, UpdateError<ParseIntError>>;

  /// An old value returned by a replacement, with the unfinished update when it was incomplete.
  type Replaced = Result<Vec<u8>, (IncompleteUpdate, Vec<u8>)>;

  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// Retains both compared read results.
    #[error(transparent)]
    Read(#[from] strict_test_support::ComparisonFailure<Read, Read>),
    /// Retains both compared update results.
    #[error(transparent)]
    Update(#[from] strict_test_support::ComparisonFailure<Updated, Updated>),
    /// Retains both compared fallible update results.
    #[error(transparent)]
    TryUpdate(#[from] strict_test_support::ComparisonFailure<TryUpdated, TryUpdated>),
    /// Retains both compared counts.
    #[error(transparent)]
    Count(#[from] strict_test_support::ComparisonFailure<usize, usize>),
    /// Retains both compared replaced values.
    #[error(transparent)]
    Replaced(#[from] strict_test_support::ComparisonFailure<Replaced, Replaced>),
  }

  /// Returns what a reader of `tracked` sees.
  fn read(tracked: &Tracked<Vec<u8>>) -> Read {
    tracked.get().cloned()
  }

  /// Returns the error every read of an incomplete byte list gives.
  fn incomplete() -> IncompleteUpdate {
    IncompleteUpdate::of::<Vec<u8>>()
  }

  /// Replaces the value of `tracked` and returns the old one in a comparable form.
  fn replace(tracked: &mut Tracked<Vec<u8>>, next: Vec<u8>) -> Replaced {
    tracked
      .replace(next)
      .map_err(|old| (old.update(), old.into_value()))
  }

  /// Parses `text` and adds the length of `bytes`, as a preparation step that can fail.
  fn parse_plus_length(text: &str, bytes: &[u8]) -> Result<usize, ParseIntError> {
    text.parse::<usize>().map(|parsed| parsed.saturating_add(bytes.len()))
  }

  #[test]
  fn a_finished_update_changes_the_value_and_leaves_it_ready() -> Result<(), TestError> {
    let mut tracked = Tracked::new(Vec::from([1_u8]));
    let length = tracked.update(|bytes| {
      bytes.push(2);
      bytes.len()
    });
    ensure_eq(length, Ok(2), "the update returns what its closure returned").map(drop)?;
    ensure_eq(read(&tracked), Ok(Vec::from([1, 2])), "the value is changed and readable")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn a_failed_preparation_leaves_the_value_unchanged_and_ready() -> Result<(), TestError> {
    let mut tracked = Tracked::new(Vec::from([1_u8]));
    let failed: TryUpdated = tracked.try_update(
      |bytes| parse_plus_length("not a number", bytes),
      |bytes, total| {
        bytes.push(9);
        total
      },
    );
    let expected: TryUpdated = parse_plus_length("not a number", &[]).map_err(UpdateError::Failed);
    ensure_eq(failed, expected, "the preparation error comes back unchanged").map(drop)?;
    ensure_eq(read(&tracked), Ok(Vec::from([1])), "the value is unchanged and readable").map(drop)?;

    let applied: TryUpdated = tracked.try_update(
      |bytes| parse_plus_length("7", bytes),
      |bytes, total| {
        bytes.push(2);
        total
      },
    );
    ensure_eq(applied, Ok(8), "a successful preparation passes its result to the change").map(drop)?;
    ensure_eq(read(&tracked), Ok(Vec::from([1, 2])), "the change was applied")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn an_update_dropped_before_it_finishes_leaves_the_value_incomplete() -> Result<(), TestError> {
    let mut tracked = Tracked::new(Vec::from([1_u8]));
    tracked.abandon_update(|bytes| bytes.push(2));

    ensure_eq(read(&tracked), Err(incomplete()), "reads report the unfinished update").map(drop)?;
    ensure_eq(
      tracked.update(|bytes| bytes.len()),
      Err(incomplete()),
      "a later update does not run on the incomplete value",
    )
    .map(drop)?;
    let prepared: TryUpdated = tracked.try_update(|bytes| parse_plus_length("1", bytes), |_bytes, total| total);
    ensure_eq(
      prepared,
      Err(UpdateError::Incomplete(incomplete())),
      "a later fallible update does not prepare against the incomplete value",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn repairing_an_incomplete_value_makes_it_ready() -> Result<(), TestError> {
    let mut tracked = Tracked::new(Vec::from([1_u8]));
    tracked.abandon_update(|_unchanged| {});
    let length = tracked.repair(|bytes| {
      bytes.clear();
      bytes.push(5);
      bytes.len()
    });
    ensure_eq(length, 1, "the repair returns what its closure returned").map(drop)?;
    ensure_eq(read(&tracked), Ok(Vec::from([5])), "the repaired value is readable")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn replacing_a_value_returns_the_old_one_with_its_state() -> Result<(), TestError> {
    let mut tracked = Tracked::new(Vec::from([1_u8]));
    ensure_eq(
      replace(&mut tracked, Vec::from([2])),
      Ok(Vec::from([1])),
      "a ready old value is returned as it was",
    )
    .map(drop)?;

    tracked.abandon_update(|_unchanged| {});
    ensure_eq(
      replace(&mut tracked, Vec::from([3])),
      Err((incomplete(), Vec::from([2]))),
      "an incomplete old value is returned inside the error",
    )
    .map(drop)?;
    ensure_eq(read(&tracked), Ok(Vec::from([3])), "the new value is ready")
      .map(drop)
      .map_err(TestError::from)
  }
}
