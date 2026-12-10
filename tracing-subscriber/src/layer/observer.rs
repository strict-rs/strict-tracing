//! Layers that only observe: the [`Observer`] trait and how an observer joins a subscriber.

use core::any::Any;
use core::any::TypeId;
use core::fmt;
use core::marker::PhantomData;

use tracing_core::Dispatch;
use tracing_core::Event;
use tracing_core::span;
use tracing_core::subscriber::Subscriber;
use tracing_core::subscriber::SubscriberResult;

use super::AsAny;
use super::Context;
#[cfg(all(feature = "registry", feature = "std"))]
use super::Filter;
use super::Layer;
use super::Layered;
use super::role::AsLayer;
use super::role::AsObserver;
use super::role::Each;
use super::role::One;
#[cfg(all(feature = "registry", feature = "std"))]
use crate::filter;

feature! {
    #![any(feature = "alloc", feature = "std")]
    use alloc::boxed::Box;
    use alloc::vec::Vec;
}

/// A handler for `tracing` spans and events that never disables one.
///
/// An `Observer` has the notification methods of [`Layer`] and none of its filtering methods
/// ([`register_callsite`], [`enabled`], [`event_enabled`] and the level hint). A type that
/// implements `Observer` therefore has no way to switch a span or event off for the rest of the
/// stack, and the compiler holds it to that. Layers that write, export or store what they are
/// shown should implement `Observer`. Layers that decide what is recorded implement [`Layer`].
///
/// This also bounds what a failure can stop. When an observer returns an error, or sits inside
/// a [reloadable](crate::reload) value whose update did not finish, only that observer's own
/// output stops. Every other layer keeps receiving spans and events.
///
/// An observer is added to a subscriber the same way as a layer:
///
/// ```rust
/// use tracing_core::Event;
/// use tracing_core::Subscriber;
/// use tracing_core::subscriber::SubscriberResult;
/// use tracing_subscriber::layer::Context;
/// use tracing_subscriber::layer::Observer;
/// use tracing_subscriber::prelude::*;
///
/// struct CountEvents(std::sync::atomic::AtomicUsize);
///
/// impl<S: Subscriber> Observer<S> for CountEvents {
///   fn on_event(&self, _event: &Event<'_>, _ctx: Context<'_, S>) -> SubscriberResult {
///     let _previous = self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
///     Ok(())
///   }
/// }
///
/// let subscriber = tracing_subscriber::registry().with(CountEvents(0.into()));
/// # drop(subscriber);
/// ```
///
/// A type implements `Layer` or `Observer`, never both. `Observer` says the type never filters,
/// so a `Layer` implementation beside it would repeat the defaults or contradict it. Rust cannot
/// declare two traits mutually exclusive, so the rule is enforced where such a type is first
/// added: [`SubscriberExt::with`] cannot tell which role is meant and does not compile.
///
/// An observer has no [`Layer::on_layer`] step, so a replacement value is ready to use as soon
/// as it exists. That is what lets [`reload`](crate::reload) replace one freely.
///
/// [`register_callsite`]: Layer::register_callsite
/// [`enabled`]: Layer::enabled
/// [`event_enabled`]: Layer::event_enabled
/// [`SubscriberExt::with`]: super::SubscriberExt::with
#[cfg_attr(docsrs, doc(notable_trait))]
pub trait Observer<S>: AsAny
where
  S: Subscriber,
  Self: 'static,
{
  /// Performs late initialization when the subscriber this observer is part of becomes a
  /// [`Dispatch`].
  ///
  /// See [`Layer::on_register_dispatch`] for how to keep a reference to the dispatch without a
  /// reference cycle.
  ///
  /// # Errors
  ///
  /// Returns an error if the observer cannot record that it has been attached to a dispatch.
  fn on_register_dispatch(&self, _subscriber: &Dispatch) -> SubscriberResult<()> {
    Ok(())
  }

  /// Notifies this observer that a new span was constructed with the given `Attributes` and
  /// `Id`.
  ///
  /// # Errors
  ///
  /// Returns an error if the observer cannot process the new-span notification.
  fn on_new_span(&self, _attrs: &span::Attributes<'_>, _id: span::Id, _ctx: Context<'_, S>) -> SubscriberResult<()> {
    Ok(())
  }

  /// Notifies this observer that a span with the given `Id` recorded the given `values`.
  ///
  /// # Errors
  ///
  /// Returns an error if the observer cannot process the span-record notification.
  fn on_record(&self, _span: span::Id, _values: &span::Record<'_>, _ctx: Context<'_, S>) -> SubscriberResult<()> {
    Ok(())
  }

  /// Notifies this observer that a span with the ID `span` recorded that it follows from the
  /// span with the ID `follows`.
  ///
  /// # Errors
  ///
  /// Returns an error if the observer cannot process the follows-from notification.
  fn on_follows_from(&self, _span: span::Id, _follows: span::Id, _ctx: Context<'_, S>) -> SubscriberResult<()> {
    Ok(())
  }

  /// Notifies this observer that an event has occurred.
  ///
  /// # Errors
  ///
  /// Returns an error if the observer cannot process the event notification.
  fn on_event(&self, _event: &Event<'_>, _ctx: Context<'_, S>) -> SubscriberResult<()> {
    Ok(())
  }

  /// Notifies this observer that a span with the given ID was entered.
  ///
  /// # Errors
  ///
  /// Returns an error if the observer cannot process the span-enter notification.
  fn on_enter(&self, _id: span::Id, _ctx: Context<'_, S>) -> SubscriberResult<()> {
    Ok(())
  }

  /// Notifies this observer that the span with the given ID was exited.
  ///
  /// # Errors
  ///
  /// Returns an error if the observer cannot process the span-exit notification.
  fn on_exit(&self, _id: span::Id, _ctx: Context<'_, S>) -> SubscriberResult<()> {
    Ok(())
  }

  /// Notifies this observer that the span with the given ID has been closed.
  ///
  /// # Errors
  ///
  /// Returns an error if the observer cannot process the span-close notification.
  fn on_close(&self, _id: span::Id, _ctx: Context<'_, S>) -> SubscriberResult<()> {
    Ok(())
  }

  /// Notifies this observer that a span ID has been cloned, and that the subscriber returned a
  /// different ID.
  ///
  /// # Errors
  ///
  /// Returns an error if the observer cannot process the span-ID change notification.
  fn on_id_change(&self, _old: span::Id, _new: span::Id, _ctx: Context<'_, S>) -> SubscriberResult<()> {
    Ok(())
  }

  /// Composes this observer around the given [`Layer`] or `Observer`, returning a [`Layered`]
  /// struct implementing [`Layer`].
  ///
  /// This is [`Layer::and_then`] for an observer.
  fn and_then<L, Role>(self, layer: L) -> Layered<L::Layer, ObserverLayer<Self, S>, S>
  where
    L: IntoLayer<S, Role>,
    Self: Sized,
  {
    ObserverLayer::new(self).and_then(layer)
  }

  /// Composes this observer with the given [`Subscriber`], returning a [`Layered`] struct that
  /// implements [`Subscriber`].
  ///
  /// This is [`Layer::with_subscriber`] for an observer. [`SubscriberExt::with`] is the more
  /// usual way to write it.
  ///
  /// [`SubscriberExt::with`]: super::SubscriberExt::with
  fn with_subscriber(self, inner: S) -> Layered<ObserverLayer<Self, S>, S>
  where
    Self: Sized,
  {
    ObserverLayer::new(self).with_subscriber(inner)
  }

  /// Combines this observer with a [`Filter`], returning a [`Filtered`] layer.
  ///
  /// The [`Filter`] controls which spans and events this observer sees. See [the documentation
  /// on per-layer filtering][plf] for details.
  ///
  /// [`Filtered`]: crate::filter::Filtered
  /// [plf]: crate::layer#per-layer-filtering
  #[cfg(all(feature = "registry", feature = "std"))]
  #[cfg_attr(docsrs, doc(cfg(all(feature = "registry", feature = "std"))))]
  fn with_filter<F>(self, filter: F) -> filter::Filtered<ObserverLayer<Self, S>, F, S>
  where
    Self: Sized,
    F: Filter<S>,
  {
    filter::Filtered::new(ObserverLayer::new(self), filter)
  }

  /// Erases the type of this observer, returning a [`Box`]ed `dyn Layer` trait object.
  ///
  /// This is [`Layer::boxed`] for an observer.
  #[cfg(any(feature = "alloc", feature = "std"))]
  #[cfg_attr(docsrs, doc(cfg(any(feature = "alloc", feature = "std"))))]
  fn boxed(self) -> Box<dyn Layer<S> + Send + Sync + 'static>
  where
    Self: Sized + Send + Sync,
    S: 'static,
  {
    Box::new(ObserverLayer::new(self))
  }

  #[doc(hidden)]
  fn downcast_ref_by_id(&self, id: TypeId) -> Option<&dyn Any> {
    let this = self.as_any();
    (this.type_id() == id).then_some(this)
  }
}

/// The [`Layer`] built from an [`Observer`].
///
/// This is the only `Layer` an observer can become. It forwards every notification and leaves
/// the filtering methods at the defaults of the [`Layer`] trait, so it enables everything.
/// [`SubscriberExt::with`] and [`Layer::and_then`] build it for an observer; code that needs a
/// `Layer` from an observer directly can call [`ObserverLayer::new`].
///
/// [`SubscriberExt::with`]: super::SubscriberExt::with
pub struct ObserverLayer<O, S> {
  /// The observer that receives the notifications.
  observer:    O,
  /// Connects this layer to the subscriber type it wraps.
  _subscriber: PhantomData<fn(S)>,
}

/// A value that [`SubscriberExt::with`] and [`Layer::and_then`] accept.
///
/// This is implemented for every [`Layer`], for every [`Observer`], and for an `Option`, `Vec` or
/// `Box` of observers. The `Role` parameter is inferred from which of those the value is. See
/// the [`role`](super::role) module.
///
/// A [`Layer`] joins the subscriber as it is. An [`Observer`] is wrapped in an
/// [`ObserverLayer`]. Containers of observers are converted element by element, so an absent
/// optional observer behaves like any other absent optional layer.
///
/// [`SubscriberExt::with`]: super::SubscriberExt::with
#[diagnostic::on_unimplemented(
  message = "`{Self}` cannot be added to a subscriber of type `{S}`",
  label = "this type implements neither `Layer` nor `Observer` for that subscriber",
  note = "implement `Observer` for a type that only records spans and events, or `Layer` for a type that also filters them"
)]
pub trait IntoLayer<S, Role>
where
  S: Subscriber,
{
  /// The layer this value becomes.
  type Layer: Layer<S>;

  /// Converts this value into the layer that joins the subscriber.
  fn into_layer(self) -> Self::Layer;
}

/// One [`Observer`], or an `Option`, `Vec` or `Box` of them.
///
/// The `Shape` parameter is inferred. See the [`role`](super::role) module.
pub trait Observers<S, Shape>
where
  S: Subscriber,
{
  /// The layer these observers become.
  type Layer: Layer<S>;

  /// Wraps every observer in an [`ObserverLayer`], keeping the container around them.
  fn into_observer_layer(self) -> Self::Layer;
}

// === impl ObserverLayer ===

impl<O, S> ObserverLayer<O, S>
where
  O: Observer<S>,
  S: Subscriber,
{
  /// Returns the layer that forwards every notification to `observer`.
  pub const fn new(observer: O) -> Self {
    Self {
      observer,
      _subscriber: PhantomData,
    }
  }
}

impl<O, S> ObserverLayer<O, S> {
  /// Borrows the observer.
  pub const fn observer(&self) -> &O {
    &self.observer
  }

  /// Mutably borrows the observer.
  ///
  /// This is primarily for use with [`reload::Handle::modify`](crate::reload::Handle::modify).
  pub const fn observer_mut(&mut self) -> &mut O {
    &mut self.observer
  }

  /// Returns the observer.
  pub fn into_observer(self) -> O {
    self.observer
  }
}

impl<O, S> Layer<S> for ObserverLayer<O, S>
where
  O: Observer<S>,
  S: Subscriber,
{
  #[inline]
  fn on_register_dispatch(&self, subscriber: &Dispatch) -> SubscriberResult<()> {
    self.observer.on_register_dispatch(subscriber)
  }

  #[inline]
  fn on_new_span(&self, attrs: &span::Attributes<'_>, id: span::Id, ctx: Context<'_, S>) -> SubscriberResult<()> {
    self.observer.on_new_span(attrs, id, ctx)
  }

  #[inline]
  fn on_record(&self, span: span::Id, values: &span::Record<'_>, ctx: Context<'_, S>) -> SubscriberResult<()> {
    self.observer.on_record(span, values, ctx)
  }

  #[inline]
  fn on_follows_from(&self, span: span::Id, follows: span::Id, ctx: Context<'_, S>) -> SubscriberResult<()> {
    self.observer.on_follows_from(span, follows, ctx)
  }

  #[inline]
  fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) -> SubscriberResult<()> {
    self.observer.on_event(event, ctx)
  }

  #[inline]
  fn on_enter(&self, id: span::Id, ctx: Context<'_, S>) -> SubscriberResult<()> {
    self.observer.on_enter(id, ctx)
  }

  #[inline]
  fn on_exit(&self, id: span::Id, ctx: Context<'_, S>) -> SubscriberResult<()> {
    self.observer.on_exit(id, ctx)
  }

  #[inline]
  fn on_close(&self, id: span::Id, ctx: Context<'_, S>) -> SubscriberResult<()> {
    self.observer.on_close(id, ctx)
  }

  #[inline]
  fn on_id_change(&self, old: span::Id, new: span::Id, ctx: Context<'_, S>) -> SubscriberResult<()> {
    self.observer.on_id_change(old, new, ctx)
  }

  #[doc(hidden)]
  #[inline]
  fn downcast_ref_by_id(&self, id: TypeId) -> Option<&dyn Any> {
    if id == TypeId::of::<Self>() {
      return Some(self);
    }
    self.observer.downcast_ref_by_id(id)
  }
}

impl<O: Clone, S> Clone for ObserverLayer<O, S> {
  fn clone(&self) -> Self {
    Self {
      observer:    self.observer.clone(),
      _subscriber: PhantomData,
    }
  }
}

impl<O: fmt::Debug, S> fmt::Debug for ObserverLayer<O, S> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("ObserverLayer").field("observer", &self.observer).finish()
  }
}

// === impl IntoLayer ===

impl<S, L> IntoLayer<S, AsLayer> for L
where
  S: Subscriber,
  L: Layer<S>,
{
  type Layer = L;

  #[inline]
  fn into_layer(self) -> L {
    self
  }
}

impl<S, T, Shape> IntoLayer<S, AsObserver<Shape>> for T
where
  S: Subscriber,
  T: Observers<S, Shape>,
{
  type Layer = T::Layer;

  #[inline]
  fn into_layer(self) -> T::Layer {
    self.into_observer_layer()
  }
}

// === impl Observers ===

impl<S, O> Observers<S, One> for O
where
  S: Subscriber,
  O: Observer<S>,
{
  type Layer = ObserverLayer<O, S>;

  #[inline]
  fn into_observer_layer(self) -> ObserverLayer<O, S> {
    ObserverLayer::new(self)
  }
}

impl<S, T, Shape> Observers<S, Each<Shape>> for Option<T>
where
  S: Subscriber,
  T: Observers<S, Shape>,
{
  type Layer = Option<T::Layer>;

  #[inline]
  fn into_observer_layer(self) -> Option<T::Layer> {
    self.map(Observers::into_observer_layer)
  }
}

feature! {
    #![any(feature = "alloc", feature = "std")]

    impl<S, T, Shape> Observers<S, Each<Shape>> for Vec<T>
    where
        S: Subscriber,
        T: Observers<S, Shape>,
    {
        type Layer = Vec<T::Layer>;

        fn into_observer_layer(self) -> Vec<T::Layer> {
            self.into_iter().map(Observers::into_observer_layer).collect()
        }
    }

    impl<S, T, Shape> Observers<S, Each<Shape>> for Box<T>
    where
        S: Subscriber,
        T: Observers<S, Shape>,
    {
        type Layer = Box<T::Layer>;

        fn into_observer_layer(self) -> Box<T::Layer> {
            Box::new((*self).into_observer_layer())
        }
    }
}
