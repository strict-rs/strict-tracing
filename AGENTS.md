# AGENTS.md

## What this is

The `upgrade` branch of `strict-tracing` tracks [`tokio-rs/tracing`](https://github.com/tokio-rs/tracing). It has 14 publishable packages, a private `tracing-test` helper, and private examples. Preserve upstream-compatible APIs in the product crates. The root manifest owns the `cargo-upgrade` publication policy.

## Workspace architecture

The crates form a strict dependency layering — read it bottom-up, because almost every change has to respect this stack:

- **`tracing-core`** — the foundation. Defines the primitives every other crate builds on: the `Subscriber` trait, `Dispatch` (the active subscriber for a thread/the process), `Metadata`/`Callsite` (static per-instrumentation-site data), `Field`/`ValueSet`, span `Id`, and `Event`. It is `no_std`-compatible and intentionally the most stable crate (external subscriber authors depend on it directly). Depends on no other workspace crate.
- **`tracing`** — the instrumentation API that applications and libraries call: the `info!`/`span!`/`event!` macros, the `Span` type, and the `Instrument`/`WithSubscriber` future combinators. Re-exports `#[instrument]` from `tracing-attributes` behind the `attributes` feature (on by default — `default = ["std", "attributes"]`). Depends only on `tracing-core` (+ optional `tracing-attributes`).
- **`tracing-attributes`** — the proc-macro crate implementing `#[instrument]`. Its surface is asserted with compile-fail/UI tests (see Testing).
- **`tracing-subscriber`** — the consumer-facing crate where telemetry pipelines are assembled. Provides `Registry` (a `Subscriber` that stores per-span data) and the composable `Layer` trait stacked onto it with `.with(...)`, plus the `fmt`, `EnvFilter`, and `json` building blocks. It has by far the most feature flags and surface area.
- **Compat / output utilities**, each a thin bridge over the layers above: `tracing-log` (interop with the `log` crate), `tracing-serde` (serialize trace data via `serde`), `tracing-futures` & `tracing-tower` (instrument `futures` / `tower` services), `tracing-appender` (non-blocking + rolling file writers), `tracing-error` (`SpanTrace` capture), `tracing-flame` (flamegraph layer), `tracing-journald` (systemd-journal layer), `tracing-macros` (experimental).
- **Test-only crates**: `tracing-mock` (a mock `Subscriber`/`Layer` plus `expect::{...}` matchers, used as a dev-dependency across the workspace to assert exactly which spans/events/fields were emitted) and `tracing-test`.

Mental model: instrumentation in `tracing` emits to the current `Dispatch`; a `Subscriber` — usually `tracing-subscriber`'s `Registry` with a stack of `Layer`s — collects it. When changing behavior, the operative questions are "which layer/subscriber observes this?" and "does `tracing-core`'s contract still hold for external implementors?"

Each member crate has its own `AGENTS.md` with crate-specific architecture, features, testing, and gotchas — consult it (and prefer it) when working inside that crate; this root file owns only the workspace-wide conventions below.

## Build, test, lint

The source of truth for commands is `.github/workflows/CI.yml`. The workspace uses **nextest** for tests and **cargo-hack** for feature-combination checks; install both (`cargo install cargo-nextest cargo-hack`) if missing.

```bash
cargo check --all --tests --benches                              # fast compile gate (CI's first job)
cargo +nightly fmt --all                                         # format — edition 2024 rules need nightly
cargo fmt --all -- --check                                       # CI's format gate
cargo clippy --all --examples --tests --benches -- -D warnings   # lint — warnings are hard errors
cargo nextest run --profile ci --workspace                       # unit + integration tests
cargo test --doc --workspace                                     # doctests (nextest cannot run these)
```

Running a focused test:

```bash
cargo nextest run -p tracing-subscriber <substring>             # filter by test-name substring
cargo nextest run -p tracing-subscriber -E 'test(env_filter)'  # nextest filter expression
cargo test -p tracing-attributes --test instrument             # a single integration-test file (plain cargo)
cargo test --doc -p tracing-subscriber <substring>             # a single doctest
```

Two test crates are **not workspace members** and must be run by entering their directories (CI does exactly this):

```bash
(cd tracing/test_static_max_level_features && cargo test)      # compile-time max-level feature gating
(cd tracing/test-log-support && cargo test)                    # log-crate interop
```

`no_std` / feature-edge steps that CI runs separately:

```bash
cargo test --no-default-features -p tracing-core               # no-std build
cargo test --no-default-features -p tracing
cargo nextest run --profile ci --all-features -p tracing-subscriber
```

## Feature-flag conventions

Features are the trickiest part of editing this workspace — internalize these before touching any `Cargo.toml`:

- **`[workspace.dependencies]` owns the "features-off" baseline.** Many entries set `default-features = false`; a member that needs the defaults opts back in locally with `default-features = true`. This is deliberate: Cargo features are *additive*, so once any member turns a default on the whole graph gets it — only the workspace can enforce "off" centrally. Do not "fix" a missing default by flipping the workspace entry; add `default-features = true` (or the specific feature) at the member that actually needs it.
- **Feature combinations are checked exhaustively** via `cargo hack check --feature-powerset --no-dev-deps`, per crate. `tracing` and `tracing-subscriber` have too many features for a full powerset, so CI excludes the `max_level_*` / `release_max_level_*` set for `tracing` and includes only `fmt ansi json registry env-filter` for `tracing-subscriber`. Any feature you add must still build in combination with the others.
- **Unstable APIs are gated behind `--cfg tracing_unstable`**, not a Cargo feature (e.g. `valuable` support). Build or document them with `RUSTFLAGS="--cfg tracing_unstable"`.
- Recognized custom cfgs (declared in `[workspace.lints.rust]`, so they don't trip `unexpected_cfgs`): `tracing_unstable`, `flaky_tests`, `unsound_local_offset`.

## Fork-specific conventions

- Use Rust 2024, Rust `1.100` or later, and resolver `3`. The independent log and level fixtures own their compiler floors and source patches.
- **Dependency versions are pinned centrally** in `[workspace.dependencies]` — both the internal path crates and external deps. Bump a version there, not in member manifests.
- Keep both UI globs on one stable `trybuild::TestCases` in the upgrade workspace. Independent test processes would overwrite the same generated project.
- Preserve the feature-combination checks. Use `cargo publish --registry cargo-upgrade -p <crate>` for an authorized upgrade release. The upstream `bin/publish` script also pushes Git tags.
- Build default documentation with `RUSTDOCFLAGS="--cfg docsrs" cargo +nightly doc --no-deps`. Also run `cargo +nightly doc --no-deps --all-features` with the full `RUSTFLAGS` and `RUSTDOCFLAGS` from the all-feature documentation step in `.github/workflows/CI.yml`. Keep links to optional APIs usable in both builds.

## Commit messages

Use Conventional-Commit subjects with a **required scope** and a structured body. This supersedes the upstream per-crate commit style documented in `CONTRIBUTING.md`.

- **Subject:** `type(scope): imperative structural description` — e.g. `refactor(tracing-core): split callsite registration`. The scope is mandatory (a crate name like `tracing-subscriber`, or something broad like `workspace`). Append `!` for breaking changes (`feat(tracing)!: ...`). **Never use `chore`** — pick a descriptive type (`feat`, `fix`, `refactor`, `perf`, `build`, `ci`, `docs`, `test`, `style`, `revert`).
- **Body:** 1–5 sections sized to the change. Each section starts with a **plain-text header line** (no `#`, no bold, no underline), followed by 3–5 imperative bullets describing structural changes (what was introduced, replaced, removed, renamed, rewired). Separate sections with exactly one blank line; don't pad small commits with empty sections.
- Pass the message via HEREDOC to `git commit -m` so blank lines and bullet spacing survive shell quoting.
