//! Event macro integration coverage.

#![cfg(feature = "std")]

#[cfg(test)]
mod tests {
  // These tests require the thread-local scoped dispatcher, which only works when
  // we have a standard library. The behaviour being tested should be the same
  // with the standard lib disabled.
  //
  // The alternative would be for each of these tests to be defined in a separate
  // file, which is :(
  use std::cell::Cell;
  use std::convert::identity;
  use std::num::NonZeroI32;
  use std::num::Wrapping;
  use std::path::PathBuf;

  use strict_test_support::ResultFailure;
  use strict_test_support::ensure_eq;
  use strict_test_support::ensure_ok;
  use tracing::Level;
  use tracing::debug;
  use tracing::error;
  use tracing::field::debug as debug_value;
  use tracing::field::debug;
  use tracing::field::display;
  use tracing::info;
  use tracing::level_filters::STATIC_MAX_LEVEL;
  use tracing::subscriber::with_default;
  use tracing::trace;
  use tracing_core::subscriber::SubscriberError;
  /// Native failures from these behavioral checks.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// The subscriber could not be registered as a dispatcher.
    #[error(transparent)]
    Registration(#[from] SubscriberError),
    /// The mock expectations were not met.
    #[error(transparent)]
    Finished(#[from] ResultFailure<SubscriberError>),
    /// Retain the actual and expected number of path expressions evaluated.
    #[error(transparent)]
    Evaluations(#[from] strict_test_support::ComparisonFailure<usize, usize>),
  }
  use tracing_mock::*;

  macro_rules! event_without_message {
    ($name:ident : $e:expr) => {
      #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
      #[test]
      fn $name() -> Result<(), TestError> {
        let (subscriber, handle) = subscriber::mock()
          .expect_when(STATIC_MAX_LEVEL.enables(Level::INFO), |builder| {
            builder.event(
              expect::event().with_fields(
                expect::field("answer")
                  .with_value(&42)
                  .and(expect::field("to_question").with_value(&"life, the universe, and everything"))
                  .only(),
              ),
            )
          })
          .only()
          .run_with_handle();

        with_default(subscriber, || {
          info!(answer = $e, to_question = "life, the universe, and everything");
        })?;

        ensure_ok(handle.finished(), "mock expectations should finish")?;
        Ok(())
      }
    };
  }

  event_without_message! {event_without_message: 42}
  event_without_message! {wrapping_event_without_message: Wrapping(42)}
  event_without_message! {
      nonzeroi32_event_without_message:
      NonZeroI32::new(42).unwrap_or(NonZeroI32::MIN)
  }
  // needs API breakage
  // event_without_message!{nonzerou128_event_without_message:
  // std::num::NonZeroU128::new(42).unwrap_or(std::num::NonZeroU128::MIN)}

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn event_with_message() -> Result<(), TestError> {
    let (subscriber, handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::DEBUG), |builder| {
        builder.event(expect::event().with_fields(
          expect::field("message").with_value(&debug_value(format_args!("hello from my tracing::event! yak shaved = {:?}", true))),
        ))
      })
      .only()
      .run_with_handle();

    with_default(subscriber, || {
      debug!("hello from my tracing::event! yak shaved = {:?}", true);
    })?;

    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn event_borrows_temporary_paths_through_dispatch() -> Result<(), TestError> {
    let enabled = STATIC_MAX_LEVEL.enables(Level::INFO);
    let (subscriber, handle) = subscriber::mock()
      .expect_when(enabled, |builder| {
        builder.event(
          expect::event().with_fields(
            expect::field("path")
              .with_value(&display("input"))
              .and(expect::msg(format_args!("reading input")))
              .only(),
          ),
        )
      })
      .only()
      .run_with_handle();
    let calls = Cell::new(0_usize);
    let path = || {
      calls.set(calls.get().saturating_add(1));
      PathBuf::from("input")
    };
    with_default(subscriber, || {
      info!(path = %path().display(), "reading {}", path().display());
    })?;
    ensure_ok(handle.finished(), "both borrowed path displays reach the subscriber")?;
    ensure_eq(
      calls.get(),
      if enabled { 2 } else { 0 },
      "each path evaluates once for an enabled event",
    )
    .map(drop)
    .map_err(TestError::from)
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn message_without_delims() -> Result<(), TestError> {
    let (subscriber, handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::DEBUG), |builder| {
        builder.event(
          expect::event().with_fields(
            expect::field("answer")
              .with_value(&42)
              .and(expect::field("question").with_value(&"life, the universe, and everything"))
              .and(expect::msg(format_args!("hello from my event! tricky? {:?}!", true)))
              .only(),
          ),
        )
      })
      .only()
      .run_with_handle();

    with_default(subscriber, || {
      let question = "life, the universe, and everything";
      debug!(answer = 42, question, "hello from {where}! tricky? {:?}!", true, where = "my event");
    })?;

    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn string_message_without_delims() -> Result<(), TestError> {
    let (subscriber, handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::DEBUG), |builder| {
        builder.event(
          expect::event().with_fields(
            expect::field("answer")
              .with_value(&42)
              .and(expect::field("question").with_value(&"life, the universe, and everything"))
              .and(expect::msg(format_args!("hello from my event")))
              .only(),
          ),
        )
      })
      .only()
      .run_with_handle();

    with_default(subscriber, || {
      let question = "life, the universe, and everything";
      debug!(answer = 42, question, "hello from my event");
    })?;

    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn one_with_everything() -> Result<(), TestError> {
    let (subscriber, handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::ERROR), |builder| {
        builder.event(
          expect::event()
            .with_fields(
              expect::field("message")
                .with_value(&debug_value(format_args!(
                  "{:#x} make me one with{what:.>20}",
                  4_277_009_102_u64,
                  what = "everything"
                )))
                .and(expect::field("foo").with_value(&666))
                .and(expect::field("bar").with_value(&false))
                .and(expect::field("like_a_butterfly").with_value(&42.0))
                .only(),
            )
            .at_level(Level::ERROR)
            .with_target("whatever"),
        )
      })
      .only()
      .run_with_handle();

    with_default(subscriber, || {
      tracing::event!(
          target: "whatever",
          Level::ERROR,
          { foo = 666, bar = false, like_a_butterfly = 42.0 },
           "{:#x} make me one with{what:.>20}", 4_277_009_102_u64, what = "everything"
      );
    })?;

    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn moved_field() -> Result<(), TestError> {
    let (subscriber, handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::INFO), |builder| {
        builder.event(expect::event().with_fields(expect::field("foo").with_value(&display("hello from my event")).only()))
      })
      .only()
      .run_with_handle();
    with_default(subscriber, || {
      let from = "my event";
      tracing::event!(Level::INFO, foo = display(format!("hello from {from}")));
    })?;

    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn dotted_field_name() -> Result<(), TestError> {
    let (subscriber, handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::INFO), |builder| {
        builder.event(
          expect::event().with_fields(
            expect::field("foo.bar")
              .with_value(&true)
              .and(expect::field("foo.baz").with_value(&false))
              .only(),
          ),
        )
      })
      .only()
      .run_with_handle();
    with_default(subscriber, || {
      tracing::event!(Level::INFO, foo.bar = true, foo.baz = false);
    })?;

    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn borrowed_field() -> Result<(), TestError> {
    let (subscriber, handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::INFO), |builder| {
        builder.event(expect::event().with_fields(expect::field("foo").with_value(&display("hello from my event")).only()))
      })
      .only()
      .run_with_handle();
    with_default(subscriber, || {
      let from = "my event";
      let mut message = format!("hello from {from}");
      tracing::event!(Level::INFO, foo = display(&message));
      message.push_str(", which happened!");
    })?;

    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  // If emitting log instrumentation, this gets moved anyway, breaking the test.
  #[cfg(not(feature = "log"))]
  fn move_field_out_of_struct() -> Result<(), TestError> {
    use tracing::field::debug;

    #[derive(Debug)]
    struct Position {
      x: f32,
      y: f32,
    }

    let expected_pos = Position {
      x: 3.234, y: -1.223
    };
    let (subscriber, handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::DEBUG), |builder| {
        builder
          .event(
            expect::event().with_fields(
              expect::field("x")
                .with_value(&debug(3.234))
                .and(expect::field("y").with_value(&debug(-1.223)))
                .only(),
            ),
          )
          .event(expect::event().with_fields(expect::field("position").with_value(&debug(&expected_pos))))
      })
      .only()
      .run_with_handle();

    with_default(subscriber, || {
      let pos = Position {
        x: 3.234, y: -1.223
      };
      debug!(x = debug(pos.x), y = debug(pos.y));
      debug!(target: "app_events", { position = debug(pos) }, "New position");
    })?;
    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn display_shorthand() -> Result<(), TestError> {
    let (subscriber, handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::TRACE), |builder| {
        builder.event(expect::event().with_fields(expect::field("my_field").with_value(&display("hello world")).only()))
      })
      .only()
      .run_with_handle();
    with_default(subscriber, || {
      tracing::event!(Level::TRACE, my_field = %"hello world");
    })?;

    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn debug_shorthand() -> Result<(), TestError> {
    let (subscriber, handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::TRACE), |builder| {
        builder.event(expect::event().with_fields(expect::field("my_field").with_value(&debug("hello world")).only()))
      })
      .only()
      .run_with_handle();
    with_default(subscriber, || {
      tracing::event!(Level::TRACE, my_field = ?"hello world");
    })?;

    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn both_shorthands() -> Result<(), TestError> {
    let (subscriber, handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::TRACE), |builder| {
        builder.event(
          expect::event().with_fields(
            expect::field("display_field")
              .with_value(&display("hello world"))
              .and(expect::field("debug_field").with_value(&debug("hello world")))
              .only(),
          ),
        )
      })
      .only()
      .run_with_handle();
    with_default(subscriber, || {
      tracing::event!(Level::TRACE, display_field = %"hello world", debug_field = ?"hello world");
    })?;

    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  // The event carries `parent: foo.id()`, but `foo` is a TRACE span and the
  // event is itself TRACE; a `max_level_*` cap that disables TRACE compiles both
  // out, so the explicit-parent scenario cannot run. Gate the whole test on
  // TRACE remaining statically enabled.
  #[cfg(not(any(
    feature = "max_level_off",
    feature = "max_level_error",
    feature = "max_level_warn",
    feature = "max_level_info",
    feature = "max_level_debug"
  )))]
  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn explicit_child() -> Result<(), TestError> {
    let (subscriber, handle) = subscriber::mock()
      .new_span(expect::span().named("foo"))
      .event(expect::event().with_ancestry(expect::has_explicit_parent("foo")))
      .only()
      .run_with_handle();

    with_default(subscriber, || {
      let foo = tracing::span!(Level::TRACE, "foo");
      tracing::event!(parent: foo.id(), Level::TRACE, "bar");
    })?;

    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  // `foo` is a TRACE parent span while the five child events span TRACE..ERROR.
  // Under a cap that disables TRACE (but not the higher child levels), `foo` is
  // compiled out, so `foo.id()` is `None` and the surviving events become roots
  // instead of explicit children of `foo` — a shape and subset change. Gate the
  // whole test on TRACE remaining statically enabled.
  #[cfg(not(any(
    feature = "max_level_off",
    feature = "max_level_error",
    feature = "max_level_warn",
    feature = "max_level_info",
    feature = "max_level_debug"
  )))]
  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn explicit_child_at_levels() -> Result<(), TestError> {
    // `warn!` is used only here; keep its import inside this cfg-gated test so a
    // `max_level_*` cap that removes the test does not orphan the import.
    use tracing::warn;

    let (subscriber, handle) = subscriber::mock()
      .new_span(expect::span().named("foo"))
      .event(expect::event().with_ancestry(expect::has_explicit_parent("foo")))
      .event(expect::event().with_ancestry(expect::has_explicit_parent("foo")))
      .event(expect::event().with_ancestry(expect::has_explicit_parent("foo")))
      .event(expect::event().with_ancestry(expect::has_explicit_parent("foo")))
      .event(expect::event().with_ancestry(expect::has_explicit_parent("foo")))
      .only()
      .run_with_handle();

    with_default(subscriber, || {
      let foo = tracing::span!(Level::TRACE, "foo");
      trace!(parent: foo.id(), "a");
      debug!(parent: foo.id(), "b");
      info!(parent: foo.id(), "c");
      warn!(parent: foo.id(), "d");
      error!(parent: foo.id(), "e");
    })?;

    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn option_values() -> Result<(), TestError> {
    let (subscriber, handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::TRACE), |builder| {
        builder.event(
          expect::event().with_fields(
            expect::field("some_str")
              .with_value(&"yes")
              .and(expect::field("some_bool").with_value(&true))
              .and(expect::field("some_u64").with_value(&42_u64))
              .only(),
          ),
        )
      })
      .only()
      .run_with_handle();

    with_default(subscriber, || {
      let some_str = Some("yes");
      let none_str: Option<&'static str> = None;
      let some_bool = Some(true);
      let none_bool: Option<bool> = None;
      let some_u64 = Some(42_u64);
      let none_u64: Option<u64> = None;
      trace!(
        some_str = some_str,
        none_str = none_str,
        some_bool = some_bool,
        none_bool = none_bool,
        some_u64 = some_u64,
        none_u64 = none_u64
      );
    })?;

    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn option_ref_values() -> Result<(), TestError> {
    let (subscriber, handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::TRACE), |builder| {
        builder.event(
          expect::event().with_fields(
            expect::field("some_str")
              .with_value(&"yes")
              .and(expect::field("some_bool").with_value(&true))
              .and(expect::field("some_u64").with_value(&42_u64))
              .only(),
          ),
        )
      })
      .only()
      .run_with_handle();

    with_default(subscriber, || {
      let some_str = Some("yes");
      let none_str: Option<&'static str> = None;
      let some_bool = Some(true);
      let none_bool: Option<bool> = None;
      let some_u64 = Some(42_u64);
      let none_u64: Option<u64> = None;
      trace!(
        some_str = some_str,
        none_str = none_str,
        some_bool = some_bool,
        none_bool = none_bool,
        some_u64 = some_u64,
        none_u64 = none_u64
      );
    })?;

    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn option_ref_mut_values() -> Result<(), TestError> {
    let (subscriber, handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::TRACE), |builder| {
        builder.event(
          expect::event().with_fields(
            expect::field("some_str")
              .with_value(&"yes")
              .and(expect::field("some_bool").with_value(&true))
              .and(expect::field("some_u64").with_value(&42_u64))
              .only(),
          ),
        )
      })
      .only()
      .run_with_handle();

    with_default(subscriber, || {
      let some_str = &mut Some("yes");
      let none_str: &mut Option<&'static str> = &mut None;
      let some_bool = &mut Some(true);
      let none_bool: &mut Option<bool> = &mut None;
      let some_u64 = &mut Some(42_u64);
      let none_u64: &mut Option<u64> = &mut None;
      trace!(
        some_str = some_str,
        none_str = none_str,
        some_bool = some_bool,
        none_bool = none_bool,
        some_u64 = some_u64,
        none_u64 = none_u64
      );
    })?;

    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn string_field() -> Result<(), TestError> {
    let (subscriber, handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::INFO), |builder| {
        builder
          .event(expect::event().with_fields(expect::field("my_string").with_value(&"hello").only()))
          .event(expect::event().with_fields(expect::field("my_string").with_value(&"hello world!").only()))
      })
      .only()
      .run_with_handle();
    with_default(subscriber, || {
      let mut my_string = String::from("hello");

      tracing::event!(Level::INFO, my_string);

      // the string is not moved by using it as a field!
      my_string.push_str(" world!");

      tracing::event!(Level::INFO, my_string);
    })?;

    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  macro_rules! emit_constant_field_name_events {
    () => {{
      const FOO: &str = "foo";
      tracing::event!(
        Level::INFO,
        { identity(FOO) } = "bar",
        { "constant string" } = "also works",
        foo.bar = "baz",
        "quux"
      );
      tracing::event!(
          Level::INFO,
          {
              { identity(FOO) } = "bar",
              { "constant string" } = "also works",
              foo.bar = "baz",
          },
          "quux"
      );
      tracing::info!(
        { identity(FOO) } = "bar",
        { "constant string" } = "also works",
        foo.bar = "baz",
        "quux"
      );
      tracing::info!(
          {
              { identity(FOO) } = "bar",
              { "constant string" } = "also works",
              foo.bar = "baz",
          },
          "quux"
      );
      tracing::event!(
        Level::INFO,
        { identity(FOO) } = "bar",
        { "constant string" } = "also works",
        foo.bar = "baz",
        "{}",
        "quux"
      );
      tracing::event!(
          Level::INFO,
          {
              { identity(FOO) } = "bar",
              { "constant string" } = "also works",
              foo.bar = "baz",
          },
          "{}",
          "quux"
      );
      tracing::info!(
        { identity(FOO) } = "bar",
        { "constant string" } = "also works",
        foo.bar = "baz",
        "{}",
        "quux"
      );
      tracing::info!(
          {
              { identity(FOO) } = "bar",
              { "constant string" } = "also works",
              foo.bar = "baz",
          },
          "{}",
          "quux"
      );
    }};
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn constant_field_name() -> Result<(), TestError> {
    let expect_event = || {
      expect::event().with_fields(
        expect::field("foo")
          .with_value(&"bar")
          .and(expect::field("constant string").with_value(&"also works"))
          .and(expect::field("foo.bar").with_value(&"baz"))
          .and(expect::field("message").with_value(&debug(format_args!("quux"))))
          .only(),
      )
    };
    let (subscriber, handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::INFO), |builder| {
        builder
          .event(expect_event())
          .event(expect_event())
          .event(expect_event())
          .event(expect_event())
          .event(expect_event())
          .event(expect_event())
          .event(expect_event())
          .event(expect_event())
      })
      .only()
      .run_with_handle();

    with_default(subscriber, || {
      emit_constant_field_name_events!();
    })?;

    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn keyword_ident_in_field_name() -> Result<(), TestError> {
    let (subscriber, handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::ERROR), |builder| {
        builder.event(expect::event().with_fields(expect::field("crate").with_value(&"tracing")))
      })
      .only()
      .run_with_handle();

    with_default(subscriber, || error!(crate = "tracing", "message"))?;
    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }

  #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
  #[test]
  fn raw_ident_in_field_name() -> Result<(), TestError> {
    let (subscriber, handle) = subscriber::mock()
      .expect_when(STATIC_MAX_LEVEL.enables(Level::ERROR), |builder| {
        builder.event(expect::event().with_fields(expect::field("this.type").with_value(&"Value")))
      })
      .only()
      .run_with_handle();

    with_default(subscriber, || error!(this.r#type = "Value"))?;
    ensure_ok(handle.finished(), "mock expectations should finish")?;
    Ok(())
  }
}
