//! Repeated span benchmarks.

use std::hint::black_box;

use tracing::Level;
use tracing::span;
use tracing::subscriber::SubscriberError;

pub mod shared;
use shared::BenchmarkMatrix as _;

/// Benchmarks constructing repeated spans.
fn main() -> Result<(), SubscriberError> {
  shared::Recording.run("span_repeated", |bencher| {
    let span_count = black_box(N_SPANS);
    bencher.iter(|| {
      (0..span_count).fold(span!(Level::TRACE, "span", i = 0), |_, index| {
        span!(Level::TRACE, "span", i = index)
      })
    });
  })
}

/// Number of spans to create per repeated-span iteration.
const N_SPANS: u64 = 100;
