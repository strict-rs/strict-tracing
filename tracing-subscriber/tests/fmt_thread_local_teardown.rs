//! The global formatter must write events after its thread-local buffer is destroyed.
#![cfg(feature = "fmt")]

#[cfg(test)]
mod tests {
  use core::mem;

  use parking_lot::Mutex;
  use strict_test_support::RecordingWriter;
  use strict_test_support::ensure_eq;
  use tracing_core::Event;
  use tracing_core::Subscriber;
  use tracing_core::subscriber::SubscriberResult;
  use tracing_log::NormalizeEvent as _;
  use tracing_subscriber::layer::Context;
  use tracing_subscriber::layer::Observer;
  use tracing_subscriber::layer::SubscriberExt as _;
  use tracing_subscriber::util::SubscriberInitExt as _;
  use tracing_subscriber::util::TryInitError;
  use tracing_test::teardown;

  /// Whether each event came through the logger and whether it requested an explicit root.
  type Delivery = (bool, bool);

  /// Retain delivery order even when the formatted messages are identical.
  static DELIVERIES: Mutex<Vec<Delivery>> = Mutex::new(Vec::new());

  /// Observe the event before formatting erases its origin and parent.
  #[derive(Debug)]
  struct Routes;

  impl<S: Subscriber> Observer<S> for Routes {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) -> SubscriberResult {
      DELIVERIES.lock().push((event.is_log(), event.is_root()));
      Ok(())
    }
  }

  /// Failures from installing the global formatter or observing its output.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// The global subscriber could not be installed.
    #[error(transparent)]
    Install(#[from] TryInitError),
    /// The worker failed before completing teardown.
    #[error(transparent)]
    Thread(#[from] teardown::ThreadFailure),
    /// Retain the actual route and parent of every event.
    #[error(transparent)]
    Routes(#[from] strict_test_support::ComparisonFailure<Vec<Delivery>, Vec<Delivery>>),
    /// Retain the complete event stream, including any duplicate output.
    #[error(transparent)]
    Output(#[from] strict_test_support::ComparisonFailure<Vec<u8>, Vec<u8>>),
  }

  #[test]
  fn event_from_thread_local_destructor() -> Result<(), TestError> {
    const DIRECT: Delivery = (false, false);
    const FORWARDED: Delivery = (true, false);
    const ROOT: Delivery = (false, true);
    let output = RecordingWriter::default();
    let writer = output.clone();
    tracing_subscriber::fmt()
      .without_time()
      .with_ansi(false)
      .with_target(false)
      .with_level(false)
      .with_writer(move || writer.clone())
      .finish()
      .with(Routes)
      .try_init()?;

    // A live thread establishes which routes must survive teardown. The
    // independent logging fixture checks the choice against its Cargo features.
    tracing::info!("live");
    let live = mem::take(&mut *DELIVERIES.lock());
    let forwarded = cfg!(feature = "tracing-log") && live.contains(&FORWARDED);
    ensure_eq(
      live,
      if forwarded {
        vec![DIRECT, FORWARDED]
      } else {
        vec![DIRECT]
      },
      "contextual delivery starts at the subscriber",
    )
    .map(drop)?;
    teardown::run(
      || tracing::info!("thread started"),
      || {
        tracing::info!("thread-local dropped");
        tracing::info!(parent: None, "explicit root");
      },
    )?;
    let (routes, expected) = if forwarded {
      (
        vec![DIRECT, FORWARDED, DIRECT, FORWARDED, FORWARDED, ROOT],
        b"live\nlive\nthread started\nthread started\nthread-local dropped\nthread-local dropped\nexplicit root\nexplicit root\n"
          .as_slice(),
      )
    } else {
      (
        vec![DIRECT, DIRECT, ROOT],
        b"live\nthread started\nthread-local dropped\nexplicit root\n".as_slice(),
      )
    };
    ensure_eq(
      mem::take(&mut *DELIVERIES.lock()),
      routes,
      "each contextual event precedes its log record, whereas an explicit parent follows it",
    )
    .map(drop)?;
    ensure_eq(
      output.take_capture().bytes,
      expected.to_vec(),
      "each active route writes the initial event and the destructor event exactly once",
    )
    .map(drop)
    .map_err(TestError::from)
  }
}
