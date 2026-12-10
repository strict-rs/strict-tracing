//! `Dispatch::get_default` reference benchmarks.

use std::hint::black_box;

use tracing::dispatcher::get_default;
use tracing::subscriber::SubscriberError;

pub mod shared;
use shared::BenchmarkMatrix as _;

/// Benchmarks borrowing the current default dispatch.
fn main() -> Result<(), SubscriberError> {
  shared::Dispatches.run("Dispatch::get_ref", |bencher| {
    bencher.iter(|| {
      get_default(|current| {
        let _value = black_box(&current);
      });
    });
  })
}
