//! Span benchmarks without fields.

use tracing::Level;
use tracing::span;
use tracing::subscriber::SubscriberError;

pub mod shared;
use shared::BenchmarkMatrix as _;

/// Benchmarks constructing spans without fields.
fn main() -> Result<(), SubscriberError> {
  shared::Recording.run("span_no_fields", |bencher| {
    bencher.iter(|| span!(Level::TRACE, "span"));
  })
}
