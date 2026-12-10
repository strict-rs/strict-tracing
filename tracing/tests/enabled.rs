#![cfg(feature = "std")]
//! Enabled macro and level-filter integration coverage.

use tracing::Level;
use tracing::enabled;
use tracing::event_enabled;
use tracing::level_filters::LevelFilter;
use tracing::level_filters::STATIC_MAX_LEVEL;
use tracing::span_enabled;
use tracing::subscriber::set_default;
use tracing_mock::subscriber;

#[cfg(test)]
mod tests {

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
    ComparisonLevelFilter(#[from] strict_test_support::ComparisonFailure<LevelFilter, LevelFilter>),
    /// Preserves the complete native failure and its inputs.
    #[error(transparent)]
    ComparisonBool(#[from] strict_test_support::ComparisonFailure<bool, bool>),
  }

  use strict_test_support::ensure;
  use strict_test_support::ensure_eq;

  use super::*;

  #[allow(
    clippy::single_call_fn,
    reason = "keep the static max-level test oracle split by build profile"
  )]
  const fn expected_static_max_level() -> LevelFilter {
    if !cfg!(debug_assertions) && release_max_level_configured() {
      expected_release_max_level()
    } else {
      expected_debug_max_level()
    }
  }

  #[allow(
    clippy::single_call_fn,
    reason = "name the release feature gate used by the static max-level oracle"
  )]
  const fn release_max_level_configured() -> bool {
    cfg!(feature = "release_max_level_off")
      || cfg!(feature = "release_max_level_error")
      || cfg!(feature = "release_max_level_warn")
      || cfg!(feature = "release_max_level_info")
      || cfg!(feature = "release_max_level_debug")
      || cfg!(feature = "release_max_level_trace")
  }

  #[allow(
    clippy::single_call_fn,
    reason = "keep release static max-level expectations readable"
  )]
  const fn expected_release_max_level() -> LevelFilter {
    if cfg!(feature = "release_max_level_trace") {
      LevelFilter::TRACE
    } else if cfg!(feature = "release_max_level_debug") {
      LevelFilter::DEBUG
    } else if cfg!(feature = "release_max_level_info") {
      LevelFilter::INFO
    } else if cfg!(feature = "release_max_level_warn") {
      LevelFilter::WARN
    } else if cfg!(feature = "release_max_level_error") {
      LevelFilter::ERROR
    } else {
      LevelFilter::OFF
    }
  }

  #[allow(
    clippy::single_call_fn,
    reason = "keep debug static max-level expectations readable"
  )]
  const fn expected_debug_max_level() -> LevelFilter {
    if cfg!(feature = "max_level_trace") {
      LevelFilter::TRACE
    } else if cfg!(feature = "max_level_debug") {
      LevelFilter::DEBUG
    } else if cfg!(feature = "max_level_info") {
      LevelFilter::INFO
    } else if cfg!(feature = "max_level_warn") {
      LevelFilter::WARN
    } else if cfg!(feature = "max_level_error") {
      LevelFilter::ERROR
    } else if cfg!(feature = "max_level_off") {
      LevelFilter::OFF
    } else {
      LevelFilter::TRACE
    }
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn static_max_level_matches_active_feature_set() -> Result<(), TestError> {
    ensure_eq(
      STATIC_MAX_LEVEL,
      expected_static_max_level(),
      "static max level matches active feature set",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn level_and_target() -> Result<(), TestError> {
    let subscriber = subscriber::mock()
      .with_filter(|meta| {
        if meta.target() == "debug_module" {
          meta.level() <= &Level::DEBUG
        } else {
          meta.level() <= &Level::INFO
        }
      })
      .only()
      .run();

    let _guard = set_default(subscriber)?;

    ensure_eq(
      enabled!(target: "debug_module", Level::DEBUG),
      STATIC_MAX_LEVEL.enables(Level::DEBUG),
      "targeted DEBUG enabled status matches static level",
    )
    .map(drop)?;
    ensure_eq(
      enabled!(Level::ERROR),
      STATIC_MAX_LEVEL.enables(Level::ERROR),
      "ERROR enabled status matches static level",
    )
    .map(drop)?;
    ensure(
      !enabled!(Level::DEBUG),
      "untargeted DEBUG remains disabled by the subscriber filter",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn span_and_event() -> Result<(), TestError> {
    let subscriber = subscriber::mock()
      .with_filter(|meta| {
        if meta.target() == "debug_module" {
          meta.level() <= &Level::DEBUG
        } else if meta.is_span() {
          meta.level() <= &Level::TRACE
        } else if meta.is_event() {
          meta.level() <= &Level::DEBUG
        } else {
          meta.level() <= &Level::INFO
        }
      })
      .only()
      .run();

    let _guard = set_default(subscriber)?;

    // Ensure that the `_event` and `_span` alternatives work correctly.
    ensure(
      !event_enabled!(Level::TRACE),
      "TRACE event remains disabled by the subscriber filter",
    )
    .map(drop)?;
    ensure_eq(
      event_enabled!(Level::DEBUG),
      STATIC_MAX_LEVEL.enables(Level::DEBUG),
      "DEBUG event enabled status matches static level",
    )
    .map(drop)?;
    ensure_eq(
      span_enabled!(Level::TRACE),
      STATIC_MAX_LEVEL.enables(Level::TRACE),
      "TRACE span enabled status matches static level",
    )
    .map(drop)?;

    // Target variants.
    ensure_eq(
      span_enabled!(target: "debug_module", Level::DEBUG),
      STATIC_MAX_LEVEL.enables(Level::DEBUG),
      "targeted DEBUG span enabled status matches static level",
    )
    .map(drop)?;
    ensure_eq(
      event_enabled!(target: "debug_module", Level::DEBUG),
      STATIC_MAX_LEVEL.enables(Level::DEBUG),
      "targeted DEBUG event enabled status matches static level",
    )
    .map(drop)
    .map_err(TestError::from)
  }
}
