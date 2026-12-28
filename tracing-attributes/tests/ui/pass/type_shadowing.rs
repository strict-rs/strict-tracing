//! This program is a regression test for [#3306], where shadowing
//! caused compilation failure in certain cases due to the original
//! function body not getting its own scope.
//!
//! [#3306]: https://github.com/tokio-rs/tracing/issues/3306
type Foo = ();
enum Bar {
    Foo,
}

#[tracing::instrument]
fn this_is_fine() -> Foo {
    // The body sees the variant, while the return type names the outer alias.
    use Bar::*;
    let Foo = Bar::Foo;
}

fn main() -> Foo {
    this_is_fine()
}
