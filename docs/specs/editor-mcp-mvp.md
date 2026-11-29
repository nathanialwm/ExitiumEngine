# Spec: Command bus, editor shell and MCP server (Jam MVP)

- Issue: #110. Amended by #236 (2026-11-29): `scene_save`, `scene_new`, `scene_load`, `asset_import` and `asset_register` join the Play refusals (D16). Amended by #245 (2026-11-29): `play_stop` restores the `Scenes` resource from a copy taken at `play_start`, and the two scene refusals say whether they can be loosened. Amended by #248 (2026-11-29): `play_stop` discards the scene loads the game left pending, through the `SceneLoadHook` resource of `exitium_scene`. Amended by #206 (SP10 of `mvp-roadmap.md`, 2026-11-29): the 12 data tools and 11 prefab tools, the Play refusal of file-writing commands, the failed-undo rule, the instance snapshot codec, `prefabs` in the scene tools, the Data Asset and Prefab panel contract and the tool-count re-check. Amended by #256 (2026-11-29): `prefab_save` of an instance into its own prefab re-bases the instance with `rebase_instance`, and `prefab_flatten` with `deep` returns the `renamed` list. The source of the contract is `docs/specs/data-assets-prefabs.md` ("MCP / editor surface", "Downstream adjustments"). Amended by #263 (2026-11-29): DP8 names the holder of the `after_write` seam and makes the failed-load test a unit test in `tools/prefab.rs`, and the Prefab panel contract row mentions the `renamed` display. Amended by #267 (2026-11-29): `prefab_save` names the `RebaseError` branch (`NotAnInstanceOf`, `NodeGone`) beside `SavedNotLoaded`, and DP8 tests `NotAnInstanceOf` through `prefab_save`. Amended by #270 (2026-11-29): `prefab_save` of an instance of a variant uses `write_prefab_variant`, rebases with that writer's `node_ids` and refuses an outdated instance with `InstanceOutdated`, and DP8 tests both through `prefab_save`. Amended by #274 (2026-11-29): `prefab_save` refuses an outdated instance with `InstanceOutdated` for a root prefab target as for a variant target (D24 of `data-assets-prefabs.md`), checked before `NestedOutdated`, and the outdated marker, `PrefabStatus.outdated_instances` and `prefab_refresh` without an `entity` follow that spec's one definition of an outdated instance. Amended by #280 (2026-11-29): the "Outdated instance" bullet names the recount owner and its callers, `prefab_refresh` without an `entity` skips and reports an outdated untracked instance (a refused count plus a capped list), DP7 asserts the one recount and that rule and builds its setups with the Rust API, and DP8's untracked cases use `instantiate_prefab` with `SpawnOptions { track_origin: false }`.
- Crates: `exitium_command` (new), `exitium_editor`, `exitium_mcp` (touchpoints: the `exitium` facade, and every merged Jam MVP spec through its "MCP / editor surface")
- Status: draft. Owner-approved: the contract in `docs/specs/jam-mvp.md` (an agent builds a game through MCP, a human refines it in the editor, the editor is a feature of the game binary built on egui, `exitium_mcp` is a separate stdio process that talks to the running editor over localhost). Everything else here is the author's proposal. The cross-spec rules C1 to C6 and the Stage 3 rulings are orchestrator rulings, not owner decisions.

## Goal

Specify the three crates that make the "agent parity" rule (CLAUDE.md, design rules 1 to 3) real for the Jam MVP:

- **`exitium_command`**, a runtime crate (it builds for wasm32), holds the command bus: typed commands and read-only queries that are reflected structs, a registry, undo and redo, merging, and the wire types of the live-control protocol. It is usable without the editor, so physics and UI register their own commands in it.
- **`exitium_editor`** is a feature of the game binary (`--features editor`, through the facade). It hosts the live-control server, the host tools (scene, assets, play control, screenshots, logs) and an egui shell on wgpu. The server also runs headless, without a window.
- **`exitium_mcp`** is a separate native process that speaks MCP over stdio to the agent and the live-control protocol over localhost to the running game. It knows no game type: its tool list is the list the running game reports.

The one rule that holds the design together: **every editor action is a registry entry (a command or a query) that the egui shell and the MCP client both call by name.** The shell never mutates the world on its own, and the MCP crate never lists a tool the game did not report. So an editor feature cannot ship without its tool, and a new command in any crate appears as a tool without an edit to `exitium_mcp`. This is also what lets the Stage 3 lanes stay independent (jam-mvp.md, "Why it passes").

This spec also fixes, for each merged spec, how its "exposure" list is built generically (see "MCP / editor surface"), and names the gaps it found in those specs and in the roadmap.

## Non-goals

- Luau, a script front end for the bus, or replay files. Commands are typed and serializable, so these can be added later (design rule 5). `CommandBus::enqueue` is the seam a script would use.
- Docking, detachable windows, saved layouts. The MVP shell has a fixed layout (open question 5).
- A game view inside the editor (the main camera rendered into a panel). The viewport shows the scene view (open question 4).
- UI WYSIWYG editor, profiler panel, offline MCP tools (docs and API query, schema dump without a running game). All are epic #6 and cut from the MVP by the roadmap ("Scope cuts"). `project_run` with `headless` gives an agent the schema without a window. (The Data Asset editor is no longer on this list: the full MVP roadmap restores it, and its contract is under "Data assets and prefabs".)
- Editing systems or schedules (ecs-scheduler.md non-goal): gameplay is Rust.
- Remote control. The server binds loopback only and has no option to do otherwise. The editor, MCP and CLI are native Windows only (the contract).
- Persisting the undo history across runs, and merging history across processes.
- An MCP transport other than stdio (streamable HTTP, SSE), MCP prompts, resources and sampling. Tools only.

## Design

### Decisions at a glance

| Id | Decision | Why |
|---|---|---|
| D1 | A command or query is a **reflected struct** (`Reflect + FromReflect + Clone`). Its fields are the tool's input, `#[reflect(skip)]` fields hold the undo state `apply` captures, and the doc comments become the tool description. | Reflection is the schema source (rule 2). The same struct is built from an MCP call, from an egui widget and from a test. |
| D2 | Values travel as **`RawJson`** (a validated string newtype holding JSON text) inside the generic commands (`SetField`, `InsertComponent`, ...). The command binds it to the target's `TypeInfo` when it applies. | The target type is known only once the entity and the path are resolved, so a value cannot be bound while the call is parsed. JSON text is also what the history shows. The egui shell writes a reflected value to JSON with the same writer. |
| D3 | The bus **applies only outside schedules**, at the frame's boundary hook (app-platform.md). Game code that wants an authoring command calls `CommandBus::enqueue`, which applies at the next boundary. | ecs-scheduler.md ("Boundary with the Phase 4 command bus"). One fixed point per frame (jam-mvp.md, Threading). |
| D4 | **One registry, two kinds:** `Command` (mutates, normally undoable) and `Query` (reads, never mutates), both returning a `Step` that may say "not done yet" (`Wait`). `play_advance` and the screenshot use `Wait`; nothing else does. | The web and the single-threaded loop cannot block (render-v1.md "Readback"). Deferred completion is the only model that works. |
| D5 | The **tool list is the registry.** `schema.get` returns every tool with an input schema derived from `TypeInfo`. `exitium_mcp` forwards `tools/call` by name. Plugin crates register their own commands (`exitium_command` is a runtime crate, so physics and UI depend on it). | C3 and C4. No crate hand-writes a tool, and the MCP crate never changes when a command is added. |
| D6 | **Protocol:** JSON-RPC 2.0 messages, one per line (NDJSON), over a TCP socket on `127.0.0.1`, a random 128-bit token in the first message, protocol version 1. | std only on the game side (no async runtime in the game), debuggable with any line tool, and a browser cannot speak it. |
| D7 | **MCP SDK: `rmcp` 3.11.0**, server side only, with `ServerHandler::list_tools` and `call_tool` written by hand (the `#[tool]` macros are for static tool sets). It lives in `exitium_mcp` only, and brings `tokio` there. | The MCP spec moves (protocol versions, structured content, progress). Alternative rejected: a hand-written JSON-RPC server (about 400 lines, no `tokio`). Fallback if the MC1 spike fails: that alternative. |
| D8 | **egui 0.37.0, egui-wgpu 0.37.0, egui-winit 0.37.0**, with default features off (no `default_fonts`: its licences fail `deny.toml`). The editor draws through a **surface overlay hook** in `exitium_render` (gap X1) on the game's own device. | Versions agree with wgpu 30.0.2 and winit 0.30.13 (see "Dependencies"). One device, one surface (render-v1.md "Editor"). |
| D9 | **Edit, Play, Paused.** The game starts paused in Edit. Play snapshots the active scene (and opted-in resources) in memory, Stop restores it and clears the undo history. | The issue's play semantics. History entries name entities that Stop recreates with new ids, so they cannot survive it. |
| D10 | **Scene commands live in `exitium_editor`, not in `exitium_command`.** The editor may depend on scene, assets, render and platform (C3); the command crate may not (it would add edges among runtime crates, C1). | Keeps `exitium_command` at core, ecs, reflect and serial. |
| D11 | **The editor never mutates the world from GUI code.** GUI functions receive a read-only view and an `ActionSink`; the sink queues `(tool name, arguments)` pairs that the boundary hook submits through the same entry point the server uses. | Parity by construction (see "Parity test"). |
| D12 | The e2e and parity tests drive the **`exitium_mcp` binary as a subprocess**. The editor crate has no dependency or dev-dependency on `exitium_mcp`. The test finds the binary from `current_exe()` (see "Test plan"). | C3. |
| D13 | Plugin crates register through `register_command::<C>(world)` and `register_query::<Q>(world)`, plain functions on `&mut World`. `exitium_command` has no `Plugin` and no edge to `exitium_app`; the registry is created on first use. | The same shape as `exitium_scene` (assets-scene-export.md D7). |
| D14 | **The `editor` feature is the facade's** (C2). The editor crate has no `main`; its `src/main.rs` stub is removed. A game starts the editor with `cargo run --features editor`. | The contract. |
| D15 | A subtree that holds a prefab instance is **snapshotted as `write_scene` text** (`SaveScope::Entities`) and restored with `instantiate`, through a `SubtreeCodec` that the editor installs. Never component by component. The undo of `ecs_despawn_entity` and of `prefab_refresh` use it. | `InstanceOrigin` is not reflected, so a reflected snapshot would lose it and the restored instance could not be refreshed or saved as an instance (data-assets-prefabs.md "Instance origin"). `exitium_command` has no scene edge (C1), so the editor supplies the codec. |
| D16 | **Commands that put play-time state into a data, prefab or scene file, add, move or remove a data or prefab asset, or change which scene is active, are refused in Play** (Playing or Paused). Ten refuse for every argument: `data_save`, `data_create`, `data_remove`, `prefab_save`, `prefab_create`, `prefab_flatten`, `prefab_remove`, `scene_save`, `scene_new`, `scene_load`. Four refuse by the asset's kind: `asset_import`, `asset_register`, `asset_remove` and `asset_rename` when it is `Data` or `Prefab` (the same files and store entries by another route). That is 14 entries. `asset_set_settings` and the other kinds of the four asset tools run in Play. The error is `validation_failed` with the hint "call play_stop". | A file written in Play would put play-time state in the project, and these commands have no journal (data-assets-prefabs.md D10). `prefab_remove` is refused too because Stop instantiates the scene again against the store. `scene_new` and `scene_load` change which scene is active. Stop restores `Scenes` itself (#245, see `play_stop`), so these two no longer protect Stop: they keep `EditorState.scene_path` and `dirty` and the agent's edit-time scene stable, and they can be loosened later (see their rows). The per-tool reasons are in the table of the "Refused in Play" bullet. |
| D17 | **A failed undo or redo drops its entry** from the stack and returns `undo_failed` with the reason. **A disk reload of a data or prefab asset drops that guid's entries.** | An entry that can never run must not trap the user on top of it (`StaleEdit`, data-assets-prefabs.md "Undo and dirty"). |

### Crate map and dependency graph

```
exitium_command/ (src/, a runtime crate, builds for wasm32)
  lib.rs
  error.rs        CommandError, ErrorCode
  command.rs      Command, Query, Step, UndoKind, Cx, QueryCx
  registry.rs     CommandRegistry, ToolInfo, register_command, register_query
  bus.rs          CommandBus, History, Journal, Origin, SubmitOptions, entity remap
  builtin/
    entity.rs     SetField, InsertComponent, RemoveComponent, SpawnEntity, DespawnEntity, Reparent, SpawnHooks, CommandConfig
    resource.rs   InsertResource, RemoveResource, SetResourceField, SendEvent
    queries.rs    ecs_get_stats ... ecs_get_component (entities), ecs_list_schedules ... ecs_list_events
    reflect.rs    reflect_list_types, reflect_get_type, reflect_dump_schema, reflect_get_schema_hash, serial_parse_text, serial_write_text
  json.rs         RawJson, reflected value to and from JSON (the serial-text-format.md mapping table)
  schema.rs       TypeInfo to JSON Schema 2020-12, ToolDef list, schema revision
  protocol.rs     wire types, framing, error codes, constants (shared with exitium_mcp)

exitium_editor/ (src/, native only)
  lib.rs
  server/         accept, handshake, reader and writer threads, queue (no World access)
  live.rs         LiveControlPlugin, boundary hook, dispatch, pending replies, discovery file, run_headless
  tools/          host tools: scene.rs, assets.rs, play.rs, render.rs, state.rs, log.rs; Stage 5: data.rs, prefab.rs
  console.rs      tracing layer and ring buffer
  gui/            egui shell: mod.rs (context, input, overlay), widgets.rs (reflection to widgets),
                  hierarchy.rs, inspector.rs, panels.rs (console, history, assets, systems), viewport.rs, actions.rs
  assets/fonts/   Roboto-Regular.ttf (v2.138, Apache-2.0) and LICENSE-Roboto.txt
exitium_mcp/ (src/, native only)
  lib.rs  main.rs   stdio MCP server (rmcp), tool table
  live.rs           protocol client, discovery
  ops/              project_build, project_test, project_run, project_stop, project_status; project_new and export (Stage 4)
```

Dependency graph ("A -> B" means A depends on B), everything the three crates need, for the intake 2 PR (C5):

```
exitium_command  -> exitium_core, exitium_ecs, exitium_reflect, exitium_serial
exitium_editor   -> exitium_core, exitium_ecs, exitium_reflect, exitium_serial, exitium_app, exitium_command,
                    exitium_scene, exitium_assets, exitium_render, exitium_platform
                    (Stage 5, intake 3 (#158), for the data tools: exitium_data; not in intake 2)
exitium_mcp      -> exitium_command                      (and nothing else in the workspace)
exitium_physics  -> exitium_command                      (optional, feature `plugin`; already in physics-2d.md)
exitium_ui       -> exitium_command                      (feature `plugin`; already in ui-mvp.md)
exitium (facade) -> exitium_command (normal), exitium_editor (optional, feature `editor`)
```

- **No edge among the runtime crates** (C1): `exitium_command` has no edge to scene, assets, render, platform, physics, audio, ui or app; the editor reaches them (C3) and nothing reaches the editor except the facade's optional edge.
- **`exitium_mcp` depends on no editor, facade or plugin crate** (C3), and the editor does not depend on `exitium_mcp` (D12). `exitium_mcp -> exitium_command` is for the `protocol` module only (it uses no ecs or reflect type), so the MCP binary links the command crate but never touches a world.
- **The editor has no edge to `exitium_physics`, `exitium_ui` or `exitium_audio`.** Their components, resources, events and commands are reached through reflection and the registry (they register themselves). The audio panel is the generic resource inspector over `AudioSettings`.
- `exitium_command -> exitium_serial` exists because the JSON mapping calls serial's `leaf` helpers, so the spelling of a number can never differ between text and JSON (serial-text-format.md, "JSON mapping"). serial has no edge to ecs, so there is no cycle.
- **`NATIVE_ONLY` crates:** `exitium_editor` (egui-winit, a TCP server and a native window; already listed), `exitium_mcp` (a stdio process on `tokio`; **intake 2 adds it**) and `exitium_cli` (already listed). Not native only: `exitium_command` (physics and UI depend on it, and a shipped game links them), so it builds for wasm32 with no `cfg` and no thread, socket or file in it. The facade builds for wasm32 with `editor` off. (`xtask` and `exitium_reflect_derive` stay listed as they are.)

### The command model (`exitium_command`)

#### Traits

```rust
/// A typed, reflected edit. The fields are the tool input; `#[reflect(skip)]` fields hold undo state.
pub trait Command: Reflect + FromReflect + Clone + Send + 'static {
    const NAME: &'static str;                       // "ecs_set_field": the registry key and the MCP tool name, `<domain>_<verb>`
    type Output: Reflect + Send + 'static;          // reflected, so the tool has an output schema; `()` for none
    /// Validate first, mutate last: on `Err` the world is unchanged (the bus checks this in debug builds and in tests).
    fn apply(&mut self, cx: &mut Cx<'_>) -> Result<Step<Self::Output>, CommandError>;
    /// Reverse the last successful `apply`. Called only when everything applied after it has been undone.
    /// Same contract as `apply`: validate first, change nothing on `Err`. A multi-step undo rolls back its earlier steps before it returns `Err` (see "Multi-step undo").
    fn undo(&mut self, cx: &mut Cx<'_>) -> Result<(), CommandError>;
    /// Undoable unless it says otherwise. May depend on the instance and the world (`SetResourceField` on a view resource).
    fn undo_kind(&self, _world: &World) -> UndoKind { UndoKind::Undoable }
    /// Fold a later command of the same type and gesture into this one. Default: never.
    fn merge(&mut self, _next: &Self) -> bool { false }
    /// Rewrite entity ids held in undo state after a despawn undo or redo changed them. Default: walks the reflected fields.
    fn remap(&mut self, map: &EntityRemap) { remap_reflected(self, map) }
    /// The asset guids this entry's undo state is tied to (a `DataEdit`, a `PrefabEdit`, an `AssetEdit`). Default: none.
    fn asset_guids(&self) -> Vec<Guid> { Vec::new() }
}
pub enum UndoKind { Undoable, NotUndoable }          // NotUndoable: recorded in the journal only (see "The bus")

/// A read. It must not change observable state: no component or resource change stamp, no entity or archetype count
/// (see "Failure" for how the bus checks it). The one allowed side effect is minting a change cursor (`ecs_query_entities`).
pub trait Query: Reflect + FromReflect + Clone + Send + 'static {
    const NAME: &'static str;
    type Output: Reflect + Send + 'static;
    fn run(&self, cx: &mut QueryCx<'_>) -> Result<Step<Self::Output>, CommandError>;
}
/// `Wait` is polled at every later boundary until it is done or its deadline passes (default 30 s, `timeout`).
pub enum Step<T> { Done(T), Wait(Box<dyn Waiter<T>>) }
pub trait Waiter<T>: Send { fn poll(&mut self, world: &mut World) -> Option<Result<T, CommandError>>; }
```

- `Cx` gives `&mut World`, the `TypeRegistry` read guard (one per submit, never a second: reflect-model.md "Threading model"), the `Origin`, the `EntityRemap` and `SpawnHooks`. `QueryCx` gives `&mut World` too: a query may refresh a cache (a UI layout pass for `ui_get_tree { fresh }`), but only through `bypass_change_detection`, which the stamp check below enforces.
- A `Command` that returns `Wait` must be `NotUndoable`: the bus answers `internal` when an undoable command returns `Wait`, and a test over every registered command asserts it never happens.
- `Output` and the input struct register their types in the `TypeRegistry`, so `reflect_get_type` and the schemas see them. Entities are written `"42v1"` (the text form), vectors as the reflect mapping says.
- `merge`, `remap` and `asset_guids` are the non-obvious hooks. Everything else is `apply` and `undo`.

#### Registry

```rust
pub fn register_command<C: Command>(world: &mut World);    // creates the CommandRegistry resource on first use
pub fn register_query<Q: Query>(world: &mut World);
pub struct ToolInfo {
    pub name: &'static str, pub kind: ToolKind /* Command | Query */, pub doc: &'static str,
    pub input: TypeId, pub output: TypeId, pub undo: UndoPolicy /* Always | Never | PerInstance */,
    pub read_only: bool, pub destructive: bool,        // MCP annotations; destructive = despawn, remove, replace
}
```

Registration is plain and explicit (no link-time magic; it fails on wasm, reflect-model.md "Registry"). A duplicate name is an error that names both types. The registry has a `revision: u64` that every registration bumps. The server also watches the `TypeRegistry` type count, so a type registered late (a plugin added at run time) changes the schema revision and the MCP client refreshes (`notify.schema_changed`).

#### The bus

`CommandBus` is a resource. The host calls it outside schedules: `submit` applies now, `enqueue` queues for the next boundary (a system may call `enqueue`; it never applies from inside a run). **Who drains the queue.** `exitium_command` has no `Plugin` (D13), so it cannot install a hook itself. `CommandBus::drain(&mut self, world)` applies the queue in order and is the one entry every host calls. A host announces itself with `CommandBus::attach_host(world)`, and until one has, `enqueue` returns `CommandError::NoHost` instead of queueing into the void. Two hosts exist: `LiveControlPlugin` (the live-control hook calls `drain`, so a game with the editor needs nothing else) and the facade's `DefaultPlugins`, which installs a plain boundary hook that calls `drain` in **every** build, with or without the `editor` feature (issue FH0). So a shipped game that never loads the editor still drains its bus; only the editor builds add the server.

```rust
impl CommandBus {
    pub fn submit(&mut self, world: &mut World, cmd: Box<dyn DynCommand>, opts: SubmitOptions) -> Result<Outcome, CommandError>;
    pub fn submit_by_name(&mut self, world: &mut World, name: &str, args: &dyn Reflect, opts: SubmitOptions) -> Result<Outcome, CommandError>;
    pub fn enqueue(&mut self, cmd: Box<dyn DynCommand>, opts: SubmitOptions) -> Result<(), CommandError>;   // NoHost until attach_host
    pub fn drain(&mut self, world: &mut World) -> Vec<Result<Outcome, CommandError>>;                       // called by a boundary hook
    pub fn attach_host(&mut self, world: &mut World);
    pub fn undo(&mut self, world: &mut World, steps: u32) -> Result<UndoReport, CommandError>;
    pub fn redo(&mut self, world: &mut World, steps: u32) -> Result<UndoReport, CommandError>;
    pub fn batch(&mut self, world: &mut World, cmds: Vec<Box<dyn DynCommand>>, label: &str, atomic: bool) -> Result<Vec<Outcome>, CommandError>;
    pub fn journal(&self, since: u64, limit: usize) -> &[JournalEntry];
    pub fn clear_history(&mut self);   // play stop, scene replace
    pub fn drop_history_for(&mut self, guid: Guid) -> usize;   // entries of both stacks whose `asset_guids()` names it; returns the count
}
pub struct SubmitOptions { pub origin: Origin /* Editor | Mcp | Host */, pub gesture: Option<GestureId>, pub timeout: Option<Duration> }
pub struct Outcome { pub seq: u64, pub output: Box<dyn Reflect>, pub warnings: Vec<String>, pub tick: u64 }
```

- **Where it runs.** `submit` returns `CommandError::InSchedule` when `exitium_ecs::current_system()` is `Some` (ecs-scheduler.md "Panic context"): the bus never applies while a schedule runs. The server and the shell call it from boundary hooks.
- **History.** An undo stack and a redo stack of `Box<dyn DynCommand>` plus the captured undo state, capped at 1,000 entries and 16 MiB (an estimate from `size_of_val` and snapshot sizes); the oldest entry goes first. A new undoable command clears the redo stack.
- **Multi-step undo.** `undo` changes nothing on `Err`, which a command with two effects keeps by **ordering and rollback**: it runs the step that validates first (a store step such as `DataStore::apply_edit` checks `StaleEdit` before it changes anything), then the step that can fail for outside reasons (a file move); if the second step fails, the command runs the inverse of the first before it returns `Err`. So `data_create` undoes as `DataStore::remove` then `remove_asset`, and `data_remove` undoes as `apply_edit` then the move back from `.trash/`, and a failed move leaves the store as it was. `prefab_create` and `prefab_remove` undo the same way: `prefab_create` removes the `PrefabStore` entry (`PrefabStore::remove`) and then the file (`remove_asset`), and `prefab_remove` applies its `PrefabEdit` first and then moves the file back from `.trash/`; a failed second step runs the inverse of the first. If the rollback itself fails, the error is `rollback_failed` with what is left in `message`, and the bus clears the history, as it does after a panic, because the undo state can no longer be trusted. A **`command_batch` entry** is undone as one unit: its sub-undos run in reverse order, and on the first failure the sub-undos that already ran are applied again in forward order, so the world returns to its state before the undo; the entry is then dropped and `undo_failed` names the failing sub-command and says "rolled back" (or `rollback_failed` as above). The same holds for redo.
- **Failed undo and redo.** When an entry's `undo` (or, on redo, its `apply`) returns `Err`, the bus **drops that entry** from the stack it was on, leaves every other entry alone, journals the failure, and returns `undo_failed` with the command's reason in `message` and the hint "the entry was dropped; the next undo applies to the entry below". An entry that failed once fails again, because the state it needs is gone, so keeping it would trap the user on top of an entry that can never run. With `steps > 1` the steps before the failure stay applied, and `message` says how many ran ("2 of 3"). The data and prefab commands are the main source: `DataError::StaleEdit` and `PrefabError::StaleEdit` mean the entry changed since the edit was recorded, and the command returns them from `undo` as this error.
- **Disk reloads drop entries.** `DataChanged` and `PrefabChanged` are sent only when `load_text` applies text that came from disk: never for an in-memory edit, an undo, or the editor's own save (`note_own_write` filters that one). Before it applies its queue, the live-control hook reads the events of the previous frame and calls `drop_history_for(guid)` for each guid they name, and logs the count at info level. A reload of a base also names its dependents, so their entries go too, which is conservative. `StaleEdit` stays the safety net for anything that slips past.
- **Journal.** A ring of the last 1,000 entries of everything that ran. Each entry holds the sequence number, the origin, the tool name, a `clone_boxed` copy of the command, the result or error code, the undo class and the frame. `NotUndoable` commands (`SendEvent`, `ApplyImpulse`, `UiClick`, an audio event, a view edit) are journalled, are **not** on the undo stack and do **not** clear the redo stack: they are runtime actions, not authoring edits. This answers physics-2d.md and ui-mvp.md open question 7.
- **Gestures and merging.** The shell sets `SubmitOptions.gesture` while a mouse button is held (a slider or gizmo drag). Consecutive commands of one type with the same gesture id and `merge() == true` fold into the top history entry, so a drag is one undo step. There is no clock. An MCP call has no gesture and never merges.
- **Groups.** `batch` runs a list as one history entry (`command_batch` is its tool). With `atomic` it stops at the first error and undoes what ran, in reverse; if an undo fails too the error is `rollback_failed` and the report lists what is left. An atomic batch may contain only undoable commands.
- **Failure.** A command validates, then writes. `apply` returning `Err` leaves the world unchanged (the debug check and the tests compare entity and archetype counts, every component and resource change stamp, and a reflective dump); a command that cannot promise it (it applies a non-atomic reflected `apply`, reflect-model.md "Apply semantics") takes a `clone_boxed` snapshot first and restores it. The error is a `CommandError { code: ErrorCode, message, path: Option<String>, expected, found, hint }`, never a panic. A panic in a command is a bug: native builds catch it at the bus, report `internal`, and clear the history (its undo state is not trustworthy).
- **Queries change nothing.** The check for a query is the same as for a failed command: counts, stamps and the reflective dump are equal before and after. The one allowed exception is `ecs_query_entities`, whose first page mints a change cursor with `increment_change_cursor()` (ecs-storage-queries.md); a cursor is not a stamp on any row, so it is not compared. `World::run_system_once` runs (used for hierarchy edits) are commands' business, not queries'.
- **Entity remap.** Undoing or redoing a despawn respawns the entities with **new ids** (the generation is gone, ecs-storage-queries.md). The bus keeps an `EntityRemap { old -> new }` and applies it in two places. (1) **History:** it calls `remap` on every undo and redo entry, so a later `SetField` on the old id still finds the entity; `remap_reflected` walks reflected fields for `Entity` values, and commands whose undo state is skipped from reflection override `remap` (the despawn and insert snapshots do, through `remap_value(&mut dyn Reflect, &EntityRemap)`). (2) **Live references:** `rewrite_live_references(world, &EntityRemap)` walks every component and resource whose type contains an `Entity` (the registry computes that set once per type from `TypeInfo`) and rewrites values equal to an old id, so a `Target(Entity)` on another entity points at the respawned one again. A despawn leaves such a value holding the old, dead id, which is what makes the rewrite possible. Components with no `ReflectComponent` cannot be walked: the despawn result warns about them, as it does for unreflected components. The same function is used by `play_stop` (below). Cost is O(components that hold an `Entity`), not O(world).
- **Writes stamp the current tick** (ecs-scheduler.md): bindings and `Changed<T>` see an editor edit, an agent edit and an undo identically.

#### Boundary with ECS `Commands` (ecs-scheduler.md #22)

| | `Commands` (`exitium_ecs`) | Command bus (`exitium_command`) |
|---|---|---|
| Producers | systems, during a run | editor, MCP, tests, and host code (a system may only `enqueue`) |
| Form | closures, not serializable, no undo | reflected structs, serializable, with undo and a journal |
| Applies | at sync points inside a schedule run | at the boundary hook, never inside a run |
| Failure | skips dead entities and counts them | returns a typed error to the caller, world unchanged |
| Order | recorded order, then plan order | submission order |

The bus calls `World` methods directly and never records through `Commands`. `Commands` never records undo. Both stamp `world.change_tick()`. A bus command that spawns or despawns follows the reserve and flush rules of ecs-scheduler.md. Hierarchy changes use the same `Commands` helpers #49 defines (`set_parent`, `add_child`, `remove_child`, `despawn_recursive`), run through `World::run_system_once` exactly as assets-scene-export.md does for scene loading, so a reparent keeps `Parent` and `Children` consistent (app-platform.md: a raw overwrite of `Parent` is unsupported).

#### Built-in commands and queries (all generic over reflection)

| Name | Kind | Undo | What |
|---|---|---|---|
| `ecs_spawn_entity { components: [{ type_name, value }], name?, parent? }` | command | despawn (redo respawns, remap) | `world.spawn(())`, then `ReflectComponent::insert` for each, then `Parent` through the helper, then every `SpawnHooks` entry. Returns the entity. |
| `ecs_despawn_entity { entity, recursive: true }` | command | respawn from a reflected snapshot of the subtree (pre-order, old-to-new remap); **a subtree that holds a prefab instance is restored from `write_scene` text instead** (see "Subtree snapshots for instances") | Warns when an entity has components with no `ReflectComponent` (the same ignore list as scene save, `CommandConfig.internal_components`, set by the facade glue (FH1) from `INTERNAL_COMPONENTS`, to which FD2 adds `exitium_scene::InstanceOrigin`); the undo is then lossy and says so. |
| `ecs_insert_component { entity, type_name, value }` | command | previous value, or removal | `ReflectComponent::insert`; value bound to the type; an empty `value` uses `ReflectDefault`. |
| `ecs_remove_component { entity, type_name }` | command | re-insert the snapshot | |
| `ecs_set_field { entity, type_name, path, value }` | command | previous field value; merges within a gesture | Resolves the path on `&dyn Reflect` (reflect-model.md "Path access") and binds `value` to the field's `TypeInfo` **first**; only then `get_mut` and `as_reflect_mut` to write, so a rejected set flags nothing. |
| `ecs_reparent { entity, parent: Option<Entity> }` | command | previous parent | Cycle check; helpers above. |
| `ecs_insert_resource`, `ecs_remove_resource`, `ecs_set_resource_field { type_name, path, value }` | command | previous value or removal | `ReflectResource`; the write rules of `ecs_set_field`. **Journal-only when the type carries `custom(history = false)`** (view state such as `SceneView`, so a camera drag does not fill the history). |
| `ecs_send_event { type_name, value }` | command | none | `ReflectEvent::send`. Journal only. |
| `ecs_get_stats`, `ecs_list_components`, `ecs_list_archetypes`, `ecs_query_entities`, `ecs_get_entity`, `ecs_get_component` | query | | The storage spec's table, verbatim: `ecs_query_entities` pages by entity index and validates `changed_since`, `added_since` and `as_of` through `DynSince::{changed, added}`, so its typed errors are `cursor_expired`, `invalid_as_of`, `invalid_params`, `untracked_component`. `ecs_get_entity` also lists `unreflected: [names]` so an agent sees what it cannot edit. |
| `ecs_list_schedules`, `ecs_get_schedule`, `ecs_list_resources`, `ecs_get_resource`, `ecs_list_events` | query | | `ScheduleReport`, `ResourceInfo`, `EventInfo`, the last `RunReport` per label (ecs-scheduler.md "MCP / editor surface"). `ecs_get_stats` includes the last `RunReport`s. |
| `reflect_list_types`, `reflect_get_type`, `reflect_dump_schema`, `reflect_get_schema_hash` | query | | reflect-model.md's table. `reflect_get_type` returns the JSON Schema of one type; it is how an agent learns a value's shape, so the generic tools carry only `type_name` enums (see "JSON and schemas"). |
| `serial_parse_text { text, type_name?, mode }`, `serial_write_text { type_name, value }` | query | | `from_text_as` with its `TextError` and `TextWarning` JSON, and `to_text` or `to_document` (serial-text-format.md "MCP / editor surface"). |
| `command_undo { steps? }`, `command_redo { steps? }`, `command_history { since?, limit? }`, `command_batch { commands, label, atomic }` | built into the bus | | History is the journal; entries carry the command's JSON. |

`exitium_command` registers all of this through one function, `register_builtin(world)`, which `LiveControlPlugin` and the tests call. A game that never calls it links none of it, so a shipped game pays nothing for the generic tools.

#### Subtree snapshots for instances

A prefab instance carries `InstanceOrigin`, a component that is **not reflected** (data-assets-prefabs.md "Instance origin"). A reflected snapshot of an instance would lose it, and the restored entities could then not be refreshed, and would be saved as plain entities with `InstanceOriginMissing`. So the undo of a despawn never captures an instance component by component. `exitium_command` has no scene edge (C1), so the editor installs the capability:

```rust
/// Installed in `CommandConfig.subtree_codec` by `EditorPlugin`, which has the scene edge. `None`: reflected snapshots only.
pub trait SubtreeCodec: Send + Sync + 'static {
    /// `Some` when the subtree of `root` holds an entity with `PrefabInstance` or `PrefabNode`; `None` for an ordinary subtree.
    /// `registry` is the read guard `Cx` already holds: the codec never takes a second one (reflect-model.md "Threading model").
    fn capture(&self, world: &World, registry: &TypeRegistry, root: Entity) -> Result<Option<SubtreeText>, CommandError>;
    /// Instantiate the text again under `parent`. Returns the new entities in the order `capture` wrote them.
    fn restore(&self, world: &mut World, registry: &TypeRegistry, text: &SubtreeText, parent: Option<Entity>) -> Result<Vec<Entity>, CommandError>;
}
pub struct SubtreeText { pub root: Entity, pub text: String, pub entities: Vec<Entity> /* file order at capture */, pub warnings: Vec<String> }
```

- **The editor's implementation** calls `write_scene(world, registry, SaveScope::Entities(&[root]), ..)` with `prefabs: Some(store)` and reads `SavedScene.entities`; `restore` runs `ParsedScene::parse` and `instantiate` (the scene the root was a member of; a root that was not a member stays one). The command passes the registry from its `Cx`, so the whole call holds the one guard of the submit. `capture` reads `PrefabStore` from `&World`. `restore` needs `&mut World` and `Some(&PrefabStore)` at once, so it **takes the store out of the world for the call and puts it back on every path, the `Err` ones included** (a drop guard around `remove_resource` and `insert_resource`); a test checks the store is back after a failed restore. Every entity in the subtree is in the text, the non-instance children included, so a mixed subtree comes back whole. Nested instances are written as part of the outer instance, so there is no separate capture for them.
- **A node inside an instance.** Despawning a node `n` (it carries `PrefabNode`) does not capture `n` alone, because a node is only meaningful inside its instance. `capture` takes the **outermost** instance root above `n`, before the despawn. The undo despawns what is left of that instance's subtree and restores the captured text, so `n` and everything else come back with new ids. `SubtreeText.root` names the entity to despawn on undo.
- **Remap.** `SavedScene.entities` and the restored `SceneInstance.entities` are in the same order (data-assets-prefabs.md "Instances in a scene"), so zipping `entities` with the restore result is the `EntityRemap` of a despawn undo. The bus then applies it to history and to live references exactly as for any despawn.
- **Warnings** from the write (`PrefabNodeDetached`, `StaleEntryDropped`, `InstanceOriginMissing`) are returned in the command's `Outcome.warnings`, never dropped silently. A restored instance has a fresh `InstanceOrigin` and keeps its stale entries, so `prefab_refresh` and `scene_save` work on it.
- **Who else uses it.** `prefab_refresh` calls `capture` before it calls `refresh`, and its undo is the same despawn and `restore` (a refresh can spawn and despawn nodes, so it cannot be undone field by field). Copy and paste of entities is not in the MVP shell; if a later issue adds it (with its tool, rule 1), it uses the same codec.

#### JSON and schemas

`json.rs` implements the **serial-text-format.md "JSON mapping" table** by walking reflection and calling `exitium_serial::leaf` for every spelling. A text-form type (`Entity`, `Guid`) is a string. A reader accepts either spelling of an `i64` beyond 2^53. Binding is type-directed and collects up to 16 errors, each as `{ code, path, expected, found, hint }` (the path is in reflect path syntax, so it can be handed to `ecs_set_field`). The unit tests run every row of the table in both directions, and compare `JSON -> reflect -> text` with the text format.

`schema.rs` builds **JSON Schema 2020-12** from `TypeInfo`: structs are objects with `properties` in declaration order and `$defs` for shared types; `Option` is `anyOf [null, T]`; unit-only enums are string enums and data enums are externally tagged `oneOf`; text-form types are `{"type":"string","pattern":..}` (never the integer or object of their structure); `i64`, `u64`, `i128` and `u128` accept an integer or a decimal string; a plain float also accepts `"nan"`, `"inf"` and `"-inf"`; `range` becomes `minimum` and `maximum`, `tooltip` or the docs `description`, `default` `default`, `hidden` `x-exitium-hidden`, `custom(key)` `x-exitium-<key>`. A `RawJson` field with `custom(json = true)` is `{}` (any JSON).

The **generic tools carry names, not types:** `ecs_insert_component` has `type_name` with an `enum` of every registered component, `ecs_send_event` an `enum` of every reflected event, and so on; the shape of a `value` is fetched with `reflect_get_type`. This keeps the tool list small (budget below) while leaving nothing hand-written. Typed commands (`ui_set_field`, `physics_apply_impulse`, a game's own) carry their full reflected schema.

`ToolDef { name, title, description, input_schema, output_schema, kind, read_only, destructive, undo }` is the list `schema.get` returns. It is cached per `revision`.

### The live-control protocol

**Transport.** A TCP listener on `127.0.0.1`, port 0 (the OS picks) unless `EXITIUM_LIVE_PORT` is set. The address is not configurable: there is no way to ask for another interface. **Framing:** UTF-8 JSON, one JSON-RPC 2.0 message per line (`\n`, `\r\n` tolerated), at most `MAX_FRAME_BYTES = 16 MiB`; a longer line closes the connection with `frame_too_large`. The shared types and the codec are `exitium_command::protocol`.

**Discovery.** The token file is **per user, not per project directory** (a project may live on any drive, where other local users can often read it). The server writes `{ protocol, port, token, pid, started, game, headless, project }` by atomic rename, once it listens, to `<state>/exitium/live/<project-hash>.json`, and deletes it on a clean exit. `<state>` is `%LOCALAPPDATA%` on Windows, else `$XDG_STATE_HOME`, else `$HOME/.local/state`; the directory is created with the user's default ACL on Windows and mode `0700` (file `0600`) elsewhere. `<project-hash>` is the 64-bit FNV-1a hash, in 16 hex digits, of the project directory's canonical path (a 15-line function in `exitium_command::protocol`, shared by both sides, with a golden test). The project-path lookup stays in the MCP client: it takes the project from `--project`, `EXITIUM_PROJECT_DIR`, or by walking up from its cwd to a directory with `exitium.project`, hashes it, and reads that one file. A stale file (dead pid, refused connection) is `not_connected`. Nothing is written into the project tree, so no `.gitignore` entry is needed.

**Messages** (examples are the golden files):

```
-> {"jsonrpc":"2.0","id":1,"method":"hello","params":{"protocol":1,"token":"<32 hex>","client":"exitium_mcp 0.1.0"}}
<- {"jsonrpc":"2.0","id":1,"result":{"protocol":1,"engine":"0.1.0","game":"my_game","mode":"edit","schema_revision":7,"headless":false}}
-> {"jsonrpc":"2.0","id":2,"method":"schema.get","params":{}}
<- {"jsonrpc":"2.0","id":2,"result":{"revision":7,"tools":[{"name":"ecs_set_field","kind":"command","undo":"always","read_only":false,"destructive":false,"description":"..","input_schema":{..},"output_schema":{..}}]}}
-> {"jsonrpc":"2.0","id":3,"method":"tool.call","params":{"name":"ecs_set_field","arguments":{"entity":"42v1","type_name":"exitium_app::Transform2d","path":"translation.x","value":12.5},"timeout_ms":30000}}
<- {"jsonrpc":"2.0","id":3,"result":{"output":null,"warnings":[],"seq":41,"tick":1203}}
<- {"jsonrpc":"2.0","id":3,"error":{"code":-32000,"message":"entity 42v1 is not alive","data":{"code":"unknown_entity","path":"entity","expected":"a live entity","found":"42v1","hint":"call ecs_query_entities"}}}
<- {"jsonrpc":"2.0","method":"notify.schema_changed","params":{"revision":8}}
```

Methods: `hello`, `ping`, `schema.get`, `tool.call`, `bye`. Server notifications: `notify.schema_changed { revision }`, `notify.mode_changed { mode }`, `notify.bye { reason }`. Logs are pulled with the `log_tail` tool, not pushed.

**Error codes** (`error.data.code`, stable strings; the numeric JSON-RPC `code` is `-32000` for every tool error, and the reserved `-326xx` codes for malformed JSON-RPC): `invalid_params`, `unknown_tool`, `unknown_type`, `unknown_entity`, `path_error`, `type_mismatch`, `validation_failed`, `not_undoable`, `nothing_to_undo`, `undo_failed`, `rollback_failed`, `in_schedule`, `no_host`, `busy`, `timeout`, `unsupported`, `prefabs_pending`, `incompatible_protocol`, `unauthorized`, `frame_too_large`, `not_connected` (client side), `cancelled`, `internal`, and the three typed errors of `ecs_query_entities`: `cursor_expired`, `invalid_as_of`, `untracked_component`. `prefabs_pending` means a scene names prefabs that are not loaded yet: the call requested them and changed nothing, and `found` lists the guids (retry once they are `Ready`). `unknown_entity` means "this id is not a live entity" (never allocated, stale generation, or despawned); there is no separate "dead" code, and a malformed id string is `invalid_params`. The Rust `ErrorCode` enum is the single list: its `ALL` constant is what the golden file and the docs are built from, and a test runs every built-in command and query through its failure paths and asserts that each code it returns is in `ALL` and that each is documented here. A new code is additive.

**Versioning.** `PROTOCOL_VERSION` is a single integer. Removing or renaming a method or field, or changing its meaning, bumps it; adding an optional field, a method or a notification does not. Both sides ignore unknown fields and unknown notifications; an unknown method is `-32601`. A `hello` with another version is refused with `incompatible_protocol` naming both numbers, then the connection closes. `schema_revision` is separate: it changes when tools or types change, never the protocol.

**Security (localhost only).**
1. Loopback bind only, and a test asserts the bound address is `127.0.0.1`.
2. A **token** of 128 bits from `getrandom`, 32 hex characters, in the per-user discovery file only (never logged; compared in constant time). The first line must be a valid `hello` within 5 s, or the connection closes silently. A bad token closes the connection, and the third bad token in a row delays the next accept by 1 s.
3. A connection whose first bytes look like an HTTP request (`GET `, `POST `, `PUT `, `OPTIONS `) is closed without a reply, so a web page cannot probe the port with `fetch`.
4. **The handshake cannot starve the slot.** The accept thread only accepts and spawns a reader thread; it never reads. The 5-second hello deadline runs on that connection's own reader. The single client slot is taken **only after a valid `hello`**, so an unauthenticated connection never occupies it: a process that connects and stays silent blocks nobody. At most 4 unauthenticated connections exist at once (further ones are closed at accept), so silent connections cannot exhaust threads. After the handshake: one client at a time (a second valid `hello` gets `busy`), and a silent client is dropped after 60 s (the MCP client pings every 15 s).
5. At most 64 requests queued (`busy` beyond that); JSON nesting is limited to 128; a tool call that outlives `timeout_ms` (default 30 s) is answered `timeout`.
6. The channel is exactly as powerful as the agent already is. It exposes **registry entries only** (no eval, no shell, no raw memory); paths in scene and asset tools are relative to the project root, with `..` and absolute paths into `assets/` refused (`asset_import` may read a source file from anywhere, like a file dialog). The token, kept in a per-user directory, stops other local users and web pages. It does not stop other processes of the same user, or the agent: they can read the file, and anything running as that user can already do what the channel does.
7. A shipped game has no server: `editor` is off, and `exitium export` never turns it on (assets-scene-export.md).

### The editor (`exitium_editor`)

#### Embedding and the frame

```rust
pub struct LiveControlConfig {
    pub project_dir: Option<PathBuf>,   // None: EXITIUM_PROJECT_DIR, else the nearest ancestor of cwd with exitium.project
    pub port: u16,                      // 0, or EXITIUM_LIVE_PORT
    pub write_discovery: bool,          // true
    pub start_mode: StartMode,          // Edit (default) | Play, or EXITIUM_EDITOR_START=play
    pub request_budget: Duration,       // 4 ms of tool work per boundary
}
pub struct LiveControlPlugin(pub LiveControlConfig);       // server, host tools, builtin tools; no egui, no window
pub struct EditorPlugin { pub live: LiveControlConfig, pub gui: GuiConfig }   // LiveControlPlugin + the egui shell
pub fn run_headless(app: App, pace: Pace) -> AppExit;      // real-time paced frame loop for a windowless game
```

`exitium::DefaultPlugins` always installs the plain bus-drain hook (FH0), and adds `EditorPlugin` when the facade `editor` feature is on (FH1). With `EXITIUM_HEADLESS=1` it adds the render plugin in headless mode, no platform plugin, `LiveControlPlugin` and `run_headless` as the runner: a game server an agent can drive with no window (screenshots still work through `Renderer::headless`).

**The frame, in a windowed editor.** `App::add_boundary_hook` runs hooks at step 1 of every frame, outside any schedule, in registration order (app-platform.md):

```
winit event --> WindowHandler::raw_event --> egui_winit::State::on_window_event; consumed events never reach the game
run_frame step 1:
   hook 1, live_control:  drain the request queue (up to request_budget), poll Wait replies, apply through the bus, send replies
   hook 2, editor_gui:    take egui input, run the egui frame with a read-only view of the world and an ActionSink,
                          submit the queued actions through the same entry as hook 1, store the FullOutput for the overlay
   steps 2 to 9:          the game's frame
   Extract / RENDER:      render_frame draws the cameras; the surface overlay (egui-wgpu) paints the stored FullOutput
```

The live-control hook runs first so the panels show this frame's state. The GUI therefore lags the world by one frame at most. The overlay needs the render amendment X1 below; the raw-event wiring needs X2.

**Who owns the egui renderer.** `egui_wgpu::Renderer` is created once, on the game's device and the surface format, and lives in an `EguiGpu` behind `Arc<Mutex<..>>`. The editor hook and the `SurfaceOverlay` hold clones. Both run on the main thread, one after the other, so the lock is never contended; it exists because the overlay must be `Send + Sync` and the hook needs the renderer too. The hook locks it **outside `record`** to call `register_native_texture` and `free_texture` (the scene view texture whenever `SceneViewTarget` is recreated, and the asset thumbnails), using `Renderer::device()` and `texture_view()` read from `RendererSlot`; `record` locks it to `update_buffers` and paint. AM1's contract needs nothing more than `SurfaceOverlay::record` for this.

**Host tools** are registry entries in `exitium_editor::tools`, each a `Command` or `Query` that calls the plain Rust functions of the runtime specs: scene (`scene_new`, `scene_load`, `scene_save`, `scene_list`, `scene_validate`), assets (`asset_list`, `asset_get`, `asset_import`, `asset_register`, `asset_set_settings`, `asset_rename`, `asset_remove`), play (`play_start`, `play_pause`, `play_resume`, `play_step`, `play_stop`, `play_advance`), render (`render_screenshot { camera?, view?, width?, height?, include_debug? }`, with every argument `render-v1.md` lists, `render_screen_to_world`, `render_world_to_screen`), editor state (`editor_get_state`, `editor_select`, `editor_pick`) and logs (`log_tail`). Stage 5 adds the 12 data tools and 11 prefab tools (`tools/data.rs`, `tools/prefab.rs`, see "Data assets and prefabs"). Each lists its undo in the table under "MCP / editor surface".

**Spawn and the scene.** Every authoring spawn must call `exitium_scene::mark_member(world, entity, active_scene)` or the entity is not saved (assets-scene-export.md, "Membership is the save scope"). The editor registers a `SpawnHooks` entry that does it, and creates an "Untitled" scene when `Scenes.active` is `None`. So `ecs_spawn_entity` from MCP and "Create entity" in the hierarchy behave identically.

**`EditorState`** is a reflected resource (`mode`, `selected: Vec<Entity>`, `scene_path`, `dirty`, `history_epoch`), so the agent and the human see one state. `dirty` is the bus's history revision differing from the revision at the last save.

#### Panels (fixed layout)

| Panel | Built from | Writes through |
|---|---|---|
| Menu bar: Scene (New, Open, Save, Save As), Edit (Undo, Redo). **There is no Export menu in the MVP editor** (see the coverage table, assets row). | the tool list | `scene_*`, `command_undo`, `command_redo` |
| Toolbar: Play, Pause, Step, Stop, speed, Stop all audio | `EditorState`, `TimeConfig` | `play_*`, `ecs_set_resource_field` on `TimeConfig.time_scale`, `ecs_send_event` of `StopAllAudio` |
| Hierarchy (left): tree of `(Entity, Name, Parent, Children)`, selection, rename, create, delete, drag to reparent | `ecs_query_entities` logic | `ecs_spawn_entity`, `ecs_despawn_entity`, `ecs_reparent`, `ecs_set_field`, `editor_select` |
| Inspector (right), tab Entity: every component of the selection, add and remove component | `ReflectComponent` and `TypeInfo` | `ecs_set_field`, `ecs_insert_component`, `ecs_remove_component` |
| Inspector, tab Resources: every `ReflectResource` type, including `TimeConfig`, `SceneView`, `RenderSettings`, `PhysicsConfig`, `AudioSettings` | `ReflectResource` and `TypeInfo` | `ecs_set_resource_field` |
| Inspector, tab Systems: schedule order, access sets, sync points, ambiguities (read-only) | `ecs_get_schedule` | none |
| Viewport (centre): the scene view texture; pan and zoom write `SceneView`; a click picks; a gizmo moves `Transform2d` | `SceneView`, `CameraViews` | `ecs_set_resource_field` (journal only), `editor_select`, `ecs_set_field` |
| Bottom tabs: Console (log ring buffer, level filter), History (journal, undo and redo), Assets (list, import, settings, rename, remove, thumbnails, a play button on audio assets) | `log_tail`, `command_history`, `asset_list` | `command_undo`, `command_redo`, `asset_*`, `ecs_send_event` of `PlayAudio` |
| Data Asset panel (Stage 5; SP8 builds it): list by type and state, an inspector for the resolved value with an "overridden" marker and a revert button per field, element UI for lists and maps (below), the base picker of the New dialog, Flatten, Save, the conflict banner ("changed on disk": Take disk, Keep mine, Save anyway) | `data_types`, `data_list`, `data_get`, `reflect_get_type` | `data_create`, `data_set_field`, `data_set_element`, `data_revert_field`, `data_flatten`, `data_save`, `data_reload` |
| Prefab panel and hierarchy badges (Stage 5; SP8 builds it): list of prefabs; per instance an instance icon, an override dot per node, an "outdated" marker (the definition of "Outdated instance" under "Data assets and prefabs"), Refresh (one, or all outdated), Unpack, Revert override, Flatten (variants; after a `deep` flatten with a non-empty `renamed`, the panel lists each `old` to `new` pair, as in the `prefab.flatten` row and DG3), Save; per nested root a nested badge | `prefab_list`, `prefab_get` (with `entity` for the overrides), `PrefabStatus` | `prefab_instantiate`, `prefab_create`, `prefab_save`, `prefab_revert_override`, `prefab_unpack`, `prefab_flatten`, `prefab_refresh`, `editor_select` |

**Reflection to widgets** (`gui/widgets.rs`): `ValueRepr` leaves to drag values, checkboxes and text fields (`range` makes a slider, no `range` makes a drag value); structs to collapsing groups in declaration order; unit-only enums to combo boxes; data enums to a combo plus the active variant's fields; `Option` to a checkbox and the inner widget; lists to rows with add and remove; maps to key and value rows; text-form types (`Entity`, `Guid`) to a text field that validates with `from_text` and, for `Entity`, an eyedropper that picks from the hierarchy; `hidden` skips the widget; `tooltip` or docs are the hover text; `custom(widget = "color")` is a colour picker; `custom(widget = "asset", kind = ..)` is the **asset picker** (assets-scene-export.md): a list of `AssetRegistry` entries of that kind with a thumbnail for images, writing the chosen `Guid` through `ecs_set_field`; a `Guid` without the widget stays a text box; `custom(derived = true)` and `custom(readonly = true)` are drawn disabled; `custom(multiline = true)` is a multi-line text edit. A component or resource whose type has no registry entry is listed by name as "not reflected" and nothing else.

**Asset picker for data and prefabs.** A `Guid` field with `custom(widget = "asset", kind = "data" | "prefab")` is the same picker, filtered by `kind` and, when the field names it (`data_type`), by the data type. The list comes from `data_list` or `prefab_list`, not from the asset registry alone, so a picker shows a failed or waiting entry greyed with its state.

**List and map elements of an overridable value (Stage 5).** The widgets above draw a list as rows with add and remove. Where the value belongs to a **data variant** (the Data Asset panel, from `data_get`) or to a **live prefab instance** (the Entity tab, from `prefab_get { entity }`), the list and map widget also reads the overrides and draws them per element. Which element is "the same one" is the key of the element ops (data-assets-prefabs.md "Element ops"): the item's `list_key` field for a list of structs, the value for a list of values, the key for a map. The widget gets that field from `data_types` or from `reflect_get_type` (`x-exitium-list_key`).

| Element state | Drawing | Action it pushes |
|---|---|---|
| Added by the override | a "+" marker | none |
| Changed (an override of a field of the element, or a `set`) | a dot marker, the same as a field | none |
| Moved (a `move` op, or a different order from the base) | an arrow marker | none |
| Removed by the override | a **ghost row**: greyed, struck through, in its base position, with a "restore" button | data variant: `data_revert_field { path, key }`; instance: `prefab_revert_override { entity, type_name, path, key }` |
| Drag a row to a new place | a drop line | prototype or variant: `data_set_element { op: move, key, at }`; live instance: `ecs_set_field` with the reordered list (a live component has no ops, and the next save turns the difference into a `move`) |
| Add an element | a key field and the item fields | prototype or variant: `data_set_element { op: insert, ..}` (or `put` for a map); live instance: `ecs_set_field` with the longer list |

- **Key uniqueness.** The add row compares the key with the existing keys, as the widget draws them, and shows "key exists" in red instead of pushing the action. The tools check again (`KeyInSet`), so an agent gets the same refusal.
- **A list with no key** (an item struct with no `list_key` field, two key fields, a nested list, a float list, a fixed array) shows "replaced as a whole" next to the field, no per-element markers and no ghost rows. Any edit pushes the whole value (`data_set_field` or `ecs_set_field`), and revert applies to the whole field.
- **Refresh rate.** The overrides are re-read when the shown asset or the selected entity's components change, and at most 10 times a second.
- **One action per edit.** A gesture (a drag of a row) is one `ActionSink` push with a gesture id, like any drag value.

**Nested badges.** A node with `PrefabNested` shows a nested badge with the container's name. Its context menu has **Select outermost** (`editor_select` of the outermost instance root, which `prefab_get { entity }` returns) and **Open container** (the Prefab panel shows the outermost instance's asset; this is view state, so it has no action row). Refresh, Unpack and Revert override are disabled on a nested root with the tooltip "part of <container>", the same refusal as `NestedInInstance` from the tools; a change to nesting is made in the container prefab.

**Input.** egui gets every `WindowEvent` first (`raw_event`); it reports `consumed` for events over its panels, so a click on a panel never reaches the game. While Playing, events over the viewport are not consumed, so the game keeps keyboard input; pointer positions reach it as window coordinates, unmapped (open question 4). An agent injects input with `ecs_send_event` of `exitium_platform::InjectedInput`.

#### The editor font

Decided here, not in an implementation issue. The editor embeds **Roboto Regular, version 2.138**, from the Roboto 2 release `v2.138` at `https://github.com/googlefonts/roboto-2/releases/tag/v2.138` (`Roboto-Regular.ttf`, about 170 KB), licensed **Apache-2.0** (the same licence `deny.toml` already allows for code). It is a data file, so `cargo deny` does not see it; the check is this spec and the PR review (licensing is a high-risk area, ADR-0005). Files: `crates/exitium_editor/assets/fonts/Roboto-Regular.ttf` and `crates/exitium_editor/assets/fonts/LICENSE-Roboto.txt` (the full Apache-2.0 text, plus the upstream `NOTICE` if the release has one). Both sit inside ED8's Footprint (`crates/exitium_editor/`). It is loaded with `include_bytes!` into egui's `FontDefinitions` (egui's own `default_fonts` stay off, X11).

**Licence notice requirement.** Apache-2.0 requires a copy of the licence (and any upstream `NOTICE`) with every redistribution of the font. The editor is a development build and `exitium export` never includes it (assets-scene-export.md: `editor` is never enabled), so a shipped game carries no Roboto and needs no notice. Any distribution of an editor build, or of this repository's source, must keep `LICENSE-Roboto.txt` next to the font, which the repo layout does. The editor font is not the engine's default font for games (render-v1.md open question 7 stays open); a game that wants Roboto imports it as its own asset. Roboto 3 and later are OFL-1.1, so the version is pinned: do not "upgrade" it without a new licence decision.

#### Play, pause, step, stop (D9)

| State | `TimeConfig.paused` | Entered by |
|---|---|---|
| Edit | true | the start (unless `start_mode = Play`), `play_stop` |
| Playing | false | `play_start`, `play_resume` |
| Paused | true | `play_pause` |

- **`play_start`** (from Edit only). Snapshot, then unpause. The snapshot is: (a) `write_scene(SaveScope::Scene(active))` text with `prefabs: Some(store)`, so an instance is an instance record and not its entities, held in memory (its `SceneWarning`s are returned, never fatal: they name components that will not be restored); (b) a `clone_boxed` of every resource whose type carries `custom(play_snapshot = true)` (opt-in: game state; engine and editor resources are never restored); (c) the set of live entities; (c2) a `clone_boxed` of the **`Scenes` resource** (`next`, `scenes`, `active`), which the editor takes itself: `Scenes` is not game state, so it carries no `play_snapshot` and `exitium_scene` changes nothing for this (when `Scenes.active` is `None` the scene part of (a) and of the restore is skipped, and the copy still holds the empty value); (d) **`DataStore::begin_play()`**, the last step, so a snapshot that fails leaves no data journal running. `start_mode = Play` takes the snapshot at the second boundary, after `Startup` has run.
- **`play_pause`, `play_resume`.** Write `TimeConfig.paused`. **`play_step { ticks = 1 }`** (Paused only) adds to `TimeConfig.step_ticks`; the loop runs exactly that many ticks next frame (app-platform.md). **`play_advance { ticks }`** (Playing or Paused) is a `Wait`: it resumes or steps and replies when `Time::tick_count` has advanced by `ticks`, so an agent can "run 120 ticks and look".
- **`play_stop`.** Pause; set `SimulationMode::Frozen`; send `StopAllAudio`; **discard the loads the game left pending** (`SceneLoadHook`, see "Stop and pending loads" below; it cannot fail, and the result lists the counts as `discarded_loads`); **call `DataStore::end_play(registry)`** (it cannot fail, so the data journal is never left on; the result lists `PlayRestore.restored` and `applied_pending`); despawn every entity that is not in the pre-play live set; **assign the `Scenes` copy of `play_start` back to the resource** (all three fields, a plain assignment that cannot fail; see "Stop and `Scenes`" below); `despawn_scene` and re-`instantiate` the snapshot text into the same `SceneId` (atomic, assets-scene-export.md); build an `EntityRemap` from the pre-play entities of the scene (the snapshot's file order, recorded at `play_start`) to `SceneInstance.entities` (the same order) and run `rewrite_live_references` with it, so a non-member entity or an opted-in resource that held a scene entity points at the restored one; restore the opted-in resources; clear the undo and redo stacks and bump `history_epoch`; remap the selection by the same map. Physics rebuilds itself from the reflected components (its world is derived state, physics-2d.md). If the restore fails (it should not, the text is our own) the mode stays Edit and the error is returned.
- **What Stop does not restore** (documented limits): entities that existed before Play and are not scene members (code-spawned at `Startup`); the UI tree (`UiTree` is a resource that is not in a scene, ui-mvp.md open question 8); any resource without `play_snapshot` (`Scenes` is the one exception, restored by the editor, see "Stop and `Scenes`"); a scene other than the recorded one that the game despawned in Play (the snapshot is `Scene(active)` only: its entities stay gone, and its `SceneInfo` stays in `Scenes`, so `scene_list` shows it with no entities). Authoring data belongs in the scene. (A `LoadScene` the game already served in Play is covered by "Stop and `Scenes`", and one still pending at Stop is discarded, see "Stop and pending loads": neither is a limit.)
- **Stop and `Scenes` (#245).** `Scenes` is `{ next, scenes, active }` (assets-scene-export.md). A game changes it in Play with `LoadScene`: Replace calls `despawn_scene` for the active scene and instantiates the new one under a new `SceneId` (`InstantiateOptions.scene = None` allocates a new `SceneId` in `Scenes`), and Additive adds a scene and an entry. The editor never infers what such a load did to `Scenes`. **After Stop, `Scenes` equals the copy taken at `play_start`, field by field**: `active` is the recorded `SceneId`, `scenes` holds exactly the entries it held before Play (an entry added in Play is gone, an entry a Replace removed is back, with its `source` path), and `next` is the pre-play value. The assignment comes **before** `despawn_scene` and `instantiate`, so the recorded `SceneId` has its entry when the snapshot is instantiated into it, also when a Replace in Play had despawned the recorded scene's entities. Reusing a `SceneId` that Play allocated is safe: Stop has already despawned every entity that is not in the pre-play live set, so no entity carries that `SceneMember`, and `SceneMember` is not saved. If the restore fails and the mode stays Edit, `Scenes` is already the pre-play value, which is the Edit state. Three cases, each ending in the same state: (1) a Replace of the recorded scene's file: the old entities are despawned by the game, the new scene's entities are not in the live set and are despawned by Stop, and the snapshot is instantiated again into the recorded `SceneId`; (2) an Additive load: its entities are despawned by Stop and its entry is dropped by the assignment; (3) both, in either order.
- **Stop and pending loads (#248).** The facade serves a game's `LoadScene` in `First`, which still runs in `SimulationMode::Frozen`, and keeps what it has not served in the facade-private `PendingSceneLoads` (assets-scene-export.md "Facade glue"): the events not yet read, the entries that wait for an asset (`Loading`, or a chain waiting for its `reload`), and, with prefabs, the `WaitingForPrefabs` entries. A load still in that list at Stop would complete in Edit after the restore and change the active scene, so **`play_stop` discards every pending load, inside its own call**, before any restore step.
  - **The surface.** `exitium_scene` (new module `load_hook.rs`) defines a resource `SceneLoadHook { discard_pending: fn(&mut World) -> DiscardedLoads }` and the reflected result `DiscardedLoads { unread: u32, pending: u32, waiting_for_prefabs: u32 }` (`Default` is all zeros). The facade's `ScenePlugin`, which owns the list, inserts the resource (`exitium_scene` has no `Plugin`, assets-scene-export.md D7). The editor copies the function pointer out with `world.get_resource::<SceneLoadHook>()` and calls it with `&mut World`; with no `ScenePlugin` (a headless editor test without the glue) it calls nothing and the result is `DiscardedLoads::default()`. **No new crate edge:** `exitium_editor` and the facade both depend on `exitium_scene` already, and the editor never names `LoadScene` or `PendingSceneLoads`. `SceneLoadHook` is not reflected (a function pointer has no value form) and is wiring, like the list it clears; the agent sees its effect in `discarded_loads` of the `play_stop` result.
  - **What `discard_pending` clears (the facade's, FA6).** `unread`: the glue reads `LoadScene` through an `EventCursor` that it keeps inside `PendingSceneLoads` (not the per-system state of an `EventReader`, which a function outside the schedule cannot reach), and the discard reads that cursor to the end of `Events<LoadScene>`, counting what it skips. `pending`: every entry of the list that is **not** in `WaitingForPrefabs`. `waiting_for_prefabs`: every entry that is, with the text it held. The three counts are disjoint, so **`unread + pending + waiting_for_prefabs` is the number of loads dropped** (an entry is counted once, in the state it was in). It changes no entity, not `Scenes`, not `SceneDiskChanges`, and does not retract an event already sent (`SceneLoaded` and `SceneLoadFailed` stay in their queues). It cannot cancel an asset job in flight: that finishes and the asset is cached, which is not world state. How the chain records and a late payload are handled is in assets-scene-export.md ("Scene loading", the discard rule).
  - **When it runs.** After `StopAllAudio` and before `end_play`, in the one boundary call of `play_stop`, so no `First` runs between the discard and the restore. It is not rolled back if the restore then fails: the mode stays Edit and the game's loads are gone, which is the Edit state. A `LoadScene` sent **after** the call (an agent's `ecs_send_event` in the same boundary or a later one) is not discarded, because the cursor has moved past the old events and the list is empty: the fence is not sticky. `scene_load` and `scene_new` do not use `LoadScene` (they instantiate directly), so no tool is affected. `play_start` discards nothing: a load that was pending in Edit is served in Play and Stop reverts it with every other Play change, because the snapshot was taken before it.
  - **Rejected.** (1) A `DiscardSceneLoads` event that the glue handles in `First`: it sits in another queue than `LoadScene`, so when `play_stop` is followed in the same boundary by an agent's `LoadScene` the glue cannot tell on which side of the discard each was sent. (2) A registry command that the editor calls by name: it becomes an MCP tool with its own Edit guard for an internal step, and a second discard path for an agent to misuse. (3) An edge `exitium_editor -> exitium`: a cycle, because the facade depends on the editor under the `editor` feature. The hook is called synchronously, so its order against every other step of Stop is exact.
- **Data and prefabs in Play** (data-assets-prefabs.md "Play snapshot"). `DataStore` is not reflected, so the generic snapshot never sees it; `begin_play` and `end_play` are its snapshot. A data edit made in Play (`data_set_field`, `data_set_element`, `data_revert_field`, `data_flatten`, `data_reload`) is allowed, is journaled by the store, and is **reverted on Stop**, with its dirty state. A disk reload applied during Play is kept; a reload that was parked behind a dirty entry is applied after the restore. Prefabs have no in-memory edit state: the scene text already covers live instances, and Stop instantiates them again against the store's **current** prefabs, so a prefab that was reloaded during Play shows in its new version, with `StaleInstanceEntry` warnings when an instance's patch no longer fits.
- **Refused in Play (D16).** In Playing and Paused the mode is not Edit, and the 14 entries of D16 are refused: the ten that refuse for every argument (`data_save`, `data_create`, `data_remove`, `prefab_save`, `prefab_create`, `prefab_flatten`, `prefab_remove`, `scene_save`, `scene_new`, `scene_load`) and `asset_import`, `asset_register`, `asset_remove` and `asset_rename` when the asset's kind is `Data` or `Prefab`. The four asset tools move or add the same files and store entries as `data_create` and `data_remove`, and Play has no journal for them either. Each starts with one shared guard (`refuse_in_play(world, kind)` in `tools/play.rs`, which reads `EditorState.mode`; `kind` is `None` for the ten and the asset's `AssetKind` for the four, which pass for any other kind) and returns `validation_failed` with `expected: "mode edit"`, `found: "playing"` or `"paused"`, and the hint "call play_stop". For `asset_remove` and `asset_rename` the kind is the registered asset's; for `asset_import` and `asset_register` it is the kind the tool would register (its `kind` argument when it has one, else the extension table), and a file whose kind cannot be decided is left to the tool's own error. `DataStore::in_play()` must agree with the mode (a debug assertion). `prefab_remove` is on the list for a second reason: Stop instantiates the scene again, and that needs every prefab it names to be in the store. The list is a constant, `REFUSED_IN_PLAY: &[(tool, Kinds)]`, with `Kinds::All` for the ten and `Kinds::Only(&[Data, Prefab])` for the four, that the test reads. Everything else, including `prefab_instantiate`, `prefab_revert_override`, `prefab_unpack`, `prefab_refresh`, `data_reload`, `asset_set_settings`, and the queries `scene_list`, `scene_validate`, `asset_list` and `asset_get`, is allowed, and Stop undoes what is in the world with the scene. The menu items and the Assets panel call these tools, so in Play they get the same refusal; the GUI has no second check.

  The six scene and asset tools that #236 decided, one by one (each row holds for Playing and for Paused):

  | Tool | In Play | Reason |
  |---|---|---|
  | `scene_save` | refused | It writes the play-time world (bullets spawned, bodies moved) to the scene file, or to a new path it registers, and Stop then restores the snapshot, so the file and the editor disagree. It has no undo and no journal. To keep a change made in Play, `play_stop` and make it again. |
  | `scene_new` | refused | It starts a new scene in place of the active one, which Replace does, and clears the history. It writes no file. It is refused so that the scene the agent authored, and that Play snapshotted, stays the active scene until `play_stop`. **Can be loosened once #245 lands, and stays refused in the MVP.** Stop now restores `Scenes` and the entities for any scene change, so the refusal is no longer needed for Stop's correctness. What a tool does and a game's `LoadScene` does not is write `EditorState.scene_path` and `dirty`, which Stop does not restore. A later issue that allows it must record and restore those two at Stop, and change the Play test from "refused" to "Stop equals the pre-play state". |
  | `scene_load` | refused, for Replace and for Additive | The same reason as `scene_new`: Replace swaps the active scene and clears the history, and Additive adds a scene to `Scenes`. One rule with no check of the `mode` argument is easier to test than a guard that reads an argument. An agent that wants to try another scene calls `play_stop`, `scene_load`, `play_start`. The game's own `LoadScene` event is game code, not a tool, and is not refused. **Loosening: as `scene_new`**, for Replace and for Additive together: the same two additions (restore `scene_path` and `dirty`, flip the test) and nothing more, because the `Scenes` and entity restore of Stop is the same for the tool and for the game. |
  | `asset_import` | refused for `Data` and `Prefab`, allowed for the other kinds | A data or prefab file enters the store and the manifest with no journal, the same as `data_create`, and Stop instantiates against the store. An image, font, audio, scene or text file is not part of the play snapshot: Stop does not touch the registry, so the import stays after Stop, which is intended (an agent can add art while the game runs). |
  | `asset_register` | as `asset_import` | The same reasons. It registers a file already under `assets/`. |
  | `asset_set_settings` | allowed | It sets `ImageSettings` of an image, which holds no scene or store state and is not in the snapshot. A value set in Play stays after Stop. It writes the manifest, not the world. |

  **What the two scene refusals are for.** Since #245, Stop restores `Scenes` for every scene change made in Play, by the game's `LoadScene` or by a tool, so the refusals do not guard Stop. They keep two things stable that Stop does not restore (`EditorState.scene_path` and `dirty`) and keep the scene the agent authored the active one for the whole Play session. Loosening them is a separate issue, not filed: an agent has `play_stop`, `scene_load`, `play_start`, and no use case needs the load while the game runs.
- **Edit mode and `Update`.** `TimeConfig.paused` alone leaves `Update` and `PostUpdate` running every frame (app-platform.md: a paused game is still drawn), so a game that mutates the world in `Update` would mutate the edit-time world. Gap X3 is closed by amendment AM3, which adds the reflected `SimulationMode { Running, Frozen }` to `exitium_app`; **AM3 is a predecessor of ED6**, and ED6 sets `Frozen` on entering Edit (the start, `play_stop`) and `Running` on `play_start` and `play_resume`. Paused (the human stepping) stays `Running` with `paused = true`, so `Update` keeps running there, as app-platform.md intends.

#### Scene save and load

`scene_save { path?, scope?, drop_stale? }` calls `write_scene` (scope `Scene(active)`, `asset_path` from the registry, `ignore_unreflected` from `CommandConfig.internal_components`, **`prefabs: Some(store)` and `drop_stale`** in `SaveOptions`), then `exitium_assets::native::write_atomic`, then `AssetRegistry::register` and a manifest save for a new file, then `note_own_write`; it returns the `SceneWarning`s, so an agent that forgot `#[reflect(Component)]` is told. The warnings include the instance ones: **`StaleInstanceEntry`** (an instance override that no longer fits its prefab: it is kept in the file and written back, and `drop_stale: true` is how an agent removes it, which reports `StaleEntryDropped`), `PrefabNodeDetached` and `InstanceOriginMissing`. It writes a file, so it has no undo. `scene_load { path, mode, parent? }` reads the asset, `ParsedScene::parse`, then `ParsedScene::prefab_guids()`: **if any prefab is not `Ready` in the `PrefabStore`, the call requests them from the `AssetServer`, changes nothing and returns `prefabs_pending` with the guids in `found`**, and the agent retries; a prefab that failed or is `NotFound` after the server's retries is `validation_failed` naming `PrefabFailed(guid)`, as in the facade's `LoadScene`. Otherwise it `instantiate`s with `resolve_asset` and `prefabs: Some(store)` and requests `asset_refs`; Replace first `despawn_scene`s the active scene, and only after the prefabs are known to be ready, so a pending call never leaves the world half changed. The result carries the load's `StaleInstanceEntry` warnings. Both `scene_load` and `scene_new` are commands: additive undo despawns the instance; Replace keeps the previous scene's text and undo reloads it, and the history is cleared (entities change), recorded in the result as `history_cleared`. `scene_validate` runs `validate_scene` on a scratch world with the store and touches nothing; it also requests any missing prefab (a request is not a change of the world), so a second call can validate the instance. Without a `PrefabStore` (no `PrefabPlugin`) the three tools pass `prefabs: None`, and a scene that holds an instance fails with `PrefabStoreMissing`. The menu items call these tools.

#### Data assets and prefabs (Stage 5)

The tools are `tools/data.rs` and `tools/prefab.rs`. Each wraps the plain functions of `data-assets-prefabs.md` (its "MCP / editor surface" table is the list of functions; the tool table below is the list of names). `DataStore` and `PrefabStore` are not reflected, so these tools are the complete view of them. The editor needs `exitium_editor -> exitium_data`, added by intake 3 (#158); the prefab tools need only `exitium_scene`.

- **Values are text.** `data_set_field`, `data_set_element` and the `value` of a data edit are **serial text** (a `String`), not `RawJson`: the override is stored and written in that form, and `data_get` prints the same form, so a value an agent reads can be written back unchanged. A path is the reflect-model.md syntax (`stats.hp`). The input schemas stay small for it (`type_name` is an enum of the registered data types in `data_create`), and the shape of a type comes from `data_types` or `reflect_get_type`. The prefab tools take no value: they name an entity, a component and a path.
- **Undo records.** `DataEdit` and `PrefabEdit` live in the history in memory only, like `AssetEdit`, and the command returns their guids from `asset_guids`. `data_create` and `data_remove` undo both halves (the store entry and the file move, `DataStore::remove` with `remove_asset`), and `prefab_create` and `prefab_remove` do the same with `PrefabStore` and `PrefabEdit`, each in the order and with the rollback of "Multi-step undo". `prefab_instantiate` undoes by despawning the instance (redo instantiates again, new ids, remap). `prefab_unpack` and `prefab_revert_override` undo from the record the scene function returns, which holds the removed components by value (`InstanceOrigin` too) in a `#[reflect(skip)]` field. `prefab_refresh` undoes through the subtree codec (above). `data_save` and `prefab_save` write a file and have no undo (`NotUndoable`).
- **File writes.** A command that writes a file writes it **first** and registers the asset **after** (`native::write_atomic`, then `register_asset` for a new file, then `note_own_write`), so there is never an in-memory-only asset, and an own write is not reported back as a disk change. `data_save` and `prefab_save` take `drop_stale` (the kept stale entries are written back unless it is set) and `data_save` takes `overwrite` (refused with `DiskChanged` while disk text is parked). The seven file-writing data and prefab commands, `scene_save`, `scene_new`, `scene_load`, and `asset_import`, `asset_register`, `asset_remove` and `asset_rename` of a `Data` or `Prefab` asset are refused in Play (D16).
- **`prefab_save` of an instance into its own prefab.** When `root` carries `PrefabInstance { asset: P }` and the target is `P`, the command does two steps, in this order. First it writes the file (`write_prefab` when `P` is a root prefab, `write_prefab_variant` when `P` is a variant, as `data-assets-prefabs.md` specifies in "Saving an instance of the target" and "Saving an instance of a variant"), which returns `WrittenPrefab { text, node_ids, warnings }`, and registers and loads it like any save. Then, once the store holds the loaded `Arc<ResolvedPrefab>` (`saved`), it calls `rebase_instance(world, root, &saved, &node_ids)` (SV4a), passing the writer's `node_ids`, not ids derived again by the command. The rebase makes the live instance current: without it the instance would look outdated, and the next `prefab_refresh` would spawn the new nodes a second time. The call is the same for both writers: `rebase_instance` has no variant branch and takes the `node_ids` of whichever writer ran. **If the instance is outdated** (`PrefabInstance.generation` differs from `PrefabStore::generation(P)`), the writer refuses the save with `InstanceOutdated { root, asset }` before it writes anything, **for a root prefab target and a variant target alike** (D24 of `data-assets-prefabs.md`). This check runs before the writer's other checks, and `NestedOutdated` is second. The command returns the error, writes no file, registers and loads nothing, calls no rebase, adds no history entry, and leaves the world as it was. A root prefab is written whole from the live nodes, so without the refusal the save would silently replace every change made to `P` since the spawn (a second instance of `P` saved first is the usual way). The fix is `prefab_refresh` on the instance, then the save again. An instance with no `InstanceOrigin` cannot be refreshed (`RefreshUnavailable`), so if it is outdated it cannot be saved either: the caller re-spawns the prefab with tracking on, or unpacks the instance. The check compares only when `PrefabInstance.asset` is the target: an instance of a different asset is not compared and takes the other paths (`RootIsInstance` from `write_prefab` for a root prefab target, a variant save without a rebase for a variant target). **`NestedOutdated { node, asset }`** is reached only when the instance's own generation is current, and `prefab_refresh` clears it only in one of its two causes: a patch masked a change to a nested prefab (the instance is outdated by the definition in "Outdated instance" below, and the refresh works), or `P`'s re-resolve failed and kept its last good `Arc` because a nested prefab lost a node that `P` names (the refresh cannot clear it, and the way out is to fix the nested prefab so that `P` resolves again). **If the written file fails to load**, the command does not call `rebase_instance`: it returns the load error (`SavedNotLoaded { path, error }`), the live entities and the instance's origin are untouched, and the file stays as written (write first, D9; the command has no undo). **If `rebase_instance` fails** (`RebaseError`), the command returns that error as it is. The file stays as written and loaded, the world is unchanged (the rebase checks both variants before it writes anything), and there is no undo (`NotUndoable`, as for the load failure). The instance still looks outdated until the cause is fixed. The variant the command can reach is `NotAnInstanceOf { root, guid }` for a root with a `PrefabInstance` but **no `InstanceOrigin`** (spawned with `track_origin: false`, so there is no base to re-base): the caller re-spawns the prefab with tracking on, or unpacks the instance, and saving again does not help. `prefab_refresh` refuses such an instance with `RefreshUnavailable`, so nothing is spawned twice. If that first save changed the resolved nodes (the instance had live edits), the instance is outdated afterwards for good: the next `prefab_save` of it is `InstanceOutdated` and `prefab_refresh` gives `RefreshUnavailable`, and the remedy is the same. A root whose `InstanceOrigin.prefab.guid` differs from the saved guid is a defensive case (a bug elsewhere) and gives the same error. `NodeGone { entity }` is a defensive check for a writer bug, since `node_ids` comes from the same exclusive-world command, and `prefab_save` cannot reach it. `data-assets-prefabs.md` ("Saving an instance of the target") specifies both branches, and this spec uses its names. They hold for a variant save as well ("Saving an instance of a variant"), where the only `NotAnInstanceOf` that `prefab_save` can reach is again the root with no `InstanceOrigin`. A save of a subtree that is not an instance of the target needs no rebase. The rebase changes components but adds no history entry, because `prefab_save` is `NotUndoable`.
- **Outdated instance.** The outdated marker, `PrefabStatus.outdated_instances` and `prefab_refresh` without an `entity` all use the one definition of `data-assets-prefabs.md` ("Resolved form and the store"): an instance of `P` is **outdated** when (a) `PrefabInstance.generation` differs from the store's generation of `P`, or (b) a `PrefabNested.generation` below the root differs from the store's `nested` entry for that nested root. Case (a) is what `prefab_save` refuses as `InstanceOutdated`. Case (b) is the masked case of `NestedOutdated`: a nested change that a patch masks sends no `PrefabChanged`, so the trigger is the `PrefabLoaded.renested` that `load_text` returns (see the next bullet), and the marker, the count and the refresh-all include that instance. An instance whose container's re-resolve failed is **not** outdated by this definition: it has no marker, the count and the refresh-all skip it (a refresh could not clear it), and `prefab_save` of it returns `NestedOutdated` until the nested prefab is fixed. The `prefab_save` error names are unchanged: `InstanceOutdated` is case (a), and `NestedOutdated` covers the masked case and the failed re-resolve. **An instance with no `InstanceOrigin`** (spawned with `track_origin: false`) is outdated by the definition like any other, because the test reads only `PrefabInstance` and `PrefabNested`, but a refresh refuses it with `RefreshUnavailable` (see "`prefab_refresh` without an `entity`" below).
- **Who recounts `PrefabStatus.outdated_instances`.** The one owner is `recount_outdated(world)` (SV4b), and `data-assets-prefabs.md` ("Runtime components") lists its callers. The editor's part is these. (1) An editor command that changes the store (`prefab_save`, `prefab_create`, `prefab_remove`, `prefab_flatten`, and the undo and redo of each) calls it after each **successful** `load_text`, `apply_edit`, `remove` or `flatten`. It keys on the call succeeding and not on a `PrefabLoaded`, because only `load_text` returns one (`apply_edit` and `remove` return a `PrefabEdit`, `flatten` a `FlattenReport`), and an undo changes nodes and generations, while a `remove` or its undo makes `get(P)` `None` or `Some`, which drops or restores every instance of `P` in the count. After `load_text` it may skip the call when the `PrefabLoaded` has empty `changed` and `renested`. (2) `play_stop` and **every** editor command that spawns or despawns instances call it afterwards: `scene_load` and `scene_new` (they replace the scene's entities), `prefab_instantiate`, `ecs_spawn_entity`, `ecs_despawn_entity`, the undo and redo of each (including those of `prefab_refresh` and `prefab_unpack`, which restore through the `SubtreeCodec`), and copy and paste of an instance if a later issue adds it (it uses the same codec, "Who else uses it"). The list is the rule "an exclusive-world caller that spawns or despawns tracked instances recounts" of `data-assets-prefabs.md`, so a command added later that spawns or despawns instances joins it. `refresh`, `rebase_instance` and `unpack` recount at their own end, so a command that calls one of them does not call it again. (3) The facade glue (FD2) recounts for the payloads it delivers, when the `PrefabLoaded` has a non-empty `changed` or `renested`. **`PrefabStatus.outdated_instances` is the count as of the last trigger, not always current**, and the staleness goes both ways until the next trigger: a `Commands` despawn of an outdated instance leaves it too high, and a spawner that holds a pre-reload `Arc` spawns an outdated instance that it misses (too low). The marker and `prefab_refresh` without an `entity` read `outdated_instances(world, &store)`, which is always current, so between triggers the count can differ from them, and the Prefab panel does not assume that it matches the markers.
- **`prefab_refresh` without an `entity`.** It calls `outdated_instances(world, &store)`, then `refresh_many` on the result (SV4a: one `Result` per root, no recount), then `recount_outdated` once. `refresh_many` does not recount, so a refresh-all is one scan and not one per instance. The sequence lives in this command, so its "one recount" assertion is DP7's (`PrefabStatus.recounts`), not SV4b's. **An outdated instance with no `InstanceOrigin` is selected, refused and skipped**, by the rule of `data-assets-prefabs.md` ("Refresh-all and an untracked instance"): `refresh_many` returns an `Err` for that root and goes on, so the command never fails the batch, and the world is unchanged for the refused root. The instance stays counted in `PrefabStatus.outdated_instances` and keeps its marker, so a count above zero after a refresh-all means refused roots remain, not that the refresh failed. Only `prefab_unpack`, a despawn of the instance, or `play_stop` despawning it clears it. A scene reload does **not**: a Replace load despawns only the `SceneMember` roots, and an instance spawned at runtime has no `SceneMember`. **The output** is a reflected struct `PrefabRefreshOutput { refreshed: Vec<Entity>, refused_count: u32, refused: Vec<RefusedRoot> }` with `RefusedRoot { entity: Entity, reason: String }` (both in `tools/prefab.rs`). `refused` is **capped at `REFUSED_ROOTS_CAP = 32` entries** (`pub const REFUSED_ROOTS_CAP: usize = 32` in `tools/prefab.rs`, public so the integration test in `crates/exitium_editor/tests/` reads it and not a copy of the number), in `outdated_instances` order (sorted by `Entity::to_bits`), and `refused_count` is the true total, so `refused_count > refused.len()` means the list was cut. The cap is needed because `prefab_refresh` is not refused in Play, where thousands of untracked bullets would otherwise give thousands of entries over MCP. `refreshed` is not capped: it is the roots the command changed. With an `entity`, an untracked instance is an error (`RefreshUnavailable`), not a refused entry, and `prefab_refresh { entity }` returns any `RefreshError` variant as its tool error, keeping the variant name. The one history step covers the refreshed roots only. **With an empty `refreshed`** (nothing was outdated, or every outdated root was refused) the command still succeeds and still recounts once, but adds **no history entry**, since there is nothing to undo.
- **`prefab_flatten` with `deep`.** The command calls `PrefabStore::flatten(guid, deep)`, writes the file first, and returns the `FlattenReport`'s `renamed` list in `Outcome.output`: the `(old, new)` flat ids that `deep` rewrote. **Shape:** the output is a reflected struct `PrefabFlattenOutput { renamed: Vec<RenamedId> }` with `RenamedId { old: String, new: String }` (both in `tools/prefab.rs`), built from the report's `(old, new)` pairs, so the agent sees an array of objects with `old` and `new` and does not depend on how reflection writes a tuple. The pair names are those of the data spec (a dotted id such as `shield.rim` becomes `shield_rim`; the rule is in `data-assets-prefabs.md`, "Ids under `deep`"). `renamed` is empty without `deep`. **Dependents that name a rewritten id go stale** (a variant of `guid`, a container's record patch, a scene instance patch: `MissingNode` or `UnknownLabel` on their next resolve, kept as text, D14). The command edits none of those files, so the agent uses `renamed` to retarget them, and the output is the only place it is reported. A `deep: false` flatten has an empty `renamed` and makes nothing stale. The Prefab panel's Flatten control shows the non-empty list (old to new) after a `deep` flatten, so a human can retarget the dependents (the `prefab.flatten` row, DG3). The undo is the `PrefabEdit` of the flatten and touches no dependent, since the command did not edit any.
- **Failed undo, disk reloads, instances.** The rules of "The bus" and "Subtree snapshots for instances" apply: a `StaleEdit` drops the entry and returns `undo_failed`; `DataChanged` and `PrefabChanged` drop the guid's entries; an instance is never captured component by component.
- **Reads cost nothing.** The queries are checked like every query (no change stamp, no count). `prefab_get { entity }` computes the overrides with `Overrides::diff` on a clone, so it changes no component.
- **Parity.** `data_remove` and `prefab_remove` have no button in the MVP panels (see the parity rows below); every other command has an `EDITOR_ACTIONS` row once SP8's panel issues land, and sits in `AGENT_ONLY` with the reason "panel: SP8 (#149)" until then.

#### Headless mode

`LiveControlPlugin` alone runs without a window, a renderer or egui. It needs `exitium_app` and the plugins the game adds; the boundary hook runs in every `run_frame`, including the headless runner. `run_headless` is that runner with real-time pacing at `fixed_hz` (sleep to the next frame) so a windowless game does not spin. Tests do not use it: they call `app.run_frame` themselves in a loop with a 1 ms sleep, so frames are deterministic and the test owns the thread (`App` is not `Send`).

#### Logs

`console.rs` installs a `tracing` layer (`tracing-subscriber` with `registry`, and `tracing-log` so wgpu and egui's `log` records land too) into a ring buffer of 4,096 `{ seq, level, target, message, frame }` entries, and a panic hook that records the panic and the failing system (`exitium_ecs::current_system()`). If the game already installed a global subscriber, the plugin does not replace it and `log_tail` returns a note saying logs are not captured. `log_tail { since?, level?, limit? }` is the tool; the Console panel reads the same buffer.

### The MCP server (`exitium_mcp`)

`exitium_mcp` is a library (the tool table, the client) and a binary `exitium_mcp` (stdio). Arguments: `--project <dir>`; environment `EXITIUM_PROJECT_DIR`, `EXITIUM_CLI`. It runs a `tokio` current-thread runtime and `rmcp`'s stdio transport; **stdout carries only MCP frames** (every log goes to stderr).

- **Tool table.** `list_tools` returns the ops tools (always present) plus the live tools from the last `schema.get`. `call_tool(name, args)` forwards a live tool as `tool.call` and maps the result: the JSON result as one text block (every client shows it) and as `structuredContent` where the SDK supports it; `render_screenshot` returns an **image block** (`image/png`) and a text block with the size; a protocol error becomes a tool error (`isError: true`) whose text carries the stable `code`, `path`, `expected`, `found` and `hint`. A call to a live tool while disconnected fails with `not_connected` and the hint "call project_run, or start the game with --features editor". When `schema_revision` changes the server sends MCP `notifications/tools/list_changed`.
- **Connection.** Lazy: the first live call, or `project_run`, reads the per-user discovery file for the project and connects; one reconnect attempt per call; a 15-second `ping`. A server `notify.bye` drops the live tools from the list.
- **`instructions`.** The MCP `initialize` result carries a short guide generated from the schema (the game name, mode, the five calls to start with: `ecs_query_entities`, `reflect_get_type`, `ecs_spawn_entity`, `scene_save`, `render_screenshot`; and the recipe for input and audio through `ecs_send_event`).
- **Ops tools** (they need no running game). `project_build { release?, features?, package? }` runs `cargo build --message-format=json` in the project and returns the exit code, the duration and up to 50 diagnostics `{ level, message, file, line }`. `project_test { filter?, package?, release? }` runs `cargo test` (or nextest when present) and returns counts and the failing tests with their output tail. `project_run { headless?, release?, features?, wait_secs = 120 }` starts `cargo run --features editor` (plus `EXITIUM_HEADLESS=1` for `headless`) as a child process, keeps the last 200 KB of its output, waits for the discovery file and a `hello`, and returns `{ pid, port, connected }` (the `pid` is the game's, read from that file, and the child is `cargo`). `project_stop { force? }` sends `AppExit` through `ecs_send_event`, waits 5 s, then stops the **whole process tree**. On Windows, killing `cargo` alone leaves the game running (the exe stays locked and the port stays held), so the tool runs `taskkill /PID <child pid> /T /F` and then `taskkill /PID <game pid> /T /F` for the pid in the discovery file if it is still alive, and removes the stale discovery file; elsewhere it signals the child's process group and the game pid. `taskkill` is the one more program `exitium_mcp` may start. `project_status { tail? }` returns whether it runs, whether it is connected, its uptime and the output tail. Arguments are validated (features match `[A-Za-z0-9_/-]+`, never `editor` in a build for export), and the only programs started are `cargo`, `taskkill` (Windows, for `project_stop`) and, in Stage 4, the `exitium` binary. Stage 4 adds `project_new`, `project_export_check` and `project_export { target, out? }`, which start `exitium new` and `exitium export --json` as child processes (jam-mvp.md Stage 4: no `exitium_mcp -> exitium_cli` edge) and report progress lines as MCP progress notifications. The binary is found from `EXITIUM_CLI`, else `exitium` on `PATH`, else `cargo run -p exitium_cli` from the engine checkout recorded in the project's `Cargo.toml`.

### Threading

| Thread | In | Role |
|---|---|---|
| Main (the app thread) | game | Everything that touches the world: bus, tools, hooks, egui, rendering. |
| `exitium-live-accept` | game | `accept`, handshake checks. Never sees the world. |
| `exitium-live-reader`, `exitium-live-writer` | game | One pair per connection: lines in to a bounded `mpsc::sync_channel(64)` of `Incoming { id, method, params }`, replies out from a channel the main thread fills. The main thread never blocks on the socket. |
| PNG worker | game | A short-lived `std::thread` per screenshot encodes and base64-encodes off the main thread; the `Wait` replies when it finishes. |
| tokio current-thread | `exitium_mcp` | MCP stdio and the live client. |

The jam-mvp.md statement "the live-control server is the only extra thread" is refined here: the server is up to three threads, plus the asset workers and audio thread that assets-scene-export.md already lists. None touches the world; the main loop drains the queue at the one boundary point. In the game process the editor adds no thread on the web (it does not build there).

## MCP / editor surface

This section is the contract of the whole feature. Every merged spec lists an "exposure" surface; **all of it is reached through the registry, with schemas derived from reflection, so no crate hand-writes a tool or a panel** (C4).

### Tool list

Names are `<domain>_<verb>`. "Where" is the crate that registers the tool. Kinds: C command, Q query, W query with `Wait`. Undo: U undoable, J journal only, none.

| Domain | Tools | Where | Kind and undo |
|---|---|---|---|
| ecs | `ecs_get_stats`, `ecs_list_components`, `ecs_list_archetypes`, `ecs_query_entities`, `ecs_get_entity`, `ecs_get_component`, `ecs_list_schedules`, `ecs_get_schedule`, `ecs_list_resources`, `ecs_get_resource`, `ecs_list_events` | command | Q |
| ecs | `ecs_spawn_entity`, `ecs_despawn_entity`, `ecs_insert_component`, `ecs_remove_component`, `ecs_set_field`, `ecs_reparent`, `ecs_insert_resource`, `ecs_remove_resource`, `ecs_set_resource_field` | command | C, U (`ecs_set_resource_field` is J for `history = false` types) |
| ecs | `ecs_send_event` | command | C, J |
| reflect, serial | `reflect_list_types`, `reflect_get_type`, `reflect_dump_schema`, `reflect_get_schema_hash`, `serial_parse_text`, `serial_write_text` | command | Q |
| command | `command_undo`, `command_redo`, `command_history`, `command_batch` | command (bus) | C, none (they move the history) |
| scene | `scene_new`, `scene_load` | editor | C, U; refused in Play |
| scene | `scene_save { path?, scope?, drop_stale? }` | editor | C, none (writes a file); refused in Play; `scene_list`, `scene_validate` are Q. `scene_load` may return `prefabs_pending` (see "Scene save and load") |
| asset | `asset_import`, `asset_register`, `asset_set_settings`, `asset_rename`, `asset_remove` | editor | C, U (undo moves files back); all but `asset_set_settings` are refused in Play for a `Data` or `Prefab` asset |
| asset | `asset_list`, `asset_get` | editor | Q |
| play | `play_start`, `play_pause`, `play_resume`, `play_step`, `play_stop` | editor | C, J |
| play | `play_advance` | editor | C with `Wait`, J |
| render | `render_screenshot { camera?, view?, width?, height?, include_debug? }` | editor | W |
| render | `render_screen_to_world`, `render_world_to_screen` | editor | Q |
| editor | `editor_get_state`, `editor_pick` | editor | Q |
| editor | `editor_select` | editor | C, J |
| log | `log_tail` | editor | Q |
| data (Stage 5) | `data_types`, `data_list`, `data_get`, `data_find_references` | editor | Q |
| data (Stage 5) | `data_create`, `data_remove`, `data_set_field`, `data_set_element`, `data_revert_field`, `data_flatten`, `data_reload` | editor | C, U (`data_create` and `data_remove` also undo the file move; both are refused in Play) |
| data (Stage 5) | `data_save` | editor | C, none (writes a file); refused in Play |
| prefab (Stage 5) | `prefab_list`, `prefab_get`, `prefab_find_references` | editor | Q |
| prefab (Stage 5) | `prefab_instantiate`, `prefab_create`, `prefab_remove`, `prefab_revert_override`, `prefab_unpack`, `prefab_flatten { guid, deep? }`, `prefab_refresh` | editor | C, U (`prefab_create`, `prefab_flatten` and `prefab_remove` write or move a file and are refused in Play; `prefab_flatten` with `deep` returns `renamed` in `Outcome.output`, and `prefab_refresh` returns `PrefabRefreshOutput` with a capped `refused` list, see "Data assets and prefabs") |
| prefab (Stage 5) | `prefab_save` | editor | C, none (writes a file); refused in Play; for an instance of its own prefab, root prefab or variant, it refuses an outdated one with `InstanceOutdated` (nothing written; `NestedOutdated` is checked second), else it calls `rebase_instance` (see "Data assets and prefabs") |
| physics | `physics_apply_impulse` (C, J), `physics_raycast`, `physics_overlap_point`, `physics_overlap_shape`, `physics_shape_cast`, `physics_body_state` (Q) | `exitium_physics` | as listed |
| ui | `ui_build_tree`, `ui_add_node`, `ui_remove_node`, `ui_reparent`, `ui_set_field`, `ui_set_theme` (C, U), `ui_click` (C, J); `ui_get_tree`, `ui_get_node`, `ui_find`, `ui_get_theme`, `ui_hit_test`, `ui_get_stats` (Q) | `exitium_ui` | as listed |
| project | `project_build`, `project_test`, `project_run`, `project_stop`, `project_status`; Stage 4: `project_new`, `project_export_check`, `project_export` | `exitium_mcp` (ops, no running game) | none |

A game adds its own commands. `exitium_mcp --groups ecs,scene,...` limits the list when a client's context budget is tight (open question 6); a group is a domain prefix, so `data` and `prefab` (23 tools) can be left out together.

**Tool count, re-checked for SP10 (#206).** The budget this spec started with was about 90 tools (Performance, open question 6). Counting every spec that registers a tool, not only the table above:

| Source | Tools | Rows in the table above |
|---|---|---|
| This table, rows ecs to log (ecs 21, reflect and serial 6, command 4, scene 5, asset 7, play 6, render 3, editor 3, log 1) | 56 | yes |
| Data and prefab (this amendment): 12 data, 11 prefab | 23 | yes |
| UI (`ui-mvp.md`): 11 commands (the seven above and `ui_focus`, `ui_choose`, `ui_drag`, `ui_text_edit`) and 6 queries | 17 | the row lists 13; the four simulation commands are registered by U27 to U31, and the registry is the list |
| Physics (`physics-2d.md`): `physics_apply_impulse`, five queries, `physics_debug_draw` (Stage 4) | 7 | the row lists 6; SP8 (#149) adds `physics_debug_draw` |
| Binary serial (`serial-binary-format.md` M1): `serial_inspect_binary`, `serial_compare_binary`, `serial_validate_binary`, `serial_convert` | 4 | M1's doc-only amendment |
| Profiler (`ecs-scheduler.md`): `profiler_get_frame_timings`, `profiler_get_alloc_stats` | 2 | SP8 (#149) |
| Tasks (`tasks-job-system.md`): `tasks_get_stats`, `tasks_get_thread_budget`, `tasks_set_thread_budget` | 3 | SP8 (#149) |
| **Live tools** (what `schema.get` returns) | **112** | |
| MCP ops tools (`project_*`, no running game) | 8 | yes |
| **Client-visible total** (what `tools/list` returns: live plus ops) | **120** | |

**One unit: the `tools/list` payload.** Every budget below counts what an MCP client receives from `tools/list`, which is all client-visible tools (live and ops, 120 today) and their schemas. `schema.get` returns the 112 live tools only, and its latency row says so. The tally is over the 90-tool figure by 30 client-visible tools (22 live), and SP10 is 23 of the 120. The names-not-types rule keeps the average tool near 1.1 KB, so 120 tools are about **132 KB, about 33,000 tokens** at the 4 bytes per token this spec already uses. The decision: the ceiling is **re-based to 135 client-visible tools and 150 KB of `tools/list` payload** (the Performance rows and CB9's acceptance use these): 135 tools at 1.1 KB is 148.5 KB, so the two limits agree, and today's 132 KB leaves 18 KB (about 16 tools) of headroom instead of sitting on the limit. That covers today's specs and no more: tilemap (#147), pixel art and lighting (#148), Luau (#150), sim (#151), saves (#152), Steam (#153), backend (#154), net (#144) and export (#155) are not specced yet and are **not counted**. **Rule:** a spec or amendment that adds a tool adds its row to this table and its count to the tally in the same PR. **Trigger:** when the client-visible total passes 135 or the measured payload passes 150 KB, the deferred scheme of open question 6 (a `tool_search` meta tool, additive in `exitium_mcp`) is built before another tool merges. SP8 (#149) totals the tally again when it merges its rows.

### Exposure coverage, spec by spec

Each row lists what the spec asks for and how it is built here. "Generic" means no code names the type: reflection and the registry do the work.

| Spec | Its exposure | Built here |
|---|---|---|
| **ecs-storage-queries.md** | `ecs_*` read tools, `DynamicQuery`, the six mutation commands, `command_undo`, `command_redo`, `command_get_history`; hierarchy, inspector and archetype views | All tools in the table above (`command_get_history` is `command_history`). Hierarchy and inspector panels. The archetype and memory view is the profiler panel, cut by the roadmap: an agent has `ecs_get_stats` and `ecs_list_archetypes`, so there is no parity gap (X9). |
| **ecs-scheduler.md** | `InsertResource`, `RemoveResource`, `SetResourceField`, `SendEvent`, nine read tools, a Systems panel, a resource inspector, event counters in the profiler panel | The four commands and the read tools exactly; Systems tab and Resources tab. Event counters: `ecs_list_events` (profiler panel cut, X9). Non-undoable events resolved by `UndoKind` and the journal. |
| **reflect-model.md** | `reflect_list_types`, `reflect_get_type`, `reflect_dump_schema`, `reflect_get_schema_hash`; type picker; inspector layout from attributes; migration warnings | The four tools; the "Add component" menu is the type picker over `ReflectDefault` types; widgets read `range`, `hidden`, `tooltip`, `docs`, `custom`. Migration warnings: no migrations in the MVP, the hash tool exists. |
| **serial-text-format.md** | a parse tool, a write tool, paste and "copy as text", canonical formatting | `serial_parse_text`, `serial_write_text`; "Copy as text" and "Paste" on a component or field in the inspector (paste is `apply_text` then `ecs_set_field`); canonical formatting is parse then write. The JSON mapping is `json.rs`. |
| **app-platform.md** | `Time` (read), `TimeConfig` (read and write), `FrameStats`, `CursorWorld`, `WindowInfo`, `WindowConfig`, `InputSnapshot`, `Transform2d`, `GlobalTransform2d` (read only), events `InjectedInput` and `AppExit`, presets `app_pause`, `app_resume`, `app_step`, `input_inject`, a time control, a gizmo, an input and window panel, the `raw_event` hook | Resources and components are generic. `app_pause` and friends are **superseded by `play_*`** (which also own the snapshot), recorded in `app-platform.md` by AM2/AM3; `input_inject` is `ecs_send_event` of `InjectedInput`, and the event enum in that tool's schema makes it discoverable (X6). The time control is the toolbar. The gizmo writes `Transform2d` through `ecs_set_field`. The input and window panel is the Resources tab over `InputSnapshot` and `WindowInfo`. `raw_event` is the input path above (gap X2). |
| **render-v1.md** | `Sprite`, `Camera2d`, `Text`, `SceneView`, `RenderSettings`, `RenderStats`, `Screenshots`, `CameraView::{screen_to_world, world_to_screen}`, the scene view panel with gizmos, inspector fields | Components and resources are generic. `render_screenshot { camera?, view?: { center, rotation, zoom }, width?, height?, include_debug? }` wraps `Screenshots::{request, take}` with all of `ScreenshotRequest`'s fields as a `Wait`, resolves the camera the way `Screenshots` does (main camera, then `SceneView`), **encodes the PNG itself** with `exitium_assets::image::encode_png` on a worker thread, refuses sizes above 2048, and halves the size (or fails with `unsupported`) when the base64 payload would pass 8 MiB. `render_screen_to_world` and `render_world_to_screen` wrap the pure functions. The viewport shows `SceneViewTarget` through `egui-wgpu` on `Renderer::device()` and `queue()`, drawn by the overlay (gap X1). Gizmos use `DebugDraw`. |
| **physics-2d.md** | components `RigidBody`, `Collider`, `Velocity`; resources `PhysicsConfig`, `PhysicsDebugSettings`, `PhysicsStats`; commands `SetPhysicsConfig`, `SetDebugDraw`, `ApplyImpulse`; queries `raycast`, `overlap_point`, `overlap_shape`, `shape_cast`, `body_state` | Components and resources generic. **`SetPhysicsConfig` and `SetDebugDraw` are not built:** `ecs_set_resource_field` covers them with undo (physics open question 5 is answered: yes, the bus has a generic resource-field command). Physics registers `physics_apply_impulse` (no undo, `UndoKind::NotUndoable`) and the five queries itself in P15 and P16 (recorded in `physics-2d.md` by AM5), through `register_command` and `register_query`. The debug-draw toggle and stats tab are the Resources tab. |
| **ui-mvp.md** | seven commands, six queries, a node tree, an inspector from `UiNodeDesc`, node picking, a theme editor | `exitium_ui` registers them in U13 (D13; blockers and open questions recorded in `ui-mvp.md` by AM6). `ui_click` is `NotUndoable` (open question 7 answered); `ui_build_tree` is one command whose undo is `detach` and whose redo is `restore` (stable ids need no remap). The UI hierarchy view and inspector are **not** in the MVP shell: the editor has no edge to `exitium_ui` (see the graph above), and the UI editor is epic #6. An agent builds and inspects UI fully through the tools, so there is no parity gap. |
| **assets-scene-export.md** | `asset_*`, `scene_*`, `audio_*`, `project_*` tools; asset browser, scene menu, audio panel, Export menu; the **asset-picker widget** keyed on `custom("widget")` and `custom("kind")`; `mark_member` on spawn; "no undo" declaration | The asset and scene tools are `tools/assets.rs` and `tools/scene.rs`, each wrapping the plain functions of the spec (the table in that spec's "MCP / editor surface"). The picker is in `gui/widgets.rs`. `mark_member` is the `SpawnHooks` entry. No-undo is `UndoKind`. `project_*` are the ops tools. **The named `audio_*` tools are not built:** `AudioSettings`, `PlayAudio`, `PlayMusic`, `StopMusic` and `StopAllAudio` are reflected, so `ecs_set_resource_field` and `ecs_send_event` cover them with discovery through the event enum (X6). The audio panel is the Resources tab over `AudioSettings` (four sliders, undoable) plus two `EDITOR_ACTIONS` rows over `ecs_send_event`: a play button on audio assets in the Assets panel (`PlayAudio`) and "Stop all audio" in the toolbar (`StopAllAudio`). **No Export menu in the MVP** (gap X13, AM9). `play_stop` calls `exitium_scene::SceneLoadHook` to discard the loads the game left pending (#248, "Stop and pending loads"). |
| **data-assets-prefabs.md** | The 12 data tools and 11 prefab tools of its "MCP / editor surface" and their undo kinds; `scene_load`, `scene_validate` and `scene_save` with `prefabs`, `PrefabsPending` and `drop_stale`; `StaleInstanceEntry` surfaced; `InstanceOrigin` in `INTERNAL_COMPONENTS`; despawn, copy and paste of an instance and `prefab_refresh` undo through `write_scene` and `instantiate`; `begin_play` and `end_play` in `play_start` and `play_stop`; 14 entries refused in Play (the seven file-writing data and prefab commands, `scene_save`, `scene_new` and `scene_load`, plus `asset_import`, `asset_register`, `asset_remove` and `asset_rename` of a `Data` or `Prefab` asset); the bus's answer to `StaleEdit`; undo entries dropped on a disk reload; the Data Asset and Prefab panels, list and map element UI, nested badges | Tools: `tools/data.rs` and `tools/prefab.rs`, one registry entry per function, in the tool table (23 tools, tallied under it). The rest is "Data assets and prefabs", "Subtree snapshots for instances", "Failed undo and redo", "Disk reloads drop entries", the Play bullets, "Scene save and load" and the panel rows and element UI under "Panels". `DataStatus`, `DataSettings`, `PrefabStatus` and the events are reflected, so `ecs_get_resource`, `ecs_set_resource_field` and `ecs_send_event` cover them with no tool of their own. FD2 adds `InstanceOrigin` to the facade's `INTERNAL_COMPONENTS`, FH1 passes that list to `CommandConfig.internal_components`, and FH2 checks the member. SP8 builds the panels. |
| **jam-mvp.md** | C1 to C6, the Stage 3 rulings, the open questions assigned to #110 | Answered in "Open questions" (the three decisions it left to this spec are D6, the wasm status of `exitium_command`, and the headless server). |

### Gaps this spec found

Each is a decision made here, or a follow-up filed by the architect with `status:needs-approval` (see "Downstream adjustments"). X1 and X2 block ED8 and FH1, X3 blocks ED6; the rest block nothing.

| Id | In | Gap | Resolution |
|---|---|---|---|
| X1 | render-v1.md | `Renderer::render` acquires, draws and presents the surface in one call, so the editor cannot draw egui on the window. Texture-only passes may not acquire the surface at all. The game's `Camera2d` passes also draw on the surface under the panels, wasting GPU time in the editor. | **AM1.** A `SurfaceOverlay` trait, `Renderer::set_overlay`, `render` acquiring the surface whenever an overlay is set, and `RenderSettings.draw_cameras_to_surface` (default true). Contract sketch below. Blocks ED8. |
| X2 | app-platform.md | `WindowHandler::raw_event` is described for keyboard, mouse and cursor events. egui-winit also needs focus, IME, modifiers, scale and file-drop events. A hidden or occluded window may stop frames, so a request waits. | **AM2.** `raw_event` receives every `WindowEvent` (consumption applies only to input events); the exact `PlatformPlugin::with_raw_event_hook` signature is pinned; the platform exposes a wake handle (`EventLoopProxy`) so the server can request a frame. Blocks ED8. |
| X3 | app-platform.md | No way to freeze `Update` in Edit mode. | **AM3.** A reflected `SimulationMode { Running, Frozen }` read by `run_frame`: Frozen skips the tick loop and `Update`, and still runs `First`, `PostUpdate`, `Extract` and `Last`. **Blocks ED6**, which sets `Frozen` in Edit. |
| X4 | reflect and the specs | The attributes this spec relies on are not on the types that need them: `custom(readonly = true)` (`Time`, `FrameStats`, `RenderStats`, `PhysicsStats`, `AudioStats`, `AssetStatus`, `CursorWorld`, `WindowInfo`, `InputSnapshot`), `custom(history = false)` (`SceneView`), `custom(play_snapshot = true)` (opt-in for game resources). | **AM4**, one small issue per crate. Without them the editor treats an unmarked type as editable, undoable and not snapshotted: correct, only less polished. |
| X5 | physics-2d.md | P15 builds `SetPhysicsConfig` and `SetDebugDraw`, which duplicate the generic resource command; its open question 5 is open. | **AM5**, an amendment of `physics-2d.md` (and **AM6** for `ui-mvp.md`'s open questions 5 and 7 and U13). |
| X6 | assets, app | Named `audio_*` and `app_*` presets and `input_inject` in two specs. | Superseded by `play_*` and the generic event tool. The supersession is recorded in the files that made the promise, by amendment issues with their own Footprints: AM9 (`assets-scene-export.md`, including `audio_set_volume`, whose undoable edit is `ecs_set_resource_field` on `AudioSettings`) and AM2/AM3 (`app-platform.md`, "Decides"). |
| X7 | ui-mvp.md | The UI tree is not in a scene, so Play and Stop do not snapshot it, and scenes do not save it. | Documented limit; the tree is rebuilt by the game's `Startup` or saved as a `.ui` asset (ui-mvp.md open question 8). Epic #5 and #6. |
| X8 | assets-scene-export.md | Scenes hold entities only; resources are not persisted. | Play uses an opt-in `play_snapshot` attribute; durable resource persistence stays with epic #7 (saves). |
| X9 | storage and scheduler specs | The profiler panel (archetype and memory view, event counters) is cut by the roadmap. | The tools exist, so an agent can do everything; the human panel is epic #6. |
| X10 | the CLI template | `exitium new` writes no `.mcp.json`, so an agent has no ready MCP configuration. (The token file is outside the project tree, so no `.gitignore` entry is needed.) | **AM7.** |
| X11 | egui | `default_fonts` brings `OFL-1.1` and `Ubuntu-font-1.0` through `epaint_default_fonts`, which `deny.toml` does not allow. | Default features off; the editor embeds **Roboto v2.138 (Apache-2.0)**, chosen in "The editor font" below. Resolves render-v1.md open question 7 for the editor only. |
| X12 | jam-mvp.md | Stage 3 is larger than its estimate (about 15 PRs). This spec files 34 issues in Stages 3 and 4, plus the amendments AM1 to AM9. | See "Performance"; the roadmap's counts are updated by AM8. |
| X13 | assets-scene-export.md | The spec asks for an Export menu in the editor that runs the CLI. `project_export` is an ops tool of the MCP process, not a registry entry of the game, so the editor cannot call it by name, and the parity test could not pass for that row. | **The MVP editor has no Export menu.** Export is the CLI (`exitium export`) for a human and `project_export` for an agent, and the human who wants it in the editor is epic #6. The agent can do everything the human can here, so there is no parity gap; a game-side `export_run` host tool (spawning the CLI from the game) is the way back if wanted, and would add a registry entry and its menu row together. Recorded in AM9. |

**AM1 contract sketch** (the render spec's amendment owns the final signatures):

```rust
pub trait SurfaceOverlay: Send + Sync + 'static {
    /// Once per presented frame, after the last camera pass and before submit.
    fn record(&mut self, cx: OverlayCx<'_>);
}
pub struct OverlayCx<'a> { pub device: &'a wgpu::Device, pub queue: &'a wgpu::Queue, pub encoder: &'a mut wgpu::CommandEncoder,
                           pub target: &'a wgpu::TextureView /* format F */, pub size_px: UVec2, pub scale_factor: f32 }
impl Renderer { pub fn set_overlay(&mut self, overlay: Option<Box<dyn SurfaceOverlay>>); }
```

The editor's overlay and its boundary hook share one `Arc<Mutex<EguiGpu>>` (the `egui_wgpu::Renderer` and the latest `FullOutput`), see "Who owns the egui renderer": the hook registers textures outside `record`, and `record` paints one `LoadOp::Load` pass over the surface. AM1 therefore needs no texture-registration API in `exitium_render`.

### Parity test

The rule is enforced three ways.

1. **By construction.** GUI code takes `&ReadView` and `&mut ActionSink` and cannot name `&mut World`. `ActionSink::push(tool, args)` is the only way a panel acts, and the boundary hook submits it through `submit_by_name`, the function the server calls for `tool.call`.
2. **By table.** `gui/actions.rs` declares `EDITOR_ACTIONS: &[EditorAction { id, label, tool }]`, one row per menu item, button, drag or paste the shell offers. Every panel issue adds its rows.
3. **By test** (XT2, in `exitium_editor`'s tests): for every row, (a) `tool` exists in the schema the server reports and has an input schema; (b) the action is run through the sink in a headless app and the MCP binary runs the same tool with the same arguments in a second headless app; the two worlds, written by `write_scene`, are equal; (c) every registry command has either an `EDITOR_ACTIONS` row or an entry in an explicit `AGENT_ONLY` list with a reason (the reverse direction is not required: the agent may do more than the human). The test fails when a row names a tool the server does not report, so deleting an MCP tool, or adding a button without its tool, breaks CI.

**Rows added by SP10.** `DataStore` and `PrefabStore` are not in the world, so check (b) also compares, for a data or prefab action, the text `data_get` returns for the touched guid (and `prefab_get` for a prefab), as well as the `write_scene` text. Queries need no row (check (c) is about commands). The panels of the Stage 5 SP8 issues add these rows; until a panel issue lands, its commands are in `AGENT_ONLY` with the reason "panel: SP8 (#149)".

| Row id | Control | Tool |
|---|---|---|
| `data.new` | New data asset (type, path, optional base) | `data_create` |
| `data.set` | Edit a field of a data asset | `data_set_field` |
| `data.element` | Insert, remove, move, set or put a list or map element | `data_set_element` |
| `data.revert` | Revert a field, or restore a ghost row (`key`) | `data_revert_field` |
| `data.flatten` | Flatten a variant | `data_flatten` |
| `data.save` | Save, and "Save anyway" (`overwrite`) | `data_save` |
| `data.take_disk`, `data.keep_mine` | The two buttons of the conflict banner | `data_reload` |
| `prefab.place` | Place a prefab (drag from the Assets panel, or a button) | `prefab_instantiate` |
| `prefab.new` | Create a prefab or a variant; a prefab made from a selection then pushes `prefab.save` as a second action | `prefab_create` |
| `prefab.save` | Save, or apply an instance to its prefab | `prefab_save` |
| `prefab.revert` | Revert an override, or restore a ghost row (`key`) | `prefab_revert_override` |
| `prefab.unpack` | Unpack an instance | `prefab_unpack` |
| `prefab.flatten` | Flatten a variant (`deep` checkbox); after a `deep` flatten with a non-empty `renamed`, the panel lists each `old` to `new` pair and says dependents naming them are stale | `prefab_flatten` |
| `prefab.refresh` | Refresh one instance, or all outdated ones (no `entity`); after a refresh-all the panel shows the refused count and the capped list when `refused_count` is not 0 | `prefab_refresh` |
| `hierarchy.select_outermost` | Select outermost, on a nested badge | `editor_select` |

`AGENT_ONLY` gains `data_remove` and `prefab_remove` with the reason "the MVP panels have no Remove button; a human removes an asset in the Assets panel (`asset_remove`), which refuses a removal that would leave a variant or container dangling (AK1) and is refused in Play for `Data` and `Prefab` assets, as `data_remove` is". A reorder or an add on a **live instance** is the existing `ecs_set_field` row, and "Open container" is view state with no action.

## Performance

Proposals, like the roadmap's. Budgets are p50 on the min-spec reference runner (4 cores, 8 GB), release, one thread unless stated; criterion benches use the 5% gate (docs/benchmarks.md); absolute figures are provisional ceilings that the first benchmark PR may re-baseline with a note to the owner. The roadmap's round-trip budgets (one command in 50 ms at p95, a 1280x720 screenshot in 250 ms) are inputs.

| Operation | Budget |
|---|---|
| `ecs_set_field` `apply`, an `f32` field, excluding JSON | <= 2 us |
| JSON arguments to a `SetField` command (100 bytes) | <= 5 us |
| `ecs_spawn_entity`, 5 components, with bus bookkeeping | <= 25 us |
| `undo` and `redo` of `ecs_set_field` | <= 2 us |
| Despawn and undo of a 50-entity subtree, 4 components each | <= 2 ms |
| Despawn and undo of one 20-node prefab instance (5 overrides), through `write_scene` text and `instantiate` | <= 1 ms |
| `rewrite_live_references` after that undo, 10,000 components that hold an `Entity` | <= 20 ms |
| History memory | <= 400 B per `ecs_set_field` entry; 1,000 entries or 16 MiB |
| `schema.get`, 200 reflected types, 112 live tools (the SP10 tally, see "Tool list"), cold | <= 30 ms; warm (same revision) <= 1 us |
| `tools/list` payload, 120 client-visible tools (ceiling 135 tools) | <= 150 KB (about 37,500 tokens; 132 KB expected at 1.1 KB a tool), generic tools <= 1.5 KB each |
| Boundary hook with no request and the GUI hidden | <= 15 us |
| Tool work per boundary | <= 4 ms (`request_budget`); the rest waits one frame |
| One command, MCP to world and back (loopback) | <= 50 ms at p95, including up to one frame of waiting |
| `ecs_query_entities`, a page of 256 entities with 3 components, as JSON | <= 3 ms |
| `render_screenshot` 1280x720 round trip | <= 250 ms; main-thread cost <= 3 ms (PNG and base64 on a worker) |
| Editor frame (egui run), 2,000 entities, inspector with 10 components | <= 2.0 ms CPU; <= 0.3 ms with the panels hidden |
| Overlay record (egui paint), a typical frame | <= 1.0 ms CPU |
| `play_start`, 1,000 entities / 10,000 entities | <= 20 ms / <= 100 ms (scene write budget) |
| `play_stop`, 1,000 entities / 10,000 entities | <= 30 ms / <= 150 ms (scene instantiate budget), plus `DataStore::end_play` with 100 edited entries <= 1 ms (`exitium_data/play/end_play/100_edited`) |
| Log capture, one event after the level filter | <= 1 us; ring 4,096 entries, <= 1 MiB |
| Idle server | 0 CPU (blocking reads), <= 64 KiB plus the log ring |
| Added cost of `--features editor` with the panels hidden | <= 0.1 ms per frame |

Benchmarks: `exitium_command/bus/{set_field,spawn_5,undo_redo_set_field}`, `exitium_command/json/{bind_component,write_component}`, `exitium_command/schema/build_tools`, `exitium_editor/undo/despawn_instance_20_nodes`, `exitium_editor/frame/{inspector_10_components,hierarchy_2000}` (a headless `egui::Context`, no GPU) and `exitium_editor/server/decode_dispatch` (a pure function, not a socket, so the gate is stable). Complexity: the bus is O(1) per command plus the command's own work; history trimming is amortized O(1); the hierarchy rebuild is O(entities) and is throttled to 4 Hz above 10,000 entities.

**Stage 3 size, honest count.** jam-mvp.md estimated about 15 PRs (command bus 3, editor lane 6, MCP lane 4, hook 1, tests 1) and a critical path of 11. The real list below is 12 issues in the command crate, 13 in the editor, 4 in MCP (one of them Stage 4), 3 facade (FH0, FH1 and FH3, the last added by #248) and 2 tests: 34 PRs. The critical path is about 12 + 13 + 1 (FH1) + 2 = 28, because the command crate is a serial chain that both lanes wait for (R3) and the editor lane is serial in one crate. FH0 is off the path (it needs only CB2 and the facade chain). The amendments AM1 to AM3 run beside the command chain. If the owner wants a shorter path, the first cuts are the Systems tab, the asset browser panel and `serial_*` text tools (each about one PR), not the bus.

## Test plan

- **Bus.** Apply, undo and redo for every built-in command, including a seeded random sequence of commands followed by undo-all (the world, written by a reflective dump, equals the start) and redo-all (equals the end). A failed command leaves the world unchanged (entity and archetype counts, every change stamp and the reflective dump). The random sequence includes components that hold an `Entity` of another entity (`Target(Entity)`, `Vec<Entity>`, a map keyed by `Entity`) and despawn and undo of their targets, so the live-reference rewrite is covered; undo-all must equal the start including those values. Non-undoable commands are journalled and do not clear the redo stack. `InSchedule` when called from a system. Merging within a gesture and never without one. `batch` atomic rollback, and `rollback_failed`. Entity remap: despawn, undo, then `SetField` on the old id works, and redo despawns the new one. History caps. A panic in a command is caught, reported as `internal`, and clears the history.
- **Reflection surface.** A rejected `ecs_set_field` flags nothing (`Changed<T>` stays false); an accepted one flags exactly once. `ecs_get_entity` lists unreflected components. Every query leaves entity and archetype counts, all change stamps and the reflective dump unchanged; the only allowed effect is the cursor `ecs_query_entities` mints on its first page, and the test asserts that this is the single exception (the cursor value is compared separately: it advanced by exactly one).
- **JSON and schema.** Every row of the serial JSON mapping table in both directions; `JSON -> reflect -> text` equals the text format on the serial golden files; the schema of every registered test type validates its own sample values; text-form types are `string`; golden schema files for a fixed test component set; a deterministic tool list (the same registry gives the same bytes).
- **Protocol.** Golden JSON for every message above. Framing: a 16 MiB line is accepted and one byte more is refused; random bytes and every truncation never panic; nesting over 128 is an error. Handshake: wrong token, wrong protocol version, no hello within 5 s, an HTTP-looking first line, a second client (`busy`), idle drop. The listener is loopback (the test reads the bound address). Requests are answered in order of submission, a `Wait` reply arrives later than a later `Done` reply.
- **Server and tools (headless app, std TCP client).** Every host tool through `tool.call`: scene save and load round trip (the second world's `write_scene` text equals the first's), unsaved-component warnings, `mark_member` on spawn and the Untitled scene, asset import and undo, `play_start`, `play_step`, `play_advance`, `play_stop` (the world equals the snapshot, new ids, selection remapped, history cleared), **`play_stop` after a game-driven scene change (#245):** the test registers a system that does what the facade's `LoadScene` glue does, with the plain API (Replace: `despawn_scene` of the active scene, then `ParsedScene::instantiate` with `scene: None`; Additive: `instantiate` with `scene: None`). Three runs from the same start (a saved scene with a few entities, `Scenes.active = Some(A)`): `play_start`, one Replace of the same file, `play_stop`; `play_start`, one Additive load, `play_stop`; `play_start`, a Replace then an Additive load, `play_stop`. In each, before Stop `Scenes` differs from the pre-play value (the test asserts it, so the case is real), and after Stop `Scenes` equals the pre-play value (a reflective dump of `next`, `scenes` and `active`: `active == Some(A)`, no `SceneInfo` added in Play, A's entry with its `source`), `write_scene(Scene(A))` equals the snapshot text, the entity count equals the pre-play count, and no entity carries a `SceneMember` that is not in `Scenes.scenes`; a second `play_start` then allocates the same `SceneId` as the first did (the reuse is safe). A variant with a Replace that the test makes remove A's `SceneInfo` shows the entry back after Stop. **`play_stop` with a load pending (#248):** the test installs a `SceneLoadHook` whose function clears a test-owned list, and a `First` system that serves that list with the plain API once a test flag marks the asset ready (a slow asset). `play_start`, a Replace entry added to the list (flag off), `play_stop`, flag on, five frames: `Scenes` equals the pre-play value, `write_scene(Scene(A))` equals the snapshot text, the entity count equals the pre-play count, and `discarded_loads.pending == 1`. The control run without the hook installed shows `Scenes.active` changed after the frames, so the test cannot pass by accident. Without a hook the result has `discarded_loads` all zeros; the hook is called once, after `StopAllAudio` and before the first despawn (the test records the order), and `play_start` does not call it; an entry added to the list after `play_stop` returns is served. The end-to-end version with the real glue is FH3's. `render_screenshot` with a headless renderer (skipped without an adapter unless `EXITIUM_REQUIRE_GPU=1`, as render-v1.md), `log_tail`.
- **Data and prefab tools (Stage 5).** Every one of the 23 tools through `tool.call` in a headless app with `DataPlugin` and `PrefabPlugin`, with the result equal to the Rust API's as JSON (a test per tool); every query leaves counts, stamps and the reflective dump unchanged (`prefab_get { entity }` included). **Play:** each entry of `REFUSED_IN_PLAY` returns `validation_failed` with the hint in Playing and in Paused and runs in Edit (the four asset entries are refused for a `Data` or `Prefab` asset and run for an image; `scene_save` in Play leaves the scene file's bytes unchanged, and `scene_save { path: <new> }` leaves the file absent, the `AssetRegistry` and the manifest unchanged, and `EditorState.dirty` and `scene_path` as they were; `scene_new` and `scene_load` for Replace and for Additive leave the entity count, `Scenes` (a reflective dump of `next`, `scenes` and `active`), `EditorState.scene_path` and `dirty`, and the history unchanged), and the test fails when a listed name is not a registered command; `asset_set_settings` of an image runs in Play and its value is still set after `play_stop`, and `scene_list`, `scene_validate`, `asset_list` and `asset_get` run in Play; `data_set_field`, `data_reload`, `prefab_instantiate`, `prefab_unpack` and `prefab_refresh` run in Play; `play_start`, three data edits, a disk reload of a fourth entry, `play_stop`: the three are restored with their dirty state, the reloaded one keeps the disk value, and the result lists `restored` and `applied_pending`. **History:** an edit, a disk reload of the same guid (`DataChanged`) and `command_undo` does not undo that edit (its entry was dropped; with no other entry it returns `nothing_to_undo`), while an entry of another guid still undoes; a forced `StaleEdit` from `undo` drops the entry, returns `undo_failed` with the reason, and the next `command_undo` applies the entry below; the same for redo. **Instances:** despawn an instance, undo it: new ids, a fresh `InstanceOrigin`, stale entries kept, `scene_save` writes the same text and `prefab_refresh` works on it; despawn a node inside an instance, undo it: the whole instance comes back and every entity is remapped; a `Target(Entity)` on another entity points at the restored one; a counting hook on the reflected snapshot path shows no instance entity was captured component by component; `prefab_refresh`, undo, redo; `prefab_refresh` without an `entity` is one history step. **Scenes:** `scene_load` of a scene whose prefab is not loaded returns `prefabs_pending` with the guids, spawns nothing (entity count unchanged, Replace does not despawn the active scene), and succeeds once the prefabs are `Ready`; a prefab that fails gives `validation_failed`; `scene_save` of an instance with a stale override warns `StaleInstanceEntry` and writes it back, and with `drop_stale: true` drops it; a scene with an instance and no store fails with `PrefabStoreMissing`; `InstanceOrigin` gives no `UnsavedComponent` warning. That `InstanceOrigin` is in the facade's `CommandConfig.internal_components`, and that `ecs_get_entity` lists none under `unreflected`, is FH2's test (it needs the facade and FD2); FH1 only checks that the facade passes the scene glue's list through.
- **GUI without a GPU.** A headless `egui::Context` runs every panel against a test world and a recording `ActionSink`: widgets exist for every `TypeInfo` kind; `range` makes a slider; `hidden` skips; `derived` and `readonly` are disabled; the asset picker lists only the requested kind; an edit pushes exactly one action with the right arguments. **List and map elements:** for a variant and for an instance, an added, a changed and a moved element each draw their marker; a removed element draws a ghost row in its base position and its restore button pushes `data_revert_field` or `prefab_revert_override` with the `key`; a row drag pushes `data_set_element { op: move }` on a data asset and `ecs_set_field` on an instance; an add whose key exists pushes nothing and shows "key exists"; an unkeyed list shows "replaced as a whole", no markers and no ghost rows, and its edit pushes the whole value. **Nested badge:** a `PrefabNested` node shows the badge, "Select outermost" pushes `editor_select` of the outermost root, and Refresh, Unpack and Revert are disabled on it.
- **MCP crate.** A fake live server (a std TCP listener in the test) drives `exitium_mcp`: `initialize`, `tools/list` before and after connect, `list_changed` on a revision change, `tools/call` forwarding, error mapping with `isError`, an image block for a screenshot, `not_connected` with the hint, reconnect, ping. Ops tools against a tiny fixture project (a fake `cargo` shim, as the CLI tests do): argument validation, diagnostics parsing, `project_run` output capture and `project_stop`.
- **End to end (XT1).** A headless app with `LiveControlPlugin`, the app, ecs, scene and assets plugins and test components; the **`exitium_mcp` binary as a subprocess**, driven by a small MCP client in the test (JSON lines on its stdin and stdout, no SDK). The script: `initialize`, `tools/list`, `ecs_spawn_entity` (three entities, one with a parent), `ecs_set_field`, `command_undo` and `command_redo`, `scene_save`; a second app loads that file through the MCP binary and `scene_save`s again; the two scene texts are equal. Finally `play_start`, `play_advance`, `play_stop`. **Finding the binary:** `tests/common/mcp_bin.rs` first honours the environment variable `EXITIUM_MCP_BIN` (an explicit override, used as is). Otherwise it **always** runs `$CARGO build -p exitium_mcp` once per test process (guarded by a `Once`, same profile and target directory; a no-op when the binary is fresh, so a stale binary from an earlier build is never driven against a newer protocol), then takes `current_exe()` (`target/<profile>/deps/<test>`), two parents up, plus `exitium_mcp` (`.exe` on Windows), and fails with the exact command to run if the file is still missing. The handshake's `protocol` number is also checked, so a mismatch fails with both numbers. `CARGO_BIN_EXE_*` is not available because the binary belongs to another package, and artifact dependencies are unstable, so this adds no edge and needs no `xtask` change.
- **Drain in a shipped game (FH0).** A facade test builds an app with `DefaultPlugins` and no `editor` feature, `enqueue`s a command from a system, runs one frame, and sees it applied; before `attach_host`, `enqueue` returns `no_host`.
- **Parity (XT2).** As described above.
- **Platform.** `cargo build --workspace --target wasm32-unknown-unknown` covers `exitium_command` (it is not `NATIVE_ONLY`); `cargo xtask ci all` passes; the dependency tree check below.

## Dependencies and wiring (for intake 2)

Everything the implementation issues need from `Cargo.toml`, `Cargo.lock`, `deny.toml` and `xtask/`, so no issue below edits them (C5, C6). Versions were checked on crates.io on 2026-11-18. **Compatibility check:** a scratch crate outside the repo with the exact feature lists below (plus wgpu 30.0.2 with the render spec's features and winit 0.30.13) resolved to **one `wgpu` (30.0.2) and one `winit` (0.30.13)** and passed `cargo check` on `x86_64-pc-windows-msvc`; the 334 packages of its full metadata (all targets) were checked against the `deny.toml` allow list and none was outside it. `cargo deny` itself was not available, so intake 2 runs it and reports `multiple-versions` warnings (the scratch tree has two each of `hashbrown`, `miniz_oxide`, `rustc-hash`, `syn` and `windows-sys`). `egui`, `egui-wgpu` and `egui-winit` 0.37.0 need Rust 1.95 and `rmcp` 1.88; the pinned toolchain is 1.100.0. The editor is native only, so no wasm check applies to it; `exitium_command` adds only `serde` and `serde_json`, both wasm-clean.

| Crate | Version | Features | Used by | Licence | wasm32 | Why not std |
|---|---|---|---|---|---|---|
| `egui` | 0.37.0 | `default-features = false` (**no `default_fonts`**) | `exitium_editor` | MIT OR Apache-2.0 | not needed (native only) | An immediate-mode GUI with text layout and widgets is the editor. Alternatives (iced, slint) need their own renderer and a larger design. No `default_fonts`: `epaint_default_fonts` is `(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0`, which `deny.toml` rejects. |
| `egui-wgpu` | 0.37.0 | `default-features = false` (the defaults enable `wgpu/webgl` and `macos-window-resize-jitter-fix`; we want neither) | `exitium_editor` | MIT OR Apache-2.0 | not needed | Paints egui with the game's wgpu device. Needs `wgpu ^30.0`, which is the render spec's 30.0.2. |
| `egui-winit` | 0.37.0 | `default-features = false`, `["x11", "clipboard"]` | `exitium_editor` | MIT OR Apache-2.0 | not needed | Turns winit events into egui input. Needs `winit ^0.30.13`, the workspace entry. `clipboard` pulls `arboard` and, on Windows, `image` 0.25 (`png`, `bmp`); it is there for pasting into the inspector. If `cargo deny` or review rejects that subtree, drop `clipboard` (open question 3). `links` and `accesskit` stay off. |
| `winit` | the workspace entry (0.30.13) | as declared by app-platform.md | `exitium_editor` (also reachable as `egui_winit::winit`) | Apache-2.0 | n/a | The editor names `WindowEvent`; one version. No `Cargo.lock` change. |
| `rmcp` | 3.11.0 | `default-features = false`, `["server", "transport-io"]` (no `macros`: tools are dynamic) | `exitium_mcp` | Apache-2.0 | not needed | The MCP protocol, versions and stdio framing (D7). Pulls `schemars`, `chrono`, `uuid`, `sha2`, `indexmap`, `futures` and others, in the MCP binary only. |
| `tokio` | 1.54.1 | `default-features = false`, `["rt", "macros", "sync", "time", "net", "io-util", "io-std", "process"]` | `exitium_mcp` | MIT | not needed | `rmcp` is async; ops tools spawn child processes with timeouts. Current-thread runtime, no `rt-multi-thread`. |
| `serde` | 1.0.229 | `derive` | `exitium_command` (protocol types), `exitium_mcp` | MIT OR Apache-2.0 | yes | Wire structs with unknown-field tolerance. |
| `serde_json` | 1.0.154 | default | `exitium_command`, `exitium_editor`, `exitium_mcp` | MIT OR Apache-2.0 | yes | A correct JSON parser and writer is high-risk to hand-write; it is already in `rmcp`'s tree. Hidden behind `RawJson` and the `json` module so game code never sees it. The reflect and serial crates stay free of serde. |
| `tracing-subscriber` | 0.3.23 | `default-features = false`, `["std", "registry", "tracing-log"]` | `exitium_editor` | MIT | not needed | A `Layer` for the console, and the `log` bridge so wgpu's and egui's records land. |
| `getrandom` | 0.4.3 | default | `exitium_editor` | MIT OR Apache-2.0 | not needed | The session token needs OS randomness; std has none. (assets-scene-export.md's "not added" list means the runtime crates; the editor is native only.) |
| `tracing` | the workspace entry (0.1.44), feature `std` | | `exitium_editor` | MIT | | Already declared. |
| `criterion` | the workspace entry | dev | `exitium_command`, `exitium_editor` | MIT OR Apache-2.0 | n/a | Benchmarks. |

Not added, on purpose: `egui_dock` and `eframe` (no docking, no second window loop), `tungstenite` or an HTTP server (std TCP is enough), `base64` (a 25-line encoder with RFC 4648 vectors, in `json.rs`), `png` or `image` as a direct dependency (the editor calls `exitium_assets::image::encode_png`), `tempfile` and any MCP client for the tests (std, and a 60-line JSON-lines client), `clap` (the MCP binary takes two flags).

**Crate edges and manifest wiring** (intake 2): the edges in "Crate map and dependency graph"; `crates/exitium_command/` created (it does not exist yet) with `CLAUDE.md`, `[dependencies]` core, ecs, reflect, serial, serde, serde_json, dev `criterion` and the `[[bench]] name = "bus"`; `exitium_editor` and `exitium_mcp` `Cargo.toml` dependency tables as in the table above and the graph; `crates/exitium_mcp/src/main.rs` declared as the `exitium_mcp` binary (the library stays); the optional `exitium_command` dependency of `exitium_physics` and `exitium_ui`, plus a **dev-dependency on `exitium_command`** in both (their tests round-trip each command through its reflected schema, P15 and U13); facade: `exitium -> exitium_command` and `exitium -> exitium_editor` as an optional dependency with `[features] editor = ["dep:exitium_editor"]`.

**Not in intake 2 (SP10, #206):** `exitium_editor -> exitium_data`. It is intake 3's edge (#158, C3; the data crate is a frozen crate, so the edge costs no parallelism), and only the Stage 5 data tools (DP3 onward) use it. The prefab tools and the instance codec need only `exitium_scene`, which the editor already has. No new crates.io dependency.

**Other intake 2 edits this spec asks for:**
- `xtask/src/ci.rs`: add `exitium_mcp` to `NATIVE_ONLY`; extend `FEATURE_CHECKS` with a native-only list so `("exitium", "editor")` runs clippy and test on the host and is **not** built for wasm32 (today `wasm()` builds every `FEATURE_CHECKS` entry for wasm32). Without it the facade's `editor` code is never compiled in CI.
- `crates/exitium_reflect_derive/`: add `exitium_command` and `exitium_editor` to `ENGINE_CRATES` (both derive `Reflect` and depend on `exitium_reflect` directly, so the `crate_paths.rs` drift test fails until they are classified) and `exitium_mcp` to `NOT_DERIVE_USERS`. Intake 2 lists the derive crate under `Edits` for this, as assets-scene-export.md does.
- `deny.toml`: no change expected; intake runs `cargo deny check`.

## Open questions

1. **Edit mode and `Update` (X3).** The frozen-mode amendment is proposed; the owner may prefer "game code must tolerate Edit" (no amendment). Recommendation: amend; it is small and Unity-like.
2. **Roboto 2.138 for the editor (X11).** Chosen in "The editor font". The owner may prefer another permissive font; the choice is one file and one `include_bytes!`. It is not the engine's default game font (render-v1.md open question 7).
3. **`clipboard` and its `image` subtree.** `egui-winit`'s `clipboard` feature adds `arboard` and, on Windows, the `image` crate (`png`, `bmp`). The tree passes the licence list, but `image` is a large crate the assets spec chose not to depend on. Recommendation: keep for the MVP (humans paste text forms), drop if review objects.
4. **A game view in the editor, and pointer mapping.** The viewport shows only the scene view; the game's cameras draw under the panels (or not at all, with `draw_cameras_to_surface = false`). A game view needs `Camera2d` to target a texture and pointer coordinates mapped through the panel's rectangle. Recommendation: after the MVP, as a render amendment.
5. **Docking and saved layouts.** Cut. `egui_dock` is a dependency and a design of its own. Recommendation: epic #6.
6. **Tool count and context cost.** The SP10 re-check counts 120 client-visible tools (112 live and 8 ops), about 33,000 tokens (132 KB) of `tools/list` in a client that loads them all (under "Tool list": the ceiling is re-based to 135 tools and 150 KB, with a rule and a trigger). Mitigations built in: names-not-types schemas and `--groups`. If it is still too much, a two-level scheme (a `tool_search` meta tool that lists names and a `tool_call` that invokes one) is additive, because the tool table already lives in the MCP crate.
7. **`rmcp` risk.** `rmcp` is 3.x and moves with the MCP spec. MC1 begins with a 100-line spike of the two handler methods and `list_changed`; if the SDK cannot do dynamic tools, structured content or progress cleanly, the fallback is the hand-written server named in D7, and only `exitium_mcp` changes.
8. **A minimized or occluded window.** Frames may stop, so a request waits. AM2 adds the wake handle; XT1 cannot test it (headless). A manual check on Windows is recorded in the ED2 PR.
9. **History after Stop and scene Replace.** Cleared. A smarter remap (old entity to new by label) would keep it. Recommendation: not in the MVP.
10. **More than one client.** One at a time. A second tool (a profiler, a test harness) may want to connect while the MCP server holds the slot. Recommendation: wait for a need.
11. **`play_snapshot` opt-in versus opt-out.** Opt-in is safe (engine state is never rewound) but a game author must mark their resources. If agents forget, `play_stop` leaves game state dirty. Recommendation: keep opt-in, and have `play_start` return the list of reflected resources it will not restore so the agent sees it.
12. **Headless env var.** `EXITIUM_HEADLESS` is read by `DefaultPlugins` (facade). If `DefaultPlugins` should stay free of environment reads, the game's `main` reads it instead and the template does. Recommendation: the facade, so `exitium new` games get it free.

## Implementation issues

Filed by the architect after this spec merges, into the Jam MVP milestone, with the `file-issue` skill. Every issue edits one crate (the facade issue edits none and holds `crates/exitium/` as a hotspot, C1), is about 600 changed lines or fewer, has acceptance criteria, `Blocked by` lines and the full labelled Footprint. Labels: `area:editor` for the command crate and the editor lane (there is no `area:command` label; the bus is Phase 4 work), `area:mcp`, `area:facade`; role `impl-editor-tools` for every issue except the facade issue, which takes the role the facade chain uses. Every issue is `Blocked by <intake-2>` (C6), and an issue in a lane is `Blocked by` the one before it. `<intake-2>` is the Stage 2 to 4 intake issue. Predecessors from other specs are named by their spec's id (for example "app A2" is `app-platform.md` A2, "assets AP3" is `assets-scene-export.md` AP3). Lane order, R3 and R4: the command chain runs alone first; the editor and MCP lanes then run side by side; AM1 to AM3 run beside the command chain.

**Common acceptance criteria for every issue:** `cargo xtask ci all` passes; new behaviour has tests; each hot path ships its benchmark with the numbers in the PR body; every module has `//!` docs and the crate `CLAUDE.md` is updated; no `unsafe`; the PR Risk section names the high-risk areas it touches (new dependency use, the protocol, the localhost server, the facade API).

### Stage 3: the command crate (`exitium_command`, Footprint: Edits `crates/exitium_command/`; Governs none; Hotspots none; New crate edges none)

**CB1. `feat(command): Command, Query, Step, the registry and errors`** (about 450 lines). Blocked by `<intake-2>`, #50 (`ReflectComponent`), ecs-scheduler.md items 12 and 13 (`current_system`, `ReflectResource`, `ReflectEvent`).
- Footprint:
  - Edits: `crates/exitium_command/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `command.rs`, `registry.rs`, `error.rs`: the traits, `Step`, `Waiter`, `UndoKind`, `register_command`, `register_query`, `ToolInfo`, the registry `revision`, `CommandError` and `ErrorCode`; a test command and query.
- Acceptance criteria:
  - [ ] A duplicate name is an error naming both types; a `Wait` returned by an undoable command is answered `internal` (a test per registered command).
  - [ ] The registry registers the input and output types in the `TypeRegistry`; builds for wasm32 with no `cfg`.
  - [ ] `CLAUDE.md` created from the intake stub states the crate's rules (reflection only, no GUI types, no socket).

**CB2. `feat(command): the bus (submit, undo, redo, journal)`** (about 580 lines). Blocked by `<intake-2>`, CB1.
- Footprint:
  - Edits: `crates/exitium_command/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `bus.rs`: `CommandBus`, `submit`, `submit_by_name`, `enqueue`, `drain`, `attach_host`, `undo`, `redo`, history caps, the journal, `Origin`, the failed-undo rule (the entry is dropped and `undo_failed` is returned), the `InSchedule` guard, the debug check that a failed command and a query change nothing (entity and archetype counts, change stamps and a reflective dump; the cursor `ecs_query_entities` mints is the one allowed exception), panic capture; `exitium_command/bus/*` benchmarks.
- Acceptance criteria:
  - [ ] The bus tests of the Test plan that need no built-in command: undo and redo order, journal-only commands, redo stack rules, `InSchedule`, caps.
  - [ ] `enqueue` returns `no_host` until `attach_host`; after it, a test host that calls `drain` at its boundary applies queued commands in order, and a system's `enqueue` is applied at the next drain and never inside the run.
  - [ ] A query test command that mints a cursor passes the no-mutation check; one that stamps a component fails it.
  - [ ] `set_field`-shaped bench meets its budget; a panicking test command clears the history and returns `internal`.
  - [ ] A test command whose `undo` returns `Err` is dropped from the stack, the call returns `undo_failed` with the reason and the hint, the entry below then undoes normally, and the same holds for redo; with `steps = 3` and a failure on the second, the first stays applied and `message` says "1 of 3".
  - [ ] A test batch whose second sub-undo returns `Err` is rolled back (the first sub-undo is applied again, the world matches its state before the undo), the entry is dropped, and `undo_failed` names the failing sub-command and says "rolled back"; a test command whose undo rollback also fails returns `rollback_failed` and clears the history.

**CB3. `feat(command): gestures, batches, entity remap, the subtree codec seam and history dropping`** (about 600 lines). Blocked by `<intake-2>`, CB2.
- Footprint:
  - Edits: `crates/exitium_command/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `merge` through `GestureId`, `batch` (atomic and not, `rollback_failed`), `EntityRemap`, `remap_reflected`, `remap_value` and `rewrite_live_references` (the registry's per-type "contains an `Entity`" set, computed once), `Command::asset_guids` and `CommandBus::drop_history_for`, and the `SubtreeCodec` trait with `SubtreeText` ("Subtree snapshots for instances"; no implementation: the editor supplies it).
- Acceptance criteria:
  - [ ] A gesture folds consecutive merging commands into one undo step; commands without a gesture never merge.
  - [ ] An atomic batch undoes its prefix on error, in reverse; a failing undo reports `rollback_failed` with what is left.
  - [ ] A remap rewrites `Entity` values in nested reflected fields and in skipped undo state through `remap`.
  - [ ] `rewrite_live_references` rewrites a `Target(Entity)`, a `Vec<Entity>` and an `Entity`-keyed map held by components and resources of other entities, touches no component whose type holds no `Entity`, and meets its budget row.
  - [ ] `drop_history_for(guid)` removes the entries of both stacks whose `asset_guids()` names the guid (and no others), returns the count, and leaves the journal alone; a test command that returns a guid proves it.

**CB4. `feat(command): SetField, InsertComponent and RemoveComponent`** (about 550 lines). Blocked by `<intake-2>`, CB3, #50, reflect #32 (path access).
- Footprint:
  - Edits: `crates/exitium_command/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `builtin/entity.rs` (part one), `RawJson` as a hand-written reflect `Value` kind, `SpawnHooks`, `CommandConfig` (`internal_components` and `subtree_codec: Option<Arc<dyn SubtreeCodec>>`), `register_builtin`.
- Acceptance criteria:
  - [ ] Path and value are bound before any write; a rejected `ecs_set_field` leaves `Changed<T>` false and an accepted one sets it once.
  - [ ] Undo restores the previous field value, or removes an inserted component; `ecs_insert_component` with an empty value uses `ReflectDefault`.
  - [ ] Merging within a gesture; the schema of each command is derived from reflection (checked once CB9 lands).

**CB5. `feat(command): SpawnEntity, DespawnEntity and Reparent`** (about 650 lines). Blocked by `<intake-2>`, CB4, #49 (hierarchy), #41 (`world.spawn(())`).
- Footprint:
  - Edits: `crates/exitium_command/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `builtin/entity.rs` (part two): spawn with components, parent and hooks; recursive despawn with a reflected subtree snapshot and the unreflected-component warning, **asking `CommandConfig.subtree_codec` first** (a `Some` from `capture` replaces the reflected snapshot, and the undo despawns `SubtreeText.root` and calls `restore`, with the remap built from `SubtreeText.entities`); reparent with a cycle check; all through the `run_system_once` helpers.
- Acceptance criteria:
  - [ ] Despawn then undo restores the subtree (components, parents, sibling order) with new ids, a later command on an old id works through the remap, and a `Target(Entity)` on another entity points at the respawned entity again.
  - [ ] `SpawnHooks` run once per spawned entity; `CommandConfig.internal_components` silences the warning for listed types.
  - [ ] With a test `SubtreeCodec` installed, a despawn whose `capture` returns `Some` is undone by `restore` (not by the reflected snapshot), the zip of `entities` with the restore result is the remap (a later command on an old id works), and with no codec or a `None` the reflected path is unchanged.
  - [ ] `Parent` and `Children` stay consistent after every command and every undo (a property test).

**CB6. `feat(command): resource and event commands`** (about 350 lines). Blocked by `<intake-2>`, CB5, ecs-scheduler.md item 13.
- Footprint:
  - Edits: `crates/exitium_command/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `builtin/resource.rs`: `ecs_insert_resource`, `ecs_remove_resource`, `ecs_set_resource_field` (journal-only for `custom(history = false)`), `ecs_send_event`.
- Acceptance criteria:
  - [ ] Resource writes follow the set-field rules (validate first, flag only on write); undo restores the previous value or removal.
  - [ ] `ecs_send_event` is `NotUndoable` and journalled; an unregistered event is `unknown_type`.

**CB7. `feat(command): reflected values to JSON, RawJson and base64`** (about 400 lines). Blocked by `<intake-2>`, CB6, the Stage 1 serial lane (serial-text-format.md S1 to S12, for the `leaf` helpers and the golden files) and reflect #37.
- Footprint:
  - Edits: `crates/exitium_command/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `json.rs` (part one): the writer, a `&dyn Reflect` to JSON by the serial mapping table, with `leaf` spellings and `ReflectTextForm`; `RawJson` (the validated reflect `Value` kind, parse and canonical write); the base64 encoder; `exitium_command/json/write_component`.
- Acceptance criteria:
  - [ ] Every row of the serial JSON mapping table, write direction; `i64` beyond 2^53 as a decimal string; `nan` and `inf` as strings for plain floats; text-form types as strings.
  - [ ] The JSON of each serial golden value equals the table's expected JSON; `RawJson` rejects invalid JSON.
  - [ ] Base64 passes the RFC 4648 vectors.

**CB8. `feat(command): JSON to reflected values with collected errors`** (about 450 lines). Blocked by `<intake-2>`, CB7.
- Footprint:
  - Edits: `crates/exitium_command/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `json.rs` (part two): the type-directed binder, JSON to a reflected value for every kind, accepting either spelling of a large integer, defaults and unknown-field rules as in serial, up to 16 errors each `{ code, path, expected, found, hint }`; `exitium_command/json/bind_component`.
- Acceptance criteria:
  - [ ] Every row of the table, read direction; `JSON -> reflect -> text` equals the text format on the serial golden files; `JSON -> reflect -> JSON` is a fixed point.
  - [ ] `Num` rejects NaN, a `NonZeroU32` rejects 0, a text-form type rejects a number; no panic on any truncation of a valid document; the binding budget row holds.

**CB9. `feat(command): JSON Schema from TypeInfo and the tool list`** (about 500 lines). Blocked by `<intake-2>`, CB8.
- Footprint:
  - Edits: `crates/exitium_command/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `schema.rs`: JSON Schema 2020-12 from `TypeInfo` and attributes, `ToolDef` list from the registry with the names-not-types rule, schema revision, caching; `exitium_command/schema/build_tools`.
- Acceptance criteria:
  - [ ] Golden schemas for a fixed test set; every registered type's schema accepts its own serialized sample; text-form types are `string`.
  - [ ] The tool list is byte-identical for the same registry; the budget rows for the 120-tool registry hold: `tools/list` <= 150 KB, generic tools <= 1.5 KB each (the tally under "Tool list").

**CB10. `feat(command): wire protocol types, framing and discovery path`** (about 450 lines). Blocked by `<intake-2>`, CB9.
- Footprint:
  - Edits: `crates/exitium_command/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `protocol.rs`: the message structs, `PROTOCOL_VERSION`, the constants, the `ErrorCode` list (`ALL`), the NDJSON codec with the frame limit and nesting limit, and the discovery path function (`<state>/exitium/live/<project-hash>.json`, FNV-1a 64 of the canonical project path); no ecs or reflect type in the module.
- Acceptance criteria:
  - [ ] Golden JSON for every message of "The live-control protocol"; unknown fields and notifications are ignored.
  - [ ] A 16 MiB line passes and one byte more is refused; random bytes and truncations never panic.
  - [ ] The hash and path have golden vectors for Windows and Unix forms; `ALL` equals the documented code list (a test reads the golden file), and the Test plan's "every returned code is in `ALL`" test is wired up.

**CB11. `feat(command): entity and component queries`** (about 600 lines). Blocked by `<intake-2>`, CB10, and the ECS lane (#42 queries and `query_dynamic`, #43 change detection, #50).
- Footprint:
  - Edits: `crates/exitium_command/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `builtin/queries.rs` (part one): `ecs_get_stats`, `ecs_list_components`, `ecs_list_archetypes`, `ecs_query_entities`, `ecs_get_entity`, `ecs_get_component`.
- Acceptance criteria:
  - [ ] Paging is by entity index and weakly consistent as specified; the typed errors of `ecs_query_entities` (`cursor_expired`, `invalid_as_of`, `invalid_params`, `untracked_component`) are returned by code and are in `ErrorCode::ALL`.
  - [ ] Every query leaves entity and archetype counts, change stamps and the reflective dump unchanged; the first page of `ecs_query_entities` advances the change cursor by exactly one and that is the only exception; a page of 256 meets its budget.

**CB12. `feat(command): introspection, reflect and text queries`** (about 550 lines). Blocked by `<intake-2>`, CB11, ecs-scheduler.md item 14, serial S12 (#55).
- Footprint:
  - Edits: `crates/exitium_command/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `builtin/reflect.rs` and the rest of `queries.rs`: schedules, resources, events; `reflect_*`; `serial_parse_text` and `serial_write_text`.
- Acceptance criteria:
  - [ ] Each tool returns data that equals the Rust API's, as JSON (a test per tool); `serial_parse_text` returns the error JSON shape of serial-text-format.md.
  - [ ] `register_builtin` lists every tool of the table "Built-in commands and queries" (a test compares the name list).

### Stage 3: the editor lane (`exitium_editor`, Footprint: Edits `crates/exitium_editor/`; Governs none; Hotspots none; New crate edges none)

**ED1. `feat(editor): library layout and the live-control server`** (about 550 lines). Blocked by `<intake-2>`, CB10.
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Removes the `main.rs` stub, adds `lib.rs`, `server/`: the loopback listener, the token and the per-user discovery file (path function from CB10, directory and file permissions), the handshake on each connection's own reader thread with the client slot taken only after a valid `hello`, the cap of 4 unauthenticated connections, reader and writer threads, the bounded queue, the HTTP-prefix rejection, `busy`, idle drop; `CLAUDE.md`.
- Acceptance criteria:
  - [ ] The handshake and security tests of the Test plan, with a std TCP client; the bound address is `127.0.0.1`; the token never appears in a log.
  - [ ] The discovery file is under the per-user state directory (never the project tree), is written atomically and removed on clean exit; a client that connects and stays silent for 5 s does not stop a second client from completing a valid `hello` meanwhile; a fifth unauthenticated connection is closed.
  - [ ] `server/decode_dispatch` benchmark; the server owns no world reference (a compile-time property: the module imports no `exitium_ecs` type).

**ED2. `feat(editor): LiveControlPlugin, dispatch and the headless runner`** (about 550 lines). Blocked by `<intake-2>`, ED1, CB12, app A1 and A2 (`add_boundary_hook`, `run_frame`).
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `live.rs`: the plugin, the boundary hook, `hello`, `schema.get`, `tool.call` through `submit_by_name`, `Wait` polling with deadlines, the request budget, `notify.schema_changed`, `register_builtin`, `attach_host` and the `CommandBus::drain` call in the hook, `run_headless`.
- Acceptance criteria:
  - [ ] A headless app answers `schema.get` and a spawn then set-field then undo sequence over TCP; replies keep request order and a `Wait` reply may arrive late.
  - [ ] A request over the 4 ms budget leaves the rest for the next frame; the idle hook meets 15 us.
  - [ ] The manual minimized-window check is recorded in the PR (open question 8).

**ED3. `feat(editor): log capture, editor state and selection tools`** (about 400 lines). Blocked by `<intake-2>`, ED2.
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `console.rs`, the `EditorState` resource, `log_tail`, `editor_get_state`, `editor_select`.
- Acceptance criteria:
  - [ ] `tracing` events and `log` records land in the ring buffer; an existing global subscriber is left alone and `log_tail` says so.
  - [ ] `editor_select` is journal-only; `EditorState` round-trips through the text format.

**ED4. `feat(editor): scene tools`** (about 600 lines). Blocked by `<intake-2>`, ED3, scene SC5, assets AP3.
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `tools/scene.rs`: `scene_new`, `scene_load`, `scene_save`, `scene_list`, `scene_validate`; the `mark_member` spawn hook and the Untitled scene; dirty tracking; history clearing on Replace.
- Acceptance criteria:
  - [ ] A scene saved and loaded into a second world writes identical text; unsaved-component warnings are returned; `ecs_spawn_entity` entities are saved.
  - [ ] Additive load undoes by despawn; Replace undo reloads the previous text.

**ED5. `feat(editor): asset tools`** (about 500 lines). Blocked by `<intake-2>`, ED4, assets AP3.
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `tools/assets.rs`: the seven asset tools wrapping `edit::*`, the `AssetEdit` undo records, path rules.
- Acceptance criteria:
  - [ ] Import copies and registers, remove moves to `.trash/`, each undo restores file and entry; `asset_remove` lists scenes that still reference the `Guid`.
  - [ ] Paths with `..` or outside `assets/` are refused.

**ED6. `feat(editor): play, pause, step, advance and stop`** (about 600 lines). Blocked by `<intake-2>`, ED4, app A2, **AM3** (the `exitium_app` implementation of `SimulationMode`), **SC1** (assets-scene-export.md: it adds `SceneLoadHook` and `DiscardedLoads`, #248).
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `tools/play.rs`: the three states, the snapshot (scene text, `play_snapshot` resources, live set, scene entities in file order), `play_*` including the `Wait` of `play_advance`, restore on stop with `rewrite_live_references`, the call of `SceneLoadHook` and the `discarded_loads` field of the `play_stop` result, history clearing, `start_mode`, and **setting `SimulationMode`**: `Frozen` on entering Edit (the start and `play_stop`), `Running` on `play_start` and `play_resume`.
- Acceptance criteria:
  - [ ] After Stop the scene equals the snapshot (new ids), spawned entities are gone, opted-in resources are restored, selection is remapped, and a non-member entity that held a scene entity points at the restored one.
  - [ ] `play_start` records a copy of `Scenes`, and `play_stop` assigns it back before `despawn_scene` and `instantiate`. The Play test of the Test plan ("`play_stop` after a game-driven scene change"): `play_start`, a Replace load, `play_stop`; `play_start`, an Additive load, `play_stop`; and one with both. Before Stop `Scenes` differs from the pre-play value; after Stop it equals it (`active`, `scenes` with the recorded entry and `source`, `next`), the scene text equals the snapshot, and the entities equal the snapshot.
  - [ ] In Edit, a test `Update` system that writes a component does not run; after `play_start` it does; after `play_stop` it stops again.
  - [ ] `play_step` runs exactly the requested ticks; `play_advance` replies after the ticks and times out with `timeout`.
  - [ ] **A pending load is discarded (#248).** The Play test of the Test plan ("`play_stop` with a load pending"), with a test hook: `play_start`, a load that the test's glue has not served (its asset is held back), `play_stop`, the asset released and frames run: `Scenes`, the scene text and the entities equal the snapshot, and `discarded_loads` counts the load. The same run without the hook installed shows the load completing after Stop and changing `Scenes` (the test asserts it, so the case is real), and `play_stop` with no hook returns `discarded_loads` all zeros. The hook is called once, before `end_play` and before any entity is despawned, and not on `play_start`.
  - [ ] The documented limits (non-member entities, `UiTree`, a pre-play scene other than the recorded one that the game despawned) are in the crate `CLAUDE.md`.

**ED7. `feat(editor): screenshot, picking and coordinate tools`** (about 450 lines). Blocked by `<intake-2>`, ED3, render I17, assets A2 (`encode_png`).
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `tools/render.rs`: `render_screenshot { camera?, view?, width?, height?, include_debug? }` (every field of `ScreenshotRequest`; a `Wait`, worker-thread PNG and base64, size and 8 MiB rules), `render_screen_to_world`, `render_world_to_screen`, `editor_pick`.
- Acceptance criteria:
  - [ ] A headless renderer screenshot returns a decodable PNG of the requested size (skipped without an adapter unless `EXITIUM_REQUIRE_GPU=1`); a size over 2048 is refused; main-thread cost meets its budget.
  - [ ] A screenshot with `camera` set uses that camera; with `view` set it frames that world rectangle; with `include_debug` true a `DebugDraw` line is visible and with false it is not.
  - [ ] The coordinate tools agree with `CameraView` and with each other; `editor_pick` returns the topmost sprite.

**ED8. `feat(editor): egui shell, input, surface overlay and the font`** (about 450 lines). Blocked by `<intake-2>`, ED2, AM1, AM2, app A2.
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `gui/mod.rs` and the font files: the egui context, `egui_winit::State`, the raw-event hook handle, the editor boundary hook (an empty egui frame), `EguiGpu` behind `Arc<Mutex<..>>`, the `SurfaceOverlay` that paints through `egui_wgpu::Renderer`, and the embedded **Roboto Regular v2.138** with `LICENSE-Roboto.txt` at `crates/exitium_editor/assets/fonts/` (the font and licence are fixed by "The editor font"; this issue does not choose them).
- Acceptance criteria:
  - [ ] A window opens on Windows with an empty egui frame painted over the game; egui's `default_fonts` are off and text renders with Roboto; the hook registers and frees a test texture outside `record`.
  - [ ] `LICENSE-Roboto.txt` is the Apache-2.0 text and sits beside the font; a test asserts both files exist and that the font's SHA-256 matches the one recorded in `CLAUDE.md`.
  - [ ] An event over an egui panel is consumed and never reaches `InputState`; the overlay costs at most 1.0 ms CPU on a typical frame.

**ED9. `feat(editor): menu, toolbar, actions and the viewport`** (about 550 lines). Blocked by `<intake-2>`, ED8, ED3, ED4, ED6, ED7.
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `gui/actions.rs` (`ActionSink`, `ReadView`, `EDITOR_ACTIONS`), `gui/viewport.rs`, and the menu bar (Scene and Edit; no Export), the play toolbar with speed and "Stop all audio": the viewport with the scene view texture, pan and zoom writing `SceneView` as journal-only edits, click picking and the `Transform2d` gizmo.
- Acceptance criteria:
  - [ ] Every menu item, toolbar button and viewport gesture has its `EDITOR_ACTIONS` row naming an existing tool; a gizmo drag is one undo step (a gesture id).
  - [ ] GUI code never names `&mut World` (a unit test greps the module sources, plus the type-level split); the recorded manual run is in the PR.

**ED10. `feat(editor): reflection to widgets`** (about 600 lines). Blocked by `<intake-2>`, ED9, render RA1, ui UA1 (the asset-picker attribute).
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `gui/widgets.rs`: widgets for every `TypeInfo` kind with `range`, `hidden`, `tooltip`, `derived`, `readonly`, `custom(widget)`, the colour picker, the asset picker, the text-form field, gesture ids for drags; each edit is one `ActionSink` push.
- Acceptance criteria:
  - [ ] The GUI-without-a-GPU tests of the Test plan for every kind; the asset picker lists only the requested kind.
  - [ ] `exitium_editor/frame/inspector_10_components` meets its budget.

**ED11. `feat(editor): hierarchy and inspector panels`** (about 600 lines). Blocked by `<intake-2>`, ED10.
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `gui/hierarchy.rs`, `gui/inspector.rs`: the tree, selection, rename, create, delete, drag to reparent; the Entity and Resources tabs, add and remove component, copy as text and paste.
- Acceptance criteria:
  - [ ] Each interaction pushes the action row declared in `EDITOR_ACTIONS` with the right arguments; the hierarchy is virtualized and meets its 2,000-entity budget.
  - [ ] Paste applies through `apply_text` and `ecs_set_field`; a parse error shows its line and column.

**ED12. `feat(editor): console, history and systems panels`** (about 400 lines). Blocked by `<intake-2>`, ED11, ED3.
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `gui/panels.rs` (part one): the Console (level filter, reads the log ring), the History panel (journal, undo and redo), the read-only Systems tab (`ecs_get_schedule`), and the dirty marker; their `EDITOR_ACTIONS` rows.
- Acceptance criteria:
  - [ ] The History panel undoes and redoes through `command_undo` and `command_redo`; the Console filters by level; the Systems tab shows order, access sets, sync points and ambiguities for a test schedule.
  - [ ] Every control has its `EDITOR_ACTIONS` row.

**ED13. `feat(editor): assets panel`** (about 450 lines). Blocked by `<intake-2>`, ED12, ED5.
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `gui/panels.rs` (part two) or `gui/assets_panel.rs`: the Assets panel (list by kind and state, import path field, image settings, rename, remove, thumbnails registered through `egui-wgpu` by the boundary hook) and the play button on audio assets (`ecs_send_event` of `PlayAudio`); their `EDITOR_ACTIONS` rows.
- Acceptance criteria:
  - [ ] Import, settings, rename and remove push the `asset_*` actions with the right arguments; the play button pushes a `PlayAudio` event.
  - [ ] Thumbnails register on the renderer's device through the shared `EguiGpu` and are freed when the asset goes.

### Stage 3: the MCP lane (`exitium_mcp`, Footprint: Edits `crates/exitium_mcp/`; Governs none; Hotspots none; New crate edges none)

**MC1. `feat(mcp): stdio MCP server skeleton on rmcp`** (about 450 lines). Blocked by `<intake-2>`, CB10.
- Footprint:
  - Edits: `crates/exitium_mcp/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds the `exitium_mcp` binary and library: the `rmcp` `ServerHandler` with a dynamic tool table, `initialize`, `instructions`, `list_tools`, `call_tool` routing, stdout-only-frames; the spike notes in `CLAUDE.md`; `CLAUDE.md`.
- Acceptance criteria:
  - [ ] A test MCP client (JSON lines) gets `initialize` and `tools/list`; nothing but frames reaches stdout; the binary exits on stdin EOF.
  - [ ] The spike result is in the PR: dynamic tools, `list_changed` and an image block work, or the fallback decision is recorded (open question 7).

**MC2. `feat(mcp): live-control client and tool forwarding`** (about 600 lines). Blocked by `<intake-2>`, MC1, CB12.
- Footprint:
  - Edits: `crates/exitium_mcp/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `live.rs`: discovery (the per-user file, by the hashed project path from CB10), connect and `hello`, request correlation, ping, reconnect, `schema.get` into the tool table, `tools/list_changed`, `tools/call` forwarding, error mapping with `isError`, the image block, `not_connected` with its hint, `--groups`.
- Acceptance criteria:
  - [ ] The MCP-crate tests of the Test plan against a fake live server, including a revision change and a screenshot.
  - [ ] The crate depends on `exitium_command` only (a test reads `Cargo.toml`); a protocol-version mismatch is reported with both numbers.

**MC3. `feat(mcp): ops tools (build, test, run, stop, status)`** (about 550 lines). Blocked by `<intake-2>`, MC2.
- Footprint:
  - Edits: `crates/exitium_mcp/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `ops/`: the five tools, argument validation, diagnostics parsing, child process management and output capture.
- Acceptance criteria:
  - [ ] Against a fixture project with a fake `cargo` shim: diagnostics are parsed, `project_run` waits for the discovery file and reports connected, output tail is bounded.
  - [ ] `project_stop` stops the **process tree**: with a fake `cargo` that spawns a grandchild which holds the port and writes the discovery file, after `project_stop` on Windows both the shim and the grandchild are gone, the port is free and the stale discovery file is removed (`taskkill /T /F` on the child pid, then on the pid from the file).
  - [ ] Invalid features and an `editor` feature in an export build are refused.

**MC4. `feat(mcp): project_new and export tools`** (about 400 lines; Stage 4). Blocked by `<intake-2>`, MC3, assets C3 and C4 (both export PRs).
- Footprint:
  - Edits: `crates/exitium_mcp/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `ops/project.rs`: `project_new`, `project_export_check`, `project_export`; locating the `exitium` binary; progress notifications; parsing the CLI's `--json`.
- Acceptance criteria:
  - [ ] Against a fake `exitium` binary: arguments, progress lines, the final JSON and a failure exit are mapped to tool results.
  - [ ] No edge from `exitium_mcp` to `exitium_cli`.

### Stage 3: facade hook and tests

**FH0. `feat(exitium): drain the command bus in DefaultPlugins`** (about 150 lines; high-risk: facade API). Blocked by `<intake-2>`, CB2, app A1 (`add_boundary_hook`), and the facade chain (the facade runs alone). It runs off the critical path: it needs only CB2.
- Footprint:
  - Edits: none
  - Governs: none
  - Hotspots: `crates/exitium/` (the facade)
  - New crate edges: none (`exitium -> exitium_command` is in intake 2)
- Adds a plugin in `DefaultPlugins`, in **every** build (no `editor` feature needed), that calls `CommandBus::attach_host` and installs a boundary hook calling `CommandBus::drain`; re-exports `exitium::command`.
- Acceptance criteria:
  - [ ] A facade test with `DefaultPlugins` and no editor: a system `enqueue`s a command, one frame runs, and the command is applied at the next boundary; `enqueue` before the plugin is added returns `no_host`.
  - [ ] When `LiveControlPlugin` is also present the queue is drained once per frame, not twice; the facade builds for wasm32.

**FH1. `feat(exitium): the editor feature and headless mode`** (about 250 lines; high-risk: facade API). Blocked by `<intake-2>`, FH0, ED9, ED12, ED13, ED6, AM1, AM2, and the facade chain (the facade runs alone).
- Footprint:
  - Edits: none
  - Governs: none
  - Hotspots: `crates/exitium/` (the facade)
  - New crate edges: none (`exitium -> exitium_editor` and `exitium -> exitium_command` are in intake 2)
- Adds, under `#[cfg(feature = "editor")]`: `EditorPlugin` in `DefaultPlugins`, the raw-event hook wiring on `PlatformPlugin`, `CommandConfig.internal_components` from the scene glue's `INTERNAL_COMPONENTS` (whatever it holds; FD2 later adds `exitium_scene::InstanceOrigin` and FH2 checks that member), the `exitium::editor` re-export, and the `EXITIUM_HEADLESS` mode (headless render, no platform, `run_headless`).
- Acceptance criteria:
  - [ ] `cargo run --features editor` on the sample game opens the editor with the scene loaded and the server listening; without the feature, nothing of the editor is compiled or linked.
  - [ ] `EXITIUM_HEADLESS=1` runs with no window and answers `schema.get`; the facade builds for wasm32 with `editor` off.
  - [ ] With the scene glue installed, `CommandConfig.internal_components` equals the scene glue's `INTERNAL_COMPONENTS` (a test compares the two lists; it names no component, so it holds before and after FD2).

**XT1. `test(editor): headless end-to-end through the MCP subprocess`** (about 500 lines). Edits one crate. Blocked by `<intake-2>`, ED6, ED7, MC3.
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `tests/e2e.rs` and `tests/common/mcp_bin.rs`: the script and the binary lookup of the Test plan.
- Acceptance criteria:
  - [ ] An MCP client builds a scene (spawn, set, undo, redo, save), a second app loads it and saves identical text, and the play cycle restores the world.
  - [ ] The test honours `EXITIUM_MCP_BIN`, otherwise always runs the guarded `cargo build -p exitium_mcp` before locating the binary, and fails with the exact build command when it is missing; the editor crate has no dependency or dev-dependency on `exitium_mcp`.

**XT2. `test(editor): the parity test`** (about 450 lines). Blocked by `<intake-2>`, XT1, ED13.
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `tests/parity.rs` as in "Parity test".
- Acceptance criteria:
  - [ ] Every `EDITOR_ACTIONS` row passes checks (a) and (b); every registry command is in a row or in `AGENT_ONLY` with a reason.
  - [ ] Removing a registered tool, or adding a row naming a missing tool, fails the test (shown once in the PR).

**FH3. `test(exitium): play_stop discards a pending LoadScene`** (about 150 lines; area `facade`; added by #248; Stage 3, filed with the facade issues). Blocked by `<intake-2>`, FH1, FA6, and the facade chain (the facade runs alone). It adds a test, not an edge, and is not a Stage 5 issue.
- Footprint:
  - Edits: `crates/exitium/` (tests only)
  - Governs: none
  - Hotspots: `crates/exitium/` (the facade)
  - New crate edges: none
- Adds a facade test with the `editor` feature, `ScenePlugin` and `AssetPlugin` over a `MemorySource` that can hold a file back.
- Acceptance criteria:
  - [ ] The Test plan case "`play_stop` with a load pending": a saved scene A is active, and a game system sends `LoadScene { path: B, mode: Replace }` once. `play_start`, two frames (the first `Update` sends the event, and the next `First` reads it and records the entry in `PendingSceneLoads`; B is held back, so `Loading`), `play_stop`, B released, five frames: `Scenes` equals the pre-play value, `write_scene(Scene(A))` equals the snapshot text, the entity count equals the pre-play count, no `SceneLoaded` is sent, and `discarded_loads` is `{ unread: 0, pending: 1, waiting_for_prefabs: 0 }` (its sum, 1, is the one load dropped).
  - [ ] The same with the `LoadScene` sent in the last `Update` before Stop (Stop runs before the next `First`, so `unread == 1` and `pending == 0`), with an `Additive` load (two frames before Stop, `pending == 1`), and with a `Ready` scene B whose `reload` the glue has started and the source holds back at Stop (two frames before Stop, `pending == 1`). In that last run `HotReload` is off, so no watcher reload is in flight and `watcher_in_flight` is false: B's payload arrives after Stop and no `SceneFileChanged` and no `SceneDiskChanges` entry follow, because the reload was the glue's own.
  - [ ] An `ecs_send_event` of `LoadScene` after `play_stop` returns is served (the discard is not sticky), and the run with the `SceneLoadHook` resource removed shows B loading after Stop, so the case is real.

### Stage 5: data and prefab tools (`exitium_editor`, SP10; Footprint: Edits `crates/exitium_editor/`; Governs none; Hotspots none; New crate edges none)

Added by the SP10 amendment (#206). Filed by the architect when this amendment merges, with the `file-issue` skill, `area:editor`, role `impl-editor-tools`. The edge `exitium_editor -> exitium_data` is intake 3's (`<intake-3>` is #158), so **every issue below is `Blocked by <intake-3>`** and by the editor lane's last issue (ED13) and XT2, and each is `Blocked by` the one before it (one crate, one issue in flight). The command-crate parts (CB2, CB3, CB4, CB5 above) land first: DP2 needs CB5, DP4 needs CB3. The common criteria of the Stage 3 list apply, and each issue puts its new commands in `AGENT_ONLY` with the reason "panel: SP8 (#149)" until SP8's panel issues move them to rows. FH2 (below) is the one facade issue and is not `Blocked by` `<intake-3>`. Ordering: SP8 (#149) is ordered after SP10, and its panel issues (below) are `Blocked by` these.

**DP1. `feat(editor): scene tools pass prefabs`** (about 350 lines). Blocked by `<intake-3>`, XT2, SV3b, FD2.
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Changes `tools/scene.rs`: `scene_load`, `scene_validate` and `scene_save` read the `PrefabStore` (`None` when the resource is absent) and pass it as `prefabs`; `scene_load` requests missing prefabs and returns `prefabs_pending` before it changes anything; `scene_save` gains `drop_stale`; the load and save results carry `StaleInstanceEntry` and the other instance warnings; `scene_save` calls `note_own_write`; `play_start` writes its snapshot with the store.
- Acceptance criteria:
  - [ ] A scene with an instance of an unloaded prefab: `scene_load` returns `prefabs_pending` with the guids, the entity count is unchanged (also for Replace), and the retry after the prefabs are `Ready` loads; a failed prefab is `validation_failed` naming `PrefabFailed`.
  - [ ] `scene_save` of an instance with a stale override warns `StaleInstanceEntry` and writes the entry back; with `drop_stale: true` it is dropped and `StaleEntryDropped` is reported; with no store a scene holding an instance is `PrefabStoreMissing`.
  - [ ] `scene_validate` validates an instance with the store, requests a missing prefab and changes nothing; `play_start` then `play_stop` restores a scene with instances.

**DP2. `feat(editor): the instance subtree codec`** (about 450 lines). Blocked by `<intake-3>`, DP1, CB5, SV3b, FD2.
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds the `SubtreeCodec` implementation (`write_scene` with `SaveScope::Entities`, `ParsedScene::parse`, `instantiate`, the registry passed from `Cx`, the store taken out of the world for `restore`), installs it in `CommandConfig.subtree_codec` from `EditorPlugin`, and adds `exitium_editor/undo/despawn_instance_20_nodes`. It does **not** touch `CommandConfig.internal_components`: the facade sets it (FH1, from the scene glue's `INTERNAL_COMPONENTS`, which FD2 extends with `exitium_scene::InstanceOrigin` and FH2 checks), and the editor cannot read the facade's constant.
- Acceptance criteria:
  - [ ] Despawn then undo of an instance: new ids, a fresh `InstanceOrigin`, stale entries kept, `scene_save` writes the same text as before the despawn; a `Target(Entity)` on another entity points at the restored entity.
  - [ ] Despawn of a node inside an instance, then undo, restores the whole instance (the outermost root) and remaps every entity; a subtree that mixes an instance and ordinary children comes back whole.
  - [ ] A counting hook on the reflected snapshot path shows no instance entity is captured component by component; `restore` returns the `PrefabStore` to the world after an `Err`; the benchmark meets its budget row. (The test sets `CommandConfig.internal_components` itself where it needs it.)

**DP3. `feat(editor): data queries`** (about 350 lines). Blocked by `<intake-3>`, DP2, DA9, FD1, ED5.
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `tools/data.rs` (part one): `data_types` (names, fields, schema, `Default`, the `list_key` fields), `data_list` (filters: type, base, state), `data_get` (the resolved value as text, base, overrides with element ops, stale entries and warnings, state, last error, parked disk text), `data_find_references` (data assets, prefabs and scenes, through AK1's `find_references`).
- Acceptance criteria:
  - [ ] Each query returns data equal to the Rust API's, as JSON (a test per tool), and changes nothing (the bus check).
  - [ ] `data_get` of a variant shows the overrides and the stale entries; of a conflicted entry, the parked text; a `Waiting` and a `Failed` entry show their state and error.

**DP4. `feat(editor): data edit tools with undo`** (about 550 lines). Blocked by `<intake-3>`, DP3, CB3.
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `tools/data.rs` (part two): `data_set_field`, `data_set_element`, `data_revert_field`, `data_flatten`, `data_reload`, each undone by its `DataEdit` and returning the guid from `asset_guids`; the live-control hook's reading of `DataChanged` and `PrefabChanged` and its `drop_history_for` calls; the `StaleEdit` to `undo_failed` mapping.
- Acceptance criteria:
  - [ ] Each command applies, undoes and redoes (edit, save, undo leaves the entry dirty); `data_set_element` on a variant appends an op with compaction, on a list with no key is refused (`OpsUnavailable`), and a duplicate key is refused (`KeyInSet`).
  - [ ] `data_reload { take_disk: true }` applies parked text (undoable) or requests a reload; `take_disk: false` drops the parked text.
  - [ ] A disk reload of a guid drops that guid's entries and no others; a forced `StaleEdit` drops the entry and returns `undo_failed`; all five commands run in Play.

**DP5. `feat(editor): data file tools, the Play guard and the data journal`** (about 600 lines). Blocked by `<intake-3>`, DP4, ED6.
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `tools/data.rs` (part three): `data_create` (render, write, register, `note_own_write`, `DataStore::create`; undo removes the store entry, then the file, with rollback as in "Multi-step undo"), `data_save` (`overwrite`, `drop_stale`, `DiskChanged`), `data_remove` (refused while a variant or an asset names it, with the list; undo applies the `DataEdit`, then moves the file back, with rollback); `refuse_in_play` and `REFUSED_IN_PLAY` in `tools/play.rs`, the plain call in `scene_save`, `scene_new` and `scene_load` (`tools/scene.rs`, built by ED4) and the kind-aware call in `asset_import`, `asset_register`, `asset_remove` and `asset_rename` (`tools/assets.rs`, built by ED5); `begin_play` and `end_play` in `play_start` and `play_stop`.
- Acceptance criteria:
  - [ ] The three commands and their undo; a test file system that fails the file step of the `data_create` undo and of the `data_remove` undo leaves the store as it was (`undo_failed`, entry dropped), and one that also fails the rollback returns `rollback_failed` and clears the history; `data_create` leaves no in-memory-only entry when the file write fails; an own write is not reported back as a reload; `data_save` with parked disk text is `DiskChanged` and works with `overwrite`.
  - [ ] The Play test of the Test plan: `REFUSED_IN_PLAY` lists the commands registered so far (the three scene tools, the four asset tools, `data_create`, `data_save`, `data_remove`) and each is refused in Playing and Paused, and the four asset tools on a `Data` asset are refused while the same calls on an image are not; `scene_save` in Play writes nothing (with the existing path and with a new one: no file, registry and manifest unchanged, `dirty` and `scene_path` unchanged), `scene_new` and `scene_load` (Replace and Additive) change nothing, and `asset_set_settings` of an image runs; `play_start`, an edit by each of the five DP4 commands, a reload, `play_stop` restore as specified (the edits are reverted with their dirty state), and the result lists `restored` and `applied_pending`.

**DP6. `feat(editor): prefab queries and prefab_instantiate`** (about 400 lines). Blocked by `<intake-3>`, DP5, SV4b, FD2.
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `tools/prefab.rs` (part one): `prefab_list`, `prefab_get` (records, flat nodes, nested roots, patch, warnings, stale entries and, with `entity`, the instance's overrides per node and the outermost instance), `prefab_find_references`, `prefab_instantiate` (optional parent, root components, `scene`; undo despawns, redo instantiates again).
- Acceptance criteria:
  - [ ] Each query equals the Rust API as JSON and changes nothing; `prefab_get { entity }` shows element ops as ops and nested nodes' overrides, and changes no component.
  - [ ] `prefab_instantiate` equals an instance record with an empty patch, a node of a subtree being edited makes a nested prefab, undo despawns it, and the tool runs in Play.

**DP7. `feat(editor): prefab_revert_override, prefab_unpack and prefab_refresh`** (about 450 lines). Blocked by `<intake-3>`, DP6, SV4a.
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `tools/prefab.rs` (part two): the three commands. Revert takes an entity, a component, an optional path and an optional `key`; unpack takes `recursive` and reports `dropped_stale`; refresh takes an optional `entity` (none: every instance that is outdated by the definition in "Outdated instance", one history step), captures through the codec before it calls `refresh`, and undoes through `restore`. Refresh without an `entity` runs `outdated_instances`, then `refresh_many`, then `recount_outdated` once, skips and reports a refused root, and returns `PrefabRefreshOutput` with the refused roots as a count plus a list capped at `REFUSED_ROOTS_CAP` ("Outdated instance" under "Data assets and prefabs"). **DP7 builds its test setups with the Rust API, not with `prefab_save`**, because `prefab_save` is DP8's: a masked nested change and a failed re-resolve are made by a `PrefabStore::load_text` reload of the nested prefab (changed text for the masked change, text without a node that the container's record names for the failed re-resolve), and the instances are spawned with `instantiate_prefab`.
- Acceptance criteria:
  - [ ] Revert restores the base value, or only that element with `key`, and undoes; a nested root is refused with `NestedInInstance` and names the outermost instance.
  - [ ] Unpack and its undo restore the components, `InstanceOrigin` included; refresh keeps a user-changed field, undo restores the instance on the old version after the prefab changed again, and `RefreshUnavailable` is reported for an untracked instance.
  - [ ] **Refresh without an `entity` follows the one definition ("Outdated instance").** It refreshes an instance outdated by a changed generation and an instance behind a masked nested change (case (b); no `PrefabChanged` was sent, and `PrefabStatus.outdated_instances` counts it), in one history step, and it skips an instance whose container's re-resolve failed (not outdated by the definition, so its state is unchanged). Both setups use `PrefabStore::load_text` on the nested prefab, as the paragraph above says.
  - [ ] **One recount for the all-instances path.** With three outdated instances, `prefab_refresh` with no `entity` refreshes all three and raises `PrefabStatus.recounts` by exactly one, while three single `prefab_refresh { entity }` calls on a fresh set of three outdated instances raise it by three. `recounts` is the `PrefabStatus` field that counts `recount_outdated` runs; `revision` is not used, because it bumps only when the status changes (as `DataStatus.revision` does). SV4b cannot assert this, since the sequence lives in this command.
  - [ ] **Refresh-all with an untracked instance.** Two outdated instances, one tracked and one spawned with `SpawnOptions { track_origin: false }`, with the **untracked root first** (spawned first, so it has the lower `Entity::to_bits` and `refresh_many` meets the refusal before the tracked root). `prefab_refresh` with no `entity` succeeds, refreshes the tracked instance, and returns the untracked root in `refused` with its reason (`refused_count` is 1). The untracked instance's components equal their values from before the call, `PrefabStatus.outdated_instances` is 1 afterwards, the instance keeps its marker, and the `recounts` rise is still exactly one. The undo restores the tracked instance. After `prefab_unpack` of the untracked root the count is 0.
  - [ ] **All refused.** With only untracked outdated instances, `prefab_refresh` with no `entity` succeeds with an empty `refreshed` and every root in `refused`, the history length is unchanged (no entry is added), and `PrefabStatus.recounts` rises by exactly one.
  - [ ] **The refused list is capped.** With `REFUSED_ROOTS_CAP + 8` outdated untracked instances and one tracked one, `prefab_refresh` with no `entity` succeeds, `refused` holds exactly `REFUSED_ROOTS_CAP` entries in `Entity::to_bits` order, `refused_count` is `REFUSED_ROOTS_CAP + 8`, and `refreshed` holds the tracked root. The schema test checks that `refused` is an array of objects with the string `reason` and an `entity`.

**DP8. `feat(editor): prefab file tools`** (about 500 lines). Blocked by `<intake-3>`, DP7, SV3d.
- Footprint:
  - Edits: `crates/exitium_editor/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- Adds `tools/prefab.rs` (part three): `prefab_create` (root or variant; writes first, registers after, `PrefabEdit` undo), `prefab_save` (`write_prefab` or `write_prefab_variant`, `drop_stale`, nested records, `note_own_write`; **for an instance of its own prefab, root prefab or variant, `rebase_instance(world, root, &saved, &node_ids)` after the load, with the `node_ids` of the writer that ran, no call when the written file fails to load, the `RebaseError` returned as it is when the rebase fails, and `InstanceOutdated { root, asset }` returned with nothing written when an instance of its own prefab, root prefab or variant, is outdated, checked before `NestedOutdated`**), `prefab_flatten` (`deep`; **`Outcome.output` is `PrefabFlattenOutput { renamed: Vec<RenamedId> }`, an array of `{ old, new }` objects**), `prefab_remove` (refused while a variant, a container or a loaded scene's instance uses it); their names join `REFUSED_IN_PLAY`. Adds a `#[cfg(test)]` seam in `tools/prefab.rs`, `after_write: Option<fn(&mut String)>`, which `prefab_save` runs on the written text between the write and `PrefabStore::load_text`, so a test can make the load fail (it stands in for a writer bug; the test file system fails writes and moves, so it cannot do this). **The seam is held in a `#[cfg(test)]` thread-local `Cell<Option<fn(&mut String)>>` in `tools/prefab.rs`, with a `#[cfg(test)]` setter that returns a guard resetting it to `None` on drop**, so the command struct and its reflected schema gain no field. A `cfg(test)` item exists only while the crate is compiled for its own unit tests, so the test that uses it is a unit test in the `#[cfg(test)] mod tests` of `tools/prefab.rs`, and cannot be a file in `crates/exitium_editor/tests/` (an integration test links the crate without `cfg(test)` and cannot see the seam).
- Acceptance criteria:
  - [ ] Each command, its undo (`StaleEdit` is `undo_failed`) and the refusal lists; no in-memory-only prefab after a failed write.
  - [ ] A test file system that fails the file step of the `prefab_create` undo and of the `prefab_remove` undo leaves the `PrefabStore` as it was (`undo_failed`, entry dropped), and one that also fails the rollback returns `rollback_failed` and clears the history.
  - [ ] All four are refused in Playing and Paused; the Play test of DP5 covers all 14 entries, and removing a name from `REFUSED_IN_PLAY` fails it.
  - [ ] **Save into its own prefab.** `prefab_save(root, P)` of an instance of root prefab `P` that gained a node and a nested record calls `rebase_instance` with the `node_ids` that `write_prefab` returned: the instance is current (`PrefabStatus.outdated_instances` is 0), and an immediate `prefab_refresh` changes nothing and spawns no duplicate node. **Variant instance:** `prefab_save(root, V)` of an instance of a variant `V` that gained a node (and a nested record) writes with `write_prefab_variant` and calls `rebase_instance` with the `node_ids` that writer returned: the instance is current, an immediate `prefab_refresh` changes nothing and spawns no duplicate node, and the added node's `PrefabNode.node` is the id found in the written text. **Outdated variant instance:** an instance of `V` whose `PrefabInstance.generation` differs from `PrefabStore::generation(V)` (the base changed after the spawn) is saved with `prefab_save(root, V)`: the command returns `InstanceOutdated { root, asset }`, the file on disk, the `PrefabStore` and the world (including `PrefabInstance.generation` and every `PrefabNode`) equal their values from before the call, and no history entry is added; after `prefab_refresh` on the instance the same save succeeds. **Outdated root-prefab instance:** two instances of root prefab `P`, the second one gains a node and is saved first with `prefab_save(second, P)`; then `prefab_save(first, P)` returns `InstanceOutdated { root, asset }` (the first instance's `PrefabInstance.generation` is older than `PrefabStore::generation(P)`), the file on disk is byte-identical to what the second instance's save wrote, and the `PrefabStore`, the world and the history are as before the call; after `prefab_refresh` on the first instance the same save works. An instance of a different asset is not compared: it is saved into `P` as `RootIsInstance`, with no `InstanceOutdated`, even when its own generation is old. **`NestedOutdated` after the check** (DP7 builds these two setups with `PrefabStore::load_text`; DP8 builds them with `prefab_save` of a live subtree into the nested prefab `N`: an edit of a node that a patch of `P` masks gives the masked change, and a save of `N` without a node that `P`'s record names gives the failed re-resolve): an instance made outdated by a masked nested change (a patch hides the nested prefab's change, so `P`'s generation did not move) is saved with `NestedOutdated`, nothing written, counted in `PrefabStatus.outdated_instances` and selected by `prefab_refresh` without an `entity`, and the same save works after that refresh; an instance whose container's re-resolve failed (a nested prefab lost a node that `P` names) is saved with `NestedOutdated`, nothing written, not counted, and unchanged by `prefab_refresh` without an `entity`. **Untracked, then outdated:** an instance of `P` is spawned with `instantiate_prefab` and `SpawnOptions { track_origin: false }` (not through `prefab_instantiate`, which has no such argument), and the test gives it a live edit that **changes the written nodes** (an added node; a field edit alone leaves the resolved nodes equal and the instance not outdated afterwards). It is saved once (`NotAnInstanceOf`, the file written); the next `prefab_save` of it returns `InstanceOutdated` and `prefab_refresh` on it returns `RefreshUnavailable`. **Writer ids, not derived ones:** the added node's `Name` derives an id that another node of the file already holds, so the writer gives it the `_2` suffix, and after the save that entity's `PrefabNode.node` equals the `_2` id found in the written text. **Failed load:** this is a unit test in `tools/prefab.rs` (the seam is invisible to `crates/exitium_editor/tests/`): it sets the `after_write` seam to corrupt the written text, so `load_text` fails; the command returns `SavedNotLoaded`, the instance's `PrefabInstance.generation`, `InstanceOrigin` and every `PrefabNode` equal their values from before the call (so `rebase_instance` did not run), and the file on disk is what the writer wrote. **`RebaseError` branch:** an instance of `P` spawned with `instantiate_prefab` and `SpawnOptions { track_origin: false }` (not through `prefab_instantiate`; it has `PrefabInstance` and no `InstanceOrigin`) and given a live edit that changes the written nodes (an added node) is saved into `P` with `prefab_save(root, P)`: the command returns `NotAnInstanceOf`, the file on disk is what the writer wrote and `P` is loaded in the store, and the live entities, `PrefabInstance.generation` and every `PrefabNode` equal their values from before the call (no history entry is added). `NodeGone` is not tested here, because `prefab_save` cannot reach it (`data-assets-prefabs.md` tests it with a direct `rebase_instance` call).
  - [ ] **Flatten reports `renamed`.** `prefab_flatten { deep: true }` of a variant with a nested prefab returns `renamed` in `Outcome.output` with each pair as an object `{ old, new }` (`shield.rim` to `shield_rim`, and `shield_rim_2` when an own node holds `shield_rim`), and a variant that named `@shield.rim` has a stale entry afterwards; without `deep`, `renamed` is empty and nothing goes stale. The schema test checks that `renamed` is an array of objects with the string fields `old` and `new` (not an array of two-element arrays).

**FH2. `test(exitium): InstanceOrigin stays internal under the editor feature`** (about 80 lines; the one facade issue of Stage 5; area `facade`). Blocked by `<intake-2>`, FH1, FD2, DP2, and the facade chain (the facade runs alone). It is not `Blocked by` `<intake-3>`: it adds a test, not an edge.
- Footprint:
  - Edits: `crates/exitium/` (tests only)
  - Governs: none
  - Hotspots: `crates/exitium/` (the facade)
  - New crate edges: none
- Adds a facade test with the `editor` feature and the scene glue installed.
- Acceptance criteria:
  - [ ] `CommandConfig.internal_components` contains `exitium_scene::InstanceOrigin`; `ecs_get_entity` on an instance root lists no `InstanceOrigin` under `unreflected`; a despawn of the instance and its undo take the `SubtreeCodec` path (no reflected snapshot of the instance entities).
  - [ ] The test fails when `InstanceOrigin` is removed from `INTERNAL_COMPONENTS`.

**Panel issues (filed by SP8, #149, `Blocked by` DP5 and DP8 and ED11).** Fixed here so SP8 does not reopen them; each moves its commands from `AGENT_ONLY` to `EDITOR_ACTIONS` rows (the table under "Parity test") and adds the action test of the Test plan.
- **DG1. Data Asset panel** (about 600 lines): list, inspector with markers, base picker in the New dialog, Flatten, Save, the conflict banner. Criteria: each control pushes the row's tool with the right arguments; the banner shows when `DataStatus.conflicts` names the entry.
- **DG2. List and map element widget** (about 500 lines): markers, ghost rows with restore, drag to reorder, key-uniqueness check, "replaced as a whole". Criteria: the "List and map elements" cases of the GUI test.
- **DG3. Prefab panel and badges** (about 600 lines): instance icon, override dot, "outdated" marker, Refresh, Unpack, Revert, Flatten (a `deep` flatten shows the `renamed` pairs), Save, the nested badge with Select outermost and Open container. Criteria: the "Nested badge" cases, the "outdated" marker shown for exactly the instances that `PrefabStatus.outdated_instances` counts (a masked nested change included, an instance whose container's re-resolve failed not), the `renamed` list shown after a `deep` flatten with a non-empty result, and a nested root disables the three commands that `NestedInInstance` refuses.

## Downstream adjustments

Applied by the architect when this spec merges. The amendment issues **AM1 to AM9** are filed as issues (`status:needs-approval`, one crate or one exact spec file each, into the Jam MVP milestone) with the Footprints below; none is filed yet. A spec-amendment issue has `Edits` set to its spec file and `Governs` set to the crates it decides, so it never runs beside work on those crates (`factory-run`, Footprint). The last bullets edit existing issue bodies. Amendments to merged specs live in AM5, AM6 and AM9 (and AM1, AM2/AM3, AM8), so every supersession is recorded in a file that has a Footprint.

**AM1. render: the surface overlay (X1).** Blocks ED8 and FH1. Runs beside the command chain.
- `docs(spec): amend render v1 for the editor surface overlay`. Blocked by render I16 and I17.
  - Edits: `docs/specs/render-v1.md`
  - Governs: `crates/exitium_render/`
  - Hotspots: none
  - New crate edges: none
- `feat(render): SurfaceOverlay, set_overlay and draw_cameras_to_surface` (the sketch above, plus `RenderSettings.draw_cameras_to_surface`). Blocked by `<intake-2>`, the amendment above. Acceptance: with an overlay set, `render` acquires the surface even when every pass targets a texture, and calls the overlay once after the last camera pass, before submit; with the overlay unset nothing changes (the render benchmarks hold); `draw_cameras_to_surface = false` skips surface passes and still serves screenshots.
  - Edits: `crates/exitium_render/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none

**AM2 and AM3. app and platform: editor hooks (X2) and a frozen mode (X3).** One spec amendment for both, then two implementations.
- `docs(spec): amend app-platform for the editor hooks and SimulationMode`. Decides: `raw_event` receives every `WindowEvent` and consumption applies only to keyboard, mouse and cursor events; the exact `PlatformPlugin::with_raw_event_hook` signature (`FnMut(&PlatformWindow, &WindowEvent) -> bool + 'static`); a wake handle so the server can request a frame; the reflected `SimulationMode { Running, Frozen }`, where Frozen skips the tick loop and `Update` and still runs `First`, `PostUpdate`, `Extract` and `Last`. **It also records the supersession** of the presets `app_pause`, `app_resume`, `app_step` and `input_inject` in "MCP / editor surface": `play_start`, `play_pause`, `play_resume`, `play_step`, `play_advance` and `play_stop` replace the first three (they also own the play snapshot), and `input_inject` is `ecs_send_event` of `exitium_platform::InjectedInput`; the amended text says the generic tools already cover them and no preset is built.
  - Edits: `docs/specs/app-platform.md`
  - Governs: `crates/exitium_platform/, crates/exitium_app/`
  - Hotspots: none
  - New crate edges: none
- `feat(platform): raw_event for every WindowEvent, the hook signature and a wake handle` (blocks ED8 and FH1). Blocked by `<intake-2>`, the amendment above, app-platform.md PP2 (the windowed runner and `WindowHandler`). Acceptance: the pure translation tests still pass; a test handler sees focus, IME, modifier and scale events through `raw_event`; a consumed keyboard or pointer event never reaches `InputState`.
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `feat(app): SimulationMode in the frame driver` (**blocks ED6**, which sets it). Blocked by `<intake-2>`, the amendment above, app A2. Acceptance: Frozen runs no tick and no `Update`; `First`, `PostUpdate`, `Extract` and `Last` still run; `SimulationMode` is reflected; the frame-driver benchmark holds.
  - Edits: `crates/exitium_app/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none

**AM4. attributes (X4).** Not blocking. One small issue per crate (`exitium_app`, `exitium_render`, `exitium_physics`, `exitium_audio`, `exitium_assets`, `exitium_platform`), each `Blocked by` `<intake-2>` and the issue that creates the types. It adds `custom(readonly = true)` to the status and info types of that crate (`Time`, `FrameStats`, `CursorWorld`; `RenderStats`, `CameraViews` if reflected; `PhysicsStats`; `AudioStats`; `AssetStatus`; `WindowInfo`, `InputSnapshot`) and, in render, `custom(history = false)` on `SceneView`. Acceptance: each type's `TypeInfo` carries the attribute and its schema hash is unchanged (attributes are not hashed).
  - Edits: `crates/exitium_<crate>/` (one issue per crate named above)
  - Governs: none
  - Hotspots: none
  - New crate edges: none

**AM7. CLI template (X10).** `exitium new` writes a `.mcp.json` that starts `exitium_mcp --project .` from the engine checkout; the template `CLAUDE.md` documents `custom(play_snapshot = true)`. (No `.gitignore` entry: the token file is outside the project tree.) Blocked by `<intake-2>` and assets C1.
  - Edits: `crates/exitium_cli/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none

**AM8. jam-mvp.md.** Stage 3's counts (about 15 PRs, critical path 11) are replaced by this spec's list; its line "the live-control server is the only extra thread" is refined to the threads in "Threading"; its known-wiring line for `exitium_command` gains `exitium_serial`.
  - Edits: `docs/specs/jam-mvp.md`
  - Governs: none
  - Hotspots: none
  - New crate edges: none

**AM5. physics-2d.md amendment (X5).** Not yet filed; filed by the architect when this spec merges, because P15 and P16 are placeholders inside `physics-2d.md` and nothing else records the change.
- `docs(spec): amend physics-2d for the command bus`. **Decides and records:** `SetPhysicsConfig` and `SetDebugDraw` are **not built** (superseded by the generic `ecs_set_resource_field`, which is undoable; a change to `PhysicsConfig::units_per_meter` rebuilds the world through reconcile's `Changed` check); open question 5 is answered (yes, the bus has a generic resource-field command); P15 registers only `physics_apply_impulse` with `UndoKind::NotUndoable` (the "no undo" declaration now exists); P16 registers the five queries with `register_query` under the names `physics_raycast`, `physics_overlap_point`, `physics_overlap_shape`, `physics_shape_cast` and `physics_body_state` (`physics_get_stats` is the generic `ecs_get_resource` on `PhysicsStats`); the Stage 2 "Commands" test row loses the two commands and gains "`ecs_set_resource_field` on `PhysicsConfig` applies and undoes"; P15 and P16 are `Blocked by` CB9 (their round-trip tests use the schema API) and by the dev-dependency edge from intake 2.
  - Edits: `docs/specs/physics-2d.md`
  - Governs: `crates/exitium_physics/`
  - Hotspots: none
  - New crate edges: none

**AM6. ui-mvp.md amendment.** Same status as AM5.
- `docs(spec): amend ui-mvp for the command bus`. **Decides and records:** U13 is `Blocked by` CB9 and registers the seven commands and six queries under the `ui_*` names with `register_command` and `register_query` (registration from the crate, not the facade, so the "or the facade" alternative of open question 7 is closed); `ui_click` is `UndoKind::NotUndoable` and `ui_build_tree` is one command whose undo is `detach` and whose redo is `restore`; `ui_get_tree { fresh }` may run layout only through the non-stamping query path; open question 7 is answered, and the pointer in open question 5 to #110's ordering is recorded as settled by app-platform.md and this spec.
  - Edits: `docs/specs/ui-mvp.md`
  - Governs: `crates/exitium_ui/`
  - Hotspots: none
  - New crate edges: none

**AM9. assets-scene-export.md amendment (X6, X13).** Same status as AM5.
- `docs(spec): amend assets-scene-export for the editor and MCP surface`. **Decides and records:** the named `audio_play`, `audio_play_music`, `audio_stop`, `audio_set_volume` and `audio_status` tools are **not built**; `ecs_send_event` (`PlayAudio`, `PlayMusic`, `StopMusic`, `StopAllAudio`), `ecs_set_resource_field` on `AudioSettings` (this is the undoable `audio_set_volume`) and `ecs_get_resource` on `AudioStats` cover them, and the audio actions are journal-only. The editor has **no Export menu** in the MVP; `project_new`, `project_export_check` and `project_export` stay MCP ops tools that start the CLI (the "Parity on the editor side" sentence loses its Export item), and the audio panel is the generic Resources tab plus a play button and "Stop all audio". The "no undo" declaration is `UndoKind`; `mark_member` is the `SpawnHooks` entry. The generic asset-picker widget (the editor's ED10) is `Blocked by` RA1 and UA1.
  - Edits: `docs/specs/assets-scene-export.md`
  - Governs: `crates/exitium_assets/, crates/exitium_audio/, crates/exitium_scene/, crates/exitium_cli/`
  - Hotspots: none
  - New crate edges: none

**SP10 (#206, applied in this amendment).** The data and prefab tools, the Play refusals, the failed-undo and disk-reload history rules, the instance codec and the scene tools' `prefabs` are specified above, and the Stage 5 issues DP1 to DP8 carry them; CB2, CB3, CB4 and CB5 gained the bus parts (the failed-undo drop, `asset_guids`, `drop_history_for`, the `SubtreeCodec` seam). What is left for others: the facade's FD2 adds `exitium_scene::InstanceOrigin` to `INTERNAL_COMPONENTS` (its "Adds" line; its criteria do not test it), FH1 passes the list to `CommandConfig` without naming any component (so the jam editor path does not wait for Stage 5), and the new Stage 5 facade issue FH2 tests the `InstanceOrigin` member once FD2 and FH1 have landed (a later amendment of `data-assets-prefabs.md` may add the same check to FD2, and then FH2 closes as done), `data-assets-prefabs.md` is unchanged, and SP8 (#149) builds the panels (DG1 to DG3) and totals the tool tally again, adding the rows it owns (`physics_debug_draw`, the profiler and tasks tools). The Jam text's "about 80 tools" is replaced by the tally under "Tool list". **#236** widened the Play refusals from nine entries to 14 (D16; the per-tool table is in the "Refused in Play" bullet of "Play, pause, step, stop"); `data-assets-prefabs.md` lists only its own tools as refused and needs no edit. **#245** specified what `play_stop` does with `Scenes` (it restores the copy taken at `play_start`, in the "Stop and `Scenes`" bullet), added the Test plan case and the ED6 criterion, and left both scene refusals in place with the conditions for loosening them. A `LoadScene` pending at Stop is a documented limit, with follow-up #248. **#256** carried two requirements of `data-assets-prefabs.md` that #206 missed: `prefab_save` of an instance into its own prefab calls `rebase_instance` with the writer's `node_ids` (and not when the written file fails to load), and `prefab_flatten` with `deep` returns `renamed` in `Outcome.output`. They are in the "Data assets and prefabs" bullets, the two table rows and DP8. **#267** added the `RebaseError` branch of `prefab_save` (the rebase fails, the file stays, the world is unchanged) to the bullet and to DP8, matching `data-assets-prefabs.md` (PR #266).

**Other edits to existing issue bodies (no new issue).**
- **ecs-scheduler.md and ecs-storage-queries.md.** The commands they list "for the bus" are CB4 to CB6 and the read tools are CB11 and CB12. #50 and ecs-scheduler.md item 13 are real predecessors of CB1.
- **app-platform.md.** The editor reads `PrimaryWindow` and `WindowInfo` and installs the hook through `PlatformPlugin` (the supersession of the presets is recorded by AM2/AM3).
- **intake 2.** Adds the list in "Dependencies and wiring", including `exitium_mcp` in `NATIVE_ONLY`, the native-only feature check for `exitium/editor`, and the `exitium_reflect_derive` edits.
