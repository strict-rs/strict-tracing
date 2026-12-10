//! Collects and records trace data.
use core::error;
use core::fmt;

#[cfg(feature = "std")]
#[cfg_attr(docsrs, doc(cfg(feature = "std")))]
pub use tracing_core::dispatcher::DefaultGuard;
pub use tracing_core::dispatcher::SetGlobalDefaultError;
use tracing_core::subscriber::Subscriber as CoreSubscriber;
pub use tracing_core::subscriber::*;

use crate::Dispatch;
use crate::dispatcher;

/// Returned when [`set_global_default`] cannot install a subscriber.
#[derive(Clone, Debug)]
pub enum GlobalDefaultError {
  /// The subscriber could not be registered, so no dispatcher was built from it and the global
  /// default is unchanged.
  Register(SubscriberError),
  /// A global default dispatcher was already installed.
  AlreadySet(SetGlobalDefaultError),
}

impl fmt::Display for GlobalDefaultError {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match *self {
      Self::Register(ref error) => write!(f, "the subscriber could not be registered as a dispatcher: {error}"),
      Self::AlreadySet(ref error) => fmt::Display::fmt(error, f),
    }
  }
}

impl error::Error for GlobalDefaultError {
  fn source(&self) -> Option<&(dyn error::Error + 'static)> {
    match *self {
      Self::Register(ref error) => Some(error),
      Self::AlreadySet(_) => None,
    }
  }
}

impl From<SubscriberError> for GlobalDefaultError {
  fn from(error: SubscriberError) -> Self {
    Self::Register(error)
  }
}

impl From<SetGlobalDefaultError> for GlobalDefaultError {
  fn from(error: SetGlobalDefaultError) -> Self {
    Self::AlreadySet(error)
  }
}

/// Sets this [`Subscriber`] as the default for the current thread for the
/// duration of a closure.
///
/// The default subscriber is used when creating a new [`Span`] or
/// [`Event`].
///
/// # Errors
///
/// Returns the subscriber's error if it cannot be registered as a dispatcher.
/// The closure is then not called and the current default is unchanged.
///
/// [`Span`]: super::span::Span
/// [`Subscriber`]: super::subscriber::Subscriber
/// [`Event`]: super::event::Event
#[cfg(feature = "std")]
#[cfg_attr(docsrs, doc(cfg(feature = "std")))]
pub fn with_default<T, S>(subscriber: S, f: impl FnOnce() -> T) -> Result<T, SubscriberError>
where
  S: CoreSubscriber + Send + Sync + 'static,
{
  let dispatch = Dispatch::new(subscriber)?;
  Ok(dispatcher::with_default(&dispatch, f))
}

/// Sets this subscriber as the global default for the duration of the entire program.
/// Will be used as a fallback if no thread-local subscriber has been set in a thread (using
/// `with_default`.)
///
/// Can only be set once; subsequent attempts to set the global default will fail.
/// Returns whether the initialization was successful.
///
/// Note: Libraries should *NOT* call `set_global_default()`! That will cause conflicts when
/// executables try to set them later.
///
/// # Errors
///
/// Returns [`GlobalDefaultError::Register`] if the subscriber cannot be registered as a
/// dispatcher. Nothing is installed, so a later call with a working subscriber can still
/// succeed.
///
/// Returns [`GlobalDefaultError::AlreadySet`] if another global default subscriber has
/// already been installed.
///
/// [`Subscriber`]: super::subscriber::Subscriber
/// [`Event`]: super::event::Event
pub fn set_global_default<S>(subscriber: S) -> Result<(), GlobalDefaultError>
where
  S: CoreSubscriber + Send + Sync + 'static,
{
  let dispatch = Dispatch::new(subscriber)?;
  dispatcher::set_global_default(dispatch)?;
  Ok(())
}

/// Sets the [`Subscriber`] as the default for the current thread for the
/// duration of the lifetime of the returned [`DefaultGuard`].
///
/// The default subscriber is used when creating a new [`Span`] or [`Event`].
///
/// # Errors
///
/// Returns the subscriber's error if it cannot be registered as a dispatcher.
/// The current default is then unchanged.
///
/// [`Span`]: super::span::Span
/// [`Subscriber`]: super::subscriber::Subscriber
/// [`Event`]: super::event::Event
/// [`DefaultGuard`]: super::dispatcher::DefaultGuard
#[cfg(feature = "std")]
#[cfg_attr(docsrs, doc(cfg(feature = "std")))]
pub fn set_default<S>(subscriber: S) -> Result<DefaultGuard, SubscriberError>
where
  S: CoreSubscriber + Send + Sync + 'static,
{
  let dispatch = Dispatch::new(subscriber)?;
  Ok(dispatcher::set_default(&dispatch))
}
