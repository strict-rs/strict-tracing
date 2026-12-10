//! Compile coverage for `MockHandle` completion helpers.
#![cfg(test)]

/// Accepts the typed completion result and rejects the panicking completion helper.
#[test]
fn ui() -> Result<(), trybuild::TryBuildError> {
  let mut cases = trybuild::TestCases::new();
  cases.pass("tests/ui/pass/*.rs");
  cases.compile_fail("tests/ui/fail/*.rs");
  cases.run()
}
