//! ## Per-Layer Filtering
//!
//! Per-layer filters permit individual `Layer`s to have their own filter
//! configurations without interfering with other `Layer`s.
//!
//! This module is not public; the public APIs defined in this module are
//! re-exported in the top-level `filter` module. Therefore, this documentation
//! primarily concerns the internal implementation details. For the user-facing
//! public API documentation, see the individual public types in this module, as
//! well as the `Layer` trait documentation's [per-layer filtering
//! section][1].
//!
//! ## How does per-layer filtering work?
//!
//! As described in the API documentation, the [`Filter`] trait defines a
//! filtering strategy for a per-layer filter. We expect there will be a variety
//! of implementations of [`Filter`], both in `tracing-subscriber` and in user
//! code.
//!
//! To actually *use* a [`Filter`] implementation, it is combined with a
//! [`Layer`] by the [`Filtered`] struct defined in this module. [`Filtered`]
//! implements [`Layer`] by calling into the wrapped [`Layer`], or not, based on
//! the filtering strategy. While there will be a variety of types that implement
//! [`Filter`], all actual *uses* of per-layer filtering will occur through the
//! [`Filtered`] struct. Therefore, most of the implementation details live
//! there.
//!
//! [1]: crate::layer#per-layer-filtering
//! [`Filter`]: crate::layer::Filter
//! [`Layer`]: crate::layer::Layer
//! [`Filtered`]: crate::filter::Filtered
use alloc::boxed::Box;
use alloc::fmt;
use alloc::sync::Arc;
use core::any::Any;
use core::any::TypeId;
use core::marker::PhantomData;
use core::ops::Deref as _;

use tracing_core::Dispatch;
use tracing_core::Event;
use tracing_core::Metadata;
use tracing_core::dispatcher::Operation;
use tracing_core::dispatcher::ok_or_report;
use tracing_core::span;
use tracing_core::subscriber::Interest;
use tracing_core::subscriber::PerLayerFilterError;
use tracing_core::subscriber::Subscriber;
use tracing_core::subscriber::SubscriberError;
use tracing_core::subscriber::SubscriberResult;

use super::FILTERING;
use super::FmtBitset;
use crate::filter::LevelFilter;
use crate::layer::Context;
use crate::layer::Layer;
use crate::layer;
use crate::registry;
pub mod combinator;

/// A [`Layer`] that wraps an inner [`Layer`] and adds a [`Filter`] which
/// controls what spans and events are enabled for that layer.
///
/// This is returned by the [`Layer::with_filter`] method. See the
/// [documentation on per-layer filtering][plf] for details.
///
/// [`Filter`]: crate::layer::Filter
/// [plf]: crate::layer#per-layer-filtering
#[cfg_attr(docsrs, doc(cfg(feature = "registry")))]
#[derive(Clone)]
pub struct Filtered<L, F, S> {
  /// The per-layer filter applied before forwarding to the inner layer.
  filter:      F,
  /// The wrapped layer that receives enabled spans and events.
  layer:       L,
  /// Marker used for internal per-layer-filter downcast detection.
  id:          MagicPlfDowncastMarker,
  /// Connects this filtered layer to the subscriber type it wraps.
  _subscriber: PhantomData<fn(S)>,
}

/// Uniquely identifies an individual [`Filter`] instance in the context of
/// a [`Subscriber`].
///
/// When adding a [`Filtered`] [`Layer`] to a [`Subscriber`], the [`Subscriber`]
/// generates a `FilterId` for that [`Filtered`] layer. The [`Filtered`] layer
/// will then use the generated ID to query whether a particular span was
/// previously enabled by that layer's [`Filter`].
///
/// **Note**: Currently, the [`Registry`] type provided by this crate is the
/// **only** [`Subscriber`] implementation capable of participating in per-layer
/// filtering. Therefore, the `FilterId` type cannot currently be constructed by
/// code outside of `tracing-subscriber`. In the future, new APIs will be added to
/// `tracing-subscriber` to allow non-Registry [`Subscriber`]s to also participate in per-layer
/// filtering. When those APIs are added, subscribers will be responsible
/// for generating and assigning `FilterId`s.
///
/// [`Filter`]: crate::layer::Filter
/// [`Subscriber`]: tracing_core::Subscriber
/// [`Layer`]: crate::layer::Layer
/// [`Registry`]: crate::registry::Registry
#[cfg(feature = "registry")]
#[cfg_attr(docsrs, doc(cfg(feature = "registry")))]
#[derive(Copy, Clone)]
pub struct FilterId(pub(super) u64);

/// Extension trait adding [combinators] for combining [`Filter`].
///
/// [combinators]: crate::filter::combinator
/// [`Filter`]: crate::layer::Filter
pub trait FilterExt<S>: layer::Filter<S> {
  /// Combines this [`Filter`] with another [`Filter`] s so that spans and
  /// events are enabled if and only if *both* filters return `true`.
  ///
  /// # Examples
  ///
  /// Enabling spans or events if they have both a particular target *and* are
  /// above a certain level:
  ///
  /// ```
  /// use tracing_subscriber::{
  ///     filter::{filter_fn, LevelFilter, FilterExt},
  ///     prelude::*,
  /// };
  ///
  /// # fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync + 'static>> {
  /// // Enables spans and events with targets starting with `interesting_target`:
  /// let target_filter = filter_fn(|meta| {
  ///     meta.target().starts_with("interesting_target")
  /// });
  ///
  /// // Enables spans and events with levels `INFO` and below:
  /// let level_filter = LevelFilter::INFO;
  ///
  /// // Combine the two filters together, returning a filter that only enables
  /// // spans and events that *both* filters will enable:
  /// let filter = target_filter.and(level_filter);
  ///
  /// tracing_subscriber::registry()
  ///     .with(tracing_subscriber::fmt::layer().with_filter(filter))
  ///     .try_init()?;
  ///
  /// // This event will *not* be enabled:
  /// tracing::info!("an event with an uninteresting target");
  ///
  /// // This event *will* be enabled:
  /// tracing::info!(target: "interesting_target", "a very interesting event");
  ///
  /// // This event will *not* be enabled:
  /// tracing::debug!(target: "interesting_target", "interesting debug event...");
  /// # Ok(()) }
  /// ```
  ///
  /// [`Filter`]: crate::layer::Filter
  fn and<B>(self, other: B) -> combinator::And<Self, B, S>
  where
    Self: Sized,
    B: layer::Filter<S>,
  {
    combinator::And::new(self, other)
  }

  /// Combines two [`Filter`]s so that spans and events are enabled if *either* filter
  /// returns `true`.
  ///
  /// # Examples
  ///
  /// Enabling spans and events at the `INFO` level and above, and all spans
  /// and events with a particular target:
  /// ```
  /// use tracing_subscriber::{
  ///     filter::{filter_fn, LevelFilter, FilterExt},
  ///     prelude::*,
  /// };
  ///
  /// # fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync + 'static>> {
  /// // Enables spans and events with targets starting with `interesting_target`:
  /// let target_filter = filter_fn(|meta| {
  ///     meta.target().starts_with("interesting_target")
  /// });
  ///
  /// // Enables spans and events with levels `INFO` and below:
  /// let level_filter = LevelFilter::INFO;
  ///
  /// // Combine the two filters together so that a span or event is enabled
  /// // if it is at INFO or lower, or if it has a target starting with
  /// // `interesting_target`.
  /// let filter = level_filter.or(target_filter);
  ///
  /// tracing_subscriber::registry()
  ///     .with(tracing_subscriber::fmt::layer().with_filter(filter))
  ///     .try_init()?;
  ///
  /// // This event will *not* be enabled:
  /// tracing::debug!("an uninteresting event");
  ///
  /// // This event *will* be enabled:
  /// tracing::info!("an uninteresting INFO event");
  ///
  /// // This event *will* be enabled:
  /// tracing::info!(target: "interesting_target", "a very interesting event");
  ///
  /// // This event *will* be enabled:
  /// tracing::debug!(target: "interesting_target", "interesting debug event...");
  /// # Ok(()) }
  /// ```
  ///
  /// Enabling a higher level for a particular target by using `or` in
  /// conjunction with the [`and`] combinator:
  ///
  /// ```
  /// use tracing_subscriber::filter::FilterExt;
  /// use tracing_subscriber::filter::LevelFilter;
  /// use tracing_subscriber::filter::filter_fn;
  /// use tracing_subscriber::prelude::*;
  ///
  /// # fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync + 'static>> {
  /// // This filter will enable spans and events with targets beginning with
  /// // `my_crate`:
  /// let my_crate = filter_fn(|meta| meta.target().starts_with("my_crate"));
  ///
  /// let filter = my_crate
  ///     // Combine the `my_crate` filter with a `LevelFilter` to produce a
  ///     // filter that will enable the `INFO` level and lower for spans and
  ///     // events with `my_crate` targets:
  ///     .and(LevelFilter::INFO)
  ///     // If a span or event *doesn't* have a target beginning with
  ///     // `my_crate`, enable it if it has the `WARN` level or lower:
  ///     .or(LevelFilter::WARN);
  ///
  /// tracing_subscriber::registry()
  ///   .with(tracing_subscriber::fmt::layer().with_filter(filter))
  ///   .try_init()?;
  /// # Ok(()) }
  /// ```
  ///
  /// [`Filter`]: crate::layer::Filter
  /// [`and`]: FilterExt::and
  fn or<B>(self, other: B) -> combinator::Or<Self, B, S>
  where
    Self: Sized,
    B: layer::Filter<S>,
  {
    combinator::Or::new(self, other)
  }

  /// Inverts `self`, returning a filter that enables spans and events only if
  /// `self` would *not* enable them.
  ///
  /// This inverts the values returned by the [`enabled`] and [`callsite_enabled`]
  /// methods on the wrapped filter; it does *not* invert [`event_enabled`], as
  /// filters which do not implement filtering on event field values will return
  /// the default `true` even for events that their [`enabled`] method disables.
  ///
  /// Consider a normal filter defined as:
  ///
  /// ```ignore (pseudo-code)
  /// // for spans
  /// match callsite_enabled() {
  ///     ALWAYS => on_span(),
  ///     SOMETIMES => if enabled() { on_span() },
  ///     NEVER => (),
  /// }
  /// // for events
  /// match callsite_enabled() {
  ///    ALWAYS => on_event(),
  ///    SOMETIMES => if enabled() && event_enabled() { on_event() },
  ///    NEVER => (),
  /// }
  /// ```
  ///
  /// and an inverted filter defined as:
  ///
  /// ```ignore (pseudo-code)
  /// // for spans
  /// match callsite_enabled() {
  ///     ALWAYS => (),
  ///     SOMETIMES => if !enabled() { on_span() },
  ///     NEVER => on_span(),
  /// }
  /// // for events
  /// match callsite_enabled() {
  ///     ALWAYS => (),
  ///     SOMETIMES => if !enabled() { on_event() },
  ///     NEVER => on_event(),
  /// }
  /// ```
  ///
  /// A proper inversion would do `!(enabled() && event_enabled())` (or
  /// `!enabled() || !event_enabled()`), but because of the implicit `&&`
  /// relation between `enabled` and `event_enabled`, it is difficult to
  /// short circuit and not call the wrapped `event_enabled`.
  ///
  /// A combinator which remembers the result of `enabled` in order to call
  /// `event_enabled` only when `enabled() == true` is possible, but requires
  /// additional thread-local mutable state to support a very niche use case.
  //  Also, it'd mean the wrapped layer's `enabled()` always gets called and
  //  globally applied to events where it doesn't today, since we can't know
  //  what `event_enabled` will say until we have the event to call it with.
  ///
  /// [`Filter`]: crate::layer::Filter
  /// [`enabled`]: crate::layer::Filter::enabled
  /// [`event_enabled`]: crate::layer::Filter::event_enabled
  /// [`callsite_enabled`]: crate::layer::Filter::callsite_enabled
  fn not(self) -> combinator::Not<Self, S>
  where
    Self: Sized,
  {
    combinator::Not::new(self)
  }

  /// [Boxes] `self`, erasing its concrete type.
  ///
  /// This is equivalent to calling [`Box::new`], but in method form, so that
  /// it can be used when chaining combinator methods.
  ///
  /// # Examples
  ///
  /// When different combinations of filters are used conditionally, they may
  /// have different types. For example, the following code won't compile,
  /// since the `if` and `else` clause produce filters of different types:
  ///
  /// ```compile_fail
  /// use tracing_subscriber::{
  ///     filter::{filter_fn, LevelFilter, FilterExt},
  ///     prelude::*,
  /// };
  ///
  /// # fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync + 'static>> {
  /// let enable_bar_target: bool = // ...
  /// # false;
  ///
  /// let filter = if enable_bar_target {
  ///     filter_fn(|meta| meta.target().starts_with("foo"))
  ///         // If `enable_bar_target` is true, add a `filter_fn` enabling
  ///         // spans and events with the target `bar`:
  ///         .or(filter_fn(|meta| meta.target().starts_with("bar")))
  ///         .and(LevelFilter::INFO)
  /// } else {
  ///     filter_fn(|meta| meta.target().starts_with("foo"))
  ///         .and(LevelFilter::INFO)
  /// };
  ///
  /// tracing_subscriber::registry()
  ///     .with(tracing_subscriber::fmt::layer().with_filter(filter))
  ///     .try_init()?;
  /// # Ok(()) }
  /// ```
  ///
  /// By using `boxed`, the types of the two different branches can be erased,
  /// so the assignment to the `filter` variable is valid (as both branches
  /// have the type `Box<dyn Filter<S> + Send + Sync + 'static>`). The
  /// following code *does* compile:
  ///
  /// ```
  /// use tracing_subscriber::{
  ///     filter::{filter_fn, LevelFilter, FilterExt},
  ///     prelude::*,
  /// };
  ///
  /// # fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync + 'static>> {
  /// let enable_bar_target: bool = // ...
  /// # false;
  ///
  /// let filter = if enable_bar_target {
  ///     filter_fn(|meta| meta.target().starts_with("foo"))
  ///         .or(filter_fn(|meta| meta.target().starts_with("bar")))
  ///         .and(LevelFilter::INFO)
  ///         // Boxing the filter erases its type, so both branches now
  ///         // have the same type.
  ///         .boxed()
  /// } else {
  ///     filter_fn(|meta| meta.target().starts_with("foo"))
  ///         .and(LevelFilter::INFO)
  ///         .boxed()
  /// };
  ///
  /// tracing_subscriber::registry()
  ///     .with(tracing_subscriber::fmt::layer().with_filter(filter))
  ///     .try_init()?;
  /// # Ok(()) }
  /// ```
  ///
  /// [Boxes]: std::boxed
  /// [`Box::new`]: std::boxed::Box::new
  fn boxed(self) -> Box<dyn layer::Filter<S> + Send + Sync + 'static>
  where
    Self: Sized + Send + Sync + 'static,
  {
    Box::new(self)
  }
}

// === impl Filter ===

#[cfg(feature = "registry")]
#[cfg_attr(docsrs, doc(cfg(feature = "registry")))]
impl<S> layer::Filter<S> for LevelFilter {
  fn enabled(&self, meta: &Metadata<'_>, _: &Context<'_, S>) -> SubscriberResult<bool> {
    Ok(meta.level() <= self)
  }

  fn callsite_enabled(&self, meta: &'static Metadata<'static>) -> SubscriberResult<Interest> {
    Ok(if meta.level() <= self {
      Interest::always()
    } else {
      Interest::never()
    })
  }

  fn max_level_hint(&self) -> SubscriberResult<Option<LevelFilter>> {
    Ok(Some(*self))
  }
}

/// Implements every `Filter` method by forwarding to the dereferenced filter.
macro_rules! filter_impl_body {
  () => {
    #[inline]
    fn enabled(&self, meta: &Metadata<'_>, cx: &Context<'_, S>) -> SubscriberResult<bool> {
      self.deref().enabled(meta, cx)
    }

    #[inline]
    fn callsite_enabled(&self, meta: &'static Metadata<'static>) -> SubscriberResult<Interest> {
      self.deref().callsite_enabled(meta)
    }

    #[inline]
    fn max_level_hint(&self) -> SubscriberResult<Option<LevelFilter>> {
      self.deref().max_level_hint()
    }

    #[inline]
    fn event_enabled(&self, event: &Event<'_>, cx: &Context<'_, S>) -> SubscriberResult<bool> {
      self.deref().event_enabled(event, cx)
    }

    #[inline]
    fn on_new_span(&self, attrs: &span::Attributes<'_>, id: span::Id, ctx: Context<'_, S>) -> SubscriberResult<()> {
      self.deref().on_new_span(attrs, id, ctx)
    }

    #[inline]
    fn on_record(&self, id: span::Id, values: &span::Record<'_>, ctx: Context<'_, S>) -> SubscriberResult<()> {
      self.deref().on_record(id, values, ctx)
    }

    #[inline]
    fn on_enter(&self, id: span::Id, ctx: Context<'_, S>) -> SubscriberResult<()> {
      self.deref().on_enter(id, ctx)
    }

    #[inline]
    fn on_exit(&self, id: span::Id, ctx: Context<'_, S>) -> SubscriberResult<()> {
      self.deref().on_exit(id, ctx)
    }

    #[inline]
    fn on_close(&self, id: span::Id, ctx: Context<'_, S>) -> SubscriberResult<()> {
      self.deref().on_close(id, ctx)
    }
  };
}

#[cfg(feature = "registry")]
#[cfg_attr(docsrs, doc(cfg(feature = "registry")))]
impl<S> layer::Filter<S> for Arc<dyn layer::Filter<S> + Send + Sync + 'static> {
  filter_impl_body!();
}

#[cfg(feature = "registry")]
#[cfg_attr(docsrs, doc(cfg(feature = "registry")))]
impl<S> layer::Filter<S> for Box<dyn layer::Filter<S> + Send + Sync + 'static> {
  filter_impl_body!();
}

// Implement Filter for Option<Filter> where None => allow
#[cfg(feature = "registry")]
#[cfg_attr(docsrs, doc(cfg(feature = "registry")))]
impl<F, S> layer::Filter<S> for Option<F>
where
  F: layer::Filter<S>,
{
  #[inline]
  fn enabled(&self, meta: &Metadata<'_>, ctx: &Context<'_, S>) -> SubscriberResult<bool> {
    self.as_ref().map_or(Ok(true), |inner| inner.enabled(meta, ctx))
  }

  #[inline]
  fn callsite_enabled(&self, meta: &'static Metadata<'static>) -> SubscriberResult<Interest> {
    self
      .as_ref()
      .map_or_else(|| Ok(Interest::always()), |inner| inner.callsite_enabled(meta))
  }

  #[inline]
  fn max_level_hint(&self) -> SubscriberResult<Option<LevelFilter>> {
    self.as_ref().map_or(Ok(None), layer::Filter::max_level_hint)
  }

  #[inline]
  fn event_enabled(&self, event: &Event<'_>, ctx: &Context<'_, S>) -> SubscriberResult<bool> {
    self.as_ref().map_or(Ok(true), |inner| inner.event_enabled(event, ctx))
  }

  #[inline]
  fn on_new_span(&self, attrs: &span::Attributes<'_>, id: span::Id, ctx: Context<'_, S>) -> SubscriberResult<()> {
    if let Some(inner) = self.as_ref() {
      inner.on_new_span(attrs, id, ctx)?;
    }
    Ok(())
  }

  #[inline]
  fn on_record(&self, id: span::Id, values: &span::Record<'_>, ctx: Context<'_, S>) -> SubscriberResult<()> {
    if let Some(inner) = self.as_ref() {
      inner.on_record(id, values, ctx)?;
    }
    Ok(())
  }

  #[inline]
  fn on_enter(&self, id: span::Id, ctx: Context<'_, S>) -> SubscriberResult<()> {
    if let Some(inner) = self.as_ref() {
      inner.on_enter(id, ctx)?;
    }
    Ok(())
  }

  #[inline]
  fn on_exit(&self, id: span::Id, ctx: Context<'_, S>) -> SubscriberResult<()> {
    if let Some(inner) = self.as_ref() {
      inner.on_exit(id, ctx)?;
    }
    Ok(())
  }

  #[inline]
  fn on_close(&self, id: span::Id, ctx: Context<'_, S>) -> SubscriberResult<()> {
    if let Some(inner) = self.as_ref() {
      inner.on_close(id, ctx)?;
    }
    Ok(())
  }
}

// === impl Filtered ===

impl<L, F, S> Filtered<L, F, S> {
  /// Wraps the provided [`Layer`] so that it is filtered by the given
  /// [`Filter`].
  ///
  /// This is equivalent to calling the [`Layer::with_filter`] method.
  ///
  /// See the [documentation on per-layer filtering][plf] for details.
  ///
  /// [`Filter`]: crate::layer::Filter
  /// [plf]: crate::layer#per-layer-filtering
  #[allow(
    clippy::single_call_fn,
    reason = "public wrapper constructor is part of the per-layer filter API"
  )]
  pub const fn new(layer: L, filter: F) -> Self {
    Self {
      layer,
      filter,
      id: MagicPlfDowncastMarker(FilterId::disabled()),
      _subscriber: PhantomData,
    }
  }

  /// Returns the filter ID the subscriber gave this layer when it was attached.
  ///
  /// A filtered layer has no ID until it is attached, and keeps none if the subscriber does
  /// not support per-layer filters or has no ID left. Without an ID its decisions cannot be
  /// recorded, so the layer it filters receives nothing and every notification returns this
  /// error.
  #[inline]
  fn registered_id(&self) -> Result<FilterId, PerLayerFilterError> {
    if self.id.0.is_disabled() {
      return Err(PerLayerFilterError::not_registered::<L>());
    }
    Ok(self.id.0)
  }

  /// Runs a callback if this layer's filter enabled the current span or event.
  fn did_enable(id: FilterId, f: impl FnOnce() -> SubscriberResult<()>) -> SubscriberResult<()> {
    FILTERING.with(|filtering| filtering.did_enable(id, f))
  }

  /// Returns a decision of this layer's filter, treating a filter that could not decide as
  /// having disabled the span or event for this layer.
  ///
  /// The error stays with this layer: it goes to [`report_unreturned`] and no other layer sees
  /// it.
  ///
  /// [`report_unreturned`]: tracing_core::dispatcher::report_unreturned
  fn decided(decision: SubscriberResult<bool>) -> bool {
    ok_or_report(Operation::PerLayerFilter, decision).unwrap_or(false)
  }

  /// Borrows the [`Filter`](crate::layer::Filter) used by this layer.
  pub const fn filter(&self) -> &F {
    &self.filter
  }

  /// Mutably borrows the [`Filter`](crate::layer::Filter) used by this layer.
  ///
  /// This changes the filter of a filtered layer that is not attached to a subscriber yet.
  ///
  /// To change a filter while the subscriber is running, make the filter a
  /// [part of a reloadable value](crate::reload#parts). A whole `Filtered` layer cannot be put
  /// in a [`reload::Layer`](crate::reload::Layer), because it stores the filter ID its
  /// subscriber gave it.
  ///
  /// # Examples
  ///
  /// ```
  /// # use tracing_subscriber::{filter, fmt, prelude::*, Registry};
  /// let mut filtered_layer = fmt::Layer::<Registry>::default().with_filter(filter::LevelFilter::WARN);
  /// *filtered_layer.filter_mut() = filter::LevelFilter::INFO;
  ///
  /// let subscriber = tracing_subscriber::registry().with(filtered_layer);
  /// # drop(subscriber);
  /// ```
  pub const fn filter_mut(&mut self) -> &mut F {
    &mut self.filter
  }

  /// Borrows the inner [`Layer`] wrapped by this `Filtered` layer.
  pub const fn inner(&self) -> &L {
    &self.layer
  }

  /// Mutably borrows the inner [`Layer`] wrapped by this `Filtered` layer.
  ///
  /// This changes the layer of a filtered layer that is not attached to a subscriber yet. To
  /// change it while the subscriber is running, make it a
  /// [part of a reloadable value](crate::reload#parts).
  ///
  /// When the filtered layer was built from an [`Observer`](crate::layer::Observer), the
  /// inner layer is the [`ObserverLayer`](crate::layer::ObserverLayer) around it.
  ///
  /// # Examples
  ///
  /// ```
  /// # use tracing_subscriber::{filter, fmt, prelude::*, Registry};
  /// # fn non_blocking<T: std::io::Write>(writer: T) -> (fn() -> std::io::Stdout) {
  /// #   std::io::stdout
  /// # }
  /// let mut filtered_layer = fmt::layer::<Registry>()
  ///   .with_writer(non_blocking(std::io::stderr()))
  ///   .with_filter(filter::LevelFilter::INFO);
  /// *filtered_layer.inner_mut().observer_mut().writer_mut() = non_blocking(std::io::stdout());
  ///
  /// let subscriber = tracing_subscriber::registry().with(filtered_layer);
  /// # drop(subscriber);
  /// ```
  ///
  /// [`Layer`]: crate::layer::Layer
  pub const fn inner_mut(&mut self) -> &mut L {
    &mut self.layer
  }
}

impl<S, L, F> Layer<S> for Filtered<L, F, S>
where
  S: Subscriber + for<'span> registry::LookupSpan<'span> + 'static,
  F: layer::Filter<S> + 'static,
  L: Layer<S>,
{
  fn on_register_dispatch(&self, subscriber: &Dispatch) -> SubscriberResult<()> {
    self.layer.on_register_dispatch(subscriber)
  }

  fn on_layer(&mut self, subscriber: &mut S) -> SubscriberResult<()> {
    self.id = MagicPlfDowncastMarker(subscriber.register_filter());
    let registered = self.registered_id().map(drop).map_err(SubscriberError::from);
    SubscriberError::both(registered, self.layer.on_layer(subscriber))
  }

  // TODO(eliza): can we figure out a nice way to make the `Filtered` layer
  // not call `is_enabled_for` in hooks that the inner layer doesn't actually
  // have real implementations of? probably not...
  //
  // it would be cool if there was some wild rust reflection way of checking
  // if a trait impl has the default impl of a trait method or not, but that's
  // almost certainly impossible...right?

  fn register_callsite(&self, metadata: &'static Metadata<'static>) -> SubscriberResult<Interest> {
    // A filtered layer with no filter ID receives nothing, so it has no interest to add. It
    // must still not disable the callsite for the other layers.
    if self.registered_id().is_err() {
      return Ok(Interest::always());
    }

    // A filter that cannot state its interest is asked again at every span or event. Its
    // error stays with this layer and does not stop the callsite for the other layers.
    let interest = ok_or_report(Operation::PerLayerFilter, self.filter.callsite_enabled(metadata)).unwrap_or_else(Interest::sometimes);

    // If the filter didn't disable the callsite, allow the inner layer to
    // register it — since `register_callsite` is also used for purposes
    // such as reserving/caching per-callsite data, we want the inner layer
    // to be able to perform any other registration steps. However, we'll
    // ignore its `Interest`.
    if !interest.is_never() {
      let _layer_interest = self.layer.register_callsite(metadata)?;
    }

    // Add our `Interest` to the current sum of per-layer filter `Interest`s
    // for this callsite.
    FILTERING.with(|filtering| filtering.add_interest(interest));

    // don't short circuit! if the stack consists entirely of `Layer`s with
    // per-layer filters, the `Registry` will return the actual `Interest`
    // value that's the sum of all the `register_callsite` calls to those
    // per-layer filters. if we returned an actual `never` interest here, a
    // `Layered` layer would short-circuit and not allow any `Filtered`
    // layers below us if _they_ are interested in the callsite.
    Ok(Interest::always())
  }

  fn enabled(&self, metadata: &Metadata<'_>, cx: Context<'_, S>) -> SubscriberResult<bool> {
    // A filtered layer with no filter ID cannot record a decision. It lets the other layers
    // decide, and its own notifications return the error.
    let Ok(id) = self.registered_id() else {
      return Ok(true);
    };
    let filtered_cx = cx.with_filter(id);
    // A filter that cannot decide disables the span or event for this layer only.
    let enabled = Self::decided(self.filter.enabled(metadata, &filtered_cx));
    FILTERING.with(|filtering| filtering.set(id, enabled));

    if enabled {
      // If the filter enabled this metadata, ask the wrapped layer if
      // _it_ wants it --- it might have a global filter.
      self.layer.enabled(metadata, filtered_cx)
    } else {
      // Otherwise, return `true`. The _per-layer_ filter disabled this
      // metadata, but returning `false` in `Layer::enabled` will
      // short-circuit and globally disable the span or event. This is
      // *not* what we want for per-layer filters, as other layers may
      // still want this event. Returning `true` here means we'll continue
      // asking the next layer in the stack.
      //
      // Once all per-layer filters have been evaluated, the `Registry`
      // at the root of the stack will return `false` from its `enabled`
      // method if *every* per-layer  filter disabled this metadata.
      // Otherwise, the individual per-layer filters will skip the next
      // `new_span` or `on_event` call for their layer if *they* disabled
      // the span or event, but it was not globally disabled.
      Ok(true)
    }
  }

  fn on_new_span(&self, attrs: &span::Attributes<'_>, id: span::Id, cx: Context<'_, S>) -> SubscriberResult<()> {
    let filter_id = self.registered_id()?;
    Self::did_enable(filter_id, || {
      let filtered_cx = cx.with_filter(filter_id);
      SubscriberError::both(
        self.filter.on_new_span(attrs, id, filtered_cx.clone()),
        self.layer.on_new_span(attrs, id, filtered_cx),
      )
    })
  }

  #[doc(hidden)]
  fn max_level_hint(&self) -> SubscriberResult<Option<LevelFilter>> {
    // The hint belongs to the filter and needs no filter ID, so a filtered layer gives it
    // before it is attached too. A filter that cannot state its hint gives none, which never
    // hides a level from the other layers.
    Ok(ok_or_report(Operation::PerLayerFilter, self.filter.max_level_hint()).flatten())
  }

  fn on_record(&self, span: span::Id, values: &span::Record<'_>, cx: Context<'_, S>) -> SubscriberResult<()> {
    let filter_id = self.registered_id()?;
    let Some(enabled_cx) = cx.if_enabled_for(span, filter_id) else {
      return Ok(());
    };
    SubscriberError::both(
      self.filter.on_record(span, values, enabled_cx.clone()),
      self.layer.on_record(span, values, enabled_cx),
    )
  }

  fn on_follows_from(&self, span: span::Id, follows: span::Id, cx: Context<'_, S>) -> SubscriberResult<()> {
    let filter_id = self.registered_id()?;
    // only call `on_follows_from` if both spans are enabled by us
    if cx.is_enabled_for(span, filter_id) && cx.is_enabled_for(follows, filter_id) {
      self.layer.on_follows_from(span, follows, cx.with_filter(filter_id))?;
    }
    Ok(())
  }

  fn event_enabled(&self, event: &Event<'_>, cx: Context<'_, S>) -> SubscriberResult<bool> {
    // See the comments in `enabled` for both early outcomes.
    let Ok(id) = self.registered_id() else {
      return Ok(true);
    };
    let filtered_cx = cx.with_filter(id);
    let enabled = FILTERING.with(|filtering| filtering.and(id, || Self::decided(self.filter.event_enabled(event, &filtered_cx))));

    if enabled {
      // If the filter enabled this event, ask the wrapped subscriber if
      // _it_ wants it --- it might have a global filter.
      self.layer.event_enabled(event, filtered_cx)
    } else {
      // Otherwise, return `true`. See the comment in `enabled` for why this
      // is necessary.
      Ok(true)
    }
  }

  fn on_event(&self, event: &Event<'_>, cx: Context<'_, S>) -> SubscriberResult<()> {
    let filter_id = self.registered_id()?;
    Self::did_enable(filter_id, || self.layer.on_event(event, cx.with_filter(filter_id)))
  }

  fn on_enter(&self, id: span::Id, cx: Context<'_, S>) -> SubscriberResult<()> {
    let Some(enabled_cx) = cx.if_enabled_for(id, self.registered_id()?) else {
      return Ok(());
    };
    SubscriberError::both(self.filter.on_enter(id, enabled_cx.clone()), self.layer.on_enter(id, enabled_cx))
  }

  fn on_exit(&self, id: span::Id, cx: Context<'_, S>) -> SubscriberResult<()> {
    let Some(enabled_cx) = cx.if_enabled_for(id, self.registered_id()?) else {
      return Ok(());
    };
    SubscriberError::both(self.filter.on_exit(id, enabled_cx.clone()), self.layer.on_exit(id, enabled_cx))
  }

  fn on_close(&self, id: span::Id, cx: Context<'_, S>) -> SubscriberResult<()> {
    let Some(enabled_cx) = cx.if_enabled_for(id, self.registered_id()?) else {
      return Ok(());
    };
    SubscriberError::both(self.filter.on_close(id, enabled_cx.clone()), self.layer.on_close(id, enabled_cx))
  }

  // XXX(eliza): the existence of this method still makes me sad...
  fn on_id_change(&self, old: span::Id, new: span::Id, cx: Context<'_, S>) -> SubscriberResult<()> {
    if let Some(enabled_cx) = cx.if_enabled_for(old, self.registered_id()?) {
      self.layer.on_id_change(old, new, enabled_cx)?;
    }
    Ok(())
  }

  #[doc(hidden)]
  #[inline]
  fn downcast_ref_by_id(&self, id: TypeId) -> Option<&dyn Any> {
    if id == TypeId::of::<Self>() {
      Some(self)
    } else if id == TypeId::of::<L>() {
      Some(&self.layer)
    } else if id == TypeId::of::<F>() {
      Some(&self.filter)
    } else if id == TypeId::of::<MagicPlfDowncastMarker>() {
      Some(&self.id)
    } else {
      self.layer.downcast_ref_by_id(id)
    }
  }
}

impl<L, F, S> fmt::Debug for Filtered<L, F, S>
where
  F: fmt::Debug,
  L: fmt::Debug,
{
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("Filtered")
      .field("filter", &self.filter)
      .field("layer", &self.layer)
      .field("id", &self.id)
      .finish()
  }
}

// === impl FilterId ===

impl FilterId {
  /// Returns the sentinel ID used before a filter is registered.
  pub(crate) const fn disabled() -> Self {
    Self(u64::MAX)
  }

  /// Returns whether this is the sentinel ID of a filter that was never registered.
  pub(crate) const fn is_disabled(self) -> bool {
    self.0 == Self::disabled().0
  }

  /// Returns a `FilterId` that will consider _all_ spans enabled.
  pub(crate) const fn none() -> Self {
    Self(0)
  }

  /// Constructs a filter ID from a zero-based filter slot.
  #[allow(
    clippy::single_call_fn,
    reason = "filter registration keeps slot-to-bit encoding behind a named constructor"
  )]
  pub(crate) fn new(id: u8) -> Self {
    1_u64.checked_shl(u32::from(id)).map_or_else(Self::disabled, Self)
  }

  /// Combines two `FilterId`s, returning a new `FilterId` that will match a
  /// [`FilterMap`] where the span was disabled by _either_ this `FilterId`
  /// *or* the combined `FilterId`.
  ///
  /// This method is called by [`Context`]s when adding the `FilterId` of a
  /// [`Filtered`] layer to the context.
  ///
  /// This is necessary for cases where we have a tree of nested [`Filtered`]
  /// layers, like this:
  ///
  /// ```text
  /// Filtered {
  ///     filter1,
  ///     Layered {
  ///         layer1,
  ///         Filtered {
  ///              filter2,
  ///              layer2,
  ///         },
  /// }
  /// ```
  ///
  /// We want `layer2` to be affected by both `filter1` _and_ `filter2`.
  /// Without combining `FilterId`s, this works fine when filtering
  /// `on_event`/`new_span`, because the outer `Filtered` layer (`filter1`)
  /// won't call the inner layer's `on_event` or `new_span` callbacks if it
  /// disabled the event/span.
  ///
  /// However, it _doesn't_ work when filtering span lookups and traversals
  /// (e.g. `scope`). This is because the [`Context`] passed to `layer2`
  /// would set its filter ID to the filter ID of `filter2`, and would skip
  /// spans that were disabled by `filter2`. However, what if a span was
  /// disabled by `filter1`? We wouldn't see it in `new_span`, but we _would_
  /// see it in lookups and traversals...which we don't want.
  ///
  /// When a [`Filtered`] layer adds its ID to a [`Context`], it _combines_ it
  /// with any previous filter ID that the context had, rather than replacing
  /// it. That way, `layer2`'s context will check if a span was disabled by
  /// `filter1` _or_ `filter2`. The way we do this, instead of representing
  /// `FilterId`s as a number number that we shift a 1 over by to get a mask,
  /// we just store the actual mask,so we can combine them with a bitwise-OR.
  ///
  /// For example, if we consider the following case (pretending that the
  /// masks are 8 bits instead of 64 just so i don't have to write out a bunch
  /// of extra zeroes):
  ///
  /// - `filter1` has the filter id 1 (`0b0000_0001`)
  /// - `filter2` has the filter id 2 (`0b0000_0010`)
  ///
  /// A span that gets disabled by filter 1 would have the [`FilterMap`] with
  /// bits `0b0000_0001`.
  ///
  /// If `FilterId` was internally represented as `(bits to shift + 1)`,
  /// when `layer2`'s [`Context`] checked if it enabled the  span, it would
  /// make the mask `0b0000_0010` (`1 << 1`). That bit would not be set in the
  /// [`FilterMap`], so it would see that it _didn't_ disable  the span. Which
  /// is *true*, it just doesn't reflect the tree-like shape of the actual
  /// subscriber.
  ///
  /// By having the IDs be masks instead of shifts, though, when the
  /// [`Filtered`] with `filter2` gets the [`Context`] with `filter1`'s filter ID,
  /// instead of replacing it, it ors them together:
  ///
  /// ```ignore
  /// 0b0000_0001 | 0b0000_0010 == 0b0000_0011;
  /// ```
  ///
  /// We then test if the span was disabled by  seeing if _any_ bits in the
  /// mask are `1`:
  ///
  /// ```ignore
  /// filtermap & mask != 0;
  /// 0b0000_0001 & 0b0000_0011 != 0;
  /// 0b0000_0001 != 0;
  /// true;
  /// ```
  ///
  /// [`Context`]: crate::layer::Context
  /// [`FilterMap`]: crate::filter::FilterMap
  pub(crate) const fn and(self, Self(other): Self) -> Self {
    // If this mask is disabled, just return the other --- otherwise, we
    // would always see that every span is disabled.
    if self.is_disabled() {
      return Self(other);
    }

    Self(self.0 | other)
  }
}

impl fmt::Debug for FilterId {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    // don't print a giant set of the numbers 0..63 if the filter ID is disabled.
    if self.is_disabled() {
      return f.debug_tuple("FilterId").field(&format_args!("DISABLED")).finish();
    }

    if f.alternate() {
      f.debug_struct("FilterId")
        .field("ids", &format_args!("{:?}", FmtBitset(self.0)))
        .field("bits", &format_args!("{:b}", self.0))
        .finish()
    } else {
      f.debug_tuple("FilterId").field(&FmtBitset(self.0)).finish()
    }
  }
}

impl fmt::Binary for FilterId {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_tuple("FilterId").field(&format_args!("{:b}", self.0)).finish()
  }
}

// === impl FilterExt ===

impl<F, S> FilterExt<S> for F where F: layer::Filter<S> {}

/// This is a horrible and bad abuse of the downcasting system to expose
/// *internally* whether a layer has per-layer filtering, within
/// `tracing-subscriber`, without exposing a public API for it.
///
/// If a `Layer` has per-layer filtering, it will downcast to a
/// `MagicPlfDowncastMarker`. Since layers which contain other layers permit
/// downcasting to recurse to their children, this will do the Right Thing with
/// layers like Reload, Option, etc.
///
/// Why is this a wrapper around the `FilterId`, you may ask? Because
/// downcasting works by returning a pointer, and we don't want to risk
/// introducing UB by  constructing pointers that _don't_ point to a valid
/// instance of the type they claim to be. In this case, we don't _intend_ for
/// this pointer to be dereferenced, so it would actually be fine to return one
/// that isn't a valid pointer...but we can't guarantee that the caller won't
/// (accidentally) dereference it, so it's better to be safe than sorry. We
/// could, alternatively, add an additional field to the type that's used only
/// for returning pointers to as as part of the evil downcasting hack, but I
/// thought it was nicer to just add a `repr(transparent)` wrapper to the
/// existing `FilterId` field, since it won't make the struct any bigger.
///
/// Don't worry, this isn't on the test. :)
#[derive(Clone, Copy)]
#[repr(transparent)]
pub(super) struct MagicPlfDowncastMarker(FilterId);
impl fmt::Debug for MagicPlfDowncastMarker {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    // Just pretend that `MagicPlfDowncastMarker` doesn't exist for
    // `fmt::Debug` purposes...if no one *sees* it in their `Debug` output,
    // they don't have to know I thought this code would be a good idea.
    fmt::Debug::fmt(&self.0, f)
  }
}

#[cfg(test)]
mod tests {
  use alloc::boxed::Box;
  use alloc::format;
  use alloc::string::String;
  use alloc::sync::Arc;
  use alloc::vec;
  use alloc::vec::Vec;
  use core::any::Any;
  use core::any::TypeId;
  use core::cell::Cell;
  use core::cell::RefCell;
  use core::sync::atomic::AtomicUsize;
  use core::sync::atomic::Ordering;
  use std::cell;

  use parking_lot::Mutex;
  use strict_test_support::ensure;
  use strict_test_support::ensure_contains;
  use strict_test_support::ensure_eq;
  use strict_test_support::ensure_ok;
  use strict_test_support::ensure_some;
  use tracing_core::subscriber::SubscriberError;

  use super::*;
  use crate::filter::FilterMap;
  use crate::filter::FilterState;
  use crate::filter::is_plf_downcast_marker;
  use crate::filter::layer_has_plf;
  #[cfg(feature = "fmt")]
  use crate::fmt::Subscriber as FmtSubscriber;
  use crate::layer::Filter as _;
  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// A boolean expectation failed.
    #[error(transparent)]
    Condition(#[from] strict_test_support::ConditionFailure),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    OptionInterest(#[from] strict_test_support::OptionFailure<Interest>),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    OptionSpanId(#[from] strict_test_support::OptionFailure<Id>),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    ResultSubscriberError(#[from] strict_test_support::ResultFailure<SubscriberError>),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    ResultCellBorrowError(#[from] strict_test_support::ResultFailure<cell::BorrowError>),
    /// Retains the searched text and expected substring.
    #[error(transparent)]
    Substring(#[from] strict_test_support::SubstringFailure<String, String>),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    ComparisonString(#[from] strict_test_support::ComparisonFailure<String, String>),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    ComparisonLevelFilter(#[from] strict_test_support::ComparisonFailure<LevelFilter, LevelFilter>),
    /// Retains both compared notification outcomes.
    #[error(transparent)]
    ComparisonOutcome(#[from] strict_test_support::ComparisonFailure<SubscriberResult, SubscriberResult>),
    /// Retains both compared counts.
    #[error(transparent)]
    ComparisonCount(#[from] strict_test_support::ComparisonFailure<usize, usize>),
    /// Retains both compared level hints.
    #[error(transparent)]
    ComparisonHint(#[from] strict_test_support::ComparisonFailure<Hint, Hint>),
  }

  /// The most verbose level a layer says it enables, when it says.
  type Hint = Option<LevelFilter>;

  use tracing_core::Level;
  use tracing_core::callsite::Callsite;
  use tracing_core::event::Event;
  use tracing_core::metadata::Kind;
  use tracing_core::span::Attributes;
  use tracing_core::span::Id;
  use tracing_core::span::Record;

  /// Callsite used by layer-filter metadata fixtures.
  struct LayerFilterCallsite;

  /// Shared callsite used by layer-filter metadata fixtures.
  static LAYER_FILTER_CALLSITE: LayerFilterCallsite = LayerFilterCallsite;

  /// Metadata used for direct layer-filter calls.
  static LAYER_FILTER_META: Metadata<'static> = tracing_core::metadata! {
      name: "layer_filter_test",
      target: "layer_filter_target",
      level: Level::INFO,
      fields: &["answer"],
      callsite: &LAYER_FILTER_CALLSITE,
      kind: Kind::EVENT,
  };

  impl Callsite for LayerFilterCallsite {
    fn set_interest(&self, _: Interest) {}

    fn metadata(&self) -> &Metadata<'_> {
      &LAYER_FILTER_META
    }
  }

  /// Test layer used for `Filtered` accessor and downcast assertions.
  #[derive(Debug)]
  struct AccessLayer {
    /// Marker value exposed through accessor tests.
    name: &'static str,
  }

  impl<S> Layer<S> for AccessLayer
  where
    S: Subscriber,
  {
    fn downcast_ref_by_id(&self, id: TypeId) -> Option<&dyn Any> {
      if id == TypeId::of::<Self>() {
        return Some(self);
      }
      None
    }
  }

  /// Shared filter hook call log.
  type CallLog = Arc<Mutex<Vec<&'static str>>>;

  /// Filter whose hook return values and call log are controlled by tests.
  #[derive(Clone, Debug)]
  struct RecordingFilter {
    /// Return value for `enabled`.
    enabled:        bool,
    /// Return value for `event_enabled`.
    event_enabled:  bool,
    /// Return value for `callsite_enabled`.
    interest:       Interest,
    /// Return value for `max_level_hint`.
    max_level_hint: Option<LevelFilter>,
    /// Shared hook call log.
    calls:          CallLog,
  }

  impl RecordingFilter {
    /// Creates a recording filter for wrapper-forwarding tests.
    fn new(calls: CallLog) -> Self {
      Self {
        enabled: false,
        event_enabled: false,
        interest: Interest::never(),
        max_level_hint: Some(LevelFilter::WARN),
        calls,
      }
    }

    /// Records that a named hook was called.
    fn record(&self, hook: &'static str) {
      self.calls.lock().push(hook);
    }
  }

  impl<S> layer::Filter<S> for RecordingFilter {
    fn enabled(&self, _meta: &Metadata<'_>, _cx: &Context<'_, S>) -> SubscriberResult<bool> {
      self.record("enabled");
      Ok(self.enabled)
    }

    fn callsite_enabled(&self, _meta: &'static Metadata<'static>) -> SubscriberResult<Interest> {
      self.record("callsite_enabled");
      Ok(self.interest)
    }

    fn max_level_hint(&self) -> SubscriberResult<Option<LevelFilter>> {
      self.record("max_level_hint");
      Ok(self.max_level_hint)
    }

    fn event_enabled(&self, _event: &Event<'_>, _cx: &Context<'_, S>) -> SubscriberResult<bool> {
      self.record("event_enabled");
      Ok(self.event_enabled)
    }

    fn on_new_span(&self, _attrs: &Attributes<'_>, _id: Id, _ctx: Context<'_, S>) -> SubscriberResult<()> {
      self.record("on_new_span");
      Ok(())
    }

    fn on_record(&self, _id: Id, _values: &Record<'_>, _ctx: Context<'_, S>) -> SubscriberResult<()> {
      self.record("on_record");
      Ok(())
    }

    fn on_enter(&self, _id: Id, _ctx: Context<'_, S>) -> SubscriberResult<()> {
      self.record("on_enter");
      Ok(())
    }

    fn on_exit(&self, _id: Id, _ctx: Context<'_, S>) -> SubscriberResult<()> {
      self.record("on_exit");
      Ok(())
    }

    fn on_close(&self, _id: Id, _ctx: Context<'_, S>) -> SubscriberResult<()> {
      self.record("on_close");
      Ok(())
    }
  }

  /// Runs a callback with span/event fixtures for filter hook forwarding tests.
  fn with_instrumentation_fixtures<R>(
    f: impl FnOnce(&Event<'_>, &Attributes<'_>, &Record<'_>, Id) -> Result<R, TestError>,
  ) -> Result<R, TestError> {
    let values = LAYER_FILTER_META.fields().value_set_all(&[]);
    let event = Event::new(&LAYER_FILTER_META, &values);
    let attrs = Attributes::new(&LAYER_FILTER_META, &values);
    let record = Record::new(&values);
    let span_id = ensure_some(Id::try_from_u64(1), "span id is nonzero")?;
    f(&event, &attrs, &record, span_id)
  }

  /// Exercises all forwarding hooks on a wrapped filter.
  fn exercise_forwarding_filter<F>(filter: &F, calls: &CallLog, label: &'static str) -> Result<(), TestError>
  where
    F: layer::Filter<registry::Registry>,
  {
    with_instrumentation_fixtures(|event, attrs, record, span_id| {
      let context = Context::<registry::Registry>::none();
      ensure(
        !ensure_ok(filter.enabled(&LAYER_FILTER_META, &context), label)?,
        "forwarded enabled result",
      )
      .map(drop)?;
      ensure(
        ensure_ok(filter.callsite_enabled(&LAYER_FILTER_META), label)?.is_never(),
        "forwarded callsite interest",
      )
      .map(drop)?;
      ensure(
        ensure_ok(filter.max_level_hint(), label)? == Some(LevelFilter::WARN),
        "forwarded max-level hint",
      )
      .map(drop)?;
      ensure(
        !ensure_ok(filter.event_enabled(event, &context), label)?,
        "forwarded event_enabled result",
      )
      .map(drop)?;
      ensure_ok(filter.on_new_span(attrs, span_id, context.clone()), label)?;
      ensure_ok(filter.on_record(span_id, record, context.clone()), label)?;
      ensure_ok(filter.on_enter(span_id, context.clone()), label)?;
      ensure_ok(filter.on_exit(span_id, context.clone()), label)?;
      ensure_ok(filter.on_close(span_id, context), label)?;

      let expected = vec![
        "enabled", "callsite_enabled", "max_level_hint", "event_enabled", "on_new_span", "on_record", "on_enter", "on_exit", "on_close",
      ];
      let actual = calls.lock().clone();
      ensure(actual == expected, "all filter hooks were forwarded")
        .map(drop)
        .map_err(TestError::from)
    })
  }

  #[test]
  fn filter_id_and_filter_map_track_disabled_filters() -> Result<(), TestError> {
    let first = FilterId::new(0);
    let second = FilterId::new(1);
    let overflow = FilterId::new(64);
    ensure(
      FilterId::disabled().and(first).0 == first.0,
      "disabled combines by yielding the other filter",
    )
    .map(drop)?;
    ensure(
      FilterId::disabled().0 == overflow.0,
      "overflowing filter slots produce the disabled sentinel",
    )
    .map(drop)?;
    ensure(
      FilterId::none().and(first).0 == first.0,
      "none combines without adding disabled bits",
    )
    .map(drop)?;
    ensure(first.and(second).0 == 3, "distinct filter IDs combine into a shared mask").map(drop)?;

    let disabled_debug = format!("{:?}", FilterId::disabled());
    ensure_contains(disabled_debug, String::from("DISABLED"), "disabled debug is named explicitly").map(drop)?;
    let first_binary = format!("{first:b}");
    ensure_contains(first_binary, String::from("FilterId"), "binary formatting names the ID type").map(drop)?;
    let first_alternate = format!("{first:#?}");
    ensure_contains(first_alternate, String::from("bits"), "alternate debug includes raw bits").map(drop)?;

    let mut map = FilterMap::new();
    ensure(map.is_enabled(first), "fresh maps treat the first filter as enabled").map(drop)?;
    ensure(map.is_enabled(second), "fresh maps treat the second filter as enabled").map(drop)?;
    ensure(map.any_enabled(), "fresh maps have at least one enabled filter").map(drop)?;

    map = map.set(first, false);
    ensure(!map.is_enabled(first), "disabling a filter records its bit").map(drop)?;
    ensure(map.is_enabled(second), "disabling one filter leaves another enabled").map(drop)?;
    ensure(map.any_enabled(), "one disabled filter does not disable the whole stack").map(drop)?;

    map = map.set(first, true);
    ensure(map.is_enabled(first), "re-enabling a filter clears its bit").map(drop)?;
    let before_disabled_sentinel = map;
    map = map.set(FilterId::disabled(), false);
    ensure(map == before_disabled_sentinel, "disabled sentinel does not change the map").map(drop)?;
    let map_debug = format!("{map:?}");
    ensure_contains(map_debug, String::from("FilterMap"), "map debug names the type").map(drop)?;
    let map_alternate = format!("{map:#?}");
    ensure_contains(map_alternate, String::from("bits"), "alternate map debug includes raw bits").map(drop)?;
    let map_binary = format!("{map:b}");
    ensure_contains(map_binary, String::from("bits"), "binary map formatting includes raw bits")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn filter_state_combines_interests_and_consumes_disabled_callbacks() -> Result<(), TestError> {
    let state = FilterState {
      enabled:  Cell::new(FilterMap::new()),
      interest: RefCell::new(None),
    };
    state.add_interest(Interest::always());
    {
      let first_interest = *ensure_ok(state.interest.try_borrow(), "first interest borrow")?;
      ensure(
        first_interest.is_some_and(Interest::is_always),
        "first interest is recorded exactly",
      )
      .map(drop)
      .map_err(TestError::from)
    }?;
    state.add_interest(Interest::never());
    let combined_interest = *ensure_ok(state.interest.try_borrow(), "combined interest borrow")?;
    ensure(
      combined_interest.is_some_and(Interest::is_sometimes),
      "conflicting interests become dynamic",
    )
    .map(drop)?;

    let filter = FilterId::new(0);
    state.set(filter, false);
    let mut callback_ran = false;
    ensure_ok(
      state.did_enable(filter, || {
        callback_ran = true;
        Ok(())
      }),
      "skipping disabled callback succeeds",
    )?;
    ensure(!callback_ran, "disabled filters do not run callbacks").map(drop)?;
    ensure(
      state.filter_map().is_enabled(filter),
      "consuming a disabled callback clears its filter bit",
    )
    .map(drop)?;

    let disabled = state.and(filter, || false);
    ensure(!disabled, "second pass can disable an enabled filter").map(drop)?;
    ensure(
      !state.filter_map().is_enabled(filter),
      "second pass disabling records the filter bit",
    )
    .map(drop)?;

    let mut skipped_second_pass = true;
    let disabled_again = state.and(filter, || {
      skipped_second_pass = false;
      true
    });
    ensure(!disabled_again, "previously disabled filters stay disabled").map(drop)?;
    ensure(skipped_second_pass, "disabled filters skip later second-pass callbacks").map(drop)?;

    state.set(filter, true);
    let enabled = state.and(filter, || true);
    ensure(enabled, "re-enabled filters can pass the second pass").map(drop)?;
    ensure(
      state.filter_map().is_enabled(filter),
      "enabled second pass leaves the filter bit clear",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn thread_local_filter_state_reports_and_clears_global_disablement() -> Result<(), TestError> {
    FILTERING.with(|filtering| {
      filtering.enabled.set(FilterMap {
        bits: u64::MAX
      });
    });
    ensure(
      !FilterState::event_enabled(),
      "event_enabled reports false when every filter disabled the event",
    )
    .map(drop)?;
    FILTERING.with(|filtering| {
      ensure(
        filtering.enabled.get() == FilterMap::new(),
        "global disablement clears the thread-local map",
      )
      .map(drop)
      .map_err(TestError::from)
    })?;

    FILTERING.with(|filtering| {
      filtering.add_interest(Interest::sometimes());
    });
    let interest = ensure_some(FilterState::take_interest(), "thread-local interest is available to the registry")?;
    ensure(interest.is_sometimes(), "thread-local interest is preserved").map(drop)?;
    ensure(FilterState::take_interest().is_none(), "taking thread-local interest consumes it").map(drop)?;
    FilterState::clear_enabled();
    ensure(FilterState::event_enabled(), "cleared filter state enables later events")
      .map(drop)
      .map_err(TestError::from)
  }

  #[test]
  fn filtered_accessors_debug_and_downcast_expose_public_parts() -> Result<(), TestError> {
    type TestFiltered = Filtered<AccessLayer, LevelFilter, registry::Registry>;

    let mut filtered = TestFiltered::new(
      AccessLayer {
        name: "inner"
      },
      LevelFilter::INFO,
    );
    ensure_eq(
      String::from(filtered.inner().name),
      String::from("inner"),
      "inner accessor exposes the layer",
    )
    .map(drop)?;
    ensure_eq(*filtered.filter(), LevelFilter::INFO, "filter accessor exposes the filter").map(drop)?;
    *filtered.filter_mut() = LevelFilter::WARN;
    ensure_eq(*filtered.filter(), LevelFilter::WARN, "filter_mut updates the filter").map(drop)?;
    filtered.inner_mut().name = "changed";
    ensure_eq(
      String::from(filtered.inner().name),
      String::from("changed"),
      "inner_mut updates the layer",
    )
    .map(drop)?;

    let debug = format!("{filtered:?}");
    ensure_contains(debug.clone(), String::from("Filtered"), "debug output names the wrapper").map(drop)?;
    ensure_contains(debug.clone(), String::from("filter"), "debug output includes the filter").map(drop)?;
    ensure_contains(debug, String::from("layer"), "debug output includes the inner layer").map(drop)?;

    ensure(
      Layer::<registry::Registry>::downcast_ref_by_id(&filtered, TypeId::of::<TestFiltered>()).is_some(),
      "filtered layer downcasts to its wrapper type",
    )
    .map(drop)?;
    ensure(
      Layer::<registry::Registry>::downcast_ref_by_id(&filtered, TypeId::of::<AccessLayer>()).is_some(),
      "filtered layer downcasts to the inner layer",
    )
    .map(drop)?;
    ensure(
      Layer::<registry::Registry>::downcast_ref_by_id(&filtered, TypeId::of::<LevelFilter>()).is_some(),
      "filtered layer downcasts to the filter",
    )
    .map(drop)?;
    ensure(
      Layer::<registry::Registry>::downcast_ref_by_id(&filtered, TypeId::of::<MagicPlfDowncastMarker>()).is_some(),
      "filtered layer exposes the per-layer-filter marker",
    )
    .map(drop)?;
    ensure(
      Layer::<registry::Registry>::downcast_ref_by_id(&filtered, TypeId::of::<usize>()).is_none(),
      "unrelated downcasts are rejected",
    )
    .map(drop)?;
    ensure(
      is_plf_downcast_marker(TypeId::of::<MagicPlfDowncastMarker>()),
      "marker type ID is recognized",
    )
    .map(drop)?;
    ensure(
      !is_plf_downcast_marker(TypeId::of::<AccessLayer>()),
      "unrelated type ID is not treated as a marker",
    )
    .map(drop)?;
    ensure(
      layer_has_plf::<_, registry::Registry>(&filtered),
      "filtered layers are detected as having per-layer filtering",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn box_arc_and_some_option_filters_forward_to_inner_filter() -> Result<(), TestError> {
    let boxed_calls = Arc::new(Mutex::new(Vec::new()));
    let boxed: Box<dyn layer::Filter<registry::Registry> + Send + Sync> = Box::new(RecordingFilter::new(Arc::clone(&boxed_calls)));
    exercise_forwarding_filter(&boxed, &boxed_calls, "boxed filter forwards")?;

    let arc_calls = Arc::new(Mutex::new(Vec::new()));
    let arc: Arc<dyn layer::Filter<registry::Registry> + Send + Sync> = Arc::new(RecordingFilter::new(Arc::clone(&arc_calls)));
    exercise_forwarding_filter(&arc, &arc_calls, "arc filter forwards")?;

    let option_calls = Arc::new(Mutex::new(Vec::new()));
    let option = Some(RecordingFilter::new(Arc::clone(&option_calls)));
    exercise_forwarding_filter(&option, &option_calls, "some option filter forwards")
  }

  #[test]
  fn none_option_filter_allows_without_inner_filter() -> Result<(), TestError> {
    let filter: Option<RecordingFilter> = None;
    with_instrumentation_fixtures(|event, attrs, record, span_id| {
      let context = Context::<registry::Registry>::none();
      ensure(
        ensure_ok(filter.enabled(&LAYER_FILTER_META, &context), "none option enabled")?,
        "missing optional filters allow metadata",
      )
      .map(drop)?;
      ensure(
        ensure_ok(
          layer::Filter::<registry::Registry>::callsite_enabled(&filter, &LAYER_FILTER_META),
          "none option interest",
        )?
        .is_always(),
        "missing optional filters are always interested",
      )
      .map(drop)?;
      ensure(
        ensure_ok(
          layer::Filter::<registry::Registry>::callsite_enabled(&filter, &LAYER_FILTER_META),
          "none option repeated interest",
        )?
        .is_always(),
        "missing optional filters keep reporting always interest",
      )
      .map(drop)?;
      ensure(
        ensure_ok(
          layer::Filter::<registry::Registry>::max_level_hint(&filter),
          "none option max level",
        )?
        .is_none(),
        "missing optional filters do not report a max-level hint",
      )
      .map(drop)?;
      ensure(
        ensure_ok(filter.event_enabled(event, &context), "none option event")?,
        "missing optional filters allow events",
      )
      .map(drop)?;
      ensure_ok(filter.on_new_span(attrs, span_id, context.clone()), "none option span")?;
      ensure_ok(filter.on_record(span_id, record, context.clone()), "none option record")?;
      ensure_ok(filter.on_enter(span_id, context.clone()), "none option enter")?;
      ensure_ok(filter.on_exit(span_id, context.clone()), "none option exit")?;
      ensure_ok(filter.on_close(span_id, context), "none option close").map_err(TestError::from)
    })
  }

  /// Layer that counts the events it is shown.
  #[derive(Debug, Default)]
  struct CountingLayer {
    /// Number of events shown to this layer.
    events: Arc<AtomicUsize>,
  }

  impl<S> Layer<S> for CountingLayer
  where
    S: Subscriber,
  {
    fn on_event(&self, _event: &Event<'_>, _ctx: Context<'_, S>) -> SubscriberResult<()> {
      let _previous = self.events.fetch_add(1, Ordering::Relaxed);
      Ok(())
    }
  }

  /// A filtered counting layer over a registry.
  type FilteredCounter = Filtered<CountingLayer, LevelFilter, registry::Registry>;

  /// Returns the error a filtered counting layer with no filter ID returns.
  fn counter_not_registered() -> SubscriberError {
    SubscriberError::from(PerLayerFilterError::not_registered::<CountingLayer>())
  }

  #[test]
  fn a_filtered_layer_with_no_filter_id_shows_its_layer_nothing_and_says_so() -> Result<(), TestError> {
    let events = Arc::new(AtomicUsize::new(0));
    let filtered: FilteredCounter = Filtered::new(
      CountingLayer {
        events: Arc::clone(&events),
      },
      LevelFilter::TRACE,
    );
    FILTERING.with(|filtering| filtering.enabled.set(FilterMap::new()));

    with_instrumentation_fixtures(|event, attrs, record, span_id| {
      let context = Context::<registry::Registry>::none();
      let notifications = [
        filtered.on_new_span(attrs, span_id, context.clone()),
        filtered.on_record(span_id, record, context.clone()),
        filtered.on_follows_from(span_id, span_id, context.clone()),
        filtered.on_event(event, context.clone()),
        filtered.on_enter(span_id, context.clone()),
        filtered.on_exit(span_id, context.clone()),
        filtered.on_close(span_id, context.clone()),
        filtered.on_id_change(span_id, span_id, context.clone()),
      ];
      for notification in notifications {
        ensure_eq(
          notification,
          Err(counter_not_registered()),
          "every notification returns the missing-ID error",
        )
        .map(drop)?;
      }
      ensure_eq(
        events.load(Ordering::Relaxed),
        0,
        "the layer behind the filter is shown nothing",
      )
      .map(drop)?;

      ensure(
        ensure_ok(filtered.enabled(&LAYER_FILTER_META, context.clone()), "enabled without an ID")?,
        "a filtered layer with no ID does not disable metadata for the other layers",
      )
      .map(drop)?;
      ensure(
        ensure_ok(filtered.event_enabled(event, context), "event_enabled without an ID")?,
        "a filtered layer with no ID does not disable an event for the other layers",
      )
      .map(drop)?;
      ensure(
        ensure_ok(filtered.register_callsite(&LAYER_FILTER_META), "register_callsite without an ID")?.is_always(),
        "a filtered layer with no ID does not disable a callsite for the other layers",
      )
      .map(drop)?;
      ensure_eq(
        ensure_ok(Layer::max_level_hint(&filtered), "max_level_hint without an ID")?,
        Some(LevelFilter::TRACE),
        "a filtered layer with no ID still gives the level hint of its filter",
      )
      .map(drop)?;
      ensure(
        FILTERING.with(|filtering| filtering.filter_map() == FilterMap::new()),
        "a filtered layer with no ID records no decision",
      )
      .map(drop)
      .map_err(TestError::from)
    })
  }

  #[test]
  fn attaching_a_filtered_layer_gives_it_one_of_sixty_four_filter_ids() -> Result<(), TestError> {
    let mut subscriber = registry::Registry::default();
    let mut within_limit = (0..64_u8).map(|_slot| FilteredCounter::new(CountingLayer::default(), LevelFilter::INFO)).collect::<Vec<_>>();
    ensure_eq(
      within_limit.on_layer(&mut subscriber),
      Ok(()),
      "sixty-four filtered layers are each given a filter ID",
    )
    .map(drop)?;

    let mut one_more = FilteredCounter::new(CountingLayer::default(), LevelFilter::INFO);
    ensure_eq(
      one_more.on_layer(&mut subscriber),
      Err(counter_not_registered()),
      "the sixty-fifth filtered layer is given no filter ID and says so",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[cfg(feature = "fmt")]
  #[test]
  fn attaching_a_filtered_layer_fails_on_a_subscriber_without_per_layer_filter_support() -> Result<(), TestError> {
    type OverFmt = Filtered<CountingLayer, LevelFilter, FmtSubscriber>;

    let mut subscriber = FmtSubscriber::new();
    let mut filtered = OverFmt::new(CountingLayer::default(), LevelFilter::INFO);
    ensure_eq(
      filtered.on_layer(&mut subscriber),
      Err(counter_not_registered()),
      "a subscriber that hands out no filter IDs makes attaching fail",
    )
    .map(drop)
    .map_err(TestError::from)
  }
}
