//! An adapter for converting [`log`] records into `tracing` `Event`s.
//!
//! This module provides the [`LogTracer`] type which implements `log`'s [logger
//! interface] by recording log records as `tracing` `Event`s. This is intended for
//! use in conjunction with a `tracing` `Subscriber` to consume events from
//! dependencies that emit [`log`] records within a trace context.
//!
//! # Usage
//!
//! To create and initialize a `LogTracer` with the default configurations, use:
//!
//! * [`init`] if you want to convert all logs, regardless of log level, allowing the tracing
//!   `Subscriber` to perform any filtering
//! * [`init_with_filter`] to convert all logs up to a specified log level
//!
//! In addition, a [builder] is available for cases where more advanced
//! configuration is required. In particular, the builder can be used to [ignore
//! log records][ignore] emitted by particular crates. This is useful in cases
//! such as when a crate emits both `tracing` diagnostics _and_ log records by
//! default.
//!
//! [logger interface]: log::Log
//! [`init`]: LogTracer.html#method.init
//! [`init_with_filter`]: LogTracer.html#method.init_with_filter
//! [builder]: LogTracer::builder()
//! [ignore]: Builder::ignore_crate()
pub use log::SetLoggerError;
#[cfg(test)]
use parking_lot::Mutex;
use tracing_core::dispatcher;
use tracing_core::dispatcher::Operation;

use crate::AsTrace as _;
#[cfg(all(feature = "interest-cache", feature = "std"))]
/// Per-thread interest cache for log metadata filtering.
mod interest_cache;

#[cfg(all(feature = "interest-cache", feature = "std"))]
#[cfg_attr(docsrs, doc(cfg(all(feature = "interest-cache", feature = "std"))))]
pub use self::interest_cache::InterestCacheConfig;

/// A simple "logger" that converts all log records into `tracing` `Event`s.
#[derive(Debug)]
pub struct LogTracer {
  /// Log targets that should not be forwarded into `tracing`.
  ignore_crates: Box<[String]>,
}

/// Configures a new `LogTracer`.
#[derive(Debug)]
pub struct Builder {
  /// Log targets that should not be forwarded into `tracing`.
  ignore_crates:         Vec<String>,
  /// Maximum `log` level forwarded by this logger.
  filter:                log::LevelFilter,
  #[cfg(all(feature = "interest-cache", feature = "std"))]
  /// Interest-cache configuration applied during initialization.
  interest_cache_config: Option<InterestCacheConfig>,
}

// ===== impl LogTracer =====

impl LogTracer {
  /// Returns a builder that allows customizing a `LogTracer` and setting it
  /// the default logger.
  ///
  /// For example:
  /// ```rust
  /// # use std::error::Error;
  /// use log;
  /// use tracing_log::LogTracer;
  ///
  /// # fn main() -> Result<(), Box<dyn Error>> {
  /// LogTracer::builder()
  ///   .ignore_crate("foo") // suppose the `foo` crate is using `tracing`'s log feature
  ///   .with_max_level(log::LevelFilter::Info)
  ///   .init()?;
  ///
  /// // will be available for Subscribers as a tracing Event
  /// log::info!("an example info log");
  /// # Ok(())
  /// # }
  /// ```
  #[must_use]
  pub fn builder() -> Builder {
    Builder::default()
  }

  /// Creates a new `LogTracer` that can then be used as a logger for the `log` crate.
  ///
  /// It is generally simpler to use the [`init`] or [`init_with_filter`] methods
  /// which will create the `LogTracer` and set it as the global logger.
  ///
  /// Logger setup without the initialization methods can be done with:
  ///
  /// ```rust
  /// # use std::error::Error;
  /// use log;
  /// use tracing_log::LogTracer;
  ///
  /// # fn main() -> Result<(), Box<dyn Error>> {
  /// let logger = LogTracer::new();
  /// log::set_boxed_logger(Box::new(logger))?;
  /// log::set_max_level(log::LevelFilter::Trace);
  ///
  /// // will be available for Subscribers as a tracing Event
  /// log::trace!("an example trace log");
  /// # Ok(())
  /// # }
  /// ```
  ///
  /// [`init`]: LogTracer::init()
  /// [`init_with_filter`]: .#method.init_with_filter
  #[allow(
    clippy::single_call_fn,
    reason = "public constructor documents standalone logger construction outside global initialization"
  )]
  #[must_use]
  pub fn new() -> Self {
    Self {
      ignore_crates: Vec::new().into_boxed_slice(),
    }
  }

  /// Sets up `LogTracer` as global logger for the `log` crate,
  /// with the given level as max level filter.
  ///
  /// Setting a global logger can only be done once.
  ///
  /// The [`builder`] function can be used to customize the `LogTracer` before
  /// initializing it.
  ///
  /// # Errors
  ///
  /// Returns the [`SetLoggerError`] reported by `log` if a global logger has
  /// already been installed.
  ///
  /// [`builder`]: LogTracer::builder()
  #[cfg(feature = "std")]
  #[cfg_attr(docsrs, doc(cfg(feature = "std")))]
  pub fn init_with_filter(level: log::LevelFilter) -> Result<(), SetLoggerError> {
    Self::builder().with_max_level(level).init()
  }

  /// Sets a `LogTracer` as the global logger for the `log` crate.
  ///
  /// Setting a global logger can only be done once.
  ///
  /// ```rust
  /// # use std::error::Error;
  /// use log;
  /// use tracing_log::LogTracer;
  ///
  /// # fn main() -> Result<(), Box<dyn Error>> {
  /// LogTracer::init()?;
  ///
  /// // will be available for Subscribers as a tracing Event
  /// log::trace!("an example trace log");
  /// # Ok(())
  /// # }
  /// ```
  ///
  /// This will forward all logs to `tracing` and lets the current `Subscriber`
  /// determine if they are enabled.
  ///
  /// The [`builder`] function can be used to customize the `LogTracer` before
  /// initializing it.
  ///
  /// If you know in advance you want to filter some log levels,
  /// use [`builder`] or [`init_with_filter`] instead.
  ///
  /// # Errors
  ///
  /// Returns the [`SetLoggerError`] reported by `log` if a global logger has
  /// already been installed.
  ///
  /// [`init_with_filter`]: LogTracer::init_with_filter()
  /// [`builder`]: LogTracer::builder()
  #[cfg(feature = "std")]
  #[cfg_attr(docsrs, doc(cfg(feature = "std")))]
  pub fn init() -> Result<(), SetLoggerError> {
    Self::builder().init()
  }
}

impl Default for LogTracer {
  fn default() -> Self {
    Self::new()
  }
}

impl log::Log for LogTracer {
  fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
    // First, check the log record against the current max level enabled by
    // the current `tracing` subscriber.
    if metadata.level().as_trace() > tracing_core::LevelFilter::current() {
      // If the log record's level is above that, disable it.
      return false;
    }

    // Okay, it wasn't disabled by the max level — if we are ignoring certain
    // module paths, ensure that the metadata does not start with one of those
    // paths.
    let target = metadata.target();
    if self.ignore_crates.iter().any(|ignored| target.starts_with(ignored)) {
      return false;
    }

    let check_dispatch = || {
      // Finally, check if the current `tracing` dispatcher cares about this.
      dispatcher::get_default(|dispatch| {
        dispatcher::ok_or_report(Operation::Enabled, dispatch.enabled(&metadata.as_trace())).unwrap_or(false)
      })
    };

    #[cfg(all(feature = "interest-cache", feature = "std"))]
    {
      interest_cache::try_cache(metadata, check_dispatch)
    }

    #[cfg(not(all(feature = "interest-cache", feature = "std")))]
    {
      check_dispatch()
    }
  }

  fn log(&self, record: &log::Record<'_>) {
    if self.enabled(record.metadata()) {
      let _ignored_error = crate::dispatch_record(record).err();
    }
  }

  fn flush(&self) {}
}

// ===== impl Builder =====

impl Builder {
  /// Returns a new `Builder` to construct a [`LogTracer`].
  #[must_use]
  pub fn new() -> Self {
    Self::default()
  }

  /// Sets a global maximum level for `log` records.
  ///
  /// Log records whose level is more verbose than the provided level will be
  /// disabled.
  ///
  /// By default, all `log` records will be enabled.
  #[must_use]
  pub fn with_max_level(self, filter: impl Into<log::LevelFilter>) -> Self {
    let level_filter = filter.into();
    Self {
      filter: level_filter,
      ..self
    }
  }

  /// Configures the `LogTracer` to ignore all log records whose target
  /// starts with the given string.
  ///
  /// This should be used when a crate enables the `tracing/log` feature to
  /// emit log records for tracing events. Otherwise, those events will be
  /// recorded twice.
  #[allow(
    clippy::single_call_fn,
    reason = "public builder method exposes the documented single-crate filtering API"
  )]
  #[must_use]
  pub fn ignore_crate(mut self, name: impl Into<String>) -> Self {
    self.ignore_crates.push(name.into());
    self
  }

  /// Configures the `LogTracer` to ignore all log records whose target
  /// starts with any of the given the given strings.
  ///
  /// This should be used when a crate enables the `tracing/log` feature to
  /// emit log records for tracing events. Otherwise, those events will be
  /// recorded twice.
  #[must_use]
  pub fn ignore_all<I>(self, crates: impl IntoIterator<Item = I>) -> Self
  where
    I: Into<String>,
  {
    crates.into_iter().fold(self, Self::ignore_crate)
  }

  /// Configures the `LogTracer` to either disable or enable the interest cache.
  ///
  /// When enabled, a per-thread LRU cache will be used to cache whenever the logger
  /// is interested in a given [level] + [target] pair for records generated through
  /// the `log` crate.
  ///
  /// When no `trace!` logs are enabled the logger is able to cheaply filter
  /// them out just by comparing their log level to the globally specified
  /// maximum, and immediately reject them. When *any* other `trace!` log is
  /// enabled (even one which doesn't actually exist!) the logger has to run
  /// its full filtering machinery on each and every `trace!` log, which can
  /// potentially be very expensive.
  ///
  /// Enabling this cache is useful in such situations to improve performance.
  ///
  /// You most likely do not want to enabled this if you have registered any dynamic
  /// filters on your logger and you want them to be run every time.
  ///
  /// This is disabled by default.
  ///
  /// [level]: log::Metadata::level
  /// [target]: log::Metadata::target
  #[cfg(all(feature = "interest-cache", feature = "std"))]
  #[cfg_attr(docsrs, doc(cfg(all(feature = "interest-cache", feature = "std"))))]
  #[must_use]
  pub const fn with_interest_cache(mut self, config: InterestCacheConfig) -> Self {
    self.interest_cache_config = Some(config);
    self
  }

  /// Constructs a new `LogTracer` with the provided configuration and sets it
  /// as the default logger.
  ///
  /// Setting a global logger can only be done once.
  ///
  /// # Errors
  ///
  /// Returns the [`SetLoggerError`] reported by `log` if a global logger has
  /// already been installed.
  #[cfg(feature = "std")]
  #[cfg_attr(docsrs, doc(cfg(feature = "std")))]
  pub fn init(self) -> Result<(), SetLoggerError> {
    #[cfg(all(feature = "interest-cache", feature = "std"))]
    interest_cache::configure(self.interest_cache_config);

    let ignore_crates = self.ignore_crates.into_boxed_slice();
    let logger = Box::new(LogTracer {
      ignore_crates,
    });
    log::set_boxed_logger(logger)?;
    log::set_max_level(self.filter);
    Ok(())
  }
}

impl Default for Builder {
  fn default() -> Self {
    Self {
      ignore_crates: Vec::new(),
      filter: log::LevelFilter::max(),
      #[cfg(all(feature = "interest-cache", feature = "std"))]
      interest_cache_config: None,
    }
  }
}

/// Registering a dispatcher rebuilds every callsite and invalidates cached log interest.
/// Keep registration, cache observations, and dispatcher teardown in the same test scope.
#[cfg(test)]
static INTEREST: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
  use std::num::NonZeroU64;
  use std::sync::Arc;

  use log::Log as _;
  use parking_lot::Mutex;
  use tracing_core::subscriber::SubscriberError;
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
    ComparisonLogLevelFilter(#[from] strict_test_support::ComparisonFailure<log::LevelFilter, log::LevelFilter>),
  }

  use strict_test_support::ensure;
  use strict_test_support::ensure_eq;
  use tracing_core::Event;
  use tracing_core::LevelFilter;
  use tracing_core::Metadata;
  use tracing_core::Subscriber;
  use tracing_core::dispatcher;
  use tracing_core::span;
  use tracing_core::span::Attributes;
  use tracing_core::span::Record;
  use tracing_core::subscriber::SubscriberResult;

  use super::INTEREST;
  use super::LogTracer;
  use crate::NormalizeEvent as _;

  /// Events captured by the direct logger tests.
  #[derive(Default)]
  struct CapturedEvents {
    /// Normalized target for every forwarded log event.
    normalized_targets: Mutex<Vec<String>>,
  }

  /// Subscriber that records normalized log metadata.
  struct CapturingSubscriber {
    /// Shared event log.
    captured:  Arc<CapturedEvents>,
    /// Static max-level hint returned to the dispatcher.
    max_level: LevelFilter,
  }

  impl Subscriber for CapturingSubscriber {
    fn enabled(&self, _meta: &Metadata<'_>) -> SubscriberResult<bool> {
      Ok(true)
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
      Some(self.max_level)
    }

    fn new_span(&self, _span: &Attributes<'_>) -> SubscriberResult<span::Id> {
      Ok(span::Id::from_non_zero_u64(NonZeroU64::MIN))
    }

    fn record(&self, _span: span::Id, _values: &Record<'_>) -> SubscriberResult {
      Ok(())
    }

    fn record_follows_from(&self, _span: span::Id, _follows: span::Id) -> SubscriberResult {
      Ok(())
    }

    fn event(&self, event: &Event<'_>) -> SubscriberResult {
      if let Some(normalized) = event.normalized_metadata() {
        self.captured.normalized_targets.lock().push(String::from(normalized.target()));
      }

      Ok(())
    }

    fn enter(&self, _span: span::Id) -> SubscriberResult {
      Ok(())
    }

    fn exit(&self, _span: span::Id) -> SubscriberResult {
      Ok(())
    }
  }

  #[test]
  fn builder_records_level_filter_and_ignored_targets() -> Result<(), TestError> {
    let builder = LogTracer::builder()
      .with_max_level(log::LevelFilter::Info)
      .ignore_crate("ignored")
      .ignore_all(["also_ignored"]);

    ensure_eq(builder.filter, log::LevelFilter::Info, "builder stores max log level").map(drop)?;
    ensure(
      builder.ignore_crates.as_slice() == [String::from("ignored"), String::from("also_ignored")],
      "builder stores ignored target prefixes in order",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn enabled_respects_tracing_max_level_and_ignored_targets() -> Result<(), TestError> {
    let _interest = INTEREST.lock();
    let captured = Arc::new(CapturedEvents::default());
    let subscriber = CapturingSubscriber {
      captured,
      max_level: LevelFilter::INFO,
    };
    let dispatch = dispatcher::Dispatch::new(subscriber)?;
    let logger = LogTracer {
      ignore_crates: vec![String::from("ignored")].into_boxed_slice(),
    };

    dispatcher::with_default(&dispatch, || {
      let accepted_metadata = log::Metadata::builder().level(log::Level::Info).target("accepted").build();
      let too_verbose_metadata = log::Metadata::builder().level(log::Level::Debug).target("accepted").build();
      let ignored_metadata = log::Metadata::builder()
        .level(log::Level::Info)
        .target("ignored::module")
        .build();

      ensure(logger.enabled(&accepted_metadata), "info log is enabled by max level").map(drop)?;
      ensure(!logger.enabled(&too_verbose_metadata), "debug log is rejected by tracing max level").map(drop)?;
      ensure(!logger.enabled(&ignored_metadata), "ignored target prefix rejects log record")
        .map(drop)
        .map_err(TestError::from)
    })
  }

  #[test]
  fn log_forwards_enabled_records_and_filters_disabled_records() -> Result<(), TestError> {
    let _interest = INTEREST.lock();
    let captured = Arc::new(CapturedEvents::default());
    let subscriber = CapturingSubscriber {
      captured:  Arc::clone(&captured),
      max_level: LevelFilter::INFO,
    };
    let dispatch = dispatcher::Dispatch::new(subscriber)?;
    let logger = LogTracer {
      ignore_crates: vec![String::from("ignored")].into_boxed_slice(),
    };

    dispatcher::with_default(&dispatch, || {
      let accepted_record = log::Record::builder()
        .args(format_args!("accepted"))
        .level(log::Level::Info)
        .target("accepted")
        .build();
      logger.log(&accepted_record);

      let too_verbose_record = log::Record::builder()
        .args(format_args!("too verbose"))
        .level(log::Level::Debug)
        .target("accepted")
        .build();
      logger.log(&too_verbose_record);

      let ignored_record = log::Record::builder()
        .args(format_args!("ignored"))
        .level(log::Level::Info)
        .target("ignored::module")
        .build();
      logger.log(&ignored_record);

      let targets = captured.normalized_targets.lock();
      ensure(
        targets.as_slice() == [String::from("accepted")],
        "only enabled log record is forwarded",
      )
      .map(drop)
      .map_err(TestError::from)
    })
  }
}
