//! Extension traits and other utilities to make working with subscribers more
//! ergonomic.

use core::convert::Infallible;
use core::error::Error;
use core::fmt;

use tracing_core::dispatcher;
use tracing_core::dispatcher::SetGlobalDefaultError;
use tracing_core::dispatcher::TryIntoDispatch;
use tracing_core::subscriber::SubscriberError;
#[cfg(feature = "tracing-log")]
use tracing_log::AsLog as _;
#[cfg(feature = "tracing-log")]
use tracing_log::log_tracer::SetLoggerError;

/// Extension trait adding utility methods for subscriber initialization.
///
/// This trait provides extension methods to make configuring and setting a
/// [default subscriber] more ergonomic. It is automatically implemented for all
/// types that can be converted into a [trace dispatcher] through
/// [`TryIntoDispatch`]. Every `Subscriber` implements that conversion, so all
/// `Subscriber` implementations implement this extension trait as well. Types
/// which can be converted into `Subscriber`s, such as builders that construct a
/// `Subscriber`, may implement [`TryIntoDispatch`], and will also receive an
/// implementation of this trait.
///
/// [default subscriber]: https://docs.rs/tracing/0.1.21/tracing/dispatcher/index.html#setting-the-default-subscriber
/// [trace dispatcher]: https://docs.rs/tracing/0.1.21/tracing/dispatcher/index.html
pub trait SubscriberInitExt: Sized + TryIntoDispatch<Error: Into<TryInitError>> {
  /// Sets `self` as the [default subscriber] in the current scope, returning a
  /// guard that will unset it when dropped.
  ///
  /// If the "tracing-log" feature flag is enabled, this will also initialize
  /// a [`log`] compatibility layer. This allows the subscriber to consume
  /// `log::Record`s as though they were `tracing` `Event`s.
  ///
  /// # Errors
  ///
  /// Returns the error of converting `self` into a dispatcher: for a subscriber,
  /// the error it returned when it could not be registered. The current default
  /// is then unchanged.
  ///
  /// [default subscriber]: https://docs.rs/tracing/0.1.21/tracing/dispatcher/index.html#setting-the-default-subscriber
  /// [`log`]: https://crates.io/log
  #[cfg(feature = "std")]
  #[cfg_attr(docsrs, doc(cfg(feature = "std")))]
  fn set_default(self) -> Result<dispatcher::DefaultGuard, Self::Error> {
    let dispatch = self.try_into_dispatch()?;

    #[cfg(feature = "tracing-log")]
    match tracing_log::LogTracer::init() {
      Ok(()) | Err(_) => {}
    }

    Ok(dispatcher::set_default(&dispatch))
  }

  /// Attempts to set `self` as the [global default subscriber] in the current
  /// scope, returning an error if one is already set.
  ///
  /// If the "tracing-log" feature flag is enabled, this will also attempt to
  /// initialize a [`log`] compatibility layer. This allows the subscriber to
  /// consume `log::Record`s as though they were `tracing` `Event`s.
  ///
  /// # Errors
  ///
  /// Returns [`TryInitError::Register`] if `self` is a subscriber that cannot be
  /// registered as a dispatcher. Nothing is installed, so a later call with a
  /// working subscriber can still succeed.
  ///
  /// Returns [`TryInitError::AlreadySet`] if a global default subscriber has
  /// already been set.
  ///
  /// Returns [`TryInitError::SetLogger`] if a `log` logger has already been set
  /// (when the "tracing-log" feature is enabled).
  ///
  /// [global default subscriber]: https://docs.rs/tracing/0.1.21/tracing/dispatcher/index.html#setting-the-default-subscriber
  /// [`log`]: https://crates.io/log
  fn try_init(self) -> Result<(), TryInitError> {
    let dispatch = self.try_into_dispatch().map_err(Into::into)?;
    dispatcher::set_global_default(dispatch)?;

    // Since we are setting the global default subscriber, we can
    // opportunistically go ahead and set its global max level hint as
    // the max level for the `log` crate as well. This should make
    // skipping `log` diagnostics much faster.
    #[cfg(feature = "tracing-log")]
    tracing_log::LogTracer::builder()
      // Note that we must call this *after* setting the global default
      // subscriber, so that we get its max level hint.
      .with_max_level(tracing_core::LevelFilter::current().as_log())
      .init()?;

    Ok(())
  }
}

impl<T> SubscriberInitExt for T where T: TryIntoDispatch<Error: Into<TryInitError>> {}

/// Error returned by [`try_init`](SubscriberInitExt::try_init) if a global default subscriber could
/// not be initialized.
#[derive(Debug)]
pub enum TryInitError {
  /// The subscriber could not be registered as a dispatcher, so nothing was installed.
  Register(SubscriberError),
  /// A global default subscriber was already installed.
  AlreadySet(SetGlobalDefaultError),
  /// The `log` compatibility layer could not be installed.
  #[cfg(feature = "tracing-log")]
  #[cfg_attr(docsrs, doc(cfg(feature = "tracing-log")))]
  SetLogger(SetLoggerError),
}

impl fmt::Display for TryInitError {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match *self {
      Self::Register(ref error) => write!(f, "the subscriber could not be registered as a dispatcher: {error}"),
      Self::AlreadySet(ref error) => fmt::Display::fmt(error, f),
      #[cfg(feature = "tracing-log")]
      Self::SetLogger(ref error) => fmt::Display::fmt(error, f),
    }
  }
}

impl Error for TryInitError {
  fn source(&self) -> Option<&(dyn Error + 'static)> {
    match *self {
      Self::Register(ref error) => Some(error),
      Self::AlreadySet(_) => None,
      #[cfg(feature = "tracing-log")]
      Self::SetLogger(_) => None,
    }
  }
}

impl From<SubscriberError> for TryInitError {
  fn from(error: SubscriberError) -> Self {
    Self::Register(error)
  }
}

impl From<Infallible> for TryInitError {
  fn from(never: Infallible) -> Self {
    match never {}
  }
}

impl From<SetGlobalDefaultError> for TryInitError {
  fn from(error: SetGlobalDefaultError) -> Self {
    Self::AlreadySet(error)
  }
}

#[cfg(feature = "tracing-log")]
impl From<SetLoggerError> for TryInitError {
  fn from(error: SetLoggerError) -> Self {
    Self::SetLogger(error)
  }
}
