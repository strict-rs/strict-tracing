![Tracing — Structured, application-level diagnostics][splash]

[splash]: https://raw.githubusercontent.com/tokio-rs/tracing/main/assets/splash.svg

# tracing-mock

Utilities for testing [`tracing`] and crates that uses it.

[![Upstream on crates.io][crates-badge]][crates-url]
[![Upstream documentation][docs-badge]][docs-url]
[![Upstream documentation (v0.2.x)][docs-v0.2.x-badge]][docs-v0.2.x-url]
[![MIT licensed][mit-badge]][mit-url]
[![Build Status][actions-badge]][actions-url]
[![Discord chat][discord-badge]][discord-url]

[Upstream documentation][docs-v0.2.x-url] | [Chat][discord-url]

[crates-badge]: https://img.shields.io/crates/v/tracing-mock.svg
[crates-url]: https://crates.io/crates/tracing-mock/0.1.0-beta.3
[docs-badge]: https://docs.rs/tracing-mock/badge.svg
[docs-url]: https://docs.rs/tracing-mock/0.1.0-beta.3
[docs-v0.2.x-badge]: https://img.shields.io/badge/docs-v0.2.x-blue
[docs-v0.2.x-url]: https://tracing.rs/tracing_mock
[mit-badge]: https://img.shields.io/badge/license-MIT-blue.svg
[mit-url]: LICENSE
[actions-badge]: https://github.com/strict-rs/strict-tracing/actions/workflows/ci.yml/badge.svg
[actions-url]: https://github.com/strict-rs/strict-tracing/actions/workflows/ci.yml
[discord-badge]: https://img.shields.io/discord/500028886025895936?logo=discord&label=discord&logoColor=white
[discord-url]: https://discord.gg/EeF3cQw

## Overview

[`tracing`] is a framework for instrumenting Rust programs to collect
structured, event-based diagnostic information. `tracing-mock` provides
tools for making expectations about what `tracing` diagnostics are emitted
by code under test.

*Compiler support: [requires `rustc` 1.100+][msrv]*

[msrv]: #supported-rust-versions
[`tracing`]: https://github.com/tokio-rs/tracing

## Usage

The `tracing-mock` crate provides a mock [`Subscriber`][tracing-subscriber] that
allows asserting on the order and contents of [spans][tracing-spans] and
[events][tracing-events].

To get started with `tracing-mock`, check the documentation in the
[`subscriber`][mock-subscriber-mod] module and [`MockSubscriber`] struct.

Use the same registry as the instrumented code so the mock and runtime share one dispatcher. For the strict family, add these test dependencies to `Cargo.toml`.

```toml
[dev-dependencies]
tracing = { version = "0.5.0", registry = "cargo-strict" }
tracing-core = { version = "0.5.0", registry = "cargo-strict" }
tracing-mock = { version = "0.5.0", registry = "cargo-strict" }
```

[tracing-spans]: https://docs.rs/tracing/0.1/tracing/#spans
[tracing-events]: https://docs.rs/tracing/0.1/tracing/#events
[tracing-subscriber]: https://docs.rs/tracing/0.1/tracing/trait.Subscriber.html
[mock-subscriber-mod]: https://docs.rs/tracing-mock/0.1.0-beta.3/tracing_mock/subscriber/index.html
[`MockSubscriber`]: https://docs.rs/tracing-mock/0.1.0-beta.3/tracing_mock/subscriber/struct.MockSubscriber.html

## Examples

Below is an example that checks that an event contains a message:

```rust
use tracing::subscriber::with_default;
use tracing_mock::{expect, subscriber};

fn main() -> Result<(), tracing_core::subscriber::SubscriberError> {
    fn yak_shaving() {
        tracing::info!("preparing to shave yaks");
    }

    let (subscriber, handle) = subscriber::mock()
        .event(expect::event().with_fields(expect::msg("preparing to shave yaks")))
        .only()
        .run_with_handle();

    with_default(subscriber, || {
        yak_shaving();
    })?;

    handle.finished()?;
    Ok(())
}
```

Below is a slightly more complex example. `tracing-mock` asserts that, in order:
- a span is created with a single field/value pair
- the span is entered
- an event is created with the field `number_of_yaks`, a corresponding
  value of 3, and the message "preparing to shave yaks", and nothing else
- an event is created with the field `all_yaks_shaved`, a corresponding value
  of `true`, and the message "yak shaving completed"
- the span is exited
- no further traces are received

```rust
use tracing::subscriber::with_default;
use tracing_mock::{expect, subscriber};

fn main() -> Result<(), tracing_core::subscriber::SubscriberError> {
    #[tracing::instrument]
    fn yak_shaving(number_of_yaks: u32) {
        tracing::info!(number_of_yaks, "preparing to shave yaks");

        let number_shaved = number_of_yaks; // shave_all
        tracing::info!(
            all_yaks_shaved = number_shaved == number_of_yaks,
            "yak shaving completed."
        );
    }

    let yak_count: u32 = 3;
    let span = expect::span().named("yak_shaving");

    let (subscriber, handle) = subscriber::mock()
        .new_span(
            span.clone()
                .with_fields(expect::field("number_of_yaks").with_value(&yak_count).only()),
        )
        .enter(span.clone())
        .event(
            expect::event().with_fields(
                expect::field("number_of_yaks")
                    .with_value(&yak_count)
                    .and(expect::msg("preparing to shave yaks"))
                    .only(),
            ),
        )
        .event(
            expect::event().with_fields(
                expect::field("all_yaks_shaved")
                    .with_value(&true)
                    .and(expect::msg("yak shaving completed."))
                    .only(),
            ),
        )
        .exit(span.clone())
        .only()
        .run_with_handle();

    with_default(subscriber, || {
        yak_shaving(yak_count);
    })?;

    handle.finished()?;
    Ok(())
}
```

## Supported Rust Versions

The strict release line uses Rust 2024 and requires Rust `1.100` or newer.

## License

This project is licensed under the [MIT license][mit-url].

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in Tracing by you, shall be licensed as MIT, without any additional
terms or conditions.
