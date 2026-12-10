use strict_test_support::TestFailure;
use tracing_mock::expect;
use tracing_mock::subscriber;

fn main() -> Result<(), TestFailure> {
  let (_subscriber, handle) = subscriber::mock().event(expect::event()).run_with_handle();

  let finished: Result<(), TestFailure> = handle.finished();
  finished
}
