# AGENTS.md

`tracing-test` is private. Keep `publish = false` and use versionless development paths so consumers cannot resolve the unrelated crate with the same name on crates.io.

## What it provides

- `PollN<T, E>` — a `Future` (where `T: Unpin, E: Unpin`) that returns `Pending` (re-waking itself) until its Nth poll, then resolves to a stored `Result`. Constructed via `PollN::new_ok(finish_at)` / `PollN::new_err(finish_at)` (both on `PollN<(), ()>`). Used to assert how instrumented futures behave across multiple polls.
- `block_on_future(future)` drives a future to completion with `tokio_test::task::spawn`.
- `src/teardown.rs` registers the exit callback before running the worker body. Preserve that order so the worker releases subscriber state before the callback logs. Keep spawn, local access, and panic payloads distinct in `ThreadFailure`.

## Consumers

Exercise the future helpers through `tracing-attributes`, `tracing-futures/tests/std_future.rs`, and the independent `tracing/test_static_max_level_features` workspace. Keep the two `tracing-subscriber` teardown cases in separate binaries because each installs a process-wide subscriber.

## Testing

- `cargo test -p tracing-test` runs the crate's own `PollN::new_ok` / `new_err` smoke tests. It is still only support code, so keep coverage behavior-focused and tiny.

## Gotchas

- Keep it dependency-light and `publish = false`. If a helper is needed by published crates, the manifest note says move it back into `tracing-mock` rather than publishing this crate.
