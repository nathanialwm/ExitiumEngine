# exitium_ecs

Archetype SoA ECS: entities, components, queries, change detection. Spec: `docs/specs/ecs-storage-queries.md`. Read it before editing. The crate is still a stub. Hottest and riskiest code in the engine (INTERVIEW R11).

## Public API
- Game-facing types go through the `exitium` facade. What is re-exported is decided in the first facade PR (a high-risk surface).
- `Component: Send + Sync`. `#[derive(Component)]`, `#[derive(Resource)]` and `#[derive(Event)]` live in the sibling proc-macro crate `exitium_ecs_derive` and are re-exported here (`ecs-scheduler.md`, items 15 and 16). `#[derive(Reflect)]` never implements them. `ReflectComponent` lives here too (hook: #50).
- `QueryData` and `QueryFilter` are sealed. No sparse sets, hooks or `Or<>` in v1.
- Scheduler, `Commands`, resources, events: `TODO(spec #22)`.

## Invariants
- `Entity` is 8 bytes (`RawHandle` layout, `NonZeroU32` generation), so `Option<Entity>` is 8 bytes. Generation 0 is rejected.
- Structural change needs `&mut World` and happens at sync points. **Columns never reallocate during a parallel phase.**
- A parallel task builds references only for its own rows. Nothing returns `&mut Column` or a whole-column `&mut [T]`.
- Ticks: `Mut<T>` flags only on `DerefMut`, and `get*` burn no tick. Pending amendments, not merged (`get_mut` window, sweep polling, MCP `as_of`): #79. `Entity` reflection: pending #78 (the merged spec has it as a derived struct).

## unsafe
Exactly three designated modules: `storage/column.rs`, `world/cell.rs`, `query/fetch.rs`. Everything else keeps the deny. `// SAFETY:` on every block. Each module's `//!` lists its invariants. The whole crate's tests run under Miri, so keep them Miri-friendly. Extra reviewer scrutiny (ADR-0005).

## Dependencies
Declared by intake 1 (#156), so ECS issues never edit the manifest: `exitium_core`, `exitium_reflect` (the hook), `exitium_tasks` (`parallel_for`), `exitium_profiler` (spans) and `exitium_ecs_derive`. No external crates; `criterion` is dev-only. No edge to `exitium_serial` (roadmap C7), `exitium_app` or any other runtime crate. The `profiling` feature (off by default) forwards to `exitium_profiler/profiling`; #65 adds `exitium_tasks/profiling` to it.

## wasm
Must build for `wasm32-unknown-unknown`, also with `profiling` (a `FEATURE_CHECKS` entry in `xtask/src/ci.rs`). `par_iter_mut` falls back to sequential through `exitium_tasks`.

## Benchmarks
`benches/ecs.rs` (#51, #52) and `benches/scheduler.rs` (`ecs-scheduler.md` item 18), both declared in the manifest and empty placeholders until those issues fill them. Storage benches follow the storage spec's Performance table. Compare against a plain `Vec` AoS loop and a hand-written SoA baseline. Cases: iterate 1 to 4 components, `Changed`, `par_iter_mut` (4 threads), spawn/despawn, add/remove, `get`, tick sweep. Memory is tracked against the 4-thread, 8 GB min-spec profile (#66).
