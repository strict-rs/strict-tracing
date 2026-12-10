//! Benchmarks formatting subscriber paths.

use std::io;
use std::time::Duration;

use criterion::BenchmarkGroup;
use criterion::BenchmarkId;
use criterion::Criterion;
use criterion::Throughput;
use criterion::measurement::WallTime;
use tracing::dispatcher::with_default;
use tracing::subscriber::SubscriberError;

/// Benchmark support shared with the filtering benchmarks.
#[path = "support/support.rs"]
pub mod support;
use support::MultithreadedBench;

/// A fake writer that doesn't actually do anything.
///
/// We want to measure the subscriber's overhead, *not* the performance of
/// stdout/file writers. Using a no-op Write implementation lets us only measure
/// the subscriber's overhead.
struct NoWriter;

impl io::Write for NoWriter {
  fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
    Ok(buf.len())
  }

  fn flush(&mut self) -> io::Result<()> {
    Ok(())
  }
}

/// Benchmarks creating spans through a formatting subscriber.
#[allow(
  clippy::single_call_fn,
  reason = "names the span-creation benchmark group in the entry point"
)]
fn bench_new_span(criterion: &mut Criterion) -> Result<(), SubscriberError> {
  bench_thrpt(criterion, "new_span", |group, configured_span_count| {
    let single_thread = mk_dispatch()?;
    register_benchmark(group.bench_with_input(
      BenchmarkId::new("single_thread", configured_span_count),
      configured_span_count,
      |bencher, &span_count| {
        with_default(&single_thread, || {
          bencher.iter(|| emit_spans(span_count));
        });
      },
    ));
    let dispatch = mk_dispatch()?;
    register_benchmark(group.bench_with_input(
      BenchmarkId::new("multithreaded", configured_span_count),
      configured_span_count,
      |bencher, &span_count| {
        bencher
          .iter_custom(|iters| multithreaded_total(&dispatch, iters, |bench| register_worker_set(bench, span_count, WorkerKind::Span)));
      },
    ));
    Ok(())
  })
}

/// The `Criterion` group type used by these benchmarks.
type Group<'a> = BenchmarkGroup<'a, WallTime>;

/// Registers a benchmark group for each configured span or event count.
fn bench_thrpt(
  criterion: &mut Criterion,
  name: &'static str,
  mut register: impl FnMut(&mut Group<'_>, &usize) -> Result<(), SubscriberError>,
) -> Result<(), SubscriberError> {
  const N_SPANS: &[(usize, u64)] = &[(1, 1), (10, 10), (50, 50)];

  {
    let mut group = criterion.benchmark_group(name);
    for &(spans, elements) in N_SPANS {
      register_benchmark(group.throughput(Throughput::Elements(elements)));
      register(&mut group, &spans)?;
    }
    group.finish();
  };
  Ok(())
}

/// Consumes Criterion's fluent group return value after registering a benchmark.
const fn register_benchmark(_group: &mut Group<'_>) {}

/// Adds one elapsed worker run to a Criterion custom-iteration total.
const fn add_elapsed(total: Duration, elapsed: Duration) -> Duration {
  total.saturating_add(elapsed)
}

/// Runs a benchmark worker registration function for each custom iteration.
fn multithreaded_total(dispatch: &tracing::Dispatch, iters: u64, mut register_workers: impl FnMut(&MultithreadedBench)) -> Duration {
  let mut total = Duration::ZERO;
  for _ in 0..iters {
    let bench = MultithreadedBench::new(dispatch.clone());
    register_workers(&bench);
    let elapsed = bench.run();
    total = add_elapsed(total, elapsed);
  }
  total
}

/// Builds a formatting dispatch that writes to `NoWriter`.
fn mk_dispatch() -> Result<tracing::Dispatch, SubscriberError> {
  let subscriber = tracing_subscriber::FmtSubscriber::builder().with_writer(|| NoWriter).finish();
  tracing::Dispatch::new(subscriber)
}

/// Emits the configured number of span constructions.
fn emit_spans(span_count: usize) {
  for span_index in 0..span_count {
    let _span = tracing::info_span!("span", span_index);
  }
}

/// Multithreaded formatting benchmark worker shape.
#[derive(Clone, Copy)]
enum WorkerKind {
  /// Worker constructs spans.
  Span,
  /// Worker emits root events.
  Event,
  /// Worker emits events below its own parent span.
  UniqueParent,
}

/// Registers the four workers used by a multithreaded benchmark case.
fn register_worker_set(bench: &MultithreadedBench, count: usize, worker_kind: WorkerKind) {
  for _ in 0..4 {
    match worker_kind {
      WorkerKind::Span => {
        let _worker = bench.thread(move || emit_spans(count));
      }
      WorkerKind::Event => {
        let _worker = bench.thread(move || emit_events(count));
      }
      WorkerKind::UniqueParent => {
        let _worker = bench.thread_with_setup(move |start| {
          let span = tracing::info_span!("unique_parent", foo = false);
          let _guard = span.enter();
          let _wait = start.wait();
          emit_events(count);
        });
      }
    }
  }
}

/// Benchmarks emitting events through a formatting subscriber.
#[allow(
  clippy::single_call_fn,
  reason = "names the event benchmark group in the entry point"
)]
fn bench_event(criterion: &mut Criterion) -> Result<(), SubscriberError> {
  bench_thrpt(criterion, "event", |group, event_count| {
    register_root_event_benches(group, *event_count)?;
    register_unique_parent_event_benches(group, *event_count)?;
    register_shared_parent_event_bench(group, *event_count)?;
    register_multi_parent_event_bench(group, *event_count)
  })
}

/// Registers root-event formatting benchmarks.
#[allow(
  clippy::single_call_fn,
  reason = "Criterion benchmark registration keeps root event cases grouped"
)]
fn register_root_event_benches(group: &mut Group<'_>, event_count: usize) -> Result<(), SubscriberError> {
  let single_threaded = mk_dispatch()?;
  register_benchmark(group.bench_with_input(
    BenchmarkId::new("root/single_threaded", event_count),
    &event_count,
    |bencher, &count| {
      with_default(&single_threaded, || {
        bencher.iter(|| emit_events(count));
      });
    },
  ));
  let multithreaded = mk_dispatch()?;
  register_benchmark(group.bench_with_input(
    BenchmarkId::new("root/multithreaded", event_count),
    &event_count,
    |bencher, &count| {
      bencher.iter_custom(|iters| multithreaded_total(&multithreaded, iters, |bench| register_worker_set(bench, count, WorkerKind::Event)));
    },
  ));
  Ok(())
}

/// Registers benchmarks for events under unique parent spans.
#[allow(
  clippy::single_call_fn,
  reason = "Criterion benchmark registration keeps unique-parent event cases grouped"
)]
fn register_unique_parent_event_benches(group: &mut Group<'_>, event_count: usize) -> Result<(), SubscriberError> {
  let single_threaded = mk_dispatch()?;
  register_benchmark(group.bench_with_input(
    BenchmarkId::new("unique_parent/single_threaded", event_count),
    &event_count,
    |bencher, &count| {
      with_default(&single_threaded, || {
        let span = tracing::info_span!("unique_parent", foo = false);
        let _guard = span.enter();
        bencher.iter(|| emit_events(count));
      });
    },
  ));
  let multithreaded = mk_dispatch()?;
  register_benchmark(group.bench_with_input(
    BenchmarkId::new("unique_parent/multithreaded", event_count),
    &event_count,
    |bencher, &count| {
      bencher.iter_custom(|iters| {
        multithreaded_total(&multithreaded, iters, |bench| {
          register_worker_set(bench, count, WorkerKind::UniqueParent);
        })
      });
    },
  ));
  Ok(())
}

/// Registers the shared-parent multithreaded event benchmark.
#[allow(
  clippy::single_call_fn,
  reason = "Criterion benchmark registration keeps the shared-parent event case named"
)]
fn register_shared_parent_event_bench(group: &mut Group<'_>, event_count: usize) -> Result<(), SubscriberError> {
  let dispatch = mk_dispatch()?;
  register_benchmark(group.bench_with_input(
    BenchmarkId::new("shared_parent/multithreaded", event_count),
    &event_count,
    |bencher, &count| {
      bencher.iter_custom(|iters| {
        let mut total = Duration::ZERO;
        for _ in 0..iters {
          let parent = with_default(&dispatch, || tracing::info_span!("shared_parent", foo = "hello world"));
          let bench = MultithreadedBench::new(dispatch.clone());
          register_shared_parent_worker(&bench, parent.clone(), count);
          register_shared_parent_worker(&bench, parent.clone(), count);
          register_shared_parent_worker(&bench, parent.clone(), count);
          register_shared_parent_worker(&bench, parent.clone(), count);
          let elapsed = bench.run();
          // Close the parent span outside the measured run.
          drop(parent);
          total = add_elapsed(total, elapsed);
        }
        total
      });
    },
  ));
  Ok(())
}

/// Registers one worker for the shared-parent benchmark.
fn register_shared_parent_worker(bench: &MultithreadedBench, parent: tracing::Span, event_count: usize) {
  let _worker = bench.thread_with_setup(move |start| {
    let _guard = parent.enter();
    let _wait = start.wait();
    emit_events(event_count);
  });
}

/// Registers the chained-parent multithreaded event benchmark.
#[allow(
  clippy::single_call_fn,
  reason = "Criterion benchmark registration keeps the multi-parent event case named"
)]
fn register_multi_parent_event_bench(group: &mut Group<'_>, event_count: usize) -> Result<(), SubscriberError> {
  let dispatch = mk_dispatch()?;
  register_benchmark(group.bench_with_input(
    BenchmarkId::new("multi-parent/multithreaded", event_count),
    &event_count,
    |bencher, &count| {
      bencher.iter_custom(|iters| {
        let mut total = Duration::ZERO;
        for _ in 0..iters {
          let parent = with_default(&dispatch, || tracing::info_span!("multiparent", foo = "hello world"));
          let bench = MultithreadedBench::new(dispatch.clone());
          register_multi_parent_worker(&bench, parent.clone(), count);
          register_multi_parent_worker(&bench, parent.clone(), count);
          register_multi_parent_worker(&bench, parent.clone(), count);
          register_multi_parent_worker(&bench, parent.clone(), count);
          let elapsed = bench.run();
          // Close the parent span outside the measured run.
          drop(parent);
          total = add_elapsed(total, elapsed);
        }
        total
      });
    },
  ));
  Ok(())
}

/// Registers one worker for the chained-parent benchmark.
fn register_multi_parent_worker(bench: &MultithreadedBench, parent: tracing::Span, event_count: usize) {
  let _worker = bench.thread_with_setup(move |start| {
    let _guard = parent.enter();
    let _wait = start.wait();
    let mut span = tracing::info_span!("parent");
    for event_index in 0..event_count {
      let next_span = tracing::info_span!(parent: &span, "parent2", event_index, event_count);
      next_span.in_scope(|| {
        tracing::info!(event_index);
      });
      span = next_span;
    }
  });
}

/// Emits the configured number of `info` events.
fn emit_events(event_count: usize) {
  for event_index in 0..event_count {
    tracing::info!(event_index);
  }
}

/// Runs the formatting subscriber benchmarks.
fn main() -> Result<(), SubscriberError> {
  {
    let mut criterion = Criterion::default().configure_from_args();
    bench_new_span(&mut criterion)?;
    bench_event(&mut criterion)?;
    criterion.final_summary();
  };
  Ok(())
}
