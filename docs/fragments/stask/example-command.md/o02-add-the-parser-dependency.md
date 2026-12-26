## Add the parser dependency

Extend `[dependencies]` in the independent `stask/Cargo.toml`. When a handler first uses `template-core`, move it from `[dev-dependencies]` to `[dependencies]`. Keep `strict-test-support` as a development dependency and `publish = false` on the runner. Match the `bpaf` and `template-core` releases used by `template-stask` so the parser and handler share types.

```toml
[dependencies]
bpaf = { version = "0.10.1", registry = "cargo-strict", default-features = false }
template-core = { version = "0.17.1", registry = "cargo-strict" }
template-stask = { version = "0.17.1", registry = "cargo-strict" }
thiserror = { version = "2.1.2", registry = "cargo-upgrade" }
```

Keep the upgrade runtime with its exact upgrade derive. Once the strict runtime and a compatible derive are available, select `cargo-strict` for the runtime and let its `~2.1.2` requirement select the derive. Redirect incoming requests for the runtime, remove any same-index redirects, and refresh the runner lock.
