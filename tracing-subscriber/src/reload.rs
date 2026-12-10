//! Wrapper for a `Layer` to allow it to be dynamically reloaded.
//!
//! This module provides a [`Layer` type] that wraps a value and lets a [`Handle`] change or
//! replace that value at runtime. The wrapper takes the role of the value it wraps: it
//! implements the [`Layer` trait], the [`Observer` trait] or the [`Filter` trait] when the value
//! does.
//!
//! This can be used in cases where a subset of `Layer` or `Filter` functionality
//! should be dynamically reconfigured, such as when filtering directives may
//! change at runtime. Note that this layer introduces a (relatively small)
//! amount of overhead, and should thus only be used as needed.
//!
//! # Examples
//!
//! Reloading a [global filtering](crate::layer#global-filtering) layer:
//!
//! ```rust
//! # use tracing::info;
//! use tracing_subscriber::{filter, fmt, reload, prelude::*};
//! # fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
//! let filter = filter::LevelFilter::WARN;
//! let (filter, reload_handle) = reload::Layer::new(filter);
//! tracing_subscriber::registry()
//!   .with(filter)
//!   .with(fmt::Layer::default())
//!   .try_init()?;
//! #
//! # // specifying the Registry type is required
//! # let _: &reload::Handle<filter::LevelFilter, tracing_subscriber::Registry> = &reload_handle;
//! #
//! info!("This will be ignored");
//! reload_handle.modify(|filter| *filter = filter::LevelFilter::INFO)?;
//! info!("This will be logged");
//! # Ok(()) }
//! ```
//!
//! Reloading a layer together with its [per-layer filter](crate::layer#per-layer-filtering).
//! The layer and the filter are [parts](#parts) of one reloadable value:
//!
//! ```rust
//! # use tracing::info;
//! use tracing_subscriber::Registry;
//! use tracing_subscriber::filter;
//! use tracing_subscriber::fmt;
//! use tracing_subscriber::prelude::*;
//! use tracing_subscriber::reload;
//!
//! struct Console {
//!   output: fmt::Layer<Registry>,
//!   level:  filter::LevelFilter,
//! }
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
//! let (console, reload_handle) = reload::Layer::new(Console {
//!   output: fmt::Layer::default(),
//!   level:  filter::LevelFilter::WARN,
//! });
//! let filtered = console
//!   .part(|parts| &parts.output)
//!   .with_filter(console.part(|parts| &parts.level));
//!
//! tracing_subscriber::registry().with(filtered).try_init()?;
//! info!("This will be ignored");
//! reload_handle.modify(|parts| parts.level = filter::LevelFilter::INFO)?;
//! info!("This will be logged");
//! # Ok(()) }
//! ```
//!
//! # Parts
//!
//! A [`Filtered`] layer is given a filter ID by its subscriber when it is attached, and stores
//! the ID in itself. A reloadable value must therefore never hold a whole `Filtered` layer:
//! replacing the value would replace the ID. Attaching a `reload::Layer` whose value registers a
//! per-layer filter fails, and [`try_init`] returns that error.
//!
//! Build the filtered layer outside the reloadable value instead. [`Layer::part`] returns a view
//! of one field of the value, and the view is an [`Observer`] or a [`Filter`] when the field is.
//! [`Layer::optional_part`] does the same for a field that may be absent. Any number of filtered
//! layers, in a tree or a box, can be built from the parts of one value. One [`Handle`] then
//! changes any number of parts under one lock, and [`Handle::reload`] replaces all of them.
//!
//! # Updates that do not finish
//!
//! If the closure passed to [`Handle::modify`] unwinds, the value may be half-changed. It is
//! marked incomplete, and every use of it returns
//! [`IncompleteUpdate`](crate::update::IncompleteUpdate) until [`Handle::reload`] replaces it or
//! [`Handle::repair`] fixes it in place. What stops in the meantime follows from the role of
//! the value:
//!
//! | The value is | It was added with | While it is incomplete |
//! |---|---|---|
//! | a [`Layer`][`Layer` trait] | [`SubscriberExt::with`] | no new spans or events for the whole subscriber |
//! | a [`Filter`] | [`with_filter`] | only the layer it filters stops |
//! | an [`Observer`] | [`SubscriberExt::with`] | only its own output stops |
//!
//! [`Handle::try_modify`] is for a change that can fail. Its first step reads the value and can
//! return an error, which leaves the value untouched. Its second step changes the value.
//!
//! ## Note
//!
//! The [`Layer`] implementation is unable to implement downcasting functionality,
//! so certain [`Layer`] will fail to downcast if wrapped in a `reload::Layer`.
//!
//! [`Filter` trait]: crate::layer::Filter
//! [`Filter`]: crate::layer::Filter
//! [`Filtered`]: crate::filter::Filtered
//! [`Layer` type]: Layer
//! [`Layer` trait]: super::layer::Layer
//! [`Observer` trait]: crate::layer::Observer
//! [`Observer`]: crate::layer::Observer
//! [`SubscriberExt::with`]: crate::layer::SubscriberExt::with
//! [`try_init`]: crate::util::SubscriberInitExt::try_init
//! [`with_filter`]: crate::layer::Layer::with_filter
use core::any::Any;
use core::any::TypeId;
use core::any::type_name;
use std::error;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::Weak;

use parking_lot::RwLock;
use tracing_core::Dispatch;
use tracing_core::Event;
use tracing_core::LevelFilter;
use tracing_core::Metadata;
use tracing_core::callsite;
use tracing_core::span;
use tracing_core::subscriber::IncompleteUpdate;
use tracing_core::subscriber::Interest;
#[cfg(feature = "registry")]
use tracing_core::subscriber::PerLayerFilterError;
use tracing_core::subscriber::Subscriber;
use tracing_core::subscriber::SubscriberError;
use tracing_core::subscriber::SubscriberResult;
#[cfg(feature = "tracing-log")]
use tracing_log::AsLog;
#[cfg(feature = "tracing-log")]
use tracing_log::log;

use crate::layer;
#[cfg(feature = "registry")]
use crate::registry;
use crate::update::Tracked;
use crate::update::UpdateError;

/// The reloadable value and its mark, shared by the wrapper, its handles and its parts.
type Shared<L> = RwLock<Tracked<L>>;

/// Wraps a `Layer`, `Observer` or `Filter`, allowing it to be reloaded dynamically at runtime.
///
/// See the [module-level documentation](self) for what the wrapper implements and for
/// [parts](self#parts).
#[derive(Debug)]
pub struct Layer<L, S> {
  // TODO(eliza): this once used a `crossbeam_util::ShardedRwLock`. We may
  // eventually wish to replace it with a sharded lock implementation on top
  // of our internal `RwLock` wrapper type. If possible, we should profile
  // this first to determine if it's necessary.
  /// The reloadable layer or filter state.
  inner: Arc<Shared<L>>,
  /// Connects this reload layer to the wrapped subscriber type.
  _s:    PhantomData<fn(S)>,
}

/// Allows reloading the state of an associated [`Layer`](crate::layer::Layer).
#[derive(Debug)]
pub struct Handle<L, S> {
  /// Weak reference to the reloadable layer or filter state.
  inner: Weak<Shared<L>>,
  /// Connects this handle to the wrapped subscriber type.
  _s:    PhantomData<fn(S)>,
}

/// A view of one part of a reloadable value.
///
/// A part is an [`Observer`] when the field it selects is one, and a [`Filter`] when the field
/// is one. It is returned by [`Layer::part`] and [`Layer::optional_part`]. See the
/// [module-level documentation](self#parts).
///
/// A part that selects an absent optional field observes nothing, and as a filter enables
/// everything, like an absent `Option` of a filter.
///
/// [`Observer`]: crate::layer::Observer
/// [`Filter`]: crate::layer::Filter
pub struct Part<L, P, S> {
  /// The reloadable value this part belongs to.
  inner:  Arc<Shared<L>>,
  /// How this part is found inside the value.
  select: Select<L, P>,
  /// Connects this part to the wrapped subscriber type.
  _s:     PhantomData<fn(S)>,
}

/// How a part is found inside the reloadable value.
enum Select<L, P> {
  /// The part is always present.
  Present(fn(&L) -> &P),
  /// The part may be absent.
  Optional(fn(&L) -> Option<&P>),
}

/// Indicates that an error occurred when reloading a layer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReloadError {
  /// The specific reload failure.
  kind: ErrorKind,
}

/// Failure modes for reload operations.
#[derive(Clone, Debug, Eq, PartialEq)]
enum ErrorKind {
  /// The subscriber containing the reload layer has been dropped.
  SubscriberGone,
  /// An earlier update to the reloadable value did not finish.
  Incomplete(IncompleteUpdate),
}

/// Error returned by [`Handle::try_modify`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TryModifyError<E> {
  /// The step that prepares the change failed. The value is unchanged.
  Failed(E),
  /// The value could not be reached, or an earlier update to it did not finish.
  Reload(ReloadError),
}

/// Error returned by reload operations.
pub use ReloadError as Error;

/// Rebuilds the callsite interest cache when dropped.
///
/// A handle creates this before it takes the write lock, so the lock is released first and the
/// rebuild runs after every update attempt, including one that unwinds. Without the rebuild, a
/// callsite cached as always enabled would keep creating spans without asking a filter that the
/// update left incomplete.
struct RebuildInterestOnDrop;

// ===== impl Layer =====

impl<L, S> crate::Layer<S> for Layer<L, S>
where
  L: crate::Layer<S> + 'static,
  S: Subscriber,
{
  fn on_register_dispatch(&self, subscriber: &Dispatch) -> SubscriberResult {
    self.current(|inner| inner.on_register_dispatch(subscriber))
  }

  fn on_layer(&mut self, subscriber: &mut S) -> SubscriberResult {
    #[cfg(feature = "registry")]
    let filters_before = registry::Registry::filter_count_under(subscriber);
    let attached = self
      .inner
      .write()
      .update(|inner| inner.on_layer(subscriber))
      .map_err(SubscriberError::from)
      .flatten();
    // A value that registered a per-layer filter now holds that filter's ID. Replacing the
    // value would replace the ID, so the value is refused. Watching the registration itself
    // sees through boxes and trees.
    #[cfg(feature = "registry")]
    if registry::Registry::filter_count_under(subscriber) != filters_before {
      return SubscriberError::both(Err(PerLayerFilterError::inside_reloadable::<L>().into()), attached);
    }
    attached
  }

  #[inline]
  fn register_callsite(&self, metadata: &'static Metadata<'static>) -> SubscriberResult<Interest> {
    self.current(|inner| inner.register_callsite(metadata))
  }

  #[inline]
  fn enabled(&self, metadata: &Metadata<'_>, ctx: layer::Context<'_, S>) -> SubscriberResult<bool> {
    self.current(|inner| inner.enabled(metadata, ctx))
  }

  #[inline]
  fn on_new_span(&self, attrs: &span::Attributes<'_>, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_new_span(attrs, id, ctx))
  }

  #[inline]
  fn on_record(&self, span: span::Id, values: &span::Record<'_>, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_record(span, values, ctx))
  }

  #[inline]
  fn on_follows_from(&self, span: span::Id, follows: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_follows_from(span, follows, ctx))
  }

  #[inline]
  fn event_enabled(&self, event: &Event<'_>, ctx: layer::Context<'_, S>) -> SubscriberResult<bool> {
    self.current(|inner| inner.event_enabled(event, ctx))
  }

  #[inline]
  fn on_event(&self, event: &Event<'_>, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_event(event, ctx))
  }

  #[inline]
  fn on_enter(&self, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_enter(id, ctx))
  }

  #[inline]
  fn on_exit(&self, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_exit(id, ctx))
  }

  #[inline]
  fn on_close(&self, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_close(id, ctx))
  }

  #[inline]
  fn on_id_change(&self, old: span::Id, new: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_id_change(old, new, ctx))
  }

  #[inline]
  fn max_level_hint(&self) -> SubscriberResult<Option<LevelFilter>> {
    self.current(crate::Layer::max_level_hint)
  }

  #[doc(hidden)]
  fn downcast_ref_by_id(&self, id: TypeId) -> Option<&dyn Any> {
    // It is not sound to return arbitrary references through a reloadable
    // layer, because the reference could point into the locked layer and be
    // invalidated after the guard is dropped. `NoneLayerMarker` is special:
    // it is used only as a boolean marker and returned as a static value.
    if id == TypeId::of::<layer::NoneLayerMarker>() {
      let marker_present = self
        .inner
        .read()
        .get()
        .is_ok_and(|inner| inner.downcast_ref_by_id(id).is_some());
      if marker_present {
        return Some(&layer::NONE_LAYER_MARKER);
      }
    }

    None
  }
}

// ===== impl Observer =====

impl<L, S> layer::Observer<S> for Layer<L, S>
where
  L: layer::Observer<S> + 'static,
  S: Subscriber,
{
  fn on_register_dispatch(&self, subscriber: &Dispatch) -> SubscriberResult {
    self.current(|inner| inner.on_register_dispatch(subscriber))
  }

  #[inline]
  fn on_new_span(&self, attrs: &span::Attributes<'_>, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_new_span(attrs, id, ctx))
  }

  #[inline]
  fn on_record(&self, span: span::Id, values: &span::Record<'_>, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_record(span, values, ctx))
  }

  #[inline]
  fn on_follows_from(&self, span: span::Id, follows: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_follows_from(span, follows, ctx))
  }

  #[inline]
  fn on_event(&self, event: &Event<'_>, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_event(event, ctx))
  }

  #[inline]
  fn on_enter(&self, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_enter(id, ctx))
  }

  #[inline]
  fn on_exit(&self, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_exit(id, ctx))
  }

  #[inline]
  fn on_close(&self, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_close(id, ctx))
  }

  #[inline]
  fn on_id_change(&self, old: span::Id, new: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_id_change(old, new, ctx))
  }
}

// ===== impl Filter =====

#[cfg(all(feature = "registry", feature = "std"))]
#[cfg_attr(docsrs, doc(cfg(all(feature = "registry", feature = "std"))))]
impl<S, L> layer::Filter<S> for Layer<L, S>
where
  L: layer::Filter<S> + 'static,
  S: Subscriber,
{
  #[inline]
  fn callsite_enabled(&self, metadata: &'static Metadata<'static>) -> SubscriberResult<Interest> {
    self.current(|inner| inner.callsite_enabled(metadata))
  }

  #[inline]
  fn enabled(&self, metadata: &Metadata<'_>, ctx: &layer::Context<'_, S>) -> SubscriberResult<bool> {
    self.current(|inner| inner.enabled(metadata, ctx))
  }

  #[inline]
  fn event_enabled(&self, event: &Event<'_>, ctx: &layer::Context<'_, S>) -> SubscriberResult<bool> {
    self.current(|inner| inner.event_enabled(event, ctx))
  }

  #[inline]
  fn on_new_span(&self, attrs: &span::Attributes<'_>, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_new_span(attrs, id, ctx))
  }

  #[inline]
  fn on_record(&self, span: span::Id, values: &span::Record<'_>, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_record(span, values, ctx))
  }

  #[inline]
  fn on_enter(&self, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_enter(id, ctx))
  }

  #[inline]
  fn on_exit(&self, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_exit(id, ctx))
  }

  #[inline]
  fn on_close(&self, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current(|inner| inner.on_close(id, ctx))
  }

  #[inline]
  fn max_level_hint(&self) -> SubscriberResult<Option<LevelFilter>> {
    self.current(layer::Filter::max_level_hint)
  }
}

impl<L, S> Layer<L, S> {
  /// Wraps the given value, returning a `reload::Layer` and a `Handle` that allows the value
  /// to be modified at runtime.
  ///
  /// The value is usually a [`Layer`], an [`Observer`] or a [`Filter`], and the returned
  /// wrapper is then one too. It may also be any type that only holds [parts](self#parts).
  ///
  /// [`Layer`]: crate::layer::Layer
  /// [`Observer`]: crate::layer::Observer
  /// [`Filter`]: crate::layer::Filter
  #[allow(
    clippy::single_call_fn,
    reason = "public reload constructor is called by downstream layer and filter users"
  )]
  pub fn new(inner: L) -> (Self, Handle<L, S>) {
    let this = Self {
      inner: Arc::new(RwLock::new(Tracked::new(inner))),
      _s:    PhantomData,
    };
    let handle = this.handle();
    (this, handle)
  }

  /// Returns a `Handle` that can be used to reload the wrapped value.
  #[must_use]
  pub fn handle(&self) -> Handle<L, S> {
    Handle {
      inner: Arc::downgrade(&self.inner),
      _s:    PhantomData,
    }
  }

  /// Returns a view of the part of the reloadable value that `select` returns.
  ///
  /// The view is an [`Observer`] when the part is one, and a [`Filter`] when the part is one.
  /// Every view reads the same value, so one [`Handle`] changes all of them together. See the
  /// [module-level documentation](self#parts).
  ///
  /// [`Observer`]: crate::layer::Observer
  /// [`Filter`]: crate::layer::Filter
  #[must_use]
  pub fn part<P>(&self, select: fn(&L) -> &P) -> Part<L, P, S> {
    self.select(Select::Present(select))
  }

  /// Returns a view of a part of the reloadable value that may be absent.
  ///
  /// While `select` returns `None`, the view observes nothing, and as a filter it enables
  /// everything. See [`Layer::part`].
  #[must_use]
  pub fn optional_part<P>(&self, select: fn(&L) -> Option<&P>) -> Part<L, P, S> {
    self.select(Select::Optional(select))
  }

  /// Returns the view that finds its part with `select`.
  fn select<P>(&self, select: Select<L, P>) -> Part<L, P, S> {
    Part {
      inner: Arc::clone(&self.inner),
      select,
      _s: PhantomData,
    }
  }

  /// Runs `f` on the current value, or returns the unfinished update that left it incomplete.
  fn current<R>(&self, f: impl FnOnce(&L) -> SubscriberResult<R>) -> SubscriberResult<R> {
    let current = self.inner.read();
    f(current.get()?)
  }
}

// ===== impl Part =====

impl<L, P, S> Part<L, P, S> {
  /// Runs `f` on the current part, or returns the unfinished update that left the value
  /// incomplete. An absent part gives `absent`.
  fn current<R>(&self, absent: R, f: impl FnOnce(&P) -> SubscriberResult<R>) -> SubscriberResult<R> {
    let current = self.inner.read();
    match self.select {
      Select::Present(select) => f(select(current.get()?)),
      Select::Optional(select) => select(current.get()?).map_or(Ok(absent), f),
    }
  }
}

impl<L, P, S> layer::Observer<S> for Part<L, P, S>
where
  L: 'static,
  P: layer::Observer<S>,
  S: Subscriber,
{
  fn on_register_dispatch(&self, subscriber: &Dispatch) -> SubscriberResult {
    self.current((), |part| part.on_register_dispatch(subscriber))
  }

  #[inline]
  fn on_new_span(&self, attrs: &span::Attributes<'_>, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current((), |part| part.on_new_span(attrs, id, ctx))
  }

  #[inline]
  fn on_record(&self, span: span::Id, values: &span::Record<'_>, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current((), |part| part.on_record(span, values, ctx))
  }

  #[inline]
  fn on_follows_from(&self, span: span::Id, follows: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current((), |part| part.on_follows_from(span, follows, ctx))
  }

  #[inline]
  fn on_event(&self, event: &Event<'_>, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current((), |part| part.on_event(event, ctx))
  }

  #[inline]
  fn on_enter(&self, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current((), |part| part.on_enter(id, ctx))
  }

  #[inline]
  fn on_exit(&self, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current((), |part| part.on_exit(id, ctx))
  }

  #[inline]
  fn on_close(&self, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current((), |part| part.on_close(id, ctx))
  }

  #[inline]
  fn on_id_change(&self, old: span::Id, new: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current((), |part| part.on_id_change(old, new, ctx))
  }
}

#[cfg(all(feature = "registry", feature = "std"))]
#[cfg_attr(docsrs, doc(cfg(all(feature = "registry", feature = "std"))))]
impl<L, P, S> layer::Filter<S> for Part<L, P, S>
where
  P: layer::Filter<S>,
  S: Subscriber,
{
  #[inline]
  fn callsite_enabled(&self, metadata: &'static Metadata<'static>) -> SubscriberResult<Interest> {
    self.current(Interest::always(), |part| part.callsite_enabled(metadata))
  }

  #[inline]
  fn enabled(&self, metadata: &Metadata<'_>, ctx: &layer::Context<'_, S>) -> SubscriberResult<bool> {
    self.current(true, |part| part.enabled(metadata, ctx))
  }

  #[inline]
  fn event_enabled(&self, event: &Event<'_>, ctx: &layer::Context<'_, S>) -> SubscriberResult<bool> {
    self.current(true, |part| part.event_enabled(event, ctx))
  }

  #[inline]
  fn on_new_span(&self, attrs: &span::Attributes<'_>, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current((), |part| part.on_new_span(attrs, id, ctx))
  }

  #[inline]
  fn on_record(&self, span: span::Id, values: &span::Record<'_>, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current((), |part| part.on_record(span, values, ctx))
  }

  #[inline]
  fn on_enter(&self, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current((), |part| part.on_enter(id, ctx))
  }

  #[inline]
  fn on_exit(&self, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current((), |part| part.on_exit(id, ctx))
  }

  #[inline]
  fn on_close(&self, id: span::Id, ctx: layer::Context<'_, S>) -> SubscriberResult {
    self.current((), |part| part.on_close(id, ctx))
  }

  #[inline]
  fn max_level_hint(&self) -> SubscriberResult<Option<LevelFilter>> {
    self.current(None, layer::Filter::max_level_hint)
  }
}

impl<L, P, S> Clone for Part<L, P, S> {
  fn clone(&self) -> Self {
    Self {
      inner:  Arc::clone(&self.inner),
      select: self.select,
      _s:     PhantomData,
    }
  }
}

impl<L, P, S> fmt::Debug for Part<L, P, S> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("Part")
      .field("of", &format_args!("{}", type_name::<L>()))
      .field("part", &format_args!("{}", type_name::<P>()))
      .field("optional", &matches!(self.select, Select::Optional(_)))
      .finish_non_exhaustive()
  }
}

impl<L, P> Clone for Select<L, P> {
  fn clone(&self) -> Self {
    *self
  }
}

impl<L, P> Copy for Select<L, P> {}

// ===== impl Handle =====

impl<L, S> Handle<L, S> {
  /// Replaces the current value with the provided `new_value`.
  ///
  /// This also recovers from an update that did not finish: the new value is ready, whatever
  /// state the old one was in. The old value is dropped after the lock is released.
  ///
  /// A replacement [`Layer`] is not attached again, so it never receives [`on_layer`]. A
  /// replacement that holds a [`Filtered`] layer therefore has no filter ID; that filtered
  /// layer receives nothing and its notifications return an error. Build filtered layers from
  /// [parts](self#parts) instead.
  ///
  /// [`Layer`]: crate::layer::Layer
  /// [`on_layer`]: crate::layer::Layer::on_layer
  /// [`Filtered`]: crate::filter::Filtered
  ///
  /// # Errors
  ///
  /// Returns [`Error`] if the subscriber containing this reloadable value has
  /// been dropped.
  pub fn reload(&self, new_value: impl Into<L>) -> Result<(), Error> {
    let inner = self.upgrade()?;
    let replacement = new_value.into();
    let _rebuild = RebuildInterestOnDrop;
    let old = inner.write().replace(replacement);
    // The lock was released at the end of the statement above.
    drop(old);
    Ok(())
  }

  /// Invokes a closure with a mutable reference to the current value, allowing it to be
  /// modified in place.
  ///
  /// If the closure unwinds, the value is left marked incomplete. See the
  /// [module-level documentation](self#updates-that-do-not-finish).
  ///
  /// # Errors
  ///
  /// Returns [`Error`] if the subscriber containing this reloadable value has
  /// been dropped, or if an earlier update did not finish. The closure does not
  /// run in either case.
  pub fn modify(&self, apply: impl FnOnce(&mut L)) -> Result<(), Error> {
    let inner = self.upgrade()?;
    let _rebuild = RebuildInterestOnDrop;
    let updated = inner.write().update(apply);
    updated.map_err(Error::incomplete)
  }

  /// Changes the current value in place when a fallible first step succeeds.
  ///
  /// `prepare` reads the current value and returns what the change needs, or an error.
  /// `apply` receives that and changes the value. An error from `prepare` is returned as
  /// [`TryModifyError::Failed`] and leaves the value untouched, so a failed change never
  /// leaves a half-changed value. Put every step that can fail in `prepare`.
  ///
  /// Both steps run under one write lock, so no other change happens between them.
  ///
  /// # Errors
  ///
  /// Returns [`TryModifyError::Failed`] with the error `prepare` returned.
  ///
  /// Returns [`TryModifyError::Reload`] if the subscriber containing this reloadable value has
  /// been dropped, or if an earlier update did not finish. Neither step runs in that case.
  pub fn try_modify<P, E>(&self, prepare: impl FnOnce(&L) -> Result<P, E>, apply: impl FnOnce(&mut L, P)) -> Result<(), TryModifyError<E>> {
    let inner = self.upgrade().map_err(TryModifyError::Reload)?;
    let _rebuild = RebuildInterestOnDrop;
    let updated = inner.write().try_update(prepare, apply);
    updated.map_err(|error| match error {
      UpdateError::Failed(failure) => TryModifyError::Failed(failure),
      UpdateError::Incomplete(incomplete) => TryModifyError::Reload(Error::incomplete(incomplete)),
    })
  }

  /// Invokes a closure with a mutable reference to the current value, whether or not an
  /// earlier update finished, and marks the value ready when the closure returns.
  ///
  /// This is for a value that cannot be built again and so cannot be passed to
  /// [`Handle::reload`]. The closure must leave the whole value in a usable state.
  ///
  /// # Errors
  ///
  /// Returns [`Error`] if the subscriber containing this reloadable value has
  /// been dropped.
  pub fn repair(&self, apply: impl FnOnce(&mut L)) -> Result<(), Error> {
    let inner = self.upgrade()?;
    let _rebuild = RebuildInterestOnDrop;
    inner.write().repair(apply);
    Ok(())
  }

  /// Returns a clone of the current value.
  ///
  /// # Errors
  ///
  /// Returns [`Error`] if the subscriber containing this reloadable value has
  /// been dropped, or if an earlier update did not finish.
  pub fn clone_current(&self) -> Result<L, Error>
  where
    L: Clone,
  {
    self.with_current(L::clone)
  }

  /// Invokes a closure with a borrowed reference to the current value, returning the result.
  ///
  /// # Errors
  ///
  /// Returns [`Error`] if the subscriber containing this reloadable value has
  /// been dropped, or if an earlier update did not finish.
  pub fn with_current<T>(&self, f: impl FnOnce(&L) -> T) -> Result<T, Error> {
    let inner = self.upgrade()?;
    let current = inner.read();
    current.get().map(f).map_err(Error::incomplete)
  }

  /// Returns the shared value, or the error for a subscriber that has been dropped.
  fn upgrade(&self) -> Result<Arc<Shared<L>>, Error> {
    self.inner.upgrade().ok_or(Error {
      kind: ErrorKind::SubscriberGone,
    })
  }
}

impl<L, S> Clone for Handle<L, S> {
  fn clone(&self) -> Self {
    Self {
      inner: Weak::clone(&self.inner),
      _s:    PhantomData,
    }
  }
}

// ===== impl RebuildInterestOnDrop =====

impl Drop for RebuildInterestOnDrop {
  fn drop(&mut self) {
    callsite::rebuild_interest_cache();

    // If the `log` crate compatibility feature is in use, set `log`'s max
    // level as well, in case the max `tracing` level changed. We do this
    // *after* rebuilding the interest cache, as that's when the `tracing`
    // max level filter is re-computed.
    #[cfg(feature = "tracing-log")]
    log::set_max_level(AsLog::as_log(&LevelFilter::current()));
  }
}

// ===== impl Error =====

impl ReloadError {
  /// Returns the error for a value whose earlier update did not finish.
  const fn incomplete(incomplete: IncompleteUpdate) -> Self {
    Self {
      kind: ErrorKind::Incomplete(incomplete),
    }
  }

  /// Returns `true` if this error occurred because an earlier update to the
  /// reloadable value did not finish.
  ///
  /// [`Handle::reload`] and [`Handle::repair`] recover from it.
  #[must_use]
  pub const fn is_incomplete(&self) -> bool {
    matches!(self.kind, ErrorKind::Incomplete(_))
  }

  /// Returns `true` if this error occurred because the `Subscriber`
  /// containing the reloadable layer was dropped.
  #[must_use]
  pub const fn is_dropped(&self) -> bool {
    matches!(self.kind, ErrorKind::SubscriberGone)
  }
}

impl fmt::Display for ReloadError {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self.kind {
      ErrorKind::SubscriberGone => f.pad("subscriber no longer exists"),
      ErrorKind::Incomplete(ref incomplete) => fmt::Display::fmt(incomplete, f),
    }
  }
}

impl error::Error for ReloadError {}

// ===== impl TryModifyError =====

impl<E: fmt::Display> fmt::Display for TryModifyError<E> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match *self {
      Self::Failed(ref error) => write!(f, "the change was not applied: {error}"),
      Self::Reload(ref error) => fmt::Display::fmt(error, f),
    }
  }
}

impl<E: error::Error + 'static> error::Error for TryModifyError<E> {
  fn source(&self) -> Option<&(dyn error::Error + 'static)> {
    match *self {
      Self::Failed(ref error) => Some(error),
      Self::Reload(ref error) => Some(error),
    }
  }
}

#[cfg(test)]
mod tests {
  use alloc::format;
  use alloc::string::String;
  use alloc::sync::Arc;
  use alloc::vec;
  use alloc::vec::Vec;
  use core::num::NonZeroU64;
  use core::num::ParseIntError;

  use parking_lot::Mutex;
  use strict_test_support::ensure;
  use strict_test_support::ensure_contains;
  use strict_test_support::ensure_eq;
  use strict_test_support::ensure_ok;
  use tracing_core::subscriber::SubscriberError;

  use super::*;
  use crate::layer::Filter as _;
  use crate::layer::Layer as _;
  use crate::registry;

  /// What a read of the current number through a handle gives.
  type Current = Result<usize, ReloadError>;

  /// The outcome of a change through a handle.
  type Changed = Result<(), ReloadError>;

  /// The outcome of a fallible change whose preparation parses a number.
  type TryModified = Result<(), TryModifyError<ParseIntError>>;

  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// The subscriber could not be registered as a dispatcher.
    #[error(transparent)]
    Registration(#[from] SubscriberError),
    /// A boolean expectation failed.
    #[error(transparent)]
    Condition(#[from] strict_test_support::ConditionFailure),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    ComparisonUsize(#[from] strict_test_support::ComparisonFailure<usize, usize>),
    /// Retains both compared current-value results.
    #[error(transparent)]
    ComparisonCurrent(#[from] strict_test_support::ComparisonFailure<Current, Current>),
    /// Retains both compared change results.
    #[error(transparent)]
    ComparisonChanged(#[from] strict_test_support::ComparisonFailure<Changed, Changed>),
    /// Retains both compared fallible change results.
    #[error(transparent)]
    ComparisonTryModified(#[from] strict_test_support::ComparisonFailure<TryModified, TryModified>),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    ResultReloadError(#[from] strict_test_support::ResultFailure<ReloadError>),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    ResultSubscriberError(#[from] strict_test_support::ResultFailure<SubscriberError>),
    /// Retains the searched text and expected substring.
    #[error(transparent)]
    Substring(#[from] strict_test_support::SubstringFailure<String, String>),
  }

  use tracing_core::Level;
  use tracing_core::callsite::Callsite;
  use tracing_core::metadata::Kind;
  use tracing_core::span::Attributes;
  use tracing_core::span::Id;
  use tracing_core::span::Record;

  /// Callsite used by reload wrapper metadata fixtures.
  struct ReloadCallsite;

  /// Shared callsite used by reload wrapper metadata fixtures.
  static RELOAD_CALLSITE: ReloadCallsite = ReloadCallsite;

  /// Metadata used for direct reload wrapper calls.
  static RELOAD_META: Metadata<'static> = tracing_core::metadata! {
      name: "reload_test",
      target: "reload_target",
      level: Level::INFO,
      fields: &["answer"],
      callsite: &RELOAD_CALLSITE,
      kind: Kind::EVENT,
  };

  impl Callsite for ReloadCallsite {
    fn set_interest(&self, _: Interest) {}

    fn metadata(&self) -> &Metadata<'_> {
      &RELOAD_META
    }
  }

  /// Shared hook call log for reload forwarding tests.
  type CallLog = Arc<Mutex<Vec<&'static str>>>;

  impl<L, S> Handle<L, S> {
    /// Leaves the value as a [`Handle::modify`] whose closure unwound leaves it: marked
    /// incomplete, with the interest cache rebuilt once the lock is released.
    ///
    /// Tests use this because they cannot unwind.
    pub(crate) fn leave_incomplete(&self) -> Result<(), Error> {
      let inner = self.upgrade()?;
      let _rebuild = RebuildInterestOnDrop;
      inner.write().abandon_update(|_unchanged| {});
      Ok(())
    }
  }

  /// Reload layer used by handle lifecycle tests.
  type NumberReloadLayer = Layer<usize, registry::Registry>;

  /// Reload handle used by handle lifecycle tests.
  type NumberReloadHandle = Handle<usize, registry::Registry>;

  /// Reload layer used by layer forwarding tests.
  type RecordingReloadLayer = Layer<RecordingLayer, registry::Registry>;

  /// Reload handle used by layer forwarding tests.
  type RecordingReloadHandle = Handle<RecordingLayer, registry::Registry>;

  /// Reload layer used by optional-layer downcast tests.
  type OptionalIdentityReloadLayer = Layer<Option<layer::Identity>, registry::Registry>;

  /// Reload handle used by optional-layer downcast tests.
  type OptionalIdentityReloadHandle = Handle<Option<layer::Identity>, registry::Registry>;

  /// Reload layer used by filter forwarding tests.
  type FilterReloadLayer = Layer<RecordingFilter, registry::Registry>;

  /// Reload handle used by filter forwarding tests.
  type FilterReloadHandle = Handle<RecordingFilter, registry::Registry>;

  /// Layer whose hooks are recorded by reload wrapper tests.
  #[derive(Debug)]
  struct RecordingLayer {
    /// Hook call log.
    calls: CallLog,
  }

  impl RecordingLayer {
    /// Records a layer hook.
    fn record(&self, hook: &'static str) {
      self.calls.lock().push(hook);
    }
  }

  impl layer::Layer<registry::Registry> for RecordingLayer {
    fn on_register_dispatch(&self, _subscriber: &Dispatch) -> SubscriberResult<()> {
      self.record("on_register_dispatch");
      Ok(())
    }

    fn on_layer(&mut self, _subscriber: &mut registry::Registry) -> SubscriberResult<()> {
      self.record("on_layer");
      Ok(())
    }

    fn register_callsite(&self, _metadata: &'static Metadata<'static>) -> SubscriberResult<Interest> {
      self.record("register_callsite");
      Ok(Interest::always())
    }

    fn enabled(&self, _metadata: &Metadata<'_>, _ctx: layer::Context<'_, registry::Registry>) -> SubscriberResult<bool> {
      self.record("enabled");
      Ok(false)
    }

    fn on_new_span(&self, _attrs: &Attributes<'_>, _id: Id, _ctx: layer::Context<'_, registry::Registry>) -> SubscriberResult<()> {
      self.record("on_new_span");
      Ok(())
    }

    fn on_record(&self, _span: Id, _values: &Record<'_>, _ctx: layer::Context<'_, registry::Registry>) -> SubscriberResult<()> {
      self.record("on_record");
      Ok(())
    }

    fn on_follows_from(&self, _span: Id, _follows: Id, _ctx: layer::Context<'_, registry::Registry>) -> SubscriberResult<()> {
      self.record("on_follows_from");
      Ok(())
    }

    fn event_enabled(&self, _event: &Event<'_>, _ctx: layer::Context<'_, registry::Registry>) -> SubscriberResult<bool> {
      self.record("event_enabled");
      Ok(false)
    }

    fn on_event(&self, _event: &Event<'_>, _ctx: layer::Context<'_, registry::Registry>) -> SubscriberResult<()> {
      self.record("on_event");
      Ok(())
    }

    fn on_enter(&self, _id: Id, _ctx: layer::Context<'_, registry::Registry>) -> SubscriberResult<()> {
      self.record("on_enter");
      Ok(())
    }

    fn on_exit(&self, _id: Id, _ctx: layer::Context<'_, registry::Registry>) -> SubscriberResult<()> {
      self.record("on_exit");
      Ok(())
    }

    fn on_close(&self, _id: Id, _ctx: layer::Context<'_, registry::Registry>) -> SubscriberResult<()> {
      self.record("on_close");
      Ok(())
    }

    fn on_id_change(&self, _old: Id, _new: Id, _ctx: layer::Context<'_, registry::Registry>) -> SubscriberResult<()> {
      self.record("on_id_change");
      Ok(())
    }

    fn max_level_hint(&self) -> SubscriberResult<Option<LevelFilter>> {
      self.record("max_level_hint");
      Ok(Some(LevelFilter::INFO))
    }
  }

  /// Filter whose hooks are recorded by reload wrapper tests.
  #[derive(Debug)]
  struct RecordingFilter {
    /// Hook call log.
    calls: CallLog,
  }

  impl RecordingFilter {
    /// Records a filter hook.
    fn record(&self, hook: &'static str) {
      self.calls.lock().push(hook);
    }
  }

  impl layer::Filter<registry::Registry> for RecordingFilter {
    fn callsite_enabled(&self, _metadata: &'static Metadata<'static>) -> SubscriberResult<Interest> {
      self.record("callsite_enabled");
      Ok(Interest::never())
    }

    fn enabled(&self, _metadata: &Metadata<'_>, _ctx: &layer::Context<'_, registry::Registry>) -> SubscriberResult<bool> {
      self.record("enabled");
      Ok(false)
    }

    fn event_enabled(&self, _event: &Event<'_>, _ctx: &layer::Context<'_, registry::Registry>) -> SubscriberResult<bool> {
      self.record("event_enabled");
      Ok(false)
    }

    fn on_new_span(&self, _attrs: &Attributes<'_>, _id: Id, _ctx: layer::Context<'_, registry::Registry>) -> SubscriberResult<()> {
      self.record("on_new_span");
      Ok(())
    }

    fn on_record(&self, _span: Id, _values: &Record<'_>, _ctx: layer::Context<'_, registry::Registry>) -> SubscriberResult<()> {
      self.record("on_record");
      Ok(())
    }

    fn on_enter(&self, _id: Id, _ctx: layer::Context<'_, registry::Registry>) -> SubscriberResult<()> {
      self.record("on_enter");
      Ok(())
    }

    fn on_exit(&self, _id: Id, _ctx: layer::Context<'_, registry::Registry>) -> SubscriberResult<()> {
      self.record("on_exit");
      Ok(())
    }

    fn on_close(&self, _id: Id, _ctx: layer::Context<'_, registry::Registry>) -> SubscriberResult<()> {
      self.record("on_close");
      Ok(())
    }

    fn max_level_hint(&self) -> SubscriberResult<Option<LevelFilter>> {
      self.record("max_level_hint");
      Ok(Some(LevelFilter::WARN))
    }
  }

  /// Runs a callback with event/span fixtures for direct hook tests.
  fn with_reload_fixtures<R>(
    f: impl FnOnce(&Event<'_>, &Attributes<'_>, &Record<'_>, Id, Id) -> Result<R, TestError>,
  ) -> Result<R, TestError> {
    let values = RELOAD_META.fields().value_set_all(&[]);
    let event = Event::new(&RELOAD_META, &values);
    let attrs = Attributes::new(&RELOAD_META, &values);
    let record = Record::new(&values);
    let first_id = Id::from_non_zero_u64(NonZeroU64::MIN);
    let second_id = Id::from_non_zero_u64(NonZeroU64::MAX);
    f(&event, &attrs, &record, first_id, second_id)
  }

  #[test]
  fn handle_reads_modifies_reloads_and_reports_dropped_state() -> Result<(), TestError> {
    let (layer, handle): (NumberReloadLayer, NumberReloadHandle) = Layer::new(1);
    ensure_eq(handle.clone_current(), Ok(1), "clone_current returns the initial value").map(drop)?;
    let current = ensure_ok(handle.with_current(|inner| *inner), "with_current reads")?;
    ensure_eq(current, 1, "with_current borrows the current value").map(drop)?;
    ensure_ok(
      handle.modify(|inner| {
        *inner = 2;
      }),
      "modify updates the current value",
    )?;
    ensure_eq(handle.clone_current(), Ok(2), "modify result is visible to clone_current").map(drop)?;
    let cloned = handle.clone();
    ensure_ok(cloned.reload(3_usize), "cloned handles can reload")?;
    ensure_eq(handle.clone_current(), Ok(3), "reload replaces the current value").map(drop)?;

    let layer_debug = format!("{layer:?}");
    ensure_contains(layer_debug, String::from("Layer"), "reload layer debug names the wrapper").map(drop)?;
    let handle_debug = format!("{handle:?}");
    ensure_contains(handle_debug, String::from("Handle"), "reload handle debug names the wrapper").map(drop)?;

    drop(layer);
    let Some(error) = handle.reload(4_usize).err() else {
      return ensure(false, "dropped reload layer returns an error")
        .map(drop)
        .map_err(TestError::from);
    };
    ensure(error.is_dropped(), "dropped reload errors report dropped state").map(drop)?;
    ensure(!error.is_incomplete(), "dropped reload errors are not incomplete-update errors").map(drop)?;
    let display = format!("{error}");
    ensure_contains(
      display,
      String::from("subscriber no longer exists"),
      "dropped error display is stable",
    )
    .map(drop)?;
    let debug = format!("{error:?}");
    ensure_contains(
      debug,
      String::from("SubscriberGone"),
      "dropped error debug preserves the error kind",
    )
    .map(drop)?;
    ensure_eq(
      handle.clone_current(),
      Err(error),
      "clone_current returns the dropped error after layer drop",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn reload_layer_forwards_registration_and_metadata_hooks() -> Result<(), TestError> {
    with_reload_fixtures(|event, _attrs, _record, _first_id, _second_id| {
      let calls = Arc::new(Mutex::new(Vec::new()));
      let (mut reload_layer, _handle): (RecordingReloadLayer, RecordingReloadHandle) = Layer::new(RecordingLayer {
        calls: Arc::clone(&calls),
      });
      let dispatch = Dispatch::new(registry::Registry::default())?;
      let mut subscriber = registry::Registry::default();
      let context = layer::Context::<registry::Registry>::none();

      ensure_ok(
        reload_layer.on_register_dispatch(&dispatch),
        "reload layer forwards dispatch registration",
      )?;
      ensure_ok(reload_layer.on_layer(&mut subscriber), "reload layer forwards attachment")?;
      ensure(
        ensure_ok(
          reload_layer.register_callsite(&RELOAD_META),
          "reload layer forwards callsite registration",
        )?
        .is_always(),
        "reload layer forwards callsite interest",
      )
      .map(drop)?;
      ensure(
        !ensure_ok(reload_layer.enabled(&RELOAD_META, context.clone()), "reload layer forwards enabled")?,
        "reload layer forwards enabled result",
      )
      .map(drop)?;
      ensure(
        !ensure_ok(reload_layer.event_enabled(event, context), "reload layer forwards event_enabled")?,
        "reload layer forwards event_enabled result",
      )
      .map(drop)?;
      ensure(
        ensure_ok(reload_layer.max_level_hint(), "reload layer forwards max-level hint")? == Some(LevelFilter::INFO),
        "reload layer forwards max-level hints",
      )
      .map(drop)?;
      ensure(
        reload_layer.downcast_ref_by_id(TypeId::of::<RecordingLayer>()).is_none(),
        "reload layers reject downcasts into lock-protected inner values",
      )
      .map(drop)?;

      let expected = vec![
        "on_register_dispatch", "on_layer", "register_callsite", "enabled", "event_enabled", "max_level_hint",
      ];
      ensure(*calls.lock() == expected, "reload layer forwards registration hooks once")
        .map(drop)
        .map_err(TestError::from)
    })
  }

  #[test]
  fn reload_layer_forwards_span_and_event_lifecycle_hooks() -> Result<(), TestError> {
    with_reload_fixtures(|event, attrs, record, first_id, second_id| {
      let calls = Arc::new(Mutex::new(Vec::new()));
      let (reload_layer, _handle): (RecordingReloadLayer, RecordingReloadHandle) = Layer::new(RecordingLayer {
        calls: Arc::clone(&calls)
      });
      let context = layer::Context::<registry::Registry>::none();

      ensure_ok(
        reload_layer.on_new_span(attrs, first_id, context.clone()),
        "reload layer forwards new spans",
      )?;
      ensure_ok(
        reload_layer.on_record(first_id, record, context.clone()),
        "reload layer forwards records",
      )?;
      ensure_ok(
        reload_layer.on_follows_from(first_id, second_id, context.clone()),
        "reload layer forwards follows-from",
      )?;
      ensure_ok(reload_layer.on_event(event, context.clone()), "reload layer forwards events")?;
      ensure_ok(reload_layer.on_enter(first_id, context.clone()), "reload layer forwards enter")?;
      ensure_ok(reload_layer.on_exit(first_id, context.clone()), "reload layer forwards exit")?;
      ensure_ok(reload_layer.on_close(first_id, context.clone()), "reload layer forwards close")?;
      ensure_ok(
        reload_layer.on_id_change(first_id, second_id, context),
        "reload layer forwards ID changes",
      )?;

      let expected = vec![
        "on_new_span", "on_record", "on_follows_from", "on_event", "on_enter", "on_exit", "on_close", "on_id_change",
      ];
      ensure(*calls.lock() == expected, "reload layer forwards lifecycle hooks once")
        .map(drop)
        .map_err(TestError::from)
    })
  }

  #[test]
  fn reload_layer_downcast_exposes_only_disabled_option_layer_marker() -> Result<(), TestError> {
    let (none_layer, _none_handle): (OptionalIdentityReloadLayer, OptionalIdentityReloadHandle) = Layer::new(None);
    ensure(
      none_layer.downcast_ref_by_id(TypeId::of::<layer::NoneLayerMarker>()).is_some(),
      "reload layer exposes the disabled optional layer marker",
    )
    .map(drop)?;
    ensure(
      none_layer.downcast_ref_by_id(TypeId::of::<Option<layer::Identity>>()).is_none(),
      "reload layer does not expose the lock-protected optional layer",
    )
    .map(drop)?;

    let (some_layer, _some_handle): (OptionalIdentityReloadLayer, OptionalIdentityReloadHandle) =
      Layer::new(Some(layer::Identity::default()));
    ensure(
      some_layer.downcast_ref_by_id(TypeId::of::<layer::NoneLayerMarker>()).is_none(),
      "enabled optional layers do not expose the disabled marker",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn reload_layer_forwards_filter_hooks() -> Result<(), TestError> {
    with_reload_fixtures(|event, attrs, record, first_id, _second_id| {
      let calls = Arc::new(Mutex::new(Vec::new()));
      let (filter, _handle): (FilterReloadLayer, FilterReloadHandle) = Layer::new(RecordingFilter {
        calls: Arc::clone(&calls)
      });
      let context = layer::Context::<registry::Registry>::none();

      ensure(
        ensure_ok(filter.callsite_enabled(&RELOAD_META), "reload filter forwards callsite interest")?.is_never(),
        "reload filter forwards callsite interest result",
      )
      .map(drop)?;
      ensure(
        !ensure_ok(filter.enabled(&RELOAD_META, &context), "reload filter forwards enabled")?,
        "reload filter forwards enabled result",
      )
      .map(drop)?;
      ensure(
        !ensure_ok(filter.event_enabled(event, &context), "reload filter forwards event_enabled")?,
        "reload filter forwards event_enabled result",
      )
      .map(drop)?;
      ensure_ok(
        filter.on_new_span(attrs, first_id, context.clone()),
        "reload filter forwards new spans",
      )?;
      ensure_ok(
        filter.on_record(first_id, record, context.clone()),
        "reload filter forwards records",
      )?;
      ensure_ok(filter.on_enter(first_id, context.clone()), "reload filter forwards enter")?;
      ensure_ok(filter.on_exit(first_id, context.clone()), "reload filter forwards exit")?;
      ensure_ok(filter.on_close(first_id, context), "reload filter forwards close")?;
      ensure(
        ensure_ok(filter.max_level_hint(), "reload filter forwards max-level hint")? == Some(LevelFilter::WARN),
        "reload filter forwards max-level hint result",
      )
      .map(drop)?;

      let expected = vec![
        "callsite_enabled", "enabled", "event_enabled", "on_new_span", "on_record", "on_enter", "on_exit", "on_close", "max_level_hint",
      ];
      ensure(*calls.lock() == expected, "reload filter forwards each filter hook once")
        .map(drop)
        .map_err(TestError::from)
    })
  }

  /// Returns the error every handle method gives for an incomplete number.
  fn incomplete_number() -> ReloadError {
    ReloadError::incomplete(IncompleteUpdate::of::<usize>())
  }

  #[test]
  fn every_method_reports_an_unfinished_update_until_reload_replaces_the_value() -> Result<(), TestError> {
    let (_layer, handle): (NumberReloadLayer, NumberReloadHandle) = Layer::new(1);
    ensure_ok(handle.leave_incomplete(), "the value is left incomplete")?;

    ensure_eq(
      handle.clone_current(),
      Err(incomplete_number()),
      "clone_current reports the unfinished update",
    )
    .map(drop)?;
    ensure_eq(
      handle.with_current(|number| *number),
      Err(incomplete_number()),
      "with_current reports the unfinished update",
    )
    .map(drop)?;
    let mut ran = false;
    let modified = handle.modify(|number| {
      ran = true;
      *number = 2;
    });
    ensure_eq(modified, Err(incomplete_number()), "modify reports the unfinished update").map(drop)?;
    let prepared: TryModified = handle.try_modify(
      |_number| {
        ran = true;
        "3".parse::<usize>()
      },
      |number, parsed| *number = parsed,
    );
    ensure_eq(
      prepared,
      Err(TryModifyError::Reload(incomplete_number())),
      "try_modify reports the unfinished update",
    )
    .map(drop)?;
    ensure(!ran, "no closure ran against the incomplete value").map(drop)?;
    ensure(incomplete_number().is_incomplete(), "the error says the update did not finish").map(drop)?;
    ensure(!incomplete_number().is_dropped(), "the error does not say the subscriber is gone").map(drop)?;
    ensure_contains(
      format!("{}", incomplete_number()),
      String::from("usize"),
      "the error names the type of the value",
    )
    .map(drop)?;

    ensure_ok(handle.reload(5_usize), "reload replaces an incomplete value")?;
    ensure_eq(handle.clone_current(), Ok(5), "the replacement is ready")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn repair_makes_an_incomplete_value_ready_in_place() -> Result<(), TestError> {
    let (_layer, handle): (NumberReloadLayer, NumberReloadHandle) = Layer::new(1);
    ensure_ok(handle.leave_incomplete(), "the value is left incomplete")?;

    ensure_ok(handle.repair(|number| *number = 7), "repair accepts an incomplete value")?;
    ensure_eq(handle.clone_current(), Ok(7), "the repaired value is ready").map(drop)?;
    ensure_ok(handle.modify(|number| *number = 8), "modify works again after a repair")?;
    ensure_eq(handle.clone_current(), Ok(8), "the later change was applied")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn a_failed_preparation_is_returned_and_leaves_the_value_unchanged() -> Result<(), TestError> {
    let (_layer, handle): (NumberReloadLayer, NumberReloadHandle) = Layer::new(1);

    let failed: TryModified = handle.try_modify(|_number| "not a number".parse::<usize>(), |number, parsed| *number = parsed);
    let expected: TryModified = "not a number".parse::<usize>().map(drop).map_err(TryModifyError::Failed);
    ensure_eq(failed, expected, "the preparation error comes back unchanged").map(drop)?;
    ensure_eq(handle.clone_current(), Ok(1), "the value is unchanged and ready").map(drop)?;

    let applied: TryModified = handle.try_modify(
      |number| "4".parse::<usize>().map(|parsed| parsed.saturating_add(*number)),
      |number, total| *number = total,
    );
    ensure_eq(applied, Ok(()), "a successful preparation is applied").map(drop)?;
    ensure_eq(handle.clone_current(), Ok(5), "the change used what the preparation produced")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn changes_through_a_handle_whose_subscriber_is_gone_report_that() -> Result<(), TestError> {
    let handle = {
      let (_layer, handle): (NumberReloadLayer, NumberReloadHandle) = Layer::new(1);
      handle
    };
    let gone = ReloadError {
      kind: ErrorKind::SubscriberGone,
    };

    ensure_eq(handle.repair(|number| *number = 2), Err(gone.clone()), "repair reports the dropped subscriber").map(drop)?;
    let prepared: TryModified = handle.try_modify(|_number| "3".parse::<usize>(), |number, parsed| *number = parsed);
    ensure_eq(
      prepared,
      Err(TryModifyError::Reload(gone)),
      "try_modify reports the dropped subscriber",
    )
    .map(drop)
    .map_err(TestError::from)
  }
}
