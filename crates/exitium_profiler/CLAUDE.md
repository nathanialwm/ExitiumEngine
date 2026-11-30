# exitium_profiler

The engine's single instrumentation API (PLAN § Target architecture: tracing, Tracy, frame stats). Spec for the Stage 1 work: `docs/specs/ecs-scheduler.md`, "Profiler and tasks amendments" (item 1 field form and span handle, #62 Tracy, #63 frame timings, #64 counting allocator; item 22 reflection is a tail edge PR).

Today: `profile_scope!` (literal names only), the `ENABLED` constant, the `profiling` feature, `benches/scope.rs` and the "Span naming convention" in `src/lib.rs` (#87); `mark_frame()`, and with `tracy` on, `init_tracy()` and `InitError` in `src/tracy.rs` (#62). Nothing else is implemented yet.

## Public API
- Other crates mark work with `profile_scope!` and never name `tracing`, Tracy or the editor profiler. The span naming rules live in `src/lib.rs`. Link to them, do not copy them here.
- Other crates must not invent their own instrumentation macros.
- The app calls `mark_frame()` once per rendered frame in every build. `init_tracy()` exists only in `tracy` builds, so its caller gates the call on its own `tracy` feature.
- #63 adds the spec's `init(config)`, which installs one registry with the Tracy layer and the `StatsLayer`. It should reuse `ZoneConfig` from `src/tracy.rs`; `init_tracy()` is the Tracy-only form.

## Invariants
- `profiling` off means the macro expands to nothing and shipped builds pay zero.
- `mark_frame()` is callable in every build, before or without `init_tracy()`, and does nothing without `tracy`.
- `tracy` on wasm32 is one readable `compile_error!`. The Tracy code is gated on `all(feature = "tracy", not(target_arch = "wasm32"))` so no second error follows it.
- Span fields are the Tracy zone's text, not part of its name (`ZoneConfig`), so a zone is one row per span name.

## Tracy
How to attach the viewer, and what a `tracy` build does at run time (client starts before `main`, memory until a viewer connects), are in the crate docs: "The `tracy` feature" in `src/lib.rs`. `tracing-tracy` is built with `only-localhost` (crate `Cargo.toml`): the client listens on `127.0.0.1` only and broadcasts only to `127.255.255.255`, so the viewer must run on the same machine. Do not drop it: without it every new `tracy` test binary in every worktree raises a Windows Firewall prompt, and the profile is open to the network. The viewer must be the Tracy release that `tracy-client-sys` vendors (v0.15.0 for 0.31.0). When intake bumps `tracing-tracy`, update the version there. `tests/tracy.rs` runs in the `tracy` feature check. `tests/tracy_smoke.rs` is `#[ignore]`d: it is the manual viewer check.

## unsafe
None today. #64 adds the crate's one designated module, `alloc.rs` (the counting allocator), with Miri tests. It is not feature-gated, so the xtask Miri step always finds it.

## Dependencies
Declared by intake 1 (#156), so #62 to #64 add no dependency (#62 only turned on `tracing-tracy`'s `only-localhost` feature):
- `profiling` (off by default) enables `tracing` and `tracing-subscriber` (`registry`, `std`; the `StatsLayer` registry).
- `tracy` (off by default) adds `tracing-tracy` (with `only-localhost`), a native-only target dependency that builds Tracy's C++ client. `tracy` on wasm32 is a `compile_error!`.
- `criterion` is dev-only.

No workspace crate. The `exitium_profiler -> exitium_reflect` edge is a Stage 1 tail edge PR (`ecs-scheduler.md` item 22), and `exitium_tasks -> exitium_profiler` is #65. A new dependency must be justified in the PR body (ADR-0005) and declared once in `[workspace.dependencies]`.

## wasm
Builds for `wasm32-unknown-unknown` (it is not in `NATIVE_ONLY`), also with `profiling` (`FEATURE_CHECKS` in `xtask/src/ci.rs`). `tracy` is checked on the host only (`NATIVE_FEATURE_CHECKS`: clippy and test, never the wasm build).

## Benchmarks
`benches/scope.rs` (the `profiling`-off cost). The #63 and #64 budgets are in the spec. Conventions: `docs/benchmarks.md`.
