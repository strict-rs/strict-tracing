//! [`Layer`]s that control which spans and events are enabled by the wrapped
//! subscriber.
//!
//! This module contains a number of types that provide implementations of
//! various strategies for filtering which spans and events are enabled. For
//! details on filtering spans and events using [`Layer`]s, see the
//! [`layer` module's documentation].
//!
//! [`layer` module's documentation]: crate::layer#filtering-with-layers
//! [`Layer`]: crate::layer
#[cfg(all(feature = "registry", feature = "std"))]
use alloc::fmt;
use core::any::TypeId;
#[cfg(all(feature = "registry", feature = "std"))]
use core::cell::Cell;
#[cfg(all(feature = "registry", feature = "std"))]
use core::cell::RefCell;
#[cfg(all(feature = "registry", feature = "std"))]
use std::thread_local;

use tracing_core::Subscriber;
#[cfg(all(feature = "registry", feature = "std"))]
use tracing_core::subscriber::Interest;
#[cfg(all(feature = "registry", feature = "std"))]
use tracing_core::subscriber::SubscriberResult;

#[cfg(all(feature = "registry", feature = "std"))]
use self::layer_filters::MagicPlfDowncastMarker;
use crate::Layer;

/// Closure-backed filter constructors and implementations.
mod filter_fn;

feature! {
    #![all(feature = "env-filter", feature = "std")]
    /// Environment-variable directive filters.
    mod env;
    pub use self::env::*;
}

feature! {
    #![all(feature = "registry", feature = "std")]
    /// Per-layer filter wrappers and combinators.
    mod layer_filters;
    pub use self::layer_filters::*;
}

/// Level-based filter implementation.
mod level;

pub use self::filter_fn::*;
pub use self::level::LevelFilter;
pub use self::level::ParseError as LevelParseError;

feature! {
    #![any(feature = "std", feature = "alloc")]
    pub mod targets;
    pub use self::targets::Targets;

    /// Shared directive parsing and matching support.
    mod directive;
    pub use self::directive::ParseError;
}

/// A bitmap tracking which [`FilterId`]s have enabled a given span or
/// event.
///
/// This is currently a private type that's used exclusively by the
/// [`Registry`]. However, in the future, this may become a public API, in order
/// to allow user subscribers to host [`Filter`]s.
///
/// [`Registry`]: crate::Registry
/// [`Filter`]: crate::layer::Filter
#[cfg(all(feature = "registry", feature = "std"))]
#[derive(Copy, Clone, Eq, PartialEq)]
pub(crate) struct FilterMap {
  /// Bits set for filters that disabled the current span or event.
  bits: u64,
}

#[cfg(all(feature = "registry", feature = "std"))]
impl FilterMap {
  /// Returns an empty filter map.
  pub(crate) const fn new() -> Self {
    Self {
      bits: 0
    }
  }

  /// Records whether a filter enabled the current span or event.
  pub(crate) const fn set(self, FilterId(mask): FilterId, enabled: bool) -> Self {
    if mask == u64::MAX {
      return self;
    }

    if enabled {
      Self {
        bits: self.bits & (!mask)
      }
    } else {
      Self {
        bits: self.bits | mask
      }
    }
  }

  #[inline]
  /// Returns whether the provided filter enabled the span or event.
  pub(crate) const fn is_enabled(self, FilterId(mask): FilterId) -> bool {
    self.bits & mask == 0
  }

  #[inline]
  /// Returns whether any filter enabled the span or event.
  pub(crate) const fn any_enabled(self) -> bool {
    self.bits != u64::MAX
  }
}

#[cfg(all(feature = "registry", feature = "std"))]
impl fmt::Debug for FilterMap {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let alt = f.alternate();
    if alt {
      f.debug_struct("FilterMap")
        .field("disabled_by", &format_args!("{:?}", FmtBitset(self.bits)))
        .field("bits", &format_args!("{:b}", self.bits))
        .finish()
    } else {
      f.debug_struct("FilterMap")
        .field("disabled_by", &format_args!("{:?}", FmtBitset(self.bits)))
        .finish()
    }
  }
}

#[cfg(all(feature = "registry", feature = "std"))]
impl fmt::Binary for FilterMap {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("FilterMap")
      .field("bits", &format_args!("{:b}", self.bits))
      .finish()
  }
}

/// Formats a `u64` as a set of enabled bit positions.
#[cfg(all(feature = "registry", feature = "std"))]
struct FmtBitset(u64);

#[cfg(all(feature = "registry", feature = "std"))]
impl fmt::Debug for FmtBitset {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let mut set = f.debug_set();
    for bit in 0..64 {
      // if the `bit`-th bit is set, add it to the debug set
      if self.0 & (1 << bit) != 0 {
        let _entry = set.entry(&bit);
      }
    }
    set.finish()
  }
}

/// The current state of `enabled` calls to per-subscriber filters on this
/// thread.
///
/// When `Filtered::enabled` is called, the filter will set the bit
/// corresponding to its ID if the filter will disable the event/span being
/// filtered. When the event or span is recorded, the per-layer filter will
/// check its bit to determine if it disabled that event or span, and skip
/// forwarding the event or span to the inner layer if the bit is set. Once
/// a span or event has been skipped by a per-layer filter, it unsets its
/// bit, so that the `FilterMap` has been cleared for the next set of
/// `enabled` calls.
///
/// `FilterState` is also read by the `Registry`, for two reasons:
///
/// 1. When filtering a span, the Registry must store the `FilterMap` generated by
///    `Filtered::enabled` calls for that span as part of the span's per-span data. This allows
///    `Filtered` layers to determine whether they had previously disabled a given span, and avoid
///    showing it to the wrapped layer if it was disabled.
///
///    This allows `Filtered` layers to also filter out the spans they
///    disable from span traversals (such as iterating over parents, etc).
/// 2. If all the bits are set, then every per-layer filter has decided it doesn't want to enable
///    that span or event. In that case, the `Registry`'s `enabled` method will return `false`, so
///    that recording a span or event can be skipped entirely.
#[cfg(all(feature = "registry", feature = "std"))]
#[derive(Debug)]
pub(crate) struct FilterState {
  /// Filter decisions for the current per-layer filtering pass.
  enabled:  Cell<FilterMap>,
  // TODO(eliza): `Interest`s should _probably_ be `Copy`. The only reason
  // they're not is our Obsessive Commitment to Forwards-Compatibility. If
  // this changes in `tracing-core`, we can make this a `Cell` rather than
  // `RefCell`...
  /// Combined callsite interest for the current per-layer filter pass.
  interest: RefCell<Option<Interest>>,
}

#[cfg(all(feature = "registry", feature = "std"))]
thread_local! {
    pub(crate) static FILTERING: FilterState = const {
        FilterState {
            enabled: Cell::new(FilterMap::new()),
            interest: RefCell::new(None),
        }
    };
}

#[cfg(all(feature = "registry", feature = "std"))]
impl FilterState {
  /// Records whether a filter enabled the current span or event.
  fn set(&self, filter: FilterId, enabled: bool) {
    self.enabled.set(self.enabled.get().set(filter, enabled));
  }

  /// Adds a callsite interest value to the current per-layer filter pass.
  fn add_interest(&self, interest: Interest) {
    let Ok(mut current_interest) = self.interest.try_borrow_mut() else {
      return;
    };
    let Some(existing_interest) = current_interest.as_mut() else {
      *current_interest = Some(interest);
      return;
    };
    if (existing_interest.is_always() && !interest.is_always()) || (existing_interest.is_never() && !interest.is_never()) {
      *existing_interest = Interest::sometimes();
    }
    // If the two interests are the same, do nothing. If the current
    // interest is `sometimes`, stay sometimes.
  }

  /// Returns whether any per-layer filter enabled the current event.
  pub(crate) fn event_enabled() -> bool {
    FILTERING
      .try_with(|this| {
        let enabled = this.enabled.get().any_enabled();
        if !enabled {
          this.enabled.set(FilterMap::new());
        }
        enabled
      })
      .unwrap_or(true)
  }

  /// Executes a closure if the filter with the provided ID did not disable
  /// the current span/event.
  ///
  /// This is used to implement the `on_event` and `new_span` methods for
  /// `Filtered`.
  fn did_enable(&self, filter: FilterId, f: impl FnOnce() -> SubscriberResult<()>) -> SubscriberResult<()> {
    let map = self.enabled.get();
    if map.is_enabled(filter) {
      // If the filter didn't disable the current span/event, run the
      // callback.
      f()
    } else {
      // Otherwise, if this filter _did_ disable the span or event
      // currently being processed, clear its bit from this thread's
      // `FilterState`. The bit has already been "consumed" by skipping
      // this callback, and we need to ensure that the `FilterMap` for
      // this thread is reset when the *next* `enabled` call occurs.
      self.enabled.set(map.set(filter, true));
      Ok(())
    }
  }

  /// Run a second filtering pass, e.g. for `Layer::event_enabled`.
  ///
  /// The decision is always recorded for `filter`, so a filter that could not decide is
  /// recorded as having disabled the event for its own layer.
  fn and(&self, filter: FilterId, f: impl FnOnce() -> bool) -> bool {
    let map = self.enabled.get();
    let enabled = map.is_enabled(filter) && f();
    self.enabled.set(map.set(filter, enabled));
    enabled
  }

  /// Clears the current in-progress filter state.
  ///
  /// This resets the [`FilterMap`] and current [`Interest`].
  #[allow(
    clippy::single_call_fn,
    reason = "per-layer filtering cleanup is the named reset point for thread-local state"
  )]
  pub(crate) fn clear_enabled() {
    // Ignore the `Result` returned by `try_with` --- if we are in the middle
    // of a panic and the thread-local has been torn down, that's fine; just
    // ignore it rather than panicking.
    match FILTERING.try_with(|filtering| {
      filtering.enabled.set(FilterMap::new());
    }) {
      Ok(()) | Err(_) => {}
    }
  }

  /// Takes the combined callsite interest for the current per-layer filter pass.
  pub(crate) fn take_interest() -> Option<Interest> {
    FILTERING
      .try_with(|filtering| filtering.interest.try_borrow_mut().ok()?.take())
      .ok()?
  }

  /// Returns the filter map accumulated for the current span or event.
  #[allow(
    clippy::single_call_fn,
    reason = "per-layer filtering exposes the accumulated filter map as a named query"
  )]
  pub(crate) const fn filter_map(&self) -> FilterMap {
    self.enabled.get()
  }
}

/// Returns whether a type ID identifies the per-layer-filter downcast marker.
#[cfg(all(feature = "registry", feature = "std"))]
pub(crate) fn is_plf_downcast_marker(type_id: TypeId) -> bool {
  type_id == TypeId::of::<MagicPlfDowncastMarker>()
}

/// Returns whether a type ID identifies the per-layer-filter downcast marker.
#[cfg(not(all(feature = "registry", feature = "std")))]
pub(crate) const fn is_plf_downcast_marker(_: TypeId) -> bool {
  false
}

/// Does a type implementing `Subscriber` contain any per-layer filters?
#[cfg(all(feature = "registry", feature = "std"))]
#[allow(
  clippy::single_call_fn,
  reason = "per-layer filter detection keeps subscriber downcast probing behind a named query"
)]
pub(crate) fn subscriber_has_plf<S>(subscriber: &S) -> bool
where
  S: Subscriber,
{
  let subscriber_ref: &dyn Subscriber = subscriber;
  subscriber_ref.is::<MagicPlfDowncastMarker>()
}

/// Does a type implementing `Subscriber` contain any per-layer filters?
#[cfg(not(all(feature = "registry", feature = "std")))]
pub(crate) const fn subscriber_has_plf<S>(_: &S) -> bool
where
  S: Subscriber,
{
  false
}

/// Does a type implementing `Layer` contain any per-layer filters?
#[cfg(all(feature = "registry", feature = "std"))]
pub(crate) fn layer_has_plf<L, S>(layer: &L) -> bool
where
  L: Layer<S>,
  S: Subscriber,
{
  layer.downcast_ref_by_id(TypeId::of::<MagicPlfDowncastMarker>()).is_some()
}

/// Does a type implementing `Layer` contain any per-layer filters?
#[cfg(not(all(feature = "registry", feature = "std")))]
pub(crate) const fn layer_has_plf<L, S>(_: &L) -> bool
where
  L: Layer<S>,
  S: Subscriber,
{
  false
}
