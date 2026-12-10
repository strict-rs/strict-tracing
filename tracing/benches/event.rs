//! Event dispatch benchmarks.

use tracing::info;
use tracing::subscriber::SubscriberError;

pub mod shared;
use shared::BenchmarkMatrix as _;

/// Benchmarks emitting an event.
fn main() -> Result<(), SubscriberError> {
  shared::Recording.run("event", |bencher| {
    bencher.iter(|| info!("hello world!"));
  })
}
