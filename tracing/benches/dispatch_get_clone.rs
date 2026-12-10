//! `Dispatch::get_default` clone benchmarks.

use std::hint::black_box;

use tracing::dispatcher::get_default;
use tracing::subscriber::SubscriberError;

pub mod shared;
use shared::BenchmarkMatrix as _;

/// Benchmarks cloning the current default dispatch.
fn main() -> Result<(), SubscriberError> {
  shared::Dispatches.run("Dispatch::get_clone", |bencher| {
    bencher.iter(|| {
      let current = get_default(Clone::clone);
      let _value = black_box(current);
    });
  })
}
