//! Dynamic span directives must remain safe to inspect during thread teardown.
#![cfg(all(feature = "env-filter", feature = "fmt"))]

#[cfg(test)]
mod tests {
  use core::mem;

  use parking_lot::Mutex;
  use strict_test_support::RecordingWriter;
  use strict_test_support::ensure_eq;
  use tracing_log::AsLog as _;
  use tracing_log::AsTrace as _;
  use tracing_subscriber::EnvFilter;
  use tracing_subscriber::filter::ParseError;
  use tracing_subscriber::fmt::writer::MakeWriterExt as _;
  use tracing_subscriber::util::SubscriberInitExt as _;
  use tracing_subscriber::util::TryInitError;
  use tracing_test::teardown;

  /// The level and log origin of a write admitted by the filter.
  type FilteredWrite = (log::Level, bool);

  /// All writes in subscriber order.
  static WRITES: Mutex<Vec<FilteredWrite>> = Mutex::new(Vec::new());

  /// Failures while filtering events outside the lifetime of a span scope.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// A span directive failed to parse.
    #[error(transparent)]
    Directive(#[from] ParseError),
    /// The filter could not be installed globally.
    #[error(transparent)]
    Install(#[from] TryInitError),
    /// The worker failed during setup or teardown.
    #[error(transparent)]
    Thread(#[from] teardown::ThreadFailure),
    /// Retain every admitted route, including any unexpected debug events.
    #[error(transparent)]
    Writes(#[from] strict_test_support::ComparisonFailure<Vec<FilteredWrite>, Vec<FilteredWrite>>),
    /// Retain all filtered output and the expected bytes.
    #[error(transparent)]
    Output(#[from] strict_test_support::ComparisonFailure<Vec<u8>, Vec<u8>>),
  }

  #[test]
  fn event_from_thread_local_destructor() -> Result<(), TestError> {
    const DIRECT: FilteredWrite = (log::Level::Info, false);
    const FORWARDED: FilteredWrite = (log::Level::Info, true);
    let output = RecordingWriter::default();
    let writer = output.clone();
    let observed = (move || writer.clone()).with_filter(|meta| {
      let level = meta.level().as_log();
      let callsite = log::Metadata::builder().level(level).build().as_trace().callsite();
      WRITES.lock().push((level, meta.callsite() == callsite));
      true
    });
    tracing_subscriber::fmt()
      .with_env_filter(EnvFilter::try_new("info,[span]=debug")?)
      .with_writer(observed)
      .without_time()
      .with_ansi(false)
      .with_target(false)
      .with_level(false)
      .finish()
      .try_init()?;

    tracing::info!("before teardown");
    let live = mem::take(&mut *WRITES.lock());
    let forwarded = cfg!(feature = "tracing-log") && live.contains(&FORWARDED);
    let (routes, _) = ensure_eq(
      live,
      if forwarded {
        vec![DIRECT, FORWARDED]
      } else {
        vec![DIRECT]
      },
      "the static directive accepts info from each enabled route",
    )?;
    teardown::run(
      || tracing::debug!("thread started"),
      || {
        tracing::debug!("debug outside of span");
        tracing::info!("thread-local dropped");
      },
    )?;
    ensure_eq(
      mem::take(&mut *WRITES.lock()),
      routes,
      "only the same info routes survive the filter after its thread-local state is gone",
    )
    .map(drop)?;
    let expected = if forwarded {
      b"before teardown\nbefore teardown\nthread-local dropped\nthread-local dropped\n".as_slice()
    } else {
      b"before teardown\nthread-local dropped\n".as_slice()
    };
    ensure_eq(
      output.take_capture().bytes,
      expected.to_vec(),
      "every active route applies the static info directive outside the span",
    )
    .map(drop)
    .map_err(TestError::from)
  }
}
