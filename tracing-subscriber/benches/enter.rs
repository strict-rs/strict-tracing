//! Benchmarks span enter paths.

use criterion::BenchmarkGroup;
use criterion::Criterion;
use criterion::measurement::WallTime;
use tracing::subscriber::SubscriberError;
use tracing_subscriber::prelude::*;

/// The `Criterion` group type used by these benchmarks.
type Group<'a> = BenchmarkGroup<'a, WallTime>;

/// Consumes Criterion's fluent group return value after registering a benchmark.
const fn register_benchmark(_group: &mut Group<'_>) {}

/// Benchmarks entering enabled and disabled spans while keeping the guard alive.
#[allow(
  clippy::single_call_fn,
  reason = "names the benchmark group whose iterations keep each span guard alive"
)]
fn enter(criterion: &mut Criterion) -> Result<(), SubscriberError> {
  let mut group = criterion.benchmark_group("enter");
  let _subscriber = tracing_subscriber::fmt()
    .with_max_level(tracing::Level::INFO)
    .finish()
    .set_default()?;
  register_benchmark(group.bench_function("enabled", |bencher| {
    let span = tracing::info_span!("foo");
    bencher.iter_with_large_drop(|| span.enter());
  }));
  register_benchmark(group.bench_function("disabled", |bencher| {
    let span = tracing::debug_span!("foo");
    bencher.iter_with_large_drop(|| span.enter());
  }));
  Ok(())
}

/// Benchmarks entering enabled and disabled spans and immediately dropping the guard.
#[allow(
  clippy::single_call_fn,
  reason = "names the benchmark group whose iterations drop each span guard at once"
)]
fn enter_exit(criterion: &mut Criterion) -> Result<(), SubscriberError> {
  let mut group = criterion.benchmark_group("enter_exit");
  let _subscriber = tracing_subscriber::fmt()
    .with_max_level(tracing::Level::INFO)
    .finish()
    .set_default()?;
  register_benchmark(group.bench_function("enabled", |bencher| {
    let span = tracing::info_span!("foo");
    bencher.iter(|| span.enter());
  }));
  register_benchmark(group.bench_function("disabled", |bencher| {
    let span = tracing::debug_span!("foo");
    bencher.iter(|| span.enter());
  }));
  Ok(())
}

/// Benchmarks entering spans while several parent spans are already entered.
#[allow(
  clippy::single_call_fn,
  reason = "names the benchmark group that enters a span under three entered parents"
)]
fn enter_many(criterion: &mut Criterion) -> Result<(), SubscriberError> {
  let mut group = criterion.benchmark_group("enter_many");
  let _subscriber = tracing_subscriber::fmt()
    .with_max_level(tracing::Level::INFO)
    .finish()
    .set_default()?;
  register_benchmark(group.bench_function("enabled", |bencher| {
    let span1 = tracing::info_span!("span1");
    let _enter1 = span1.enter();
    let span2 = tracing::info_span!("span2");
    let _enter2 = span2.enter();
    let span3 = tracing::info_span!("span3");
    let _enter3 = span3.enter();
    let span = tracing::info_span!("foo");
    bencher.iter_with_large_drop(|| span.enter());
  }));
  register_benchmark(group.bench_function("disabled", |bencher| {
    let span1 = tracing::info_span!("span1");
    let _enter1 = span1.enter();
    let span2 = tracing::info_span!("span2");
    let _enter2 = span2.enter();
    let span3 = tracing::info_span!("span3");
    let _enter3 = span3.enter();
    let span = tracing::debug_span!("foo");
    bencher.iter_with_large_drop(|| span.enter());
  }));
  Ok(())
}

/// Runs the span enter benchmarks.
fn main() -> Result<(), SubscriberError> {
  {
    let mut criterion = Criterion::default().configure_from_args();
    enter(&mut criterion)?;
    enter_exit(&mut criterion)?;
    enter_many(&mut criterion)?;
    criterion.final_summary();
  };
  Ok(())
}
