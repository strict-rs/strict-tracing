//! Span enter benchmarks.

use tracing::Level;
use tracing::span;
use tracing::subscriber::SubscriberError;

pub mod shared;
use shared::BenchmarkMatrix as _;

/// Benchmarks entering an existing span.
fn main() -> Result<(), SubscriberError> {
  shared::Dispatches.run("enter_span", |bencher| {
    let span = span!(Level::TRACE, "span");
    bencher.iter(|| {
      let _span = span.enter();
    });
  })
}
