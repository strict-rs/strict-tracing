### Choose a package family

| Branch | Registry | Subscriber contract |
|---|---|---|
| `strict` | `cargo-strict` | Use the `0.5` packages together. Handle registration errors before emitting events. |
| `upgrade` | `cargo-upgrade` | Use the upstream-compatible family with each crate's own version. |

Configure the selected registry in Cargo before resolving dependencies. Use one source for the runtime, core, subscriber, and integration crates. A subscriber compiled against a different copy of `tracing-core` cannot receive the runtime's events. The crates.io badges and docs.rs links refer to the [upstream project](https://github.com/tokio-rs/tracing).
