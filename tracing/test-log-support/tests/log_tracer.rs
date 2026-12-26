//! Check the real log bridge against the forwarding mode selected by this workspace.

#[cfg(test)]
mod tests {
  use std::iter;
  use std::mem;
  use std::sync::Arc;

  use parking_lot::Mutex;
  use strict_test_support::ComparisonFailure;
  use strict_test_support::RecordingWriter;
  use strict_test_support::ensure_eq;
  use tracing::Event;
  use tracing::Level;
  use tracing::Subscriber;
  use tracing::subscriber::SubscriberResult;
  use tracing_log::NormalizeEvent as _;
  use tracing_subscriber::EnvFilter;
  use tracing_subscriber::filter::ParseError;
  use tracing_subscriber::layer::Context;
  use tracing_subscriber::layer::Observer;
  use tracing_subscriber::layer::SubscriberExt as _;
  use tracing_subscriber::util::SubscriberInitExt as _;
  use tracing_subscriber::util::TryInitError;
  use tracing_test::teardown;

  /// Event severity, log callsite identity, and explicit root selection.
  type Delivery = (Level, bool, bool);

  /// Record each accepted event before rendering loses its routing information.
  #[derive(Debug, Default, Clone)]
  struct Events(Arc<Mutex<Vec<Delivery>>>);

  impl<S: Subscriber> Observer<S> for Events {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) -> SubscriberResult {
      self.0.lock().push((*event.metadata().level(), event.is_log(), event.is_root()));
      Ok(())
    }
  }

  /// Installation, teardown, and delivery failures retain their native evidence.
  #[derive(Debug, thiserror::Error)]
  enum TestError {
    /// Invalid span or level directive.
    #[error(transparent)]
    Filter(#[from] ParseError),
    /// Subscriber registration or logger installation failed.
    #[error(transparent)]
    Install(#[from] TryInitError),
    /// The worker did not complete its destructor.
    #[error(transparent)]
    Thread(#[from] teardown::ThreadFailure),
    /// Missing, extra, or reordered events.
    #[error(transparent)]
    Events(#[from] ComparisonFailure<Vec<Delivery>, Vec<Delivery>>),
    /// The formatter changed, dropped, or duplicated a message.
    #[error(transparent)]
    Output(#[from] ComparisonFailure<Vec<u8>, Vec<u8>>),
  }

  #[test]
  fn log_tracer_preserves_the_selected_routes_through_teardown() -> Result<(), TestError> {
    const LOG: Delivery = (Level::INFO, true, false);
    const CURRENT: Delivery = (Level::INFO, false, false);
    const ROOT: Delivery = (Level::INFO, false, true);
    let output = RecordingWriter::default();
    let writer = output.clone();
    let events = Events::default();
    tracing_subscriber::fmt()
      .with_env_filter(EnvFilter::try_new("info,[span]=debug")?)
      .without_time()
      .with_ansi(false)
      .with_target(false)
      .with_level(false)
      .with_writer(move || writer.clone())
      .finish()
      .with(events.clone())
      .try_init()?;

    // A native log record must traverse the bridge even when the subscriber
    // suppresses forwarding of tracing events in ordinary log mode.
    log::info!("bridge");
    tracing::info!("live");
    tracing::info!(parent: None, "live root");
    let (expected, bytes) = if cfg!(feature = "log-always") {
      (
        vec![LOG, CURRENT, LOG, LOG, ROOT],
        b"bridge\nlive\nlive\nlive root\nlive root\nworker\nexit bridge\nexit\nexit\nexit root\nexit root\n".as_slice(),
      )
    } else {
      (
        vec![LOG, CURRENT, ROOT],
        b"bridge\nlive\nlive root\nworker\nexit bridge\nexit\nexit root\n".as_slice(),
      )
    };
    let (_, required) = ensure_eq(
      mem::take(&mut *events.0.lock()),
      expected,
      "the live bridge follows the fixture's selected logging mode",
    )?;
    teardown::run(
      || log::info!("worker"),
      || {
        log::info!("exit bridge");
        tracing::debug!("outside the span");
        tracing::info!("exit");
        tracing::info!(parent: None, "exit root");
      },
    )?;
    ensure_eq(
      mem::take(&mut *events.0.lock()),
      iter::once(LOG).chain(required).collect::<Vec<_>>(),
      "the worker initializes the bridge before teardown and receives every required route in the destructor",
    )
    .map(drop)?;
    ensure_eq(
      output.take_capture().bytes,
      bytes.to_vec(),
      "formatted delivery order and multiplicity",
    )
    .map(drop)
    .map_err(TestError::from)
  }
}
