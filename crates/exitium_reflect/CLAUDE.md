# exitium_reflect

Runtime type info. One `#[derive(Reflect)]` feeds the inspector, serialization, Luau and MCP schemas (design rule 2). Spec: `docs/specs/reflect-model.md`. Read it before editing. Built in slices #31 to #37 and #50; #31 landed the model (`info`, `attributes`), the `Reflect`/kind traits (`reflect`, `kinds`), the registry and type data (`registry`), transparent resolution (`schema`) and the primitive `Value` impls (`primitives`).

## Public API
- Metadata is read-only. Reflection supplies the primitives (`apply`, `path_mut`, `clone_boxed`) and serializers call them directly. Editor, MCP and Lua mutations built on them go through command-bus commands (design rule 3).
- Reflection stays JSON-free. `TypeInfo` to JSON Schema lives in `exitium_mcp`.
- Re-exported as `exitium::reflect` by the facade (a high-risk surface).
- Not reflectable in v1: sets, `usize`/`isize`, borrowed fields, trait objects. `Handle<T>` has no impl (only `RawHandle`).

## Invariants
- Reflected types are `Send + Sync`. `TypeInfo` is immutable `'static` data. Registration is idempotent and order-independent.
- The schema hash and the per-type `version` are part of the persisted format. Changing what is hashed is a format change. The spec defines what the hash covers.
- Core types (`Num`, `Guid`, `NonZeroU32`, `RawHandle`, glam) get hand-written `Reflect` impls here (orphan rule). `Num`, `Guid` and `NonZeroU32` are validated `Value` kinds (amended by #78): every write goes through `set_value`, which runs the type's checking constructor and stores nothing on error. `Entity` is hand-written in `exitium_ecs`. Pinned engine names are unqualified.
- A `Value` is read only through `value_ref()` and written only through `set_value()`; `set`, `apply` and `from_reflect` route through them. Never downcast a leaf to its bare primitive.
- `Component` and `Resource` belong to `exitium_ecs`. The derive never implements them.
- Migration decoding of old binary files is decided in `TODO(spec #24)`.

## unsafe
None, and no Miri module. Downcasting uses `std::any::Any`. Leaked `TypeInfo` for generics uses `Box::leak`.

## Dependencies
`exitium_core` and `exitium_reflect_derive` (declared by intake 1, #156), no external crates, no `serde`; `criterion` is dev-only. Serializers walk reflection directly. The direction is `ecs`, `serial`, `data`, `script`, `mcp`, `editor` depend on reflect, never the reverse.

## wasm
Must build for `wasm32-unknown-unknown`. The golden-vector tests run natively. A wasm run is an open question.

## Benchmarks
`benches/` per the spec's Performance table: `type_info`, registry lookup by `TypeId` and name, path access, `apply`, `clone_boxed`, leaf walk, `shallow_hash`, `deep_hash`. One bench per row. Conventions: `docs/benchmarks.md`.
