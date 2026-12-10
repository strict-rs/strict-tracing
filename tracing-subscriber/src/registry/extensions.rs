// taken from https://github.com/hyperium/http/blob/master/src/extensions.rs.

use alloc::boxed::Box;
use alloc::fmt;
use core::any::Any;
use core::any::TypeId;
use core::hash::BuildHasherDefault;
use core::hash::Hasher;
use std::collections::HashMap;

use parking_lot::RwLockReadGuard;
use parking_lot::RwLockWriteGuard;

use crate::update::IncompleteUpdate;
use crate::update::IncompleteValue;
use crate::update::Tracked;
use crate::update::UpdateError;

/// A type map keyed by concrete value type.
///
/// The value stored for `T` is a `Tracked<T>`, so each value carries its own mark and an
/// unfinished update to one value leaves the others readable.
type AnyMap = HashMap<TypeId, Box<dyn Any + Send + Sync>, BuildHasherDefault<IdHasher>>;

/// Hashes [`TypeId`] keys using their compiler-provided hash value.
///
/// With [`TypeId`]s as keys, there's no need to hash them. They are already
/// hashes themselves, coming from the compiler. The [`IdHasher`] holds the
/// `u64` of the [`TypeId`], and then returns it, instead of doing any bit
/// fiddling.
#[derive(Default, Debug)]
struct IdHasher(u64);

impl Hasher for IdHasher {
  fn write(&mut self, bytes: &[u8]) {
    let mut hash = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
      hash ^= u64::from(*byte);
      hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    self.0 = hash;
  }

  #[inline]
  fn write_u64(&mut self, id: u64) {
    self.0 = id;
  }

  #[inline]
  fn finish(&self) -> u64 {
    self.0
  }
}

/// An immutable, read-only reference to a Span's extensions.
#[derive(Debug)]
#[cfg_attr(docsrs, doc(cfg(feature = "std")))]
pub struct Extensions<'a> {
  /// Read guard for the span's extension map.
  inner: RwLockReadGuard<'a, ExtensionsInner>,
}

#[cfg(feature = "registry")]
impl<'a> Extensions<'a> {
  /// Creates an immutable extension view from a registry read guard.
  #[allow(
    clippy::single_call_fn,
    reason = "constructor keeps extension guard wrapping local to the registry module"
  )]
  pub(super) const fn new(inner: RwLockReadGuard<'a, ExtensionsInner>) -> Self {
    Self {
      inner,
    }
  }
}

impl Extensions<'_> {
  /// Immutably borrows a type previously inserted into this `Extensions`.
  ///
  /// Returns `Ok(None)` when no value of type `T` is stored.
  ///
  /// # Errors
  ///
  /// Returns [`IncompleteUpdate`] if the last update to the stored value did not finish. The
  /// value may be half-changed, so it is not handed out. Other values on the same span are not
  /// affected.
  pub fn get<T: 'static>(&self) -> Result<Option<&T>, IncompleteUpdate> {
    self.inner.get::<T>().map(Tracked::get).transpose()
  }

  /// Returns whether a value of type `T` is stored, whether or not its last update finished.
  #[must_use]
  pub fn contains<T: 'static>(&self) -> bool {
    self.inner.contains::<T>()
  }
}

/// A mutable reference to a Span's extensions.
#[derive(Debug)]
#[cfg_attr(docsrs, doc(cfg(feature = "std")))]
pub struct ExtensionsMut<'a> {
  /// Write guard for the span's extension map.
  inner: RwLockWriteGuard<'a, ExtensionsInner>,
}

#[cfg(feature = "registry")]
impl<'a> ExtensionsMut<'a> {
  /// Creates a mutable extension view from a registry write guard.
  #[allow(
    clippy::single_call_fn,
    reason = "constructor keeps mutable extension guard wrapping local to the registry module"
  )]
  pub(super) const fn new(inner: RwLockWriteGuard<'a, ExtensionsInner>) -> Self {
    Self {
      inner,
    }
  }
}

impl ExtensionsMut<'_> {
  /// Insert a type into this `Extensions`.
  ///
  /// Note that extensions are _not_
  /// `Layer`-specific—they are _span_-specific. This means that
  /// other layers can access and mutate extensions that
  /// a different Layer recorded. For example, an application might
  /// have a layer that records execution timings, alongside a layer
  /// that reports spans and events to a distributed
  /// tracing system that requires timestamps for spans.
  /// Ideally, if one layer records a timestamp _x_, the other layer
  /// should be able to reuse timestamp _x_.
  ///
  /// Therefore, extensions should generally be newtypes, rather than common
  /// types like [`String`](std::string::String), to avoid accidental
  /// cross-`Layer` clobbering.
  ///
  /// Returns `None` when the value was inserted. If `T` is already present in
  /// `Extensions`, the provided value is returned as `Some(T)` and the
  /// existing extension is left unchanged.
  pub fn insert<T: Send + Sync + 'static>(&mut self, extension: T) -> Option<T> {
    if self.inner.contains::<T>() {
      return Some(extension);
    }

    let _previous = self.inner.insert(extension);
    None
  }

  /// Replaces an existing `T` into this extensions.
  ///
  /// If `T` is not present, `Option::None` will be returned. The new value is stored and ready
  /// in every case.
  ///
  /// # Errors
  ///
  /// Returns the old value inside [`IncompleteValue`] if its last update did not finish.
  pub fn replace<T: Send + Sync + 'static>(&mut self, extension: T) -> Result<Option<T>, IncompleteValue<T>> {
    self.inner.insert(extension).map(Tracked::into_value).transpose()
  }

  /// Immutably borrows a type previously inserted into this `Extensions`.
  ///
  /// Returns `Ok(None)` when no value of type `T` is stored.
  ///
  /// # Errors
  ///
  /// Returns [`IncompleteUpdate`] if the last update to the stored value did not finish.
  pub fn get<T: 'static>(&self) -> Result<Option<&T>, IncompleteUpdate> {
    self.inner.get::<T>().map(Tracked::get).transpose()
  }

  /// Returns whether a value of type `T` is stored, whether or not its last update finished.
  #[must_use]
  pub fn contains<T: 'static>(&self) -> bool {
    self.inner.contains::<T>()
  }

  /// Changes a type previously inserted on this `ExtensionsMut` in place.
  ///
  /// Returns `Ok(None)`, without calling `apply`, when no value of type `T` is stored.
  /// Otherwise returns what `apply` returned.
  ///
  /// If `apply` unwinds, the value is left marked incomplete, and every later read or update
  /// of it returns [`IncompleteUpdate`] until it is replaced or removed. See the
  /// [`update`](crate::update) module.
  ///
  /// # Errors
  ///
  /// Returns [`IncompleteUpdate`] if an earlier update to the stored value did not finish.
  /// `apply` does not run in that case.
  pub fn update<T: 'static, R>(&mut self, apply: impl FnOnce(&mut T) -> R) -> Result<Option<R>, IncompleteUpdate> {
    self.inner.get_mut::<T>().map(|stored| stored.update(apply)).transpose()
  }

  /// Changes a type previously inserted on this `ExtensionsMut` in place when a fallible first
  /// step succeeds.
  ///
  /// `prepare` reads the stored value and returns what the change needs, or an error.
  /// `apply` receives that and changes the value. An error from `prepare` is returned as
  /// [`UpdateError::Failed`] and leaves the value untouched. Put every step that can fail in
  /// `prepare`.
  ///
  /// Returns `Ok(None)`, without calling either step, when no value of type `T` is stored.
  ///
  /// # Errors
  ///
  /// Returns [`UpdateError::Failed`] with the error `prepare` returned.
  ///
  /// Returns [`UpdateError::Incomplete`] if an earlier update to the stored value did not
  /// finish. Neither step runs in that case.
  pub fn try_update<T: 'static, P, R, E>(
    &mut self,
    prepare: impl FnOnce(&T) -> Result<P, E>,
    apply: impl FnOnce(&mut T, P) -> R,
  ) -> Result<Option<R>, UpdateError<E>> {
    self
      .inner
      .get_mut::<T>()
      .map(|stored| stored.try_update(prepare, apply))
      .transpose()
  }

  /// Remove a type from this `Extensions`.
  ///
  /// If a extension of this type existed, it will be returned.
  ///
  /// # Errors
  ///
  /// Returns the removed value inside [`IncompleteValue`] if its last update did not finish.
  pub fn remove<T: Send + Sync + 'static>(&mut self) -> Result<Option<T>, IncompleteValue<T>> {
    self.inner.remove::<T>().map(Tracked::into_value).transpose()
  }
}

/// A type map of span extensions.
///
/// [`ExtensionsInner`] is used by [`SpanData`](super::SpanData) to store
/// span-specific data. A given `Layer` can read and write
/// data that it is interested in recording and emitting.
#[derive(Default)]
pub(super) struct ExtensionsInner {
  /// Stored extension values keyed by concrete type.
  map: AnyMap,
}

impl ExtensionsInner {
  /// Create an empty `Extensions`.
  #[cfg(any(test, feature = "registry"))]
  #[inline]
  #[allow(
    clippy::single_call_fn,
    reason = "constructor centralizes the concrete extension map representation"
  )]
  pub(super) fn new() -> Self {
    Self {
      map: AnyMap::default()
    }
  }

  /// Insert a type into this `Extensions`.
  ///
  /// If a extension of this type already existed, it will
  /// be returned with the state it was in.
  pub(super) fn insert<T: Send + Sync + 'static>(&mut self, extension: T) -> Option<Tracked<T>> {
    self
      .map
      .insert(TypeId::of::<T>(), Box::new(Tracked::new(extension)))
      .and_then(|boxed_value| boxed_value.downcast().ok().map(|typed| *typed))
  }

  /// Get a reference to a type previously inserted on this `Extensions`.
  pub(super) fn get<T: 'static>(&self) -> Option<&Tracked<T>> {
    self.map.get(&TypeId::of::<T>()).and_then(|boxed| boxed.downcast_ref())
  }

  /// Returns `true` if this map contains a value of type `T`.
  pub(super) fn contains<T: 'static>(&self) -> bool {
    self.map.contains_key(&TypeId::of::<T>())
  }

  /// Get a mutable reference to a type previously inserted on this `Extensions`.
  pub(super) fn get_mut<T: 'static>(&mut self) -> Option<&mut Tracked<T>> {
    self.map.get_mut(&TypeId::of::<T>()).and_then(|boxed| boxed.downcast_mut())
  }

  /// Remove a type from this `Extensions`.
  ///
  /// If a extension of this type existed, it will be returned with the state it was in.
  pub(super) fn remove<T: Send + Sync + 'static>(&mut self) -> Option<Tracked<T>> {
    self
      .map
      .remove(&TypeId::of::<T>())
      .and_then(|boxed| boxed.downcast().ok().map(|typed| *typed))
  }

  /// Clear the `ExtensionsInner` in-place, dropping any elements in the map but
  /// retaining allocated capacity.
  ///
  /// This permits the hash map allocation to be pooled by the registry so
  /// that future spans will not need to allocate new hashmaps.
  #[cfg(any(test, feature = "registry"))]
  pub(super) fn clear(&mut self) {
    self.map.clear();
  }
}

impl fmt::Debug for ExtensionsInner {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("Extensions")
      .field("len", &self.map.len())
      .field("capacity", &self.map.capacity())
      .finish()
  }
}

#[cfg(test)]
mod tests {
  use core::num::ParseIntError;
  use std::sync::Arc;

  use parking_lot::RwLock;
  use strict_test_support::ConditionFailure;
  use strict_test_support::ensure;
  use strict_test_support::ensure_eq;

  use super::*;

  /// A stored value of a type the tests own.
  #[derive(Clone, Debug, Eq, PartialEq)]
  struct Note(i32);

  /// What a read of a stored number gives.
  type Read = Result<Option<i32>, IncompleteUpdate>;

  /// What a read of a stored note gives.
  type NoteRead = Result<Option<Note>, IncompleteUpdate>;

  /// What a fallible update that returns a number gives.
  type TryUpdated = Result<Option<i32>, UpdateError<ParseIntError>>;

  /// An old number returned by `replace` or `remove`, with the unfinished update when it was incomplete.
  type Taken = Result<Option<i32>, (IncompleteUpdate, i32)>;

  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// A boolean expectation failed.
    #[error(transparent)]
    Condition(#[from] ConditionFailure),
    /// Retains both compared read results.
    #[error(transparent)]
    Read(#[from] strict_test_support::ComparisonFailure<Read, Read>),
    /// Retains both compared fallible update results.
    #[error(transparent)]
    TryUpdate(#[from] strict_test_support::ComparisonFailure<TryUpdated, TryUpdated>),
    /// Retains both compared taken values.
    #[error(transparent)]
    Taken(#[from] strict_test_support::ComparisonFailure<Taken, Taken>),
    /// Retains both compared notes.
    #[error(transparent)]
    Note(#[from] strict_test_support::ComparisonFailure<NoteRead, NoteRead>),
    /// Retains both compared refused insertions.
    #[error(transparent)]
    Refused(#[from] strict_test_support::ComparisonFailure<Option<i32>, Option<i32>>),
  }

  /// Returns the read-only view of the data stored on one span.
  fn view(span: &RwLock<ExtensionsInner>) -> Extensions<'_> {
    Extensions {
      inner: span.read()
    }
  }

  /// Returns the mutable view of the data stored on one span.
  fn view_mut(span: &RwLock<ExtensionsInner>) -> ExtensionsMut<'_> {
    ExtensionsMut {
      inner: span.write()
    }
  }

  /// Returns what a read of the stored number gives.
  fn read_number(span: &RwLock<ExtensionsInner>) -> Read {
    view(span).get::<i32>().map(Option::<&i32>::copied)
  }

  /// Leaves the stored number as an update that started and never finished leaves it.
  fn leave_number_incomplete(span: &RwLock<ExtensionsInner>) {
    if let Some(stored) = span.write().get_mut::<i32>() {
      stored.abandon_update(|_unchanged| {});
    }
  }

  /// Returns an old value in a comparable form.
  fn taken(old: Result<Option<i32>, IncompleteValue<i32>>) -> Taken {
    old.map_err(|incomplete| (incomplete.update(), incomplete.into_value()))
  }

  /// Parses `text` and adds the stored number, as a preparation step that can fail.
  fn parse_plus(text: &str, stored: i32) -> Result<i32, ParseIntError> {
    text.parse::<i32>().map(|parsed| parsed.saturating_add(stored))
  }

  /// Returns the error every read of an incomplete stored number gives.
  fn incomplete_number() -> IncompleteUpdate {
    IncompleteUpdate::of::<i32>()
  }

  #[test]
  fn stored_values_are_read_updated_and_removed_by_type() -> Result<(), TestError> {
    let span = RwLock::new(ExtensionsInner::new());
    ensure_eq(view_mut(&span).insert(5_i32), None, "the first number is stored").map(drop)?;
    ensure(view_mut(&span).insert(Note(10)).is_none(), "a value of another type is stored").map(drop)?;
    ensure_eq(view_mut(&span).insert(6_i32), Some(6), "a second number is handed back").map(drop)?;

    ensure_eq(read_number(&span), Ok(Some(5)), "the stored number is the first one").map(drop)?;
    ensure(view(&span).contains::<i32>(), "the number is present").map(drop)?;
    ensure(!view(&span).contains::<bool>(), "a type that was never stored is absent").map(drop)?;

    let doubled = view_mut(&span).update::<i32, _>(|number| {
      *number = number.saturating_mul(2);
      *number
    });
    ensure_eq(doubled, Ok(Some(10)), "an update returns what its closure returned").map(drop)?;
    ensure_eq(
      view_mut(&span).get::<i32>().map(Option::<&i32>::copied),
      Ok(Some(10)),
      "the mutable view reads the changed number",
    )
    .map(drop)?;

    ensure_eq(taken(view_mut(&span).replace(11_i32)), Ok(Some(10)), "replace returns the old number").map(drop)?;
    ensure_eq(taken(view_mut(&span).remove::<i32>()), Ok(Some(11)), "remove returns the stored number").map(drop)?;
    ensure_eq(read_number(&span), Ok(None), "the removed number is gone").map(drop)?;
    ensure_eq(
      view(&span).get::<Note>().map(Option::<&Note>::cloned),
      Ok(Some(Note(10))),
      "the value of the other type is untouched",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn updates_do_nothing_for_a_type_that_is_not_stored() -> Result<(), TestError> {
    let span = RwLock::new(ExtensionsInner::new());
    let mut ran = false;
    let updated = view_mut(&span).update::<i32, _>(|number| {
      ran = true;
      *number
    });
    ensure_eq(updated, Ok(None), "an update of an absent value returns nothing").map(drop)?;
    let prepared: TryUpdated = view_mut(&span).try_update::<i32, _, _, _>(
      |number| {
        ran = true;
        parse_plus("1", *number)
      },
      |_number, total| total,
    );
    ensure_eq(prepared, Ok(None), "a fallible update of an absent value returns nothing").map(drop)?;
    ensure(!ran, "neither closure ran").map(drop)?;
    ensure_eq(
      taken(view_mut(&span).remove::<i32>()),
      Ok(None),
      "remove of an absent value returns nothing",
    )
    .map(drop)?;
    ensure_eq(
      taken(view_mut(&span).replace(1_i32)),
      Ok(None),
      "replace of an absent value returns nothing",
    )
    .map(drop)?;
    ensure_eq(read_number(&span), Ok(Some(1)), "replace of an absent value stores the new one")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn a_failed_preparation_leaves_the_stored_value_unchanged() -> Result<(), TestError> {
    let span = RwLock::new(ExtensionsInner::new());
    ensure_eq(view_mut(&span).insert(5_i32), None, "the number is stored").map(drop)?;

    let failed: TryUpdated = view_mut(&span).try_update::<i32, _, _, _>(
      |number| parse_plus("not a number", *number),
      |number, total| {
        *number = total;
        total
      },
    );
    let expected: TryUpdated = parse_plus("not a number", 0).map(Some).map_err(UpdateError::Failed);
    ensure_eq(failed, expected, "the preparation error comes back unchanged").map(drop)?;
    ensure_eq(read_number(&span), Ok(Some(5)), "the stored number is unchanged and readable").map(drop)?;

    let applied: TryUpdated = view_mut(&span).try_update::<i32, _, _, _>(
      |number| parse_plus("7", *number),
      |number, total| {
        *number = total;
        total
      },
    );
    ensure_eq(applied, Ok(Some(12)), "a successful preparation passes its result to the change").map(drop)?;
    ensure_eq(read_number(&span), Ok(Some(12)), "the change was applied")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn an_incomplete_value_is_reported_and_other_values_stay_readable() -> Result<(), TestError> {
    let span = RwLock::new(ExtensionsInner::new());
    ensure_eq(view_mut(&span).insert(5_i32), None, "the number is stored").map(drop)?;
    ensure(view_mut(&span).insert(Note(10)).is_none(), "a value of another type is stored").map(drop)?;
    leave_number_incomplete(&span);

    ensure_eq(read_number(&span), Err(incomplete_number()), "a read reports the unfinished update").map(drop)?;
    ensure_eq(
      view_mut(&span).update::<i32, _>(|number| *number),
      Err(incomplete_number()),
      "an update does not run on the incomplete value",
    )
    .map(drop)?;
    let prepared: TryUpdated = view_mut(&span).try_update::<i32, _, _, _>(|number| parse_plus("1", *number), |_number, total| total);
    ensure_eq(
      prepared,
      Err(UpdateError::Incomplete(incomplete_number())),
      "a fallible update does not prepare against the incomplete value",
    )
    .map(drop)?;
    ensure(view(&span).contains::<i32>(), "the incomplete value is still present").map(drop)?;
    ensure_eq(view_mut(&span).insert(6_i32), Some(6), "an insertion does not overwrite the incomplete value").map(drop)?;
    ensure_eq(
      view(&span).get::<Note>().map(Option::<&Note>::cloned),
      Ok(Some(Note(10))),
      "a value of another type on the same span stays readable",
    )
    .map(drop)?;

    ensure_eq(
      taken(view_mut(&span).replace(7_i32)),
      Err((incomplete_number(), 5)),
      "replace returns the incomplete old value inside the error",
    )
    .map(drop)?;
    ensure_eq(read_number(&span), Ok(Some(7)), "the replacement is ready").map(drop)?;

    leave_number_incomplete(&span);
    ensure_eq(
      taken(view_mut(&span).remove::<i32>()),
      Err((incomplete_number(), 7)),
      "remove returns the incomplete value inside the error",
    )
    .map(drop)?;
    ensure_eq(read_number(&span), Ok(None), "the removed value is gone")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn clear_retains_capacity() -> Result<(), ConditionFailure> {
    let mut extensions = ExtensionsInner::new();
    let _first_previous = extensions.insert(5_i32);
    let _second_previous = extensions.insert(Note(10));
    let _third_previous = extensions.insert(true);

    ensure(extensions.map.len() == 3, "extensions store three entries").map(drop)?;
    let prev_capacity = extensions.map.capacity();
    extensions.clear();

    ensure(extensions.map.is_empty(), "after clear(), extensions map should have length 0").map(drop)?;
    ensure(
      extensions.map.capacity() == prev_capacity,
      "after clear(), extensions map should retain prior capacity",
    )
    .map(drop)
  }

  #[test]
  fn clear_drops_elements() -> Result<(), ConditionFailure> {
    struct DropMePlease(Arc<()>);
    struct DropMeTooPlease(Arc<()>);

    let mut extensions = ExtensionsInner::new();
    let val1 = DropMePlease(Arc::new(()));
    let val2 = DropMeTooPlease(Arc::new(()));

    let val1_dropped = Arc::downgrade(&val1.0);
    let val2_dropped = Arc::downgrade(&val2.0);
    let _first_previous = extensions.insert(val1);
    let _second_previous = extensions.insert(val2);

    ensure(val1_dropped.upgrade().is_some(), "first value is live before clear").map(drop)?;
    ensure(val2_dropped.upgrade().is_some(), "second value is live before clear").map(drop)?;

    extensions.clear();
    ensure(val1_dropped.upgrade().is_none(), "after clear(), val1 should be dropped").map(drop)?;
    ensure(val2_dropped.upgrade().is_none(), "after clear(), val2 should be dropped").map(drop)
  }
}
