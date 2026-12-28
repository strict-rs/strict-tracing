//! Compile coverage for subscriber initialization APIs.
#![cfg(test)]

/// Checks fallible formatting initialization and rejects panicking initialization APIs.
#[test]
#[cfg(feature = "fmt")]
fn fmt_initialization_requires_fallible_apis() -> Result<(), trybuild::TryBuildError> {
  let mut cases = trybuild::TestCases::new();
  cases.pass("tests/ui/pass/try_init.rs");
  cases.compile_fail("tests/ui/fail/fmt_builder_init_removed.rs");
  cases.compile_fail("tests/ui/fail/fmt_init_removed.rs");
  cases.run()
}

/// Rejects panicking registry initialization through the extension trait.
#[test]
#[cfg(feature = "registry")]
fn registry_initialization_requires_fallible_apis() -> Result<(), trybuild::TryBuildError> {
  let mut cases = trybuild::TestCases::new();
  cases.compile_fail("tests/ui/fail/subscriber_init_ext_init_removed.rs");
  cases.run()
}

/// Accepts layers and observers through the same `with` call, and rejects a filter used as an
/// observer, a type with both roles and a type with neither.
#[test]
#[cfg(feature = "registry")]
fn the_role_of_a_value_is_checked_where_it_joins_a_subscriber() -> Result<(), trybuild::TryBuildError> {
  let mut cases = trybuild::TestCases::new();
  cases.pass("tests/ui/pass/layer_and_observer_roles.rs");
  cases.compile_fail("tests/ui/fail/filter_as_observer.rs");
  cases.compile_fail("tests/ui/fail/both_roles.rs");
  cases.compile_fail("tests/ui/fail/both_roles_registry.rs");
  cases.compile_fail("tests/ui/fail/neither_role.rs");
  cases.run()
}
