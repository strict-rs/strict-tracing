![Tracing — Structured, application-level diagnostics][splash]

[splash]: https://raw.githubusercontent.com/tokio-rs/tracing/main/assets/splash.svg

# tracing-attributes

Macro attributes for application-level tracing.

[![Upstream on crates.io][crates-badge]][crates-url]
[![Upstream documentation][docs-badge]][docs-url]
[![Upstream documentation (v0.2.x)][docs-v0.2.x-badge]][docs-v0.2.x-url]
[![MIT licensed][mit-badge]][mit-url]
[![Build Status][actions-badge]][actions-url]
[![Discord chat][discord-badge]][discord-url]

[Upstream documentation][docs-url] | [Chat][discord-url]

[crates-badge]: https://img.shields.io/crates/v/tracing-attributes.svg
[crates-url]: https://crates.io/crates/tracing-attributes/0.1.32
[docs-badge]: https://docs.rs/tracing-attributes/badge.svg
[docs-url]: https://docs.rs/tracing-attributes/0.1.32
[docs-v0.2.x-badge]: https://img.shields.io/badge/docs-v0.2.x-blue
[docs-v0.2.x-url]: https://tracing.rs/tracing_attributes
[mit-badge]: https://img.shields.io/badge/license-MIT-blue.svg
[mit-url]: LICENSE
[actions-badge]: https://github.com/strict-rs/strict-tracing/actions/workflows/ci.yml/badge.svg
[actions-url]: https://github.com/strict-rs/strict-tracing/actions/workflows/ci.yml
[discord-badge]: https://img.shields.io/discord/500028886025895936?logo=discord&label=discord&logoColor=white
[discord-url]: https://discord.gg/EeF3cQw

## Overview

[`tracing`] is a framework for instrumenting Rust programs to collect
structured, event-based diagnostic information. This crate provides the
`#[instrument]` attribute for automatically instrumenting functions using
`tracing`.

Note that this macro is also re-exported by the main `tracing` crate.

*Compiler support: [requires `rustc` 1.100+][msrv]*

[msrv]: #supported-rust-versions

## Usage

The macro expands to calls into `tracing`. Add the runtime with its default `attributes` feature to use the re-export.

```toml
[dependencies]
tracing = { version = "0.5.0", registry = "cargo-strict" }
```

The attribute records the argument as a field on the function's [span].

```rust
use tracing::instrument;

#[instrument]
pub fn my_function(my_arg: usize) {
    // ...
}
```

If you import `tracing_attributes::instrument` directly, declare `tracing-attributes` from the same registry alongside the runtime.

[`tracing`]: ../tracing
[span]: https://docs.rs/tracing/latest/tracing/span/index.html

## Supported Rust Versions

The strict release line uses Rust 2024 and requires Rust `1.100` or newer.

## License

This project is licensed under the [MIT license](LICENSE).

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in Tokio by you, shall be licensed as MIT, without any additional
terms or conditions.
