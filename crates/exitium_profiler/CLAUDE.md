# exitium_profiler

The engine's single instrumentation API (PLAN § Target architecture: tracing, Tracy, frame stats). Spec for the Stage 1 work: `docs/specs/ecs-scheduler.md`, "Profiler and tasks amendments" (item 1 field form and span handle, #62 Tracy, #63 frame timings, #64 counting allocator; item 22 reflection is a tail edge PR).

Today (#87): `profile_scope!` (literal names only), the `ENABLED` constant, the `profiling` feature, `benches/scope.rs` and the "Span naming convention" in `src/lib.rs`. Nothing else is implemented yet.

## Public API
- Other crates mark work with `profile_scope!` and never name `tracing`, Tracy or the editor profiler. The span naming rules live in `src/lib.rs`. Link to them, do not copy them here.
- Other crates must not invent their own instrumentation macros.

## Invariants
- `profiling` off means the macro expands to nothing and shipped builds pay zero.

## unsafe
None today. #64 adds the crate's one designated module, `alloc.rs` (the counting allocator), with Miri tests. It is not feature-gated, so the xtask Miri step always finds it.

## Dependencies
Declared by intake 1 (#156), so #62 to #64 edit no manifest:
- `profiling` (off by default) enables `tracing` and `tracing-subscriber` (`registry`, `std`; the `StatsLayer` registry).
- `tracy` (off by default) adds `tracing-tracy`, a native-only target dependency that builds Tracy's C++ client. #62 makes `tracy` on wasm32 a `compile_error!`.
- `criterion` is dev-only.

No workspace crate. The `exitium_profiler -> exitium_reflect` edge is a Stage 1 tail edge PR (`ecs-scheduler.md` item 22), and `exitium_tasks -> exitium_profiler` is #65. A new dependency must be justified in the PR body (ADR-0005) and declared once in `[workspace.dependencies]`.

## wasm
Builds for `wasm32-unknown-unknown` (it is not in `NATIVE_ONLY`), also with `profiling` (`FEATURE_CHECKS` in `xtask/src/ci.rs`). `tracy` is checked on the host only (`NATIVE_FEATURE_CHECKS`: clippy and test, never the wasm build).

## Benchmarks
`benches/scope.rs` (the `profiling`-off cost). The #63 and #64 budgets are in the spec. Conventions: `docs/benchmarks.md`.
