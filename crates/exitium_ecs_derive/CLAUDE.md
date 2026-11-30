# exitium_ecs_derive

Proc-macro crate behind `#[derive(Component)]`, `#[derive(Resource)]` and `#[derive(Event)]`. A proc macro cannot live in `exitium_ecs`, so it is a sibling crate that `exitium_ecs` re-exports (item 16). Spec: `docs/specs/ecs-scheduler.md`, item 15, and `docs/specs/ecs-storage-queries.md` ("Components", open question 8). Read them before editing. The crate is still a stub: intake 1 (#156) created it.

## Public API
- Three derives only: `Component` (with `#[component(no_change_detection)]`), `Resource` and `Event`. No function-like or attribute macros.
- Users reach them through `exitium_ecs` (and the facade), never by naming this crate.
- `#[derive(Reflect)]` never implies any of them, and these derives never implement `Reflect`.

## Invariants
- Generated paths are absolute (`::exitium_ecs::Component` and friends), so the crate needs no workspace dependency and no `exitium_ecs` edge (that would be a cycle).
- Generics are supported. Errors are `compile_error!` with a span, never a panic.
- Readable by a basic-level Rust reviewer (root rule 6): attributes parsed by hand with `syn`, no `darling`.
- Not an `exitium_reflect` user: it belongs in the `NOT_DERIVE_USERS` list of `exitium_reflect_derive`'s `tests/crate_paths.rs` drift test (#34 creates that test).

## unsafe
None. No Miri module.

## Dependencies
`syn`, `quote` and `proc-macro2`, the same `[workspace.dependencies]` entries as `exitium_reflect_derive` (`MIT OR Apache-2.0`, compile time only). No workspace crate.

## wasm
In `NATIVE_ONLY` in `xtask/src/ci.rs`, like `exitium_reflect_derive`: a proc macro runs on the host. The code it generates must compile on wasm32, which the `exitium_ecs` wasm build checks.

## Benchmarks
None. It runs at compile time. Tests check the generated token streams with `proc-macro2` (no ecs dependency), and `exitium_ecs`'s integration tests use the derives (item 16).
