use alloc::fmt::Result as FmtResult;
use alloc::string::String;
use alloc::sync::Arc;
use core::fmt::Display;
use core::fmt::Error as FmtError;
use core::fmt::Write as _;

use chrono::ClockError;
use chrono::DateTime;
use chrono::Local;
use chrono::TimeZone;
use chrono::Utc;

use crate::fmt::format::Writer;
use crate::fmt::time::FormatTime;

/// Formats [local time]s and [UTC time]s with `FormatTime` implementations
/// that use the [`chrono` crate].
///
/// [local time]: [`chrono::offset::Local`]
/// [UTC time]: [`chrono::offset::Utc`]
/// [`chrono` crate]: [`chrono`]
///
/// Formats the current [local time] using a [formatter] from the [`chrono`] crate.
///
/// [local time]: chrono::Local::try_now()
/// [formatter]: chrono::format
#[cfg_attr(docsrs, doc(cfg(feature = "chrono")))]
#[derive(Debug, Clone, Eq, PartialEq, Default)]
pub struct ChronoLocal {
  /// The chrono formatter used for each local timestamp.
  format: Arc<ChronoFmtType>,
}

impl ChronoLocal {
  /// Format the time using the [`RFC 3339`] format
  /// (a subset of [`ISO 8601`]).
  ///
  /// [`RFC 3339`]: https://tools.ietf.org/html/rfc3339
  /// [`ISO 8601`]: https://en.wikipedia.org/wiki/ISO_8601
  #[must_use]
  pub fn rfc_3339() -> Self {
    Self {
      format: Arc::new(ChronoFmtType::Rfc3339),
    }
  }

  /// Format the time using the given format string.
  ///
  /// See [`chrono::format::strftime`] for details on the supported syntax.
  #[must_use]
  pub fn new(format_string: String) -> Self {
    Self {
      format: Arc::new(ChronoFmtType::Custom(format_string)),
    }
  }
}

impl FormatTime for ChronoLocal {
  fn format_time(&self, writer: &mut Writer<'_>) -> FmtResult {
    self.format.write_reading(Local::try_now(), writer)
  }
}

/// Formats the current [UTC time] using a [formatter] from the [`chrono`] crate.
///
/// [UTC time]: chrono::Utc::try_now()
/// [formatter]: chrono::format
#[cfg_attr(docsrs, doc(cfg(feature = "chrono")))]
#[derive(Debug, Clone, Eq, PartialEq, Default)]
pub struct ChronoUtc {
  /// The chrono formatter used for each UTC timestamp.
  format: Arc<ChronoFmtType>,
}

impl ChronoUtc {
  /// Format the time using the [`RFC 3339`] format
  /// (a subset of [`ISO 8601`]).
  ///
  /// [`RFC 3339`]: https://tools.ietf.org/html/rfc3339
  /// [`ISO 8601`]: https://en.wikipedia.org/wiki/ISO_8601
  #[must_use]
  pub fn rfc_3339() -> Self {
    Self {
      format: Arc::new(ChronoFmtType::Rfc3339),
    }
  }

  /// Format the time using the given format string.
  ///
  /// See [`chrono::format::strftime`] for details on the supported syntax.
  #[must_use]
  pub fn new(format_string: String) -> Self {
    Self {
      format: Arc::new(ChronoFmtType::Custom(format_string)),
    }
  }
}

impl FormatTime for ChronoUtc {
  fn format_time(&self, writer: &mut Writer<'_>) -> FmtResult {
    self.format.write_reading(Utc::try_now(), writer)
  }
}

/// The RFC 3339 format is used by default but a custom format string
/// can be used. See [`chrono::format::strftime`]for details on
/// the supported syntax.
///
/// [`chrono::format::strftime`]: https://docs.rs/chrono/0.4.9/chrono/format/strftime/index.html
#[derive(Debug, Clone, Eq, PartialEq, Default)]
enum ChronoFmtType {
  /// Format according to the RFC 3339 convention.
  #[default]
  Rfc3339,
  /// Format according to a custom format string.
  Custom(String),
}

impl ChronoFmtType {
  /// Writes one clock reading in this format.
  ///
  /// # Errors
  ///
  /// Returns [`FmtError`] without writing a partial timestamp if the clock reading failed or the
  /// custom format string is invalid, or if the writer rejects the timestamp.
  fn write_reading<Zone>(&self, reading: Result<DateTime<Zone>, ClockError>, writer: &mut Writer<'_>) -> FmtResult
  where
    Zone: TimeZone,
    Zone::Offset: Display,
  {
    let timestamp = reading.map_err(|_error| FmtError)?;
    match *self {
      Self::Rfc3339 => writer.write_str(&timestamp.to_rfc3339()),
      Self::Custom(ref format_string) => write!(writer, "{}", timestamp.format_with_pattern(format_string)),
    }
  }
}

#[cfg(test)]
mod tests {
  use alloc::borrow::ToOwned as _;
  use alloc::boxed::Box;
  use alloc::string::String;
  use core::fmt;

  use chrono::ClockError;
  use chrono::DateTime;
  use chrono::MappedLocalTime;
  use chrono::Utc;
  use strict_test_support::ComparisonFailure;
  use strict_test_support::ensure;
  use strict_test_support::ensure_eq;
  use strict_test_support::ensure_ok;

  use crate::fmt::format::Writer;
  use crate::fmt::time::FormatTime;
  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// A boolean expectation failed.
    #[error(transparent)]
    Condition(#[from] strict_test_support::ConditionFailure),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    ResultFmtError(#[from] strict_test_support::ResultFailure<fmt::Error>),
  }

  use super::ChronoFmtType;
  use super::ChronoLocal;
  use super::ChronoUtc;

  /// Two formatting results, each with the text its writer received.
  type Writes = [(fmt::Result, String); 2];
  /// Complete observed and expected writes when a rejected timestamp was accepted or left text
  /// behind.
  type RejectedWrites = ComparisonFailure<Writes, Writes>;

  /// Checks that both attempts returned a formatting error and left their writers empty.
  fn ensure_rejected(observed: Writes, context: &'static str) -> Result<(), Box<RejectedWrites>> {
    ensure_eq(observed, [(Err(fmt::Error), String::new()), (Err(fmt::Error), String::new())], context).map(drop).map_err(Box::new)
  }

  /// Formats time with `timer` and checks the default output is a valid RFC 3339 timestamp.
  fn ensure_default_rfc3339<T: FormatTime>(timer: &T, write_message: &'static str, rfc_message: &'static str) -> Result<(), TestError> {
    let mut buf = String::new();
    let mut dst: Writer<'_> = Writer::new(&mut buf);
    // e.g. `buf` contains "2023-08-18T19:05:08.662499+00:00"
    ensure_ok(timer.format_time(&mut dst), write_message)?;
    ensure(DateTime::parse_from_rfc3339(&buf).is_ok(), rfc_message)
      .map(drop)
      .map_err(TestError::from)
  }

  /// Formats time with `timer` and checks the output parses under the custom format string.
  fn ensure_custom_format<T: FormatTime>(timer: &T, write_message: &'static str, format_message: &'static str) -> Result<(), TestError> {
    let mut buf = String::new();
    let mut dst: Writer<'_> = Writer::new(&mut buf);
    // e.g. `buf` contains "Wed Aug 23 15:53:23 2023"
    ensure_ok(timer.format_time(&mut dst), write_message)?;
    ensure(
      chrono::NaiveDateTime::parse_from_str(&buf, "%a %b %e %T %Y").is_ok(),
      format_message,
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[test]
  fn test_chrono_format_time_utc_default() -> Result<(), TestError> {
    ensure_default_rfc3339(
      &ChronoUtc::default(),
      "default UTC chrono formatter writes time",
      "default UTC chrono formatter emits RFC3339",
    )
  }

  #[test]
  fn test_chrono_format_time_utc_custom() -> Result<(), TestError> {
    ensure_custom_format(
      &ChronoUtc::new("%a %b %e %T %Y".to_owned()),
      "custom UTC chrono formatter writes time",
      "custom UTC chrono formatter emits configured format",
    )
  }

  #[test]
  fn test_chrono_format_time_local_default() -> Result<(), TestError> {
    ensure_default_rfc3339(
      &ChronoLocal::default(),
      "default local chrono formatter writes time",
      "default local chrono formatter emits RFC3339",
    )
  }

  #[test]
  fn test_chrono_format_time_local_custom() -> Result<(), TestError> {
    ensure_custom_format(
      &ChronoLocal::new("%a %b %e %T %Y".to_owned()),
      "custom local chrono formatter writes time",
      "custom local chrono formatter emits configured format",
    )
  }

  #[test]
  fn failed_clock_reading_returns_an_error_and_writes_nothing() -> Result<(), Box<RejectedWrites>> {
    let rejected = [ChronoFmtType::Rfc3339, ChronoFmtType::Custom("%Y".to_owned())].map(|format| {
      let mut buf = String::new();
      let reading: Result<DateTime<Utc>, ClockError> = Err(ClockError::LocalOffset {
        utc:     DateTime::UNIX_EPOCH,
        offsets: MappedLocalTime::None,
      });
      let outcome = format.write_reading(reading, &mut Writer::new(&mut buf));
      (outcome, buf)
    });
    ensure_rejected(rejected, "an unavailable clock is a formatting error with no partial timestamp")
  }

  #[test]
  fn invalid_custom_format_returns_an_error_and_writes_nothing() -> Result<(), Box<RejectedWrites>> {
    let invalid = "%Y %".to_owned();
    let mut utc = String::new();
    let mut local = String::new();
    let utc_outcome = ChronoUtc::new(invalid.clone()).format_time(&mut Writer::new(&mut utc));
    let local_outcome = ChronoLocal::new(invalid).format_time(&mut Writer::new(&mut local));
    ensure_rejected(
      [(utc_outcome, utc), (local_outcome, local)],
      "an invalid format string is a formatting error with no partial timestamp",
    )
  }
}
