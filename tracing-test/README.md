![Tracing — Structured, application-level diagnostics][splash]

[splash]: https://raw.githubusercontent.com/tokio-rs/tracing/main/assets/splash.svg

# tracing-test

Private test helpers for [`tracing`](../tracing) and its integrations.

[![MIT licensed][mit-badge]][mit-url]
[![Build Status][actions-badge]][actions-url]
[![Discord chat][discord-badge]][discord-url]

[mit-badge]: https://img.shields.io/badge/license-MIT-blue.svg
[mit-url]: LICENSE
[actions-badge]: https://github.com/strict-rs/strict-tracing/actions/workflows/ci.yml/badge.svg
[actions-url]: https://github.com/strict-rs/strict-tracing/actions/workflows/ci.yml
[discord-badge]: https://img.shields.io/discord/500028886025895936?logo=discord&label=discord&logoColor=white
[discord-url]: https://discord.gg/EeF3cQw

## Overview

`PollN` and `block_on_future` exercise instrumented futures across repeated polls. Use `teardown::run` to emit events from a worker after its subscriber has released thread-local buffers. Register the exit callback before the worker emits its first event so that the callback runs last.

Use a local development dependency for these helpers. For published mocks and expectations, see [`tracing-mock`](../tracing-mock).

*Compiler support: [requires `rustc` 1.100+][msrv]*

[msrv]: #supported-rust-versions

## Supported Rust Versions

The strict release line uses Rust 2024 and requires Rust `1.100` or newer.

## License

This project is licensed under the [MIT license][mit-url].

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in Tracing by you, shall be licensed as MIT, without any additional
terms or conditions.
