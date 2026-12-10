//! Type-level names for the two roles a value can take in a subscriber.
//!
//! [`SubscriberExt::with`] accepts a [`Layer`] or an [`Observer`]. The compiler works out which
//! one a value is from the trait the value implements, and records the answer in the `Role`
//! type parameter of [`IntoLayer`]. The types in this module are those answers. They are never
//! constructed and callers never name them.
//!
//! [`SubscriberExt::with`]: super::SubscriberExt::with
//! [`Layer`]: super::Layer
//! [`Observer`]: super::Observer
//! [`IntoLayer`]: super::IntoLayer

use core::marker::PhantomData;

/// The value is a [`Layer`](super::Layer), and joins the subscriber as it is.
#[derive(Clone, Copy, Debug)]
pub struct AsLayer(());

/// The value is one or more [`Observer`](super::Observer)s arranged as `Shape`, and joins the
/// subscriber wrapped in [`ObserverLayer`](super::ObserverLayer).
#[derive(Clone, Copy, Debug)]
pub struct AsObserver<Shape>(PhantomData<fn(Shape)>);

/// The shape of a single [`Observer`](super::Observer).
#[derive(Clone, Copy, Debug)]
pub struct One(());

/// The shape of an `Option`, `Vec` or `Box` whose contents have the shape `Shape`.
#[derive(Clone, Copy, Debug)]
pub struct Each<Shape>(PhantomData<fn(Shape)>);
