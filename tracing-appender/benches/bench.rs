//! Benchmarks for synchronous and non-blocking appenders.

use std::io;
use std::io::Write;
use std::thread;
use std::thread::JoinHandle;
use std::time::Instant;

use criterion::Criterion;
use tracing::Dispatch;
use tracing::Level;
use tracing::dispatcher;
use tracing::event;
use tracing::subscriber::SubscriberError;
use tracing::subscriber::with_default;
use tracing_appender::non_blocking;
use tracing_subscriber::fmt::MakeWriter;

// a no-op writer is used in order to measure the overhead incurred by
// tracing-subscriber.
#[derive(Clone)]
/// A writer that accepts all bytes without storing them.
struct NoOpWriter;

impl NoOpWriter {
  /// Creates a writer for tracing overhead benchmarks.
  const fn new() -> Self {
    Self
  }
}

impl MakeWriter<'_> for NoOpWriter {
  type Writer = Self;

  fn make_writer(&self) -> Self::Writer {
    self.clone()
  }
}

impl Write for NoOpWriter {
  fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
    Ok(buf.len())
  }

  fn flush(&mut self) -> io::Result<()> {
    Ok(())
  }
}

/// Emits the measured benchmark event `iters` times.
fn record_events(iters: u64) {
  for _ in 0..iters {
    event!(Level::INFO, "event");
  }
}

/// A thread that installs its own subscriber and records the measured events.
type WriterThread = JoinHandle<Result<(), SubscriberError>>;

/// Waits for the writer threads and keeps a registration error that one of them returned.
fn join_writers(handles: Vec<WriterThread>, registration: &mut Result<(), SubscriberError>) {
  for handle in handles {
    if let Ok(Err(error)) = handle.join() {
      *registration = Err(error);
    }
  }
}

/// Registers synchronous writer benchmarks.
///
/// Returns an error if a benchmark subscriber cannot be registered as a dispatcher.
#[allow(
  clippy::single_call_fn,
  reason = "names the synchronous writer benchmark group in the entry point"
)]
fn synchronous_benchmark(criterion: &mut Criterion) -> Result<(), SubscriberError> {
  let mut group = criterion.benchmark_group("synchronous");
  let single_thread = Dispatch::new(tracing_subscriber::fmt().with_writer(NoOpWriter::new()).finish())?;
  let _single_thread_benchmark = group.bench_function("single_thread", |bencher| {
    dispatcher::with_default(&single_thread, || {
      bencher.iter(|| event!(Level::INFO, "event"));
    });
  });

  // The writer threads register their subscribers inside the timed closure, which can only
  // return a duration, so a registration error is kept here and returned afterwards.
  let mut registration = Ok(());
  let _multiple_writers_benchmark = group.bench_function("multiple_writers", |bencher| {
    bencher.iter_custom(|iters| {
      let mut handles: Vec<WriterThread> = Vec::new();

      let start = Instant::now();

      let make_writer = NoOpWriter::new();
      let cloned_make_writer = make_writer.clone();

      handles.push(thread::spawn(move || {
        let subscriber = tracing_subscriber::fmt().with_writer(make_writer);
        with_default(subscriber.finish(), || record_events(iters))
      }));

      handles.push(thread::spawn(move || {
        let subscriber = tracing_subscriber::fmt().with_writer(cloned_make_writer);
        with_default(subscriber.finish(), || record_events(iters))
      }));

      join_writers(handles, &mut registration);

      start.elapsed()
    });
  });
  registration
}

/// Registers non-blocking writer benchmarks.
///
/// Returns an error if a benchmark subscriber cannot be registered as a dispatcher.
#[allow(
  clippy::single_call_fn,
  reason = "names the non-blocking writer benchmark group in the entry point"
)]
fn non_blocking_benchmark(criterion: &mut Criterion) -> Result<(), SubscriberError> {
  let mut group = criterion.benchmark_group("non_blocking");

  let (single_thread_writer, _single_thread_guard) = non_blocking(NoOpWriter::new());
  let single_thread = Dispatch::new(tracing_subscriber::fmt().with_writer(single_thread_writer).finish())?;
  let _single_thread_benchmark = group.bench_function("single_thread", |bencher| {
    dispatcher::with_default(&single_thread, || {
      bencher.iter(|| event!(Level::INFO, "event"));
    });
  });

  // The writer threads register their subscribers inside the timed closure, which can only
  // return a duration, so a registration error is kept here and returned afterwards.
  let mut registration = Ok(());
  let _multiple_writers_benchmark = group.bench_function("multiple_writers", |bencher| {
    bencher.iter_custom(|iters| {
      let (non_blocking, _guard) = non_blocking(NoOpWriter::new());

      let mut handles: Vec<WriterThread> = Vec::new();

      let start = Instant::now();

      let cloned_make_writer = non_blocking.clone();

      handles.push(thread::spawn(move || {
        let subscriber = tracing_subscriber::fmt().with_writer(non_blocking);
        with_default(subscriber.finish(), || record_events(iters))
      }));

      handles.push(thread::spawn(move || {
        let subscriber = tracing_subscriber::fmt().with_writer(cloned_make_writer);
        with_default(subscriber.finish(), || record_events(iters))
      }));

      join_writers(handles, &mut registration);

      start.elapsed()
    });
  });
  registration
}

/// Runs the appender benchmarks.
fn main() -> Result<(), SubscriberError> {
  {
    let mut criterion = Criterion::default().configure_from_args();
    synchronous_benchmark(&mut criterion)?;
    non_blocking_benchmark(&mut criterion)?;
    criterion.final_summary();
  };
  Ok(())
}
