//! Span field benchmarks.

use std::hint::black_box;

use tracing::Level;
use tracing::field;
use tracing::span;
use tracing::subscriber::SubscriberError;

pub mod shared;
use shared::BenchmarkMatrix as _;

/// Benchmarks constructing spans with fields.
fn main() -> Result<(), SubscriberError> {
  shared::Recording.run("span_fields", |bencher| {
    bencher.iter(|| {
      let span = span!(Level::TRACE, "span", foo = "foo", bar = "bar", baz = 3, quuux = field::debug(0.99));
      let _value = black_box(span);
    });
  })
}
