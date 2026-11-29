# Spec: App loop, plugins, transforms and platform (window, input)

- Issue: #106. Amended by #139 (SP3 of `mvp-roadmap.md`, 2026-11-24): platform gamepad, the editor hooks (`editor-mcp-mvp.md` AM2 and AM3) and the supersession of the control presets. Changed sections: Non-goals, Boundaries, Module layout, the frame, "Executors and the thread pool" (from SP2, #138), "`SimulationMode`" (including the rule that engine glue never lives in `Update`), Input, "Gamepad", Window and the event loop, Stage 2, Threading, "MCP / editor surface", Performance, Test plan, Open questions, Implementation issues, Intake wiring and Cross-spec resolutions.
- Amended again by #177 (2026-11-29; owner decision of 2026-11-25, UI open question 11: text input is in the MVP): the platform side of the game UI's text input widget. Adds "Text input, IME and clipboard" and changes: Non-goals, Boundaries, Module layout, Input (`InputEvent`), Gamepad (a stale sentence), "The editor's raw-event hook" (IME events), `PlatformWindow`, Stage 2 (plugin), Threading, "MCP / editor surface", Performance, Test plan, Open questions 16 to 20, Implementation issues (TX1 to TX7), Intake wiring and Cross-spec resolutions. The names match the cross-spec row that `ui-mvp.md` (PR #175) adds for its text input widget.
- Crates: `exitium_app` and `exitium_platform`. `exitium_app` depends on `exitium_core`, `exitium_ecs` and `exitium_reflect` (and, behind its `profiling` feature, `exitium_profiler`) and has no external dependency; **#177 changes nothing in `exitium_app`**. `exitium_platform` is Stage 1 standalone (`exitium_core`, `winit` and `web-time`, plus `web-sys` and `wasm-bindgen` on wasm32, plus `gilrs` on Windows and wasm32, plus `arboard` on Windows (#177)). Its `plugin` module (Stage 2) adds `exitium_ecs`, `exitium_app` and `exitium_reflect`. Neither crate has an edge to render, physics, audio, assets, ui, scene, command, editor or mcp, and `exitium_app` has no edge to `exitium_platform` (C1). Cross-crate glue lives in the facade (see "Facade glue").
- Status: draft. The owner-approved contract (2026-11-18) fixes the ownership of `App`, `Plugin`, the schedules, `Time` and `Transform2d`, and fixes Windows and Chrome as the only tested targets. Everything else is the author's proposal. The cross-spec rules C1 to C6 are orchestrator rulings (`jam-mvp.md`).

## Goal

Specify the two crates every other runtime crate plugs into.

- **`exitium_app`** owns the plugin model, the `App` builder, the frame loop (Startup, fixed-rate ticks, variable update, render extraction), `Time`, the headless mode, and `Transform2d` / `GlobalTransform2d` with parent/child propagation. It maps those schedules onto the ECS scheduler of #22.
- **`exitium_platform`** owns the winit window and event loop on Windows and on the web, resize and high DPI, keyboard, mouse and gamepad state, the editor's raw-event hook and the wake handle. In Stage 1 it is a plain library with an example. In Stage 2 a `plugin` module makes it a `PlatformPlugin` for `exitium_app`.

The spec decides these things so that the implementation issues need no further design:

- **One fixed schedule order**, with a schedule for each phase (`First`, `FixedFirst`, `FixedUpdate`, `FixedLast`, `Update`, `PostUpdate`, `Extract`, `Last`) instead of sets inside one schedule. Physics, UI input and render extraction each get an unambiguous slot.
- **`Time` is an app resource** that carries the fixed-step alpha, and the loop clamps both a long frame and the number of catch-up ticks.
- **Input edges are relative to the schedule that reads them.** `just_pressed` inside `FixedUpdate` means "since the previous tick", and inside `Update` it means "since the previous frame", so a jump pressed on a frame with no tick is not lost.
- **World space is y up**, rotation is counter-clockwise radians, and `Transform2d` is the only transform an author writes.
- **No winit type appears in the public API** except two deliberate ones for the editor (`WindowHandler::raw_event` and `PlatformWindow::as_winit`), and **`exitium_platform` hands the renderer a window handle** through a type that implements the raw handle traits, without depending on render.
- **Everything an agent needs is reflected data and events.** This spec adds no command to the bus.

Versions were checked on 2026-11-18 (crates.io): `winit` 0.30.13 stable (0.31.0-beta.4 is the newest and is not used), `web-sys` 0.3.107, `wasm-bindgen` 0.2.130, `web-time` 1.1.0.

## Non-goals

Each has a stated path, so none blocks sidescroller, isometric, pixel art, multiplayer or destruction (design rule 5).

- **Gamepad force feedback and gyro, and touch.** Gamepad input itself is in ("Gamepad" below). `InputEvent` is `#[non_exhaustive]`, so rumble (gilrs offers it), gyro and touch each add variants and a state type without changing anything else. Pad-driven UI navigation is in scope in `ui-mvp.md` ("Focus navigation (keyboard and gamepad)"); its facade glue maps `GamepadState` to the UI's `nav` edges, and this spec adds nothing for it.
- **Logical (layout-dependent) keys in the game, and everything past plain text input.** `KeyCode` still names the key's position, as the W3C `code` does. What the layout produced for a keypress arrives as text, not as a logical key ("Text input, IME and clipboard", #177). Not in the MVP: clipboard formats other than plain text (images, HTML), IME reconversion and surrounding-text queries, IME purpose hints, multi-line editing support in the platform, touch and mobile soft keyboards (the web text bridge may show one on a phone, untested), and a platform-drawn on-screen keyboard.
- **Multiple windows, window decorations and cursor grab.** One primary window. The resource names (`PrimaryWindow`) leave room for more.
- **Render interpolation of non-physics movers.** A game system that moves a `Transform2d` in `FixedUpdate` is drawn at the tick rate. The path is an opt-in `PreviousTransform2d` plus a `PostUpdate` blend by `Time::fixed_alpha` (open question 6). Physics interpolates its own bodies (#108).
- **Keeping the world pose when reparenting.** `set_parent` keeps the local transform, so the world pose changes. A `reparent_keep_world` helper is additive.
- **A real-time headless runner.** The default headless runner runs frames back to back with simulated time. A sleeping runner needs `std::thread::sleep`, which wasm32 lacks, so it is native only and belongs to the server runtime of `net-server.md` (SP16), which uses `run_frame(seconds)` as its entry point (open question 8).
- **State machines and system enable/disable.** State gating is by schedule label (#22). Play-in-editor is `editor-mcp-mvp.md`'s, built on `TimeConfig` and `SimulationMode` (below).
- **Changing the loop through MCP beyond data.** Systems are Rust (the contract). Agents control the loop through the `TimeConfig` and `SimulationMode` fields (below) and, in an editor build, the `play_*` tools.

## Design

### Boundaries (who owns what)

| Concern | Owner |
|---|---|
| `System`, `Schedule`, `Schedules`, `Commands`, resources, events, `run_schedule`, `update_events` | `exitium_ecs` (#22) |
| `App`, `Plugin`, schedule labels and sets, the frame loop, `Time`, `TimeConfig`, `SimulationMode`, `AppExit`, headless mode, `Transform2d`, `GlobalTransform2d`, `CursorWorld` (the slot) | `exitium_app` (this spec) |
| `FixedClock` (the accumulator and the tick cap), the plain `Time` snapshot | `exitium_core` (frozen, reused) |
| winit window and loop, `InputEvent`, `InputState`, `GamepadState`, `GamepadConfig`, `WindowInfo`, `PrimaryWindow`, `WakeHandle`, the raw-event hook slot, `PlatformPlugin`; **text events, IME, the clipboard and the web text bridge (`TextInputState`, `TextInputControl`, `ImeArea`, `Clipboard`, #177)** | `exitium_platform` (this spec) |
| Window to renderer, cursor to world, platform input to `UiInputFrame`, `DefaultPlugins`, the default task pool (`ThreadingPlugin`) | the facade `crates/exitium/` (a hotspot, C1) |
| Command bus, live-control server, the `play_*` tools (they set `SimulationMode` and `TimeConfig`), the egui raw-event hook | `exitium_command`, `exitium_editor` (#110, `editor-mcp-mvp.md`) |

### Module layout

```
exitium_app/src/
  lib.rs         re-exports, crate docs
  app.rs         App, AppError, Runner, boundary hooks                        safe
  plugin.rs      Plugin, PluginGroup, PluginGroupBuilder, Plugins             safe
  schedule.rs    schedule labels (unit structs), sets (consts), IntoSystemConfigs   safe
  frame.rs       run_frame, FrameReport, AppExit, the headless runner         safe
  time.rs        Time, TimeConfig, FrameStats, SimulationMode                 safe
  cursor.rs      CursorWorld (data only)                                      safe
  transform/mod.rs        Transform2d, GlobalTransform2d, hierarchy commands  safe
  transform/propagate.rs  ensure_global_transforms, propagate_transforms      safe

exitium_platform/src/
  lib.rs
  input/key.rs     KeyCode, MouseButton                                       safe
  input/button.rs  ButtonInput<K>, EdgeView                                   safe
  input/event.rs   InputEvent, PlatformEvent, InjectedInput                      safe
  input/state.rs   InputState, InputSnapshot                                  safe
  input/gamepad.rs GamepadId, GamepadButton, GamepadAxis, GamepadState, GamepadConfig, GamepadSnapshot   safe
  input/text.rs    Modifiers, TextEvent, TextInputState, TextInputControl, ImeArea   safe   (#177)
  gamepad/translate.rs  gilrs values to InputEvent, pure functions            safe
  gamepad/backend.rs    GamepadPoller over gilrs (cfg windows or wasm; a stub elsewhere)   safe
  clipboard.rs     Clipboard, the private backend trait, the in-memory backend, the native backend over arboard (cfg windows)   safe   (#177)
  window/mod.rs    WindowConfig, WindowInfo                                   safe
  window/ime.rs    translate_ime (winit Ime to InputEvent), pure              safe   (#177)
  window/handle.rs PlatformWindow (raw handle traits), PrimaryWindow          safe
  window/wake.rs   WakeHandle                                                 safe
  window/translate.rs  winit values to PlatformEvent, pure functions          safe
  window/route.rs  WindowEventKind, classify, translate_after_hook (the raw_event consumption table)   safe
  run.rs           WindowHandler, FrameInfo, Flow, run()                      safe
  run/native.rs, run/web.rs   the two event-loop drivers (cfg target_family)  safe
  web.rs           canvas lookup, console panic hook (cfg wasm32)             safe
  web/text.rs      the web text bridge (hidden input element, composition, paste) and the web clipboard (cfg wasm32)   safe   (#177)
  plugin/          PlatformPlugin, systems, runner (Stage 2, feature `plugin`) safe
```

Neither crate contains `unsafe`. There is no designated unsafe module, so no Miri target and no `#[allow(unsafe_code)]`.

### Schedules and the frame loop

**Labels.** Ten schedules, each a unit struct that converts into the ECS's `ScheduleLabel` (`impl From<Update> for ScheduleLabel`), so a game writes `app.add_systems(FixedUpdate, my_rules)` as the contract's sketch shows. `ScheduleLabel` is the `&'static str` newtype of #22 (`"exitium_app::update"` and so on).

| Label | Runs | What goes here |
|---|---|---|
| `PreStartup` | once, before the first frame | Facade glue that hands runtime-created resources between crates (the window to the renderer). |
| `Startup` | once, after `PreStartup` | Game setup, and plugin init that needs the window (renderer init). |
| `First` | every frame, before the tick loop | Platform ingest, UI input. |
| `FixedFirst` | every tick | Physics `reconcile`; input edge view switch. |
| `FixedUpdate` | every tick (60 Hz by default) | Game rules. |
| `FixedLast` | every tick | Physics `sync_in`, `step`, `write_back`; input tick edge clear. |
| `Update` | every frame, **except while `SimulationMode::Frozen`** | Game systems that follow the frame rate (animation, camera, UI logic). Never engine glue that must run while authoring (see "`SimulationMode`"). |
| `PostUpdate` | every frame | Systems that write `Transform2d` from other state (physics interpolation), then transform propagation, then the UI's layout and draw list (set `UI`, owned by `ui-mvp.md`) and the asset request scan. |
| `Extract` | every frame, last before `Last` | Render extraction, facade glue that appends draw data, then the render submit. |
| `Last` | every frame | Clear per-frame input state, apply window config. |

**Why a schedule per phase and not sets in one schedule.** The ECS has flat sets (#22), and a set cannot mean "after every system I did not name", which is what physics needs ("after the game's `FixedUpdate` systems"). Separate schedules give a total order for free, and each one ends in a sync point, so `Commands` from one phase are applied before the next phase starts. The cost is 8 schedule runs per frame at one tick, budgeted below.

**Sets (consts, `exitium_app::sets`).** Plugins that must be ordered inside one schedule use these. The ECS `SystemSet` is a `&'static str` newtype, so each is a `const`.

| Set | Schedule | Ordering (configured by `App::new`) |
|---|---|---|
| `INPUT` | `First` | Platform ingest: events into `InputState`, window info. |
| `UI_INPUT` | `First` | After `INPUT`. The UI input system and the facade glue that feeds it. |
| `PROPAGATE` | `PostUpdate` | Transform propagation. Systems that write `Transform2d` go `before_set(PROPAGATE)`. |
| `EXTRACT` | `Extract` | Systems that read the world and fill render lists. Before `RENDER`. |
| `RENDER` | `Extract` | Submit and present. After `EXTRACT`. |

`ensure_global_transforms` and `propagate_transforms` are in `PROPAGATE`, in that order.

**The frame, exactly** (`App::run_frame`, one call per displayed frame; `frame_seconds` is measured by the caller, because `exitium_core::time` reads no clock):

```
run_frame(frame_seconds):
  0. open the `exitium_app::frame` profiler span           // feature `profiling`, see "Executors and the thread pool"
  1. each boundary hook runs, outside any schedule        // the live-control seam, below
  2. if not started: run PreStartup, Startup; started = true
  3. Time update (see "Time" for the arithmetic) -> ticks, alpha    // SimulationMode::Frozen: ticks = 0, delta = 0
  4. run First
  5. repeat `ticks` times:
       Time.tick_count += 1                               // so a tick sees a count that includes itself
       run FixedFirst, FixedUpdate, FixedLast
       world.update_events(Fixed)
  6. Time.fixed_alpha = clock.remainder() / clock.step()
  7. run Update (not when Frozen), PostUpdate, Extract, Last
  8. read AppExit events; world.update_events(Frame)
     close the `exitium_app::frame` span; exitium_profiler::mark_frame()   // feature `profiling`
  9. return FrameReport { ticks, dropped_seconds, systems_run, applied, skipped_dead_entity, exit }
```

Each "run X" is `world.run_schedule(X)` (#22). A `ScheduleError` (a cycle, an access conflict, a missing resource id) is returned as `AppError::Schedule` and is a programmer error: the native runner prints it and exits with code 1, and `App::update` panics with it. `App::build()` compiles every schedule early, so the same error shows at startup and not on the first frame (an agent runs it to check a game without a window).

**Event clocks (resolves #22 open question 4).** Both clocks stay. The driver calls `update_events(Fixed)` after each tick and `update_events(Frame)` once per frame, exactly as #22 specified. `App::add_event::<E>()` uses `Frame`, `add_fixed_event::<E>()` uses `Fixed`. An event sent in `Update` and read in `FixedUpdate` can expire if two consecutive frames run no tick (possible at 144 Hz display and 60 Hz fixed rate), so events produced and consumed in the fixed schedules use `Fixed`, and `EventReader::missed()` reports the rest. Plugins may use ECS events for per-tick delivery (this answers physics open question 3).

**Executors and the thread pool** (amended, #139, from the SP2 amendment #138, which makes the parallel executor and `par_iter_mut` MVP scope). SP2's `ExecutorKind::Parallel` and `par_iter_mut` do nothing unless a pool is installed and a schedule asks for the executor, and `ecs-scheduler.md` leaves both decisions to this spec ("Open question 12").

- **Which schedules run `Parallel`.** `Update` and `PostUpdate`. `Parallel` runs the same plan as `SingleThreaded` with the same sync points, and it resolves to `SingleThreaded` when the pool has one thread and on `wasm32`, so `exitium_app` needs no thread-count test and no `cfg`. `PreStartup`, `Startup`, `First`, `Extract` and `Last` stay `SingleThreaded`: they run once, or hold the platform ingest, the render submit and the facade glue, and only the main thread may own those. **`FixedFirst`, `FixedUpdate` and `FixedLast` stay `SingleThreaded`:** the simulation steps are the ones that should repeat (netcode, replays, the offline catch-up), and the parallel executor's order between two independent systems is unspecified. `SingleThreaded` fixes only the order of the **systems**: they run one at a time on the main thread in plan order. It does **not** make a system's own parallel work repeatable. A fixed-step system that calls `par_iter_mut` or `exitium_tasks::parallel_for` (physics may, inside its own step, which is its spec's decision) still runs that work on the process default pool, because the executor does not scope it (`ecs-scheduler.md`, "Determinism"). On a multi-thread default pool its row order and its floating-point reduction order are then unspecified. See "Repeatable runs" below for what a replay needs.
- **Who installs the pool.** The facade, not the app: a `ThreadingPlugin` in `crates/exitium/` (F4, in `DefaultPlugins` before every other plugin) builds the pool and calls `exitium_tasks::TaskPool::set_default(Arc<TaskPool>)` in its `build`, before any schedule runs. That keeps `exitium_app` free of an `exitium_tasks` edge (the app only names `exitium_ecs::ExecutorKind::Parallel`), and `exitium_tasks` has no edge to the app. `ThreadingPlugin { budget: Option<ThreadBudget> }`: `None` resolves `ThreadBudget::detect()` (environment variable, then the default detection of the tasks spec), and `Some(budget)` is explicit. The `SetThreadBudget` command of the tasks spec rebuilds the pool at a sync point and calls `set_default` again; that is the tasks spec's, not the app's.
- **Without the plugin, nothing is parallel, and nothing breaks.** A headless test or tool that builds an `App` with no `ThreadingPlugin` has no default pool, so the tasks crate's inline pool (one thread) runs every `Parallel` schedule exactly like `SingleThreaded`.
- **Repeatable runs.** `SingleThreaded` is not enough on its own, and pinning a pool on one schedule does not help: `Schedule::set_task_pool` only changes the pool the parallel executor's own segments use, and does not pin the nested `par_iter_mut` or `parallel_for` calls that a system makes on a `SingleThreaded` schedule or from a main-thread system, which use the default pool (inside a job of a pinned `Parallel` schedule they resolve to the same pool through the worker thread-local; `ecs-scheduler.md`, "Determinism" and "Which pool"; the fixed schedules are `SingleThreaded`, so it has no effect on them at all). A test, benchmark, replay, server or offline catch-up that needs the same result every run needs **one of two things**, the two options of the ECS spec:
  1. **A one-thread default pool:** `ThreadingPlugin { budget: Some(ThreadBudget::single()) }` (or `EXITIUM_THREADS=1`, or no `ThreadingPlugin` at all). Every nested call then runs inline in a fixed order, and every `Parallel` schedule runs as `SingleThreaded`. This is what the test suite and the baselines of the Performance table use.
  2. **Fixed-step bodies that do not depend on cross-row order:** disjoint writes, `Batching::Fixed(n)` for reproducible chunk boundaries, and per-chunk partial results that are combined in chunk order. Those systems give the same result on any pool, and a game that wants a repeatable multi-threaded build writes them this way.

  The engine promises neither by default: a shipped game on a multi-thread pool is not bit-repeatable unless its fixed-step systems follow option 2. A netcode or replay feature (a later spec) must pick one and test it.
- **Profiling hooks.** `run_frame` opens one `exitium_profiler` span named `exitium_app::frame` (the profiler's `crate::name` convention, `profile_scope!("exitium_app::frame")`) at step 0 (before the boundary hooks) and closes it after step 8, so the span covers hooks, ticks, `Update`, `Extract` (the submit and present) and `Last`. It calls `exitium_profiler::mark_frame()` once as the last thing before step 9, so every `run_frame` is one frame mark: a windowed frame, a headless frame and a `Frozen` frame alike. Both are behind `exitium_app`'s `profiling` feature (default off, so the span expands to nothing and `mark_frame` is not called); the feature adds the optional edge `exitium_app -> exitium_profiler` ("Intake wiring"). The profiler's `tracy` feature and `init` belong to the profiler spec; this spec only places the two calls.

**Boundary hooks (the seam for #110's live-control server).** `App::add_boundary_hook(f: impl FnMut(&mut World) + 'static)`. Hooks run at the start of every frame, in registration order, **outside** any schedule run. That is the one point at which the command bus may apply commands and the live-control server may drain its queue (the bus applies between schedule runs, #22, and the roadmap fixes "one fixed point in the frame"). A hook is not `Send`; the server thread talks to it over a channel the hook owns. The headless runner keeps calling `run_frame`, so hooks keep running without a window.

### Plugin model and the `App` builder

```rust
pub trait Plugin: 'static {
    fn build(&self, app: &mut App);
    fn name(&self) -> &str { std::any::type_name::<Self>() }
    fn is_unique(&self) -> bool { true }        // a second instance panics unless this returns false
}
pub trait PluginGroup { fn build(self) -> PluginGroupBuilder; }
pub struct PluginGroupBuilder { /* ordered Vec of (name, Box<dyn Plugin>) */ }
impl PluginGroupBuilder {
    pub fn add<P: Plugin>(self, p: P) -> Self;
    pub fn set<P: Plugin>(self, p: P) -> Self;        // replaces the instance of P; panics if P is absent
    pub fn disable<P: Plugin>(self) -> Self;
}
pub trait Plugins<Marker> { fn add_to(self, app: &mut App); }   // implemented for P: Plugin, G: PluginGroup, tuples of up to 8

pub struct App { /* World, runner, hooks, plugin names, FixedClock, started flag, AppExit cursor */ }
impl App {
    pub fn new() -> App;                                     // see below
    pub fn add_plugins<M>(&mut self, p: impl Plugins<M>) -> &mut Self;
    pub fn add_systems<M>(&mut self, label: impl Into<ScheduleLabel>, s: impl IntoSystemConfigs<M>) -> &mut Self;
    pub fn configure_set(&mut self, label: impl Into<ScheduleLabel>, set: SystemSet) -> SetConfig<'_>;
    pub fn insert_resource<R: Resource>(&mut self, r: R) -> &mut Self;
    pub fn init_resource<R: Resource + Default>(&mut self) -> &mut Self;
    pub fn register_type<T: GetTypeRegistration>(&mut self) -> &mut Self;     // components and resources: #[reflect(Component)] / #[reflect(Resource)] register their type data here
    pub fn add_event<E: Event>(&mut self) -> &mut Self;                         // Frame clock
    pub fn add_fixed_event<E: Event>(&mut self) -> &mut Self;                   // Fixed clock
    pub fn add_reflected_event<E: Event + Reflectable>(&mut self) -> &mut Self;        // Frame clock, also registers ReflectEvent
    pub fn add_reflected_fixed_event<E: Event + Reflectable>(&mut self) -> &mut Self;
    pub fn add_boundary_hook(&mut self, f: impl FnMut(&mut World) + 'static) -> &mut Self;
    pub fn set_runner(&mut self, r: impl FnOnce(App) -> AppExit + 'static) -> &mut Self;
    pub fn world(&self) -> &World;   pub fn world_mut(&mut self) -> &mut World;
    pub fn build(&mut self) -> Result<(), AppError>;                           // compile every schedule now
    pub fn run_frame(&mut self, frame_seconds: f64) -> Result<FrameReport, AppError>;
    pub fn update(&mut self);                                                   // run_frame(fixed_step) and panic on error: one tick per call, for tests
    pub fn run_frames(&mut self, n: u32, frame_seconds: f64) -> Result<FrameReport, AppError>;   // headless: the last report
    pub fn run(self) -> AppExit;                                                // the runner, or the headless runner
}
```

- **`App::new()`** creates the `World`, inserts `AppTypeRegistry` (reflect-model, "Registry ownership": the app only inserts it), `Time`, `TimeConfig`, `SimulationMode` (`Running`), `FrameStats`, `CursorWorld`, and registers `AppExit` as a `Frame` reflected event. It creates all ten schedules, each with the executor of "Executors and the thread pool" below (`Update` and `PostUpdate` get `ExecutorKind::Parallel`, the other eight stay `SingleThreaded`), applies the set ordering above, and adds `ensure_global_transforms` and `propagate_transforms` to `PostUpdate`. It registers `Transform2d`, `GlobalTransform2d`, `Time`, `TimeConfig`, `SimulationMode`, `FrameStats`, `CursorWorld` and `AppExit` with the registry. The app therefore works headless with no plugin.
- **`IntoSystemConfigs<M>`** is implemented for a plain function (`IntoSystem`), for `SystemConfig`, `Vec<SystemConfig>` (what `chain` returns), `[SystemConfig; N]` and tuples of up to 8 of those. #22 offers `system(f)` and `Schedule::add_systems(IntoIterator<SystemConfig>)`; this trait is the sugar that lets `add_systems(Update, (a, b))` read like the contract's sketch. It adds no concept.
- **A plugin inserts its resources and registers its types in `build`**, because the world already exists. `Startup` is for systems that need another plugin's data or the window. This avoids the race where a game's `Startup` system runs before a plugin's `Startup` system has inserted the resource it reads. (Physics and UI draft their resource inserts as `Startup` systems; inserting in `build` satisfies every reader and is stricter, so their issues use `build`.)
- **Duplicate plugins.** A second instance of a unique plugin panics at `add_plugins` with `plugin <name> added twice`. Panics at startup are the right failure for an agent-written game: the message names the plugin and the log shows it.
- **Plugin order is registration order.** `DefaultPlugins` (a `PluginGroup` in the facade) fixes the order of the engine's own plugins. Ordering between systems is by schedule and set, never by plugin order.
- **Run.** `App::run` calls the runner set by `set_runner`, or the headless runner if none was set. `PlatformPlugin` sets the winit runner (below). `App` is not `Send` (hooks are plain closures); it needs only `'static`, which is all that winit's web `spawn_app` requires.

**Runner contract and the web.** A runner is `FnOnce(App) -> AppExit`. On Windows it blocks until the app exits and returns the exit code. On the web the browser owns the loop: the runner hands the app to winit with `spawn_app` and **returns `AppExit { code: 0 }` at once**. `main` must return after `run()`, and must not touch the app. This is the one visible difference of the two targets in the app API.

**The headless runner** (the default, with no window). It loops `run_frame(1.0 / fixed_hz)` until a frame reports an `AppExit`, so each frame runs exactly one tick and no wall clock is read. A headless app with no system that sends `AppExit` never returns by design (it is a server). `run_frames(n, seconds)` is the bounded form for tests and for an MCP "advance N frames" tool.

### `Time`, `TimeConfig` and the fixed step

`exitium_core::Time` has `delta`, `elapsed`, `tick_count` and `fixed_step`, and no alpha. `exitium_core` is frozen for the MVP, and it cannot derive `Resource` or `Reflect` (it has no `exitium_ecs` or `exitium_reflect` edge). So `exitium_app` defines its own reflected `Time` resource with the same four fields **and** the three that the loop needs. `FixedClock` from core is reused as the accumulator, so its spiral-of-death clamp and its tests are not rewritten.

```rust
#[derive(Resource, Reflect, Clone, Copy, Debug)]
#[reflect(Resource, type_name = "exitium_app::Time")]
pub struct Time {
    pub delta: f64,             // seconds this frame, clamped and scaled; 0 while paused. Variable-rate systems read this.
    pub real_delta: f64,        // seconds this frame, clamped, not scaled, not zeroed by pause (UI and menu animation)
    pub elapsed: f64,           // sum of every frame's `delta`
    pub tick_count: u64,        // fixed ticks run, including the current one inside a tick
    pub fixed_step: f64,        // seconds per tick (1 / fixed_hz). Fixed-rate systems read this, never `delta`
    pub fixed_alpha: f32,       // fraction of the next tick already accumulated, in [0, 1). Valid in Update and later; in First it is last frame's value
    pub ticks_this_frame: u32,
    pub dropped_seconds: f64,   // time discarded this frame by the tick cap (0 on a healthy frame)
}
impl Time { pub fn fixed_step_f32(&self) -> f32; pub fn fixed_alpha(&self) -> f32; }   // `From<&Time> for exitium_core::Time` for code that wants the core snapshot

#[derive(Resource, Reflect, Clone, Debug)]
#[reflect(Resource, Default, type_name = "exitium_app::TimeConfig")]
pub struct TimeConfig {
    #[reflect(range(min = 1.0, max = 1000.0))] pub fixed_hz: f64,              // 60.0
    #[reflect(range(min = 1, max = 64))]       pub max_ticks_per_frame: u32,   // 8
    #[reflect(range(min = 0.001, max = 5.0))]  pub max_frame_seconds: f64,     // 0.25
    #[reflect(range(min = 0.0, max = 100.0))]  pub time_scale: f64,            // 1.0
    pub paused: bool,                                                          // false: no ticks run, `delta` is 0
    pub step_ticks: u32,                                                       // 0: while paused, run this many ticks and reset to 0
}
```

**Arithmetic (step 3 of the frame):**

```
raw        = if frame_seconds is finite and >= 0 { frame_seconds } else { 0 }
real_delta = min(raw, max_frame_seconds)                 // a tab that slept for minutes cannot owe thousands of ticks
delta      = if paused { 0 } else { real_delta * time_scale }
elapsed   += delta
if fixed_hz or max_ticks_per_frame changed since last frame: clock = FixedClock::new(1 / fixed_hz, max_ticks)   // the remainder resets
advance    = if paused { ticks = min(step_ticks, max_ticks); step_ticks -= ticks; dropped = 0 } else { clock.advance(delta) }
ticks_this_frame = advance.ticks;  dropped_seconds = advance.dropped
```

- **Spiral of death.** Two clamps: `max_frame_seconds` bounds one hitch, and `max_ticks_per_frame` (through `FixedClock`) bounds the work per frame. Past either, the simulation runs slower than real time instead of freezing, and `dropped_seconds` and `FrameStats` show it. With the defaults the simulation falls behind only below 8 frames per second (8 ticks of 1/60 s cover 133 ms).
- **Configuration is data, validated by the loop.** A writable reflected resource can be set to anything (reflection's `range` is a hint and does not clamp, reflect-model). The loop clamps each field into its documented range every frame, treats a non-finite value as the default, and counts frames where it had to in `FrameStats::config_clamped`. It never panics on a bad config set through MCP.
- **Pause and step.** `paused` stops the tick loop and zeroes `delta`; `Update`, `PostUpdate` and `Extract` still run every frame, so a paused game is still drawn and the editor can still pick. `step_ticks = n` while paused runs exactly `min(n, max_ticks)` ticks next frame, with `delta` still 0 and `fixed_step` unchanged, then resets itself. An agent debugs by pausing, stepping one tick and reading the world. This is two fields and no command (see the surface section). In an editor build the `play_*` tools own these two fields, together with `SimulationMode` below and the play snapshot.
- **No `Time` swap.** #22 left "the `Time` swap" to the app. This spec does not swap. Core's `Time` already says fixed-rate systems use `fixed_step` and `tick_count` and never `delta`, so one resource serves both schedules and a system reads the same type everywhere. Physics reads `Time::fixed_step` and `Time::fixed_alpha` (this resolves physics open question 2 and the "open dependency on #106" in its fixed-step section).

**`FrameStats`** (reflected resource, written by the loop at the end of each frame, so it is stale inside a frame): `frame_count: u64`, `last_ticks: u32`, `last_systems_run: u32`, `dropped_seconds_total: f64`, `stalled_frames: u32` (frames that hit either clamp), `config_clamped: u32`, `frozen_frames: u64` (frames run with `SimulationMode::Frozen`). These are the "last RunReport per schedule" aggregates #22 promises to MCP; the per-schedule detail stays in `Schedules::last_report` (#22).

**`AppExit`** is `#[derive(Event, Reflect)] struct AppExit { pub code: u8 }`, `Frame` clock. Any system, hook or agent sends it (`world.send_event(AppExit { code: 0 })` or the generic `SendEvent` command). The frame that sees it completes, including `Last`, and `run_frame` returns it in `FrameReport::exit`. The runner then stops.

### `SimulationMode` (amended, #139; the app half of `editor-mcp-mvp.md` AM3)

`TimeConfig.paused` stops the ticks and leaves `Update` and `PostUpdate` running, so a paused game is still drawn and its frame-rate systems (animation, camera, UI logic) still move. That is right for a human pausing a game and wrong for the editor's Edit mode, where a game that mutates the world in `Update` would change the scene being authored. `SimulationMode` is the second switch: it freezes the simulation but not the frame.

```rust
#[derive(Resource, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Resource, Default, type_name = "exitium_app::SimulationMode")]
pub enum SimulationMode { #[default] Running, Frozen }
```

| `SimulationMode` | `TimeConfig.paused` | Ticks | `Update` | `First`, `PostUpdate`, `Extract`, `Last` |
|---|---|---|---|---|
| `Running` | false | per `Time` | runs | run |
| `Running` | true | none, except `step_ticks` | runs | run |
| `Frozen` | any | none; `step_ticks` is not consumed | **skipped** | run |

- **Read once per frame**, at step 3, after the boundary hooks. A hook that sets the mode applies to the same frame.
- **What Frozen does at step 3.** `ticks = 0`, `delta = 0`, `dropped_seconds = 0`. `elapsed`, `tick_count`, `step_ticks`, `fixed_alpha` and the `FixedClock` remainder are left untouched, and `real_delta` is still computed. Leaving Frozen therefore never causes a catch-up burst: no time accrued while frozen. Step 5 is skipped, and step 7 runs `PostUpdate`, `Extract` and `Last` but not `Update`. `FrameStats::frozen_frames` counts these frames.
- **What still runs, and why.** `First` (platform ingest, UI input, the facade glue), so the editor still gets input and the cursor; `PostUpdate`, so a `Transform2d` the editor wrote through the bus is propagated and drawn the same frame; `Extract`, so the frame is rendered; `Last`, so input edges clear. `PreStartup` and `Startup` still run once on the first frame in either mode, so the scene's setup exists when Edit mode starts. A system that must run while authoring goes in `First`, `PostUpdate` or a boundary hook, never in `Update`.
- **Engine glue never lives in `Update`** (the rule). Frozen skips `Update`, but merged specs put engine glue there that the editor needs in Edit mode: with the asset feeding glue (`assets-scene-export.md` FA1) in `Update`, a texture would never reach the renderer, and a scene load (`LoadScene`, FA3) would never complete. So **every engine system that must run while authoring runs in `First` or `PostUpdate`**, or in another schedule that Frozen still runs, and a **game** keeps `Update` for rules that should freeze with the world. The systems this moves, named so that no issue has to guess:

  | System | Today (merged spec) | Moves to | Owner of the fix |
  |---|---|---|---|
  | Asset delivery to render, UI and audio: `take_loaded(Image)`, `take_loaded(Font)` and the retry rule (FA1), and the hot reload swap (FA5) | `Update`, after the assets plugin's `ASSETS` set | `First`, after `ASSETS` (`assets-scene-export.md` places `ASSETS` itself in `First`, after `INPUT`) | SP4, #140 |
  | The change-driven request scan for `Sprite`, `Text` and UI image and font `Guid`s (FA1) | `Update` | `PostUpdate`, after the systems that write those components (it needs no `First` slot; it runs before `Extract`, which is a later schedule) | SP4, #140 |
  | Audio feeding glue (FA2, `take_loaded(Audio)` into `ClipStore`) | `Update` | `First`, after `ASSETS` | SP4, #140 |
  | `apply_audio_settings` and `audio_events` (`AudioPlugin`: `PlayAudio`, `StopAllAudio`, `PlayMusic`, `StopMusic`) | `Update` | `First`, after `ASSETS` (without `audio_events` the editor's play button would be silent in Edit mode) | SP4, #140 |
  | Scene loading glue (`ScenePlugin`: `LoadScene`, `SceneLoaded`, `SceneLoadFailed`), FA3 | `Update` | `First`, after `ASSETS`, so the scene opens in Edit mode and the `PostUpdate` of the same frame propagates the new transforms | SP4, #140 |
  | The UI plugin's `Headless` driver (layout and draw list, `ui-mvp.md`) | the end of `Update` | `PostUpdate`, in the set `UI`, which `ui-mvp.md` declares and orders `after_set(PROPAGATE)` (so the driver sees the frame's global transforms) | SP6, #142 |

  Unchanged and already outside `Update`: the autoplay unlock (FA2) stays in `First`, after `INPUT`; `audio_update` stays in `Last`; `ui_input` is in `First`; the physics and transform systems are in `PostUpdate`.

  **What this section decides, and what it does not.** This section owns the **rule** (engine glue never in `Update`, always in `First` or `PostUpdate`). The **schedule and set each system lands in** is its owning spec's choice: SP4 (#166) has chosen `First` after `ASSETS` for delivery, the swap, scene loading and the audio systems, and `PostUpdate` for the request scan, and this table records those choices so that the two specs read the same. Where a spec picks another slot that is also `First` or `PostUpdate`, that spec wins and this table is edited to match. A spec that leaves a system in `Update` breaks the rule, and the rule wins ("Cross-spec resolutions"). `UI`, `ASSETS` and the other sets named here are declared by their own specs (`exitium_app::sets` lists only the five of "Schedules and the frame loop"). A game system that wants to run in Edit mode also goes in `PostUpdate` (open question 13).
- **Input edges while Frozen** (the fix for the stale edge after `play_start`). No tick runs while Frozen, so `end_tick` never fires, and a key or pad button pressed in Edit mode would still read as `just_pressed` in the first `FixedUpdate` after `play_start`. So the platform plugin's `Last` system calls `end_tick` on `InputState` and `GamepadState` on every frame it sees `SimulationMode::Frozen` (before `end_frame`). The Fixed edge sets are therefore empty on the first Running frame. A press made on the Running frame itself, even before the tick, is kept as usual. Only `Frozen` does this: a human pause (`paused = true`, `Running`) keeps the edges, so a press during a pause is seen by the `step_ticks` tick that follows.
- **Events.** A `Frame`-clock event sent while Frozen and read only by `Update` or fixed-schedule systems expires unread. That is intended: the world is frozen.
- **Who sets it.** Nothing in `exitium_app` or `exitium_platform` does. The default is `Running`, so every game, every headless test and every shipped build is unchanged. The editor sets `Frozen` on entering Edit (the start and `play_stop`) and `Running` on `play_start` and `play_resume`; a human pause (`play_pause`) stays `Running` with `paused = true` (`editor-mcp-mvp.md`, D9).
- **Why a resource the driver reads, and not a system run condition or a schedule.** The ECS gates by schedule label and has no per-system run condition (#22). One resource read in `run_frame` costs nothing and adds no ECS concept. The schedule list and the set ordering are unchanged.

### `Transform2d` and `GlobalTransform2d`

**Conventions (resolves physics and render open questions on axes).** World space is **y up, +x right**. Rotation is **counter-clockwise radians**. One world unit is whatever the game says (texels for pixel art, meters for a physics game); `exitium_app` assigns no meaning, the camera (#107) and `units_per_meter` (#108) do. There is no z: draw order is a `layer` and `z` on the sprite (#107), and 2D physics has none.

```rust
#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Component, Default, type_name = "exitium_app::Transform2d")]
pub struct Transform2d {
    pub translation: Vec2,
    pub rotation: f32,                                    // radians, counter-clockwise
    #[reflect(default = "Transform2d::default_scale")] pub scale: Vec2,   // Vec2::ONE, so a scene may omit it
}
impl Transform2d { pub const IDENTITY: Self; pub fn from_xy(x: f32, y: f32) -> Self; pub fn with_rotation(self, r: f32) -> Self;
                   pub fn with_scale(self, s: Vec2) -> Self; pub fn to_affine(&self) -> Affine2; }   // scale, then rotate, then translate

#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Component, Default, type_name = "exitium_app::GlobalTransform2d", custom(derived = true))]
pub struct GlobalTransform2d(pub Affine2);                // world from local; derived, never written by gameplay
impl GlobalTransform2d { pub fn translation(&self) -> Vec2; pub fn affine(&self) -> Affine2; }
```

`Vec2` and `Affine2` already reflect as structs of their components (reflect-model). The type names are **pinned**, because scenes persist `Transform2d` and a module move must not change the schema. `GlobalTransform2d` carries the `derived` marker so that the scene spec (#111) skips it on save and the inspector shows it read-only (open question 3). Saving one would be harmless: propagation recomputes it on load.

**Hierarchy** comes from the ECS (#49): `Parent(Entity)` and `Children(Vec<Entity>)`, kept consistent by `Commands` helpers there. **Reparenting goes through those helpers** (`set_parent`, `add_child`, `remove_child`, and the bus's `Reparent`, which uses them). A raw overwrite or removal of `Parent` that leaves `Children` stale is unsupported: propagation trusts `Children` to find nodes and checks `Parent` to confirm them (below). A child's global is `parent_global * child_local.to_affine()`. A non-uniform parent scale with a rotated child produces shear, which an `Affine2` holds exactly, so `GlobalTransform2d` is an affine and not a decomposed transform.

**Systems (`PostUpdate`, set `PROPAGATE`).**

1. `ensure_global_transforms`: two queries and `Commands`. (a) `(With<Transform2d>, Without<GlobalTransform2d>)` gets `GlobalTransform2d::default()`. (b) `(With<Children>, Without<Transform2d>)` gets `Transform2d::IDENTITY` and `GlobalTransform2d::default()` together. **An entity that has children is spatial:** a grouping entity with no transform, common in scenes, would otherwise leave its children unreachable (a node is reached only through a transformed parent). The ordered sync point (#22) applies the inserts before step 2, so a freshly spawned entity or group has a correct global in the same frame. An entity with `Children` that is not meant to be spatial (a non-spatial grouping) gets an identity transform it ignores; that cost is accepted.
2. `propagate_transforms`: a full top-down pass, with **value comparison instead of change flags**.
   - **Roots** (no `Parent`): `Query<(&Transform2d, &mut GlobalTransform2d, Option<&Children>), Without<Parent>>`. The new global is `local.to_affine()`. It is **written only if it differs bitwise from the stored value**. A root with `Children` goes on a scratch stack together with its global.
   - **Descent:** pop `(entity, global)`, read its `Children`, and for each child look up `(&Transform2d, &Parent)`. **Skip the child unless its `Parent` is the entity being expanded** (one compare per node). Otherwise compute `global * local.to_affine()`, write it if it differs, and push the child if it has children. So a stale `Children` entry (a child listed by a former parent) is ignored, and a node can never be visited from two parents, which would write its global twice a frame and make `Changed<GlobalTransform2d>` fire every frame. A child with no `Transform2d` is skipped (not spatial). A child despawned since the parent's `Children` was updated is skipped (`get` returns `None`). A child with a dangling `Parent` (parent despawned without `despawn_recursive`) is unreachable and keeps its last global (the helpers of #49 prevent this). The scratch stack is a `Local<Vec<..>>` reused across frames. A debug build asserts the step count stays at or below the number of transformed entities (a `Children` cycle would loop forever; #49 rejects cycles).
   - **Queries:** the write queries are `Without<Parent>` (roots) and `With<Parent>` (nodes, `&mut GlobalTransform2d`), so they are filter-disjoint and the system is accepted (#22, conflict rule 3). Read-only `Query<(&Transform2d, &Parent)>` and `Query<&Children>` supply the other reads.
3. **Why compare values and not use `Changed<Transform2d>`.** The ECS cannot observe a component removal (#21). A child detached with `remove_child` (which removes `Parent` and edits `Children`) becomes a root, and the root pass recomputes it because its stored global no longer equals its local affine, with no change flag needed. Direct writes to either transform need none either. The price is a visit per entity per frame instead of per changed entity; the budget below accepts it for the MVP. The optimization (visit only changed subtrees: `Changed<Transform2d>` and `Changed<Parent>`, topmost-dirty-ancestor first) is additive and does not change a signature.
4. **The `Changed<GlobalTransform2d>` contract.** Because a global is written only when its value changes, `Changed<GlobalTransform2d>` means "this entity moved in world space". Physics relies on this to re-place static colliders (#108, "Moved static things are re-placed here"). A test pins it.

`propagate_transforms` runs in `PostUpdate`, after the systems that write `Transform2d` (`before_set(PROPAGATE)`) and before `Extract`, so the renderer and the next frame's physics `reconcile` read a consistent global (render D1, physics "Hierarchy and `GlobalTransform2d`").

### `CursorWorld`

`CursorWorld { position: Option<Vec2> }` is a reflected resource defined in `exitium_app` (world space is app's) and **filled by facade glue**, because converting a cursor needs the camera and render has no edge to platform or app's input (C1). The glue runs in `First`, after `INPUT`, and uses the camera as of the previous frame's propagation, so it maps the cursor onto what is on screen. It passes `InputState::cursor_logical` (never the physical value) to render's `screen_to_world`, which takes logical pixels; a physical value would be wrong by the scale factor on a 1.5x display. It is `None` when the cursor is outside the window or no camera contains it. Screen space (logical pixels, top-left origin, y down, which is render's `Screen` space) is `InputState::cursor_logical`.

### Input (`exitium_platform`, Stage 1)

**Types.**

```rust
#[non_exhaustive] #[repr(u8)] pub enum KeyCode { KeyA, /* .. KeyZ */, Digit0, /* .. Digit9 */, F1, /* .. F12 */, ArrowUp, ArrowDown, ArrowLeft, ArrowRight,
    Space, Enter, Escape, Tab, Backspace, Delete, Insert, Home, End, PageUp, PageDown,
    ShiftLeft, ShiftRight, ControlLeft, ControlRight, AltLeft, AltRight, SuperLeft, SuperRight, CapsLock,
    Minus, Equal, BracketLeft, BracketRight, Backslash, Semicolon, Quote, Backquote, Comma, Period, Slash,
    Numpad0, /* .. Numpad9 */, NumpadAdd, NumpadSubtract, NumpadMultiply, NumpadDivide, NumpadEnter, NumpadDecimal }   // about 120 variants, at most 192
#[non_exhaustive] pub enum MouseButton { Left, Right, Middle, Back, Forward }

#[non_exhaustive]
pub enum InputEvent {                                    // the only way input enters the engine; real and injected input take this path
    Key { key: KeyCode, pressed: bool },
    MouseButton { button: MouseButton, pressed: bool },
    CursorMoved { physical: Vec2 },                      // device pixels, top-left origin, y down
    CursorLeft,
    Scroll { lines: Vec2 },                              // +y is away from the user (up); pixel deltas are divided by PIXELS_PER_LINE = 40
    GamepadConnected { pad: GamepadId },                 // the four gamepad variants are defined under "Gamepad" below
    GamepadDisconnected { pad: GamepadId },
    GamepadButton { pad: GamepadId, button: GamepadButton, pressed: bool },
    GamepadAxis { pad: GamepadId, axis: GamepadAxis, value: f32 },   // raw: sticks in [-1, 1] with y up, triggers in [0, 1]
    // The five text variants (#177), defined under "Text input, IME and clipboard". They carry text, so `InputEvent` is `Clone` and not `Copy`.
    KeyRepeat { key: KeyCode },                          // the OS auto-repeat of a held key; the level does not change
    Text { text: String },                               // typed characters, as the keyboard layout produced them
    ImePreedit { text: String, cursor: Option<(u32, u32)> },   // composition in progress; an empty text ends it
    ImeCommit { text: String },                          // the composition's result
    Paste { text: String },                              // the clipboard's text, delivered because a paste was asked for
}
#[non_exhaustive]
pub enum PlatformEvent { Input(InputEvent), Resized { physical: UVec2, scale_factor: f32 }, Focused(bool), CloseRequested }
```

`KeyCode` is the platform's own enum, not winit's, so no winit type is public and the winit 0.31 migration touches one file. Variant names are the W3C `KeyboardEvent.code` strings (`KeyA`, `Digit1`, `ArrowLeft`, `Space`), which are also winit's names, so an MCP caller and a browser agree. A key outside the list is dropped by the translator and counted in `InputState::unmapped`.

**`ButtonInput<K>`: pressed, just pressed, just released, per schedule.** Edges are relative to the schedule that reads them. This is what makes jump input work in `FixedUpdate` on a 144 Hz display: a press on a frame that runs no tick is kept until the next tick instead of being cleared at the end of the frame.

```rust
pub struct ButtonInput<K: ButtonId> {
    down: [u64; 4],                       // 256 buttons, `K::COUNT <= 256` asserted at compile time
    frame_pressed: [u64; 4], frame_released: [u64; 4],    // edges since the last end_frame
    fixed_pressed: [u64; 4], fixed_released: [u64; 4],    // edges since the last end_tick
    view: EdgeView,                       // Frame (default) or Fixed
}
impl<K: ButtonId> ButtonInput<K> {
    pub fn pressed(&self, k: K) -> bool;          // the level, the same in both views
    pub fn just_pressed(&self, k: K) -> bool;     // an edge since the previous run of the *current view's* schedule
    pub fn just_released(&self, k: K) -> bool;
    pub fn any_pressed(&self) -> bool;  pub fn iter_pressed(&self) -> impl Iterator<Item = K>;
    pub fn press(&mut self, k: K);  pub fn release(&mut self, k: K);   // ignored when already in that state (a repeat the translator did not catch; real repeats arrive as `InputEvent::KeyRepeat`)
    pub fn release_all(&mut self);                // releases every held button, with edges (focus loss)
    pub fn set_view(&mut self, v: EdgeView);  pub fn end_frame(&mut self);  pub fn end_tick(&mut self);
}
```

The platform plugin sets the view to `Fixed` in `FixedFirst` and back to `Frame` in `FixedLast` (which also calls `end_tick`), and calls `end_frame` in `Last`. A press and release inside one tick interval gives `just_pressed` and `just_released` both true and `pressed` false: nothing is lost and nothing is invented. If a frame runs two ticks, the first sees the edge and the second does not. A game never selects the view; `just_pressed` is correct in whichever schedule it runs.

**`InputState`** (Stage 1 resource-to-be, plain data, `Send + Sync`):

```rust
pub struct InputState {
    pub keys: ButtonInput<KeyCode>,  pub mouse: ButtonInput<MouseButton>,
    cursor_physical: Option<Vec2>,   scale_factor: f32,          // set from WindowInfo; 1.0 until a window reports
    cursor_delta: Vec2, scroll: Vec2,                            // frame quantities, cleared by end_frame; read them in Update
    pub unmapped: u32, dirty: bool,
}
impl InputState {
    pub fn apply(&mut self, e: &InputEvent);                     // the single mutation path for keyboard and mouse; a CursorMoved while the cursor is None sets it with no delta; the gamepad variants are ignored here and go to `GamepadState`, and the five text variants (`KeyRepeat` included) are ignored and go to `TextInputState`
    pub fn cursor_physical(&self) -> Option<Vec2>;               // device pixels, top-left origin
    pub fn cursor_logical(&self) -> Option<Vec2>;                // physical / scale_factor: render's Screen space
    pub fn cursor_delta(&self) -> Vec2;  pub fn scroll_lines(&self) -> Vec2;
    pub fn set_scale_factor(&mut self, s: f32);  pub fn snapshot(&self, out: &mut InputSnapshot);
    pub fn end_frame(&mut self);  pub fn end_tick(&mut self);  pub fn release_all(&mut self);
}
```

- **Cursor in screen and world space.** `cursor_physical` and `cursor_logical` are screen space. The world position needs a camera, so it is `CursorWorld` (above), filled by glue.
- **Consumption (answers UI open questions 3 and 4).** The platform never masks input. The UI reads `InputState` in the `Frame` view in `First` (`cursor_logical`, `mouse.pressed(Left)`, `keys.just_pressed(Tab | Enter | Space | Escape)`, `keys.pressed(ShiftLeft | ShiftRight)`, `scroll_lines`) and publishes `UiCapture`. Gameplay checks `UiCapture`. Masking in the shared state would make `pressed` mean different things to different readers and would need a UI edge (C1).
- **Focus loss.** `PlatformEvent::Focused(false)` calls `release_all`, so alt-tab does not leave a key stuck. Releasing emits the edges, so a held key is seen as released once.
- **`InputSnapshot`** (reflected, built by `snapshot` into a reused buffer) lists what is down: `keys: Vec<KeyCode>`, `buttons: Vec<MouseButton>`, `cursor_physical`, `cursor_logical`, `scroll_lines`. It exists because bitsets do not reflect usefully. The plugin refreshes the resource in `Last` only when `dirty`, so a still keyboard costs nothing.

### Gamepad (`exitium_platform`) (amended, #139)

Gamepad is one more source of `InputEvent`, on the same road as keyboard and mouse: **device, then `GamepadPoller`, then `PlatformEvent::Input` (or an agent's `InjectedInput`), then `GamepadState::apply` in `First`.** Everything else in the input design carries over: edges are relative to the reading schedule (the same `ButtonInput` and `EdgeView`), the platform never masks, and focus loss releases everything.

**Dependency decision: `gilrs` 0.11.2** (crates.io, 2026-11-24), the only new crates.io dependency of this amendment. Licence `Apache-2.0 OR MIT` (`gilrs-core` 0.6.8 the same). MSRV 1.84, under the pinned toolchain. The intake PR records the rest ("Intake wiring").

- **Why not std or hand-written.** std has no gamepad API. Native Windows device access is WGI (`Windows.Gaming.Input`) or XInput, both FFI, and `unsafe` is denied workspace-wide; a bespoke wrapper would need a designated unsafe module and Miri tests for no gain. The browser side is safe code over `web_sys` but would still need a button and axis mapping layer. `gilrs` does both behind one polling API. The alternatives are worse here: the SDL bindings (`sdl2`, `sdl3`) need a C library (the R5 toolchain risk) and do not build for `wasm32-unknown-unknown`, and an XInput-only crate is Windows-only.
- **Backends used.** Windows: the `wgi` feature (Windows 10 and later). The `xinput` feature is not enabled: it is the older API, needs two more crates, and WGI covers Xbox-layout pads. **`wgi` and `xinput` are mutually exclusive** in `gilrs-core` (enabling both is a `compile_error!`), so there is no fallback between them; a later wish for XInput replaces `wgi` and does not add to it. Web: the browser Gamepad API through `web_sys` (`gilrs-core` enables the `web-sys` features it needs by feature unification, so the workspace `web-sys` entry does not change). Features: `default-features = false, features = ["wgi"]` (the default is `wgi`; the entry says so explicitly). `serde-serialize` stays off, because the engine reflects its own types.
- **Target gating.** `gilrs-core` on Linux links `libudev` through `libudev-sys` and needs the system library to build, which the CI image does not have and the tested targets (Windows, Chrome) do not need. So the dependency is target-specific, `cfg(any(windows, target_family = "wasm"))`, and on every other target `gamepad/backend.rs` is a stub whose poller never reports a device. The public API has no `cfg` (only that one file does), so Linux CI and the wasm build compile the same types. Linux and macOS pads come with the Linux and macOS ports (roadmap, owner decision 3).
- **A thread that is not ours, and only one.** On Windows `gilrs-core`'s WGI backend starts one background thread that reads the devices every 8 ms and sends events over a channel. It touches no engine data: our poller only drains the channel on the main thread ("Threading"). **Force feedback is switched off** (`GilrsBuilder::with_force_feedback(false)`, see "The poller"): gilrs enables it by default, and it starts a second, permanent thread that the engine would never use (rumble is a non-goal). On the web `next_event` calls `navigator.getGamepads()` and there is no thread.
- **Web behavior to document and verify in the example.** `getGamepads()` is polled, so connect and disconnect events appear at the first poll that sees the change; the browser exposes a pad to a page only after the user presses a button on it, and `gilrs-core` warns that the Gamepad API may be unavailable outside a secure context (HTTPS or `localhost`). `gilrs-core`'s web backend calls `getGamepads()` whenever its event cache is empty, so a drain that reads to `None` costs **one call on an idle frame and two on a frame that had events** (the refill, then the terminating empty read). The poller adds no call of its own and does not poll twice in one drain, and GP2b records the measured cost; there is no way to drop the second call without a change inside `gilrs-core`, because it does not report how many events are cached.
- **Logging.** gilrs and `gilrs-core` report problems (a failed `getGamepads()`, an unreadable device) through the `log` crate. **They are not bridged to `tracing` by this spec.** The platform installs no logger and names neither `log` nor `tracing`, so those records go nowhere until a logger exists. The profiler spec's `init` may install `tracing_log::LogTracer` and then they appear with no change here. The poller's own failure to start gilrs is the one message it prints itself (`eprintln!` on native, `console.error` on the web), once.

**Types** (`input/gamepad.rs`):

```rust
pub const MAX_GAMEPADS: usize = 4;                   // local players; a fifth pad is ignored until a slot frees
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct GamepadId(u8);                            // a slot, 0..MAX_GAMEPADS (not gilrs's id); `new(u8) -> Option<Self>`, `index() -> usize`

#[non_exhaustive] #[repr(u8)] pub enum GamepadButton {
    South, East, West, North,                        // position names as in the W3C standard mapping; South is A on an Xbox pad
    LeftBumper, RightBumper,
    LeftTrigger, RightTrigger,                       // digital, derived from the trigger axes; a device never sends these two
    Select, Start, Mode,                             // Back, Start, Guide
    LeftStick, RightStick,                           // the stick clicks
    DPadUp, DPadDown, DPadLeft, DPadRight }          // 17 variants
#[non_exhaustive] #[repr(u8)] pub enum GamepadAxis { LeftStickX, LeftStickY, RightStickX, RightStickY, LeftTrigger, RightTrigger }
```

`GamepadButton` and `GamepadAxis` are the platform's own enums, like `KeyCode`: no gilrs type is public. Sticks are y up, like the rest of the engine. gilrs already normalizes stick Y to up-positive on both backends (the WGI backend and the web backend both report it through gilrs's standard layout), so the poller passes the value through with **no sign flip and no constant**; GP2b asserts it on both targets (stick up reads positive) and a later gilrs version that changed it would fail that run. An `InputEvent::GamepadButton` for `LeftTrigger` or `RightTrigger` is accepted when injected, and sets that button only.

**`GamepadState`** (a plain-data resource, `Send + Sync`, no heap, at most 1 KiB). It is separate from `InputState` so that `InputState` keeps its 512-byte budget:

```rust
pub struct GamepadState { pads: [PadState; MAX_GAMEPADS], pub ignored: u32, dirty: bool }
struct PadState { connected: bool, buttons: ButtonInput<GamepadButton>, raw: [f32; 6], left: Vec2, right: Vec2, triggers: [f32; 2] }
impl GamepadState {
    pub fn apply(&mut self, e: &InputEvent, cfg: &GamepadConfig);   // gamepad variants only; anything else is ignored
    pub fn reprocess(&mut self, cfg: &GamepadConfig);               // recompute sticks and triggers after a config change
    pub fn is_connected(&self, pad: GamepadId) -> bool;  pub fn connected(&self) -> impl Iterator<Item = GamepadId> + '_;
    pub fn buttons(&self, pad: GamepadId) -> &ButtonInput<GamepadButton>;     // pressed, just_pressed, just_released, per schedule view; an unconnected slot reads as nothing held
    pub fn left_stick(&self, pad: GamepadId) -> Vec2;  pub fn right_stick(&self, pad: GamepadId) -> Vec2;   // deadzone applied, length <= 1, y up
    pub fn left_trigger(&self, pad: GamepadId) -> f32;  pub fn right_trigger(&self, pad: GamepadId) -> f32;  // deadzone applied, 0..=1
    pub fn set_view(&mut self, v: EdgeView);  pub fn end_frame(&mut self);  pub fn end_tick(&mut self);
    pub fn release_all(&mut self);                                   // every held button released with edges, axes zeroed, connection kept
    pub fn snapshot(&self, out: &mut GamepadSnapshot);
}
```

- **Connect and disconnect.** `GamepadConnected` marks the slot connected with a fresh state. `GamepadDisconnected` releases everything with edges (a held button is seen released once, so a pulled cable never leaves one stuck), zeroes the axes and marks the slot not connected. Any other event for a slot that is not connected, and any event whose `GamepadId` is out of range (reflection can build a `GamepadId(200)` inside an injected event), is dropped and counted in `ignored`.
- **Mapping to the layout.** The table is the poller's pure translation (`gamepad/translate.rs`). gilrs reports through the standard layout on both backends, so no per-device table ships.

| gilrs event | Becomes |
|---|---|
| `Connected`, `Disconnected` | `GamepadConnected`, `GamepadDisconnected` for the pad's slot |
| `ButtonPressed` or `ButtonReleased` of `South`, `East`, `West`, `North`, `Select`, `Start`, `Mode` and `DPadUp` to `DPadRight` | `GamepadButton` of the same name, with `pressed` |
| `ButtonPressed` or `ButtonReleased` of `LeftTrigger`, `RightTrigger` (gilrs's names for the bumpers), `LeftThumb`, `RightThumb` | `GamepadButton` `LeftBumper`, `RightBumper`, `LeftStick`, `RightStick`, with `pressed` |
| `ButtonChanged(LeftTrigger2 or RightTrigger2, v)` | `GamepadAxis` `LeftTrigger` or `RightTrigger` with `value = v` |
| `ButtonPressed` or `ButtonReleased` of `LeftTrigger2` or `RightTrigger2` | dropped (the digital trigger button is derived from the axis, so one trigger pull gives one edge) |
| `AxisChanged` of `LeftStickX`, `LeftStickY`, `RightStickX`, `RightStickY` | `GamepadAxis` of the same name, the value unchanged (Y is already up-positive) |
| `AxisChanged(DPadX or DPadY)`, `LeftZ`, `RightZ`, `C`, `Z`, every `Unknown`, `ButtonRepeated`, `ButtonChanged` of any other button, `Dropped`, `ForceFeedbackEffectCompleted` | dropped (only Linux evdev reports the D-pad as axes, and that backend is not built) |

- **Deadzones** (applied in `apply` and `reprocess`, so reads are plain loads). A stick is processed as a pair, because per-axis deadzones turn a diagonal into a square and let a drifting axis steer. With `m = |(x, y)|` of the raw pair: `m <= stick_deadzone` gives `(0, 0)`, otherwise the result keeps the direction and has length `min((m - stick_deadzone) / (stick_outer - stick_deadzone), 1)`. A trigger reads `clamp((raw - trigger_deadzone) / (1 - trigger_deadzone), 0, 1)`. The digital `LeftTrigger` and `RightTrigger` buttons use hysteresis on the processed value `v`: **press** when `v >= trigger_press`, **release** when the button is down and `v <= release_at`, with `release_at = max(trigger_press - 0.1, 0)`. So a trigger resting at the threshold does not chatter. Because `trigger_press` can be as low as 0.05, `release_at` can be 0; a trigger at rest processes to exactly 0 (it is inside the deadzone), so the button always releases and can never stay down. `release_at` is always below `trigger_press`, so there is no value at which a down button is both pressed and released.
- **Non-finite and out-of-range values.** A non-finite axis value is ignored, and a finite one is clamped to its range (`[-1, 1]` for sticks, `[0, 1]` for triggers), as `InputState::apply` does for scroll.
- **Focus.** `PlatformEvent::Focused(false)` calls `GamepadState::release_all` with `InputState::release_all`. While the window is unfocused, the driver still drains the poller (so the queue cannot grow) and drops button and axis events; connect and disconnect events always pass, so the slot table stays right.

**`GamepadConfig`** (reflected resource, read and write; the loop clamps it when read, like `TimeConfig`: a non-finite value is the default, and `stick_outer` is raised to at least `stick_deadzone + 0.05`):

```rust
#[derive(Resource, Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Resource, Default, type_name = "exitium_platform::GamepadConfig")]
pub struct GamepadConfig {
    #[reflect(range(min = 0.0, max = 0.9))]  pub stick_deadzone: f32,    // 0.15
    #[reflect(range(min = 0.1, max = 1.0))]  pub stick_outer: f32,       // 0.95: the corners of a real stick rarely reach 1
    #[reflect(range(min = 0.0, max = 0.9))]  pub trigger_deadzone: f32,  // 0.05
    #[reflect(range(min = 0.05, max = 1.0))] pub trigger_press: f32,     // 0.5
}
```

The defaults are the author's starting values. The sample game tunes them with a real pad. **`GamepadSnapshot`** (reflected, read-only, built by `snapshot` into a reused buffer, like `InputSnapshot`) lists, for each connected pad, `pad`, the `buttons` held, both processed sticks and both processed triggers. It exists for the same reason: bitsets do not reflect usefully.

**The poller** (`gamepad/backend.rs`). `GamepadPoller::new(&WindowConfig) -> Option<GamepadPoller>` returns `None` when `WindowConfig::gamepad` is false (a new field, default true, read at creation like `size`) or when gilrs fails to start (the failure is printed once and the game runs without a pad). It builds gilrs in one function, `build_gilrs()`, with `GilrsBuilder::new().with_default_filters(false).set_update_state(false).add_env_mappings(false).with_force_feedback(false)`: raw events, because the deadzone is ours and reflected; no cached gilrs state, because `GamepadState` is the state; and **no force feedback**, because gilrs turns it on by default and it starts a second permanent thread (rumble is a non-goal). The included SDL mapping database stays on (the default). It keeps `[Option<gilrs::GamepadId>; MAX_GAMEPADS]`: `Connected` takes the lowest free slot (a fifth pad is ignored until a slot frees) and `Disconnected` **frees** the slot at once. **Nothing remembers a pad after it leaves**: a pad that returns is a new connection and takes the lowest free slot, which is its old one when the other pads did not move, and not otherwise. A game that wants "player 2 stays player 2" keeps its own map from the order in which it saw `GamepadConnected`.

- **When it runs.** In the driver, on every `RedrawRequested`, immediately before `handler.frame`: it drains `next_event` and calls `handler.event(window, PlatformEvent::Input(..))` for each result, at most 256 per frame (the rest wait in gilrs's queue for the next frame, so a chatty device cannot stall a frame). On the web a drain makes one `getGamepads()` call on an idle frame and two on a frame with events (see "Web behavior"); the poller adds no call of its own. The events reach `GamepadState` in `First` of the same frame, which is the roadmap's "event to state in the same frame". Gamepad events are not winit events, so they never pass through `raw_event`.
- **Translation is pure and tested without a device**, the way winit's is: `translate_button(gilrs::Button, pressed)`, `translate_trigger(gilrs::Button, f32)` and `translate_axis(gilrs::Axis, f32)` take decomposed values (gilrs's `Event` carries an opaque `Code` that a test cannot build). A table test covers every gilrs `Button` and `Axis` variant.
- **Injection.** `InjectedInput` carries an `InputEvent`, so the four gamepad variants are injectable with no new event: an agent can connect a virtual pad, press `South`, push a stick and read the result, in a headless app with no device. That is the agent-parity story for gamepad. **Injected and real pads share the slot table of `GamepadState` only, not the poller's.** An injected `GamepadConnected` for slot 0 is applied as sent, and a real pad that later connects takes the poller's lowest free slot, which can be slot 0: that real `GamepadConnected` resets slot 0 to a fresh state (the poller does not know the slot was taken by injection). **Real events win; injection is for headless and agent use**, where no device is present, and a test or agent that mixes the two on one slot gets the real device's state from then on.

**Facade glue.** None beyond the re-exports (F3) is needed for a game: it reads `GamepadState` and `GamepadConfig` directly, and `DefaultPlugins` already adds `PlatformPlugin` with gamepad on. A pad drives UI focus through the UI's own glue: `ui-mvp.md` owns focus navigation ("Focus navigation (keyboard and gamepad)"), and its facade issue F3 maps the D-pad, the left stick and the buttons from `GamepadState` to `UiInputFrame` and owns the pad's repeat (the UI reads no clock). This spec changes nothing for it (the stale sentence that called it a UI non-goal is replaced by #177).

### Text input, IME and clipboard (`exitium_platform`) (added, #177)

The platform side of the UI's `TextInput` widget (`ui-mvp.md`, "Text input"). Text takes the same road as every other input: **device, translation, `InputEvent`, state in `First`**. Three things differ from keys and pads, and each decides a part of the design:

- Text is a **stream of events, not a level**, so it lives in its own resource, `TextInputState`, as the gamepad lives in `GamepadState`. `InputState` keeps its 512-byte budget and its no-allocation rule.
- The game also has to **ask** the platform for things: turn IME on, say where the caret is, show a keyboard, write the clipboard. Those requests are data in a second resource, `TextInputControl`, applied by the runner after the frame. The winit callbacks cannot reach the `World`, and a system must not own the window, so a request is data that the runner (which owns both) applies between frames.
- The browser clipboard is **asynchronous and permission-gated** and browsers deliver IME composition only to a focused editable element, so the web needs its own small bridge ("The web text bridge"). Paste is therefore always an **event** that arrives later, on both targets, never a synchronous read in a system.

**The events** are the five `InputEvent` variants of "Input". Real input (the winit translation, the web bridge) and injected input (`InjectedInput`, an agent, a test, the Steam overlay keyboard of SP15) use the same variants and the same path, so a game cannot tell them apart.

| Variant | Meaning | Real source |
|---|---|---|
| `KeyRepeat { key }` | The OS auto-repeat of a held key. The level is unchanged, so `InputState` ignores it. | winit `KeyboardInput` with `repeat: true`; web `keydown` with `repeat` |
| `Text { text }` | Typed characters as the layout produced them (`é`, `"` after a dead key, a space). One keypress gives at most one `Text`, and a repeat gives another. | winit `KeyEvent::text`; web bridge `input` event |
| `ImePreedit { text, cursor }` | The composition so far. `cursor` is the caret's byte range inside `text` (both ends on `char` boundaries), or `None`. An **empty text ends the composition**. | winit `Ime::Preedit`; web `compositionupdate` |
| `ImeCommit { text }` | The composition's result. It ends the composition. | winit `Ime::Commit`; web `compositionend` |
| `Paste { text }` | The clipboard's text after a paste was asked for. | the runner's clipboard read (native); the web `paste` event |

`Key { key, pressed }` (existing) is the press and the release. A real keypress that makes text is translated to **`Key` (or `KeyRepeat`), then `Text`**, adjacent in the same batch. winit's `Ime::Enabled` is dropped, and `Ime::Disabled` becomes an empty `ImePreedit` (the OS ended the composition).

**`TextInputState`** (`input/text.rs`, a plain resource; it owns heap memory, unlike `InputState`):

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers { pub shift: bool, pub ctrl: bool, pub alt: bool, pub logo: bool }   // either side of the key

#[non_exhaustive] #[derive(Clone, Debug, PartialEq)]
pub enum TextEvent {
    Key { key: KeyCode, repeat: bool, mods: Modifiers },   // a key press or an OS repeat; never a release; modifier keys themselves are not recorded
    Commit(String),                                        // from `Text` or `ImeCommit`
    Preedit { text: String, cursor: Option<(u32, u32)> },  // an empty text ends the composition
    Paste(String),
}
pub const MAX_TEXT_BYTES: usize = 4096;    // per event, cut on a char boundary
pub const MAX_TEXT_EVENTS: usize = 256;    // per frame

#[derive(Default)] pub struct TextInputState { events: Vec<TextEvent>, preedit_live: bool, pub dropped: u32 }
impl TextInputState {
    pub fn apply(&mut self, e: &InputEvent, keys: &ButtonInput<KeyCode>);   // `keys` is `InputState::keys` after `InputState::apply(e)`: it gives the modifiers
    pub fn events(&self) -> &[TextEvent];       // this frame, in arrival order
    pub fn focus_lost(&mut self);               // pushes an empty Preedit when one is live, so a composition never outlives the window's focus
    pub fn end_frame(&mut self);                // clears `events` and keeps the capacity; `dropped` is a running total
}
```

**Rules of `apply`** (so a real event and an injected one are treated alike):

1. `Key { pressed: true }` and `KeyRepeat` push `TextEvent::Key` with the modifiers read from `keys`, except for the modifier keys (Shift, Control, Alt, Super, Caps Lock), which are state and not strokes. A release pushes nothing. **Every** key is recorded, not only edit keys: the UI glue also needs the repeat edge of the arrow keys for its `nav` (ui-mvp cross-spec row, item 4), and a filter here would be a second place that knows which keys matter. The cost is one entry with no heap data per keystroke.
2. `Text` drops every control character (`char::is_control`: winit gives `"\r"` for Enter, `"\u{8}"` for Backspace) and is dropped whole when the result is empty. It is also dropped while **Ctrl or Super is held and Alt is not**, because winit's `KeyEvent::text` ignores Ctrl (Ctrl+A gives `"a"`, and the Ctrl-aware text is a platform extension that the web lacks); Ctrl and Alt together is AltGr on Windows and must type. `ImeCommit` and `Paste` are **not** filtered (the UI drops what a single-line field cannot hold: it drops `\n` and `\r`, and a future multi-line widget needs them).
3. Every text is cut to `MAX_TEXT_BYTES` on a `char` boundary. An `ImePreedit` whose `cursor` is not `start <= end <= text.len()` on `char` boundaries gets `cursor: None` (a hostile injected value must not make the UI slice a string at a bad index). `preedit_live` is set when a non-empty `ImePreedit` is pushed, and **cleared by `ImeCommit`** and by an empty `ImePreedit` (on the web a composition ends with a lone `ImeCommit` and no empty preedit before it, and a later `focus_lost` must not push a spurious one). An empty `ImePreedit` pushes only while a composition is live, so `Ime::Disabled` on a window that never composed costs nothing.
4. At `MAX_TEXT_EVENTS` pending events a new one is dropped and counted in `dropped` (a frame that long is a flood, and a stuck frame must not grow without bound). **Events that end a live composition are exempt from the cap:** an `ImeCommit` or an empty `ImePreedit` while `preedit_live` is true, and the empty `ImePreedit` that `focus_lost` pushes. Dropping one would leave the UI with a stuck preedit. The exemption is bounded (it needs `preedit_live`, which a capped non-empty preedit must have set, and the event clears it), so the list can exceed the cap by one per composition at most.
5. `end_frame` runs in `Last` in **every** mode, `Frozen` included (the frozen editor still ticks the UI in `First`). Text events are **frame events**: there is no tick view, because gameplay does not read text. A game that wants the stream reads `TextInputState::events()` in `First` (after `INPUT`) or `Update`, in the `Frame` view.

**Order (what the UI relies on).**

1. **One stream, arrival order.** `Key`, `Commit`, `Preedit` and `Paste` entries are in the order the OS gave them (real input) or the order the events were sent (injected input). A keystroke's `Key` entry comes before its `Commit`.
2. **Same frame.** Events that arrive between frames are applied in `First`, set `INPUT`, of the next frame, in the same pass as key and mouse events. The UI glue reads the stream in `UI_INPUT` (after `INPUT`, before every tick), so the UI sees a keystroke in the frame it is applied, and the UI applies the stream after the pointer and key rules of that frame (`ui-mvp.md` input rule 14).
3. **The platform never masks, and does not know the UI focus.** `InputState` sees the same key event, so `keys.pressed(KeyA)` is true while the player types an "a". Gameplay checks `UiCapture::text_input`, as it checks every capture flag. The stream is produced whether or not text entry is enabled, so the first character typed in the frame a field gains focus is not lost; enabling only turns on the IME, the native paste read and the web bridge (below).
4. **Keys and composition do not overlap.** While IME is allowed and a composition is open, winit sends **no** `KeyboardInput` (its documentation of `set_ime_allowed`: "during the preedit phase the window will NOT get `KeyboardInput` events"), and the web bridge skips `keydown` while `is_composing()`. So a key never shows up both as a keystroke and as part of a composition. After `ImeCommit` or an empty `ImePreedit`, key events resume.
5. **One frame of lag for the requests.** The glue writes `TextInputControl::enabled` after `ui_input` of frame N, and the runner applies it after `run_frame` of frame N, so the IME is live for OS events from frame N+1. A composition that begins in that gap is lost (accepted: a player does not start a composition within 16 ms of clicking the field).
6. **Focus loss.** `PlatformEvent::Focused(false)` calls `TextInputState::focus_lost` together with the other `release_all` calls.

**What the stream carries for the UI** (informative; the mapping is `ui-mvp.md` F3's, listed here so the two specs can be read together). `Commit(s)` and `Paste(s)` become `Edit(Insert(s))`; `Preedit` becomes `UiTextEvent::Preedit` with the same fields; `Key` becomes an edit op by key and `mods`: Backspace, Delete, Left and Right (with `ctrl` as the word form, `shift` as select), Home, End, Enter and NumpadEnter (`Submit`), Ctrl+A (`SelectAll`), Ctrl+C, Ctrl+X, Ctrl+Z, and Ctrl+Y or Ctrl+Shift+Z (`Redo`). **Ctrl+V is not mapped by the glue**: the platform detects the paste chord itself ("Clipboard"). Up and Down arrows, with their repeats, feed the UI's `nav` y, and the keyboard's own repeat rate and delay are the OS's, so the glue needs no clock for keys. The glue still owns the repeat of the D-pad and the stick (a pad has no OS repeat).

**`TextInputControl`** (a reflected resource; the requests out). Only the facade glue writes it; no system of this crate sets `enabled`.

```rust
#[derive(Resource, Reflect, Clone, Debug, Default, PartialEq)]
#[reflect(Resource, Default, type_name = "exitium_platform::TextInputControl")]
pub struct TextInputControl {
    pub enabled: bool,                    // a text field has focus (the glue sets it from `UiCapture::text_input`)
    pub ime_area: Option<ImeArea>,        // the caret's rectangle, or None
    pub keyboard_visible: bool,           // ask for the platform's on-screen keyboard
    paste_requested: bool,                // set by `apply_platform_events` on a paste chord; the runner takes it
    clipboard_write: Option<String>,      // set by `set_clipboard_text`; the runner takes it
}
#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq)]
#[reflect(Default, type_name = "exitium_platform::ImeArea")]
pub struct ImeArea { pub position: Vec2, pub size: Vec2 }   // logical px, top-left of the window's client area, y down
pub const MAX_CLIPBOARD_BYTES: usize = 1 << 20;
impl TextInputControl {
    pub fn set_clipboard_text(&mut self, text: &str);     // replaces a pending write; cut to MAX_CLIPBOARD_BYTES on a char boundary
    pub fn clipboard_write(&self) -> Option<&str>;        // the pending text; a headless app (no runner) keeps it, so a test or agent can read what "Copy" wrote
    pub fn take_clipboard_write(&mut self) -> Option<String>;
    pub fn paste_requested(&self) -> bool;  pub fn request_paste(&mut self);  pub fn take_paste_request(&mut self) -> bool;
}
```

`enabled` is the one switch of "text entry is on": it allows the IME (native), focuses the bridge element (web) and arms the native paste read. `ime_area` is in **logical** pixels because the UI's `ime_area()` is physical and its glue divides by `dpi_scale`. `keyboard_visible` is data (see "The on-screen keyboard"). The code above is written with the Stage 2 derives; in Stage 1 the `Resource` derive is absent and `Reflect` is gated by `cfg_attr(feature = "reflect")`, like every other platform type. The all-off `Default` means a headless app reads and writes it with no window.

**Applying the requests (the runner, after `run_frame`).** `apply_text_requests` is a plain function over the `TextInputControl`, a `&dyn TextWindow` and a `&mut Clipboard`, and returns the `Paste` event to send, if any. `TextWindow { set_text_entry(bool), set_ime_area(Option<ImeArea>) }` is a private trait that `PlatformWindow` implements and a recording fake implements, so the function is tested with no window. It keeps the last applied values and does only what changed:

1. `enabled` changed: `window.set_text_entry(enabled)`. **Only on a change**, never repeated, because egui-winit in the editor also calls `set_ime_allowed` and a repeated call from here would undo it.
2. `ime_area` changed while `enabled` (and again when `enabled` turns on): `window.set_ime_area(area)`. A `None` is ignored (winit has no way to unset an area).
3. `take_clipboard_write()` is `Some`: `clipboard.set_text(&text)`.
4. `take_paste_request()` is **always called** (so a request cannot go stale), and the clipboard is read **only if `enabled` is still true after `run_frame`**: the glue can clear `enabled` in the frame that set the request (Enter submits the field), and the OS clipboard must not be read with no field focused. When the request was taken and `enabled` is true, the runner calls `clipboard.get_text()`, and on `Some(text)` it sends `PlatformEvent::Input(InputEvent::Paste { text })`, which is applied in `First` of the next frame (at most one frame, 16.7 ms, later). A request taken while `enabled` is false is dropped with no read. On the web `get_text` is always `None` and the request is dropped: the bridge's `paste` event is the web's source.

**`PlatformWindow` additions (Stage 1, so the standalone example and a plain `WindowHandler` can use them):** `set_text_entry(&self, on: bool)` (native: `Window::set_ime_allowed`; web: the bridge) and `set_ime_area(&self, area: Option<ImeArea>)` (native: `Window::set_ime_cursor_area(LogicalPosition, LogicalSize)`; web: the bridge element is moved and sized, which is what places the browser's candidate window). They stay `Send + Sync`: the web state is a `thread_local!` in `web/text.rs`, never a field.

**Winit's side (`window/translate.rs` and `window/ime.rs`, pure).** The key translator takes the decomposed values of one `KeyEvent`: `translate_key(physical: PhysicalKey, state: ElementState, repeat: bool, text: Option<&str>) -> KeyTranslation`, where `KeyTranslation { key: Option<InputEvent>, text: Option<InputEvent> }` is a plain struct and the driver sends `key` first, then `text`. A press with `repeat` is `KeyRepeat`; a release is `Key { pressed: false }` and never has text; `text` is built only for a press or repeat whose text has at least one non-control character (the filter of rule 2 runs again in `apply`, and the early check only saves an allocation for Enter, Backspace and Escape). `translate_ime(&winit::event::Ime) -> Option<InputEvent>` turns `Preedit(text, range)` into `ImePreedit` (the range's `usize` pair cast to `u32`, `None` when it does not fit), `Commit` into `ImeCommit`, `Disabled` into an empty `ImePreedit`, and drops `Enabled`. The driver calls `Window::set_ime_allowed` and `set_ime_cursor_area` **only** through `PlatformWindow::set_text_entry` and `set_ime_area`; it never turns IME on by itself, so a game that never enables text entry never has IME (winit's note: IME on makes a game's keys arrive differently, "not allowing IME is useful for games").

**The editor hook and IME events.** The editor's egui-winit also owns an IME state (`set_ime_allowed`, `Ime` events) while one of its own text fields has focus. So the hook must be able to keep an IME event from the game, and an IME event that ends a composition must reach the game even when the hook takes it, as a release must. `WindowEventKind` gains **`ImeInput`** (`Ime::Preedit` with non-empty text and `Ime::Commit`) and **`ImeClear`** (`Ime::Preedit` with empty text and `Ime::Disabled`); `Ime::Enabled` stays `Other`. `translate_after_hook` gives `ImeInput` **`No` when consumed, else `Yes`**, and `ImeClear` always `Yes` (a composition the game never saw has nothing to clear, and one it did see must be able to end). A consumed `KeyPress` or `KeyRepeat` skips the whole `KeyEvent`, so neither its `Key` nor its `Text` reaches the game. The updated table and the "Delivery" text of "The editor's raw-event hook" below say so.

**Clipboard (`clipboard.rs`).**

```rust
pub struct Clipboard(/* Box<dyn ClipboardBackend> */);       // not Send: it lives in the runner, on the main thread
impl Clipboard {
    pub fn new() -> Clipboard;          // Windows: arboard; web: navigator.clipboard; any other target: the in-memory backend. Never fails (see below)
    pub fn in_memory() -> Clipboard;    // tests, headless tools
    pub fn set_text(&mut self, text: &str);          // fire and forget; a failure is kept for `take_error`
    pub fn get_text(&mut self) -> Option<String>;    // synchronous; cut to MAX_CLIPBOARD_BYTES; always None on the web
    pub fn take_error(&mut self) -> Option<String>;  // the last failure, once
}
```

- **Native (Windows): `arboard` 3.7.0.** Plain text only: `default-features = false` (no `image-data`), so no `image` crate and no bitmap code. It owns the Win32 clipboard calls, which are FFI and would need a designated unsafe module and Miri tests here (`unsafe` is denied workspace-wide). The dependency is target-gated to `cfg(windows)`, like `gilrs`, because Windows and Chrome are the tested targets; on every other native target `Clipboard::new()` returns the in-memory backend, which keeps the API free of `cfg` and the Linux CI image free of X11 clipboard code. The Linux and macOS ports widen the `cfg` (arboard supports both), and nothing else changes. `get_text` returns `None` when the clipboard holds no text or is held by another process (Windows allows one owner at a time); the runner treats it as "nothing to paste". **`arboard::Clipboard::new()` returns a `Result`** (the Win32 clipboard can fail to open). `Clipboard::new()` does not fail: on an `Err` it uses the in-memory backend, so Copy then Paste still works inside the game, and keeps the error text for `take_error`. The runner prints a `take_error` once with `eprintln!` after the first frame, and again only for a different message.
- **Web: `navigator.clipboard.writeText`.** The page must be a **secure context** (HTTPS or `localhost`) and focused, and some browsers also need a recent user gesture (a keypress counts for a few seconds, and Copy is a keypress, so the call normally comes within it). The call returns a `Promise` that `Clipboard` does not await (no `wasm-bindgen-futures`, no `js-sys` entry): a rejection shows in the browser console as an unhandled promise rejection and the write is lost. **There is no web read**: `readText` needs a permission prompt, and a paste is delivered by the DOM `paste` event instead, which needs no permission because the user asked for it.
- **Paste on native.** The chord is detected where the modifiers are known: `apply_platform_events` calls `TextInputControl::request_paste` on a `Key { pressed: true }` of `KeyV` with `ctrl && !alt`, or of `Insert` with `shift && !ctrl`, **and only while `enabled`**. So the OS clipboard is read only when a text field has focus and the player pressed the chord. The Super+V form of macOS joins when that port arrives.
- **Copy and Cut** are UI ops: the UI puts the text in `take_clipboard_write()`, the glue calls `TextInputControl::set_clipboard_text`, and the runner writes it. A `password` field puts nothing there (the UI's rule).

**The web text bridge (`web/text.rs`, cfg wasm32).** winit 0.30's web window implements neither `set_ime_allowed` nor `set_ime_cursor_area` (both are empty in `winit-0.30.13/src/platform_impl/web/window.rs`) and its web backend sends no `Ime` events, and a browser delivers IME composition only to a focused editable element, never to a canvas. So the platform owns one hidden element:

- **The element.** One `<input type="text">`, created at the first `set_text_entry(true)` and appended to `<body>`: `position: fixed; opacity: 0; pointer-events: none; border: 0; padding: 0`, with `autocomplete="off"`, `autocapitalize="off"`, `spellcheck="false"` and `aria-hidden="true"`. `set_ime_area` moves and sizes it (the canvas's bounding rectangle plus the logical rectangle) so the browser opens its candidate window at the caret; with no area it sits at the canvas's top-left corner.
- **Focus.** `set_text_entry(true)` focuses it (`preventScroll`), and the driver re-focuses it on any frame, before `frame`, where `document.activeElement` is not the element and text entry is still on (a click on the canvas steals focus, and the pointer press that placed the caret must not end the typing). `set_text_entry(false)` blurs it and focuses the canvas. **The window's focus follows the page, not the canvas, while text entry is on:** the driver ignores a canvas `Focused(false)` that the element's own focus caused and reports the document's focus state, so typing is never seen as an alt-tab (which would call `release_all` and `focus_lost`).
- **Events.** `keydown` gives `Key { pressed: true }`, or `KeyRepeat` when `repeat()` is true, with `KeyCode::from_name(event.code())` (the W3C `code` strings are our names; an unknown code counts in `InputState::unmapped`), and is skipped while `is_composing()` or when `key()` is `"Process"`. `keyup` gives `Key { pressed: false }`. `compositionupdate` gives `ImePreedit { text: data, cursor: None }` (a browser does not expose the caret inside a composition). `compositionend` gives `ImeCommit { text: data }`, or an empty `ImePreedit` when `data` is empty. `input` gives `Text { text: data }` for `inputType == "insertText"` outside a composition and **nothing else**: Chrome also fires `input` with `insertCompositionText` after a composition, and acting on it would type the text twice. `paste` is cancelled (`preventDefault`) and gives `Paste { text: clipboardData.getData("text/plain") }`. After each handled event the element's `value` is set to `""`, so it never accumulates text. While text entry is off, the element is not focused, so none of these fire.
- **Delivery.** The closures push into a `thread_local!` queue (`VecDeque<InputEvent>`, at most 256 pending, the rest dropped and counted in `TextInputState::dropped` when they arrive), which `run/web.rs` drains into `handler.event(.., PlatformEvent::Input(..))` on every `RedrawRequested`, before `frame`, exactly where the gamepad poller drains. A key typed while the element has focus is **not** seen by the canvas, so its `Key` events come from here and `InputState` stays right (release events included). A key that is held while focus moves between the canvas and the element is released by whichever of the two has focus when it comes up, since a browser sends `keyup` to the focused element, and both paths give `Key { pressed: false }`, so no key stays down. A real focus loss (alt-tab) still ends in `release_all`.
- **Risk.** This is the least certain part of the amendment: browser IME behaviour differs between Chrome versions, and the focus hand-over interacts with winit's own canvas focus handling. The text example (TX7) is the proof, and open question 16 states the fallback.

**The on-screen keyboard.** `TextInputControl::keyboard_visible` is requested by the UI glue when a gamepad is the active device and a field has focus (`ui-mvp.md` open question 17, default kept: the platform's overlay keyboard, no UI-drawn keyboard). The platform has **no backend call for it in the MVP**: winit has no desktop on-screen keyboard API, and on the web the bridge element's focus is all there is (a phone shows its own keyboard; phones are not a tested target). The consumer is Steam: `exitium_steam` (SP15) reads the flag and opens the Steam overlay's floating keyboard on a Steam Deck or in Big Picture. Whatever text that keyboard produces must enter through `InputEvent::Text` or `ImeCommit` on the injection path, which is a plain event send, so this crate needs no Steam type and no edge. A bare Windows pad session with no Steam has no gamepad text entry, as the UI spec already says.

### Window and the event loop (`exitium_platform`, Stage 1)

```rust
pub struct WindowConfig { pub title: String, pub size: UVec2 /* logical px, 1280x720 */, pub resizable: bool, pub fullscreen: bool /* borderless */,
                          pub cursor_visible: bool, pub canvas_id: Option<String> /* web, "exitium-canvas" */, pub prevent_default: bool /* web, true */,
                          pub max_fps: Option<u32> /* native, None */, pub gamepad: bool /* true; read at creation: starts the gamepad poller */ }

pub struct WindowInfo { pub physical_size: UVec2, pub scale_factor: f32, pub focused: bool }
impl WindowInfo { pub fn logical_size(&self) -> Vec2; pub fn is_minimized(&self) -> bool /* either side is 0 */; }

/// Anything wgpu accepts as a surface target. Wraps `Arc<winit::window::Window>`.
#[derive(Clone)] pub struct PlatformWindow(/* Arc<winit::window::Window> */);
impl raw_window_handle::HasWindowHandle for PlatformWindow { .. }      // from `winit::raw_window_handle`, delegating
impl raw_window_handle::HasDisplayHandle for PlatformWindow { .. }
impl PlatformWindow { pub fn physical_size(&self) -> UVec2; pub fn scale_factor(&self) -> f32; pub fn request_redraw(&self);
                      pub fn set_title(&self, t: &str); pub fn set_cursor_visible(&self, v: bool); pub fn set_fullscreen(&self, f: bool);
                      pub fn as_winit(&self) -> &winit::window::Window;     // the escape hatch for the editor's egui-winit
                      pub fn set_text_entry(&self, on: bool); pub fn set_ime_area(&self, area: Option<ImeArea>);   // text entry (#177), see "Text input, IME and clipboard"
                      pub fn wake_handle(&self) -> WakeHandle; }            // see "The wake handle"

/// A cheap handle that any thread can use to make the event loop run a frame soon. `Clone + Send + Sync + 'static`.
#[derive(Clone)] pub struct WakeHandle(/* Arc<WakeInner> */);
impl WakeHandle { pub fn wake(&self); }          // never blocks; many calls before the next frame coalesce into one

pub trait WindowHandler: 'static {
    fn ready(&mut self, window: &PlatformWindow);                           // once, when the window exists
    fn event(&mut self, window: &PlatformWindow, e: PlatformEvent);
    fn frame(&mut self, window: &PlatformWindow, f: FrameInfo) -> Flow;     // once per redraw
    fn raw_event(&mut self, _w: &PlatformWindow, _e: &winit::event::WindowEvent) -> bool { false }   // called first for EVERY WindowEvent; true = consumed, which only matters for keyboard, mouse and cursor events (editor)
}
pub struct FrameInfo { pub seconds: f64 /* since the previous frame; 0 on the first */ }
pub enum Flow { Continue, Exit }
pub fn run(config: WindowConfig, handler: impl WindowHandler) -> Result<(), PlatformError>;   // blocks on Windows; returns at once on the web
```

**What the platform exposes for the renderer glue (answers render D2, C1-safe).** `PlatformWindow` implements `HasWindowHandle` and `HasDisplayHandle` and is `Clone + Send + Sync + 'static`, so it satisfies wgpu's blanket `From<T> for SurfaceTarget<'static>`. Render's `Renderer::new(window: impl Into<wgpu::SurfaceTarget<'static>>, size, scale_factor)` takes `platform_window.clone()` as is. The platform plugin (Stage 2) inserts the resources `PrimaryWindow(PlatformWindow)` (not reflected) and `WindowInfo` (reflected) before `PreStartup`, and sends `PlatformEvent::Resized` on every size or scale change. **The facade glue** (`PreStartup`: copy `PrimaryWindow` into render's window resource; `First`, after `INPUT`: copy `WindowInfo` into it each frame) is the only place that names both crates. `exitium_platform` never names `wgpu` or `exitium_render`; `exitium_render` never names `winit` or `exitium_platform`. `PlatformWindow` must be `Send + Sync` on wasm32 too, because the ECS `Resource` trait requires it: PL3 adds a compile-time assertion, built for wasm32. If winit's web window is not `Send + Sync`, the fallback is the ECS's non-send extension path (#22 open question 5), and this is the only point that would need it.

**The loop (`run`) on both targets.**

- winit's `ApplicationHandler` is the only driver. The window is created in `resumed` (winit 0.30 forbids creating it earlier), then `ready` is called, then `Poll` control flow runs. Each `about_to_wait` calls `window.request_redraw()`, and **each `RedrawRequested` is one frame**: measure seconds with `web_time::Instant` (a drop-in for `std::time::Instant`, which panics on wasm32-unknown-unknown), drain the gamepad poller into `event` calls ("Gamepad"), on the web also drain the text bridge's queue ("Text input, IME and clipboard"), then call `frame`. On native the loop is `ApplicationHandler<WakeUp>`, so `WakeHandle` can reach it (below). On the web `request_redraw` is `requestAnimationFrame`, so frames follow the display. On Windows, frames follow the renderer's present (vsync), or spin when there is no renderer or present is immediate; `max_fps: Some(n)` switches to `WaitUntil` for that case.
- **Native:** `EventLoop::run_app(handler)` blocks until `Flow::Exit` calls `event_loop.exit()`. Windows' title-bar drag and edge resize run an OS-owned modal loop, so frames stall while the mouse is held on the title bar and redraws come only from `Resized`. The loop's `max_frame_seconds` clamp absorbs the catch-up. Accepted for the MVP (open question 5).
- **Web differences** (`run/web.rs`):
  1. The loop cannot block: `EventLoopExtWebSys::spawn_app(handler)` moves the handler into the browser and `run` returns at once. `Flow::Exit` stops the loop but leaves the canvas.
  2. **Canvas.** The canvas is found with `document.getElementById(canvas_id)` (default `exitium-canvas`) and given to winit with `with_canvas`. If it does not exist, winit creates one and appends it to `<body>` (`with_append(true)`). `WindowConfig::size` applies only to a canvas the engine creates; an existing canvas keeps its CSS size, and the page's CSS (for example `width: 100%; height: 100%`) decides the window size.
  3. **Async init.** There is none in this crate: window creation is synchronous even on the web. The only async step is the renderer's `request_adapter` and `request_device`, which render handles with its own poll system (#107).
  4. **High DPI.** `scale_factor` is `devicePixelRatio`; browser zoom changes it and winit reports `ScaleFactorChanged`. Both targets give consumers **physical** size and `scale_factor`; logical size is derived. On Windows winit makes the process per-monitor DPI aware. A `Resized` event is emitted after every `Resized` and `ScaleFactorChanged` from winit, **reading `inner_size()` and `scale_factor()` from the window at emission time**, so the pair is always consistent.
  5. **Size can be zero at startup** (the canvas has not been laid out). `WindowInfo::is_minimized` is true, and consumers treat zero as "not ready", as render's `Skipped(Minimized)` does.
  6. **Hidden tab.** `requestAnimationFrame` stops, so no frames run, and the first frame after return has a huge `seconds`. `max_frame_seconds` clamps it.
  7. **Default key handling.** `prevent_default: true` (so arrow keys do not scroll the page); `with_focusable(true)` so the canvas can receive keys. Set it to `false` for a page that wants the browser's shortcuts.
  8. **Panics** abort the page silently by default. `web::install_console_panic_hook()` (about 20 lines over `web_sys::console::error_1`) prints the message to the console. The plugin wraps it with `exitium_ecs::current_system()` so the failing system is named (#22, "Panic context"). The `console_error_panic_hook` crate is not used: the function is 20 lines and one crate fewer in the lock.
- **Translation is pure and tested without a window.** winit's `KeyEvent` has a private field and cannot be built in a test (nor can `ScaleFactorChanged`'s `InnerSizeWriter`), so `translate.rs` takes decomposed values, and the consumption rules take an engine-owned kind (below): `translate_key(PhysicalKey, ElementState, repeat: bool, text: Option<&str>) -> KeyTranslation` (amended, #177: the repeat flag and the key's text are plain values of the private `KeyEvent`), `translate_mouse_button`, `translate_scroll(MouseScrollDelta)`, `translate_cursor(PhysicalPosition<f64>)` and `translate_ime(&Ime)` (`window/ime.rs`). All of those take public winit types or plain values that a test can construct. A table test covers every `KeyCode` variant (winit code to ours and back by name).
- **The editor's raw-event hook** (amended, #139; the platform half of `editor-mcp-mvp.md` AM2). egui-winit (#110) needs the winit `WindowEvent` and must see all of them (focus, IME, modifiers, scale factor, occlusion, resize), and the game must not see a click the editor took.
  - **Delivery.** `WindowHandler::raw_event` is called **first, for every `WindowEvent`** the driver receives, including the ones the platform translates itself (`Resized`, `ScaleFactorChanged`, `Focused`, `CloseRequested`) and the ones it ignores (`ModifiersChanged`, `Occluded`, `RedrawRequested`, `Touch`). `Ime` is no longer ignored (#177): the game now translates it, so the hook can keep a composition from the game.
  - **Consumption.** The return value (`true` = consumed) changes behavior for **keyboard, mouse-button, mouse-wheel, cursor-move and IME-input events only** (`KeyboardInput`, `MouseInput`, `MouseWheel`, `CursorMoved`, and `Ime::Preedit` with text and `Ime::Commit`): a consumed one is not translated, so `InputState` and `TextInputState` never see it (a consumed `KeyboardInput` loses its `Key`, `KeyRepeat` and `Text` together). For every other event the return value is ignored, so the editor can never swallow a resize, a scale change, a focus change or a close.
  - **State-clearing events are never consumed.** A key or button **release**, `CursorLeft` and an IME event that ends a composition (`Ime::Disabled`, `Ime::Preedit` with empty text) are translated even when `raw_event` returns true. Otherwise a drag that starts in the viewport and ends over an editor panel would leave the game's button held for good; the game ignores a release for a button it never saw pressed (`ButtonInput::release`), so delivering it is harmless. This narrows the rule above on purpose, and the acceptance of the code issue says so: a consumed press, wheel or cursor move never reaches `InputState`, and a release always does. **This spec wins over `editor-mcp-mvp.md` where they differ** (that spec still says "consumed events never reach the game" at its line 284 and in the acceptance of ED8 at line 796 and of its AM2 code issue at line 968), until SP8 (#149) patches the editor spec; "Cross-spec resolutions" names the three lines.
  - **A consumed cursor move is the cursor leaving the game.** If the hook consumes `CursorMoved` and the game has not been told, the last translated position would stay in `InputState`, `CursorWorld` would point at a stale spot under an editor panel, and the first unconsumed move after the cursor returned to the viewport would produce a `cursor_delta` spike. So the first consumed `CursorMoved` after an unconsumed one is translated as **`InputEvent::CursorLeft`** (the cursor is `None`, `CursorWorld` is `None`, no delta), and further consumed moves are dropped. `InputState::apply` of a `CursorMoved` that arrives while the cursor is `None` **sets the position and adds no delta**, so the return to the viewport never spikes. Held buttons are untouched: their releases still arrive.
  - **The routing is a pure function over engine-owned types** (so it is testable: winit's `KeyEvent` has a private field and `ScaleFactorChanged` carries an `InnerSizeWriter`, and a test cannot build either). The driver's `window_event` does three things in order: `raw_event(window, &event)`, then `classify(&event)`, then `translate_after_hook(kind, consumed, cursor_known)`. Both functions live in `window/route.rs` and name no winit type except as `classify`'s argument:

    ```rust
    pub(crate) enum WindowEventKind {            // one variant per WindowEvent the platform treats differently
        KeyPress, KeyRelease, MousePress, MouseRelease, Wheel, CursorMoved, CursorLeft,
        ImeInput, ImeClear,                                                             // #177: Preedit with text or Commit; Preedit with empty text or Disabled
        Resized, ScaleFactorChanged, Focused, CloseRequested, Occluded, Other,           // Other: Ime::Enabled, ModifiersChanged, Touch, RedrawRequested, ..
    }
    pub(crate) enum Translate { Yes, No, AsCursorLeft }
    pub(crate) fn classify(e: &winit::event::WindowEvent) -> WindowEventKind;            // a plain match, one arm per variant, no logic
    pub(crate) fn translate_after_hook(kind: WindowEventKind, consumed: bool, cursor_known: bool) -> Translate;   // pure: the whole consumption table
    ```

    `translate_after_hook` is the table: `KeyPress` (a repeat is a `KeyPress`), `MousePress`, `Wheel` and `ImeInput` give `No` when consumed, else `Yes`; `CursorMoved` gives `AsCursorLeft` when consumed and `cursor_known`, `No` when consumed and not, else `Yes`; **every other kind gives `Yes` whatever `consumed` says** (releases, `CursorLeft`, `ImeClear`, `Resized`, `ScaleFactorChanged`, `Focused`, `CloseRequested`, `Occluded`, `Other`). The driver keeps one `cursor_known: bool`, set by a translated `CursorMoved` and cleared by a translated `CursorLeft`. A test enumerates the whole `kind x consumed x cursor_known` table against this text. `classify` is tested with every winit value a test can construct (`MouseInput`, `MouseWheel`, `CursorMoved` and `CursorLeft` through winit 0.30's safe `DeviceId::dummy()`, and `Resized`, `Focused`, `CloseRequested`, `Occluded`, `ModifiersChanged`, `RedrawRequested`); its `KeyboardInput` and `ScaleFactorChanged` arms cannot be constructed, so they are one-line arms checked by review, and the fake driver feeds `WindowEventKind` values directly for those two.
  - **Not offered:** gamepad events are not winit events and never reach the hook.
  - **Where the hook is installed.** `PlatformPlugin::with_raw_event_hook(self, hook: impl FnMut(&PlatformWindow, &winit::event::WindowEvent) -> bool + 'static) -> Self` (Stage 2, below). The hook is not `Send`: it runs on the main thread, inside winit's event callback, before the world is touched. It must not borrow the `World`; the editor shares state with its boundary hooks through the `Rc<RefCell<..>>` it captured and takes the egui input at step 1 of the next frame (`editor-mcp-mvp.md`, "The frame, in a windowed editor").
  - **Public winit types.** The crate still has exactly two, both deliberate and both for the editor: this hook (`&winit::event::WindowEvent`) and the escape hatch `PlatformWindow::as_winit` (`&winit::window::Window`, which egui-winit also needs). `egui-winit` 0.37 needs `winit ^0.30.13`, the same version.
- **The wake handle** (amended, #139; the other half of AM2). The editor's live-control server runs on its own thread and queues requests that the boundary hook drains at step 1 of a frame. In a visible window `Poll` runs a frame per vsync, so a request waits at most one frame. A minimized or occluded window may produce no `RedrawRequested` at all, and `max_fps: Some(n)` with a small `n` stretches the wait, so the server needs a way to ask for a frame.
  - **API.** `PlatformWindow::wake_handle() -> WakeHandle`. `WakeHandle::wake()` is callable from any thread, never blocks and coalesces: a flag (one `AtomicBool`) ensures at most one wake is pending, so a burst of requests is one frame. The editor takes the handle from `PrimaryWindow` in `Startup` and gives it to the server thread.
  - **Native.** The loop is built with `EventLoop::<WakeUp>::with_user_event()`; the handle holds the `EventLoopProxy<WakeUp>` and the flag. `wake()` swaps the flag to true and, only if it was false, sends `WakeUp` (a send to a loop that has gone is ignored). The driver's `user_event` clears the flag and then either calls `window.request_redraw()`, or, when the window is minimized (zero size) or occluded (`WindowEvent::Occluded(true)` seen), runs one frame directly, because no redraw will come. **On Windows `Occluded` is never sent** (winit does not support it there, and a covered window keeps getting redraws), so on Windows only the minimized test (zero `inner_size`) can fire; the occluded arm is the same code and is reached on the platforms and browsers that do report it. The code has no `cfg` for this, and the manual run of the AM2 issue minimizes the window. The renderer already skips presenting a minimized window (`Skipped(Minimized)`), so the frame runs the hooks and the simulation and draws nothing.
  - **Web.** `wake()` does nothing. Frames follow `requestAnimationFrame`, and there is no live-control server on the web (the editor is Windows-only). The type exists on both targets so shared code compiles unchanged.
  - **What a wake is not.** It carries no data and runs no hook itself. It only makes a frame happen, and the frame's step 1 does the work.

### Stage 1 and Stage 2

- **Stage 1 (`exitium_platform`, `exitium_core`, `winit` and `web-time`; `web-sys` and `wasm-bindgen` on wasm32; `gilrs` on Windows and wasm32; `arboard` on Windows).** Input types and state, the gamepad types, state and poller, window config and info, `PlatformWindow`, translation, `run` on both targets, the console panic hook and two examples (window, gamepad). No ECS, no app. The examples are the proof (below). The wake handle and the every-event `raw_event` delivery land in Stage 3's pre-editor lane (the AM2 code issue), because only the editor needs them; the contract is fixed here.
- **Text input (#177) is Stage 1 code** (the types, the translation, `Clipboard`, the native driver calls, the web bridge and an example; no ECS), **sequenced after GP3** in the platform lane so that it never delays the critical path. Its plugin half is TX5 and is Stage 2.
- **Stage 1 for `exitium_app` does not exist.** `exitium_app` depends on `exitium_ecs`, so it is the Stage 2 spine (roadmap).
- **Stage 2, `exitium_app`:** the spine in the order A1 to A4 below.
- **Stage 2, `exitium_platform::plugin` (feature `plugin`, default on, like physics):**
  - `PlatformPlugin { window: WindowConfig, exit_on_close: bool (true), install_panic_hook: bool (true) }`, plus a private slot for the raw-event hook. `PlatformPlugin::with_raw_event_hook(self, hook: impl FnMut(&PlatformWindow, &winit::event::WindowEvent) -> bool + 'static) -> Self` stores the hook; `build(&self, ..)` takes it out of its `Cell` and moves it into the runner, so a plugin builds once (it is unique anyway). The editor installs its egui hook here (`PlatformPlugin::default().with_raw_event_hook(..)`, handed to `DefaultPlugins::set`), and a game never calls it.
  - **In `build`:** insert `InputState`, `InputSnapshot`, `GamepadState`, `GamepadConfig` (default), `GamepadSnapshot`, **`TextInputState` and `TextInputControl` (default, #177)**, `WindowConfig`, `WindowInfo` (zero size) and register two `Frame` events: `PlatformEvent` (sent only by the runner, **not reflected**, so MCP cannot send a resize or a close) and `InjectedInput(InputEvent)` (reflected, the injection event; its `InputEvent` now includes the gamepad variants). Register all types with the reflection registry (**`TextInputControl` and `ImeArea` reflect; `TextInputState`, `TextEvent` and `Modifiers` do not, because the stream is per-frame data an agent cannot usefully read**; Stage 1 types gain `cfg_attr(feature = "reflect", derive(Reflect))`; the `reflect` feature is added by intake 2). Install the panic hook. Set the runner.
  - **Systems.** `First`, set `INPUT`: `apply_platform_events` reads `EventReader<PlatformEvent>` and `EventReader<InjectedInput>`, sends each `InputEvent` to `InputState::apply` or, for the four gamepad variants, to `GamepadState::apply` with the current `GamepadConfig`, **and every event also to `TextInputState::apply` (which ignores what is not text or a key, and reads the modifiers from `InputState::keys` after `InputState::apply` has run), and calls `TextInputControl::request_paste` on the paste chord while `enabled` ("Text input, IME and clipboard")**, updates `WindowInfo` on `Resized` and `Focused` (with `release_all` on both states and `TextInputState::focus_lost` on focus loss), and sends `AppExit` on `CloseRequested` when `exit_on_close`. Then `reprocess_gamepad` (`INPUT`, after it) compares `GamepadConfig` with its `Local` copy of last frame's value and calls `GamepadState::reprocess` when they differ (value comparison, like `propagate_transforms`, because the ECS has no change flag it can rely on here). `FixedFirst`: set the `Fixed` view on both states. `FixedLast`: `end_tick` on both, set the `Frame` view. `Last`: **while `SimulationMode` is `Frozen`, `end_tick` on both first** (no tick will ever clear those edges; see "`SimulationMode`"), then `end_frame` on both and on `TextInputState` (the text stream is cleared in **every** mode), refresh `InputSnapshot` and `GamepadSnapshot` (each only when its state is `dirty`), and apply a changed `WindowConfig` (title, cursor visibility and fullscreen apply live; `size`, `resizable`, `canvas_id` and `gamepad` apply only at creation).
  - **The runner** implements `WindowHandler`: `ready` inserts `PrimaryWindow` and `WindowInfo` (so they exist before `PreStartup`); `event` does `world.send_event(PlatformEvent)`; `frame` calls `app.run_frame(seconds)`, **then applies the text requests** (`apply_text_requests` over `TextInputControl`, the window and the runner's `Clipboard`; a paste read sends `PlatformEvent::Input(Paste)` for the next frame), and returns `Flow::Exit` when the report holds an `AppExit`; `raw_event` forwards to the hook installed with `PlatformPlugin::with_raw_event_hook` and returns `false` when there is none.
  - **Input injection and winit input take one path into the input states:** the runner sends `PlatformEvent::Input` (winit and gamepad input alike), an agent sends `InjectedInput`, both between frames and both consumed in `First` by `apply_platform_events`, which dispatches to `InputState::apply` or `GamepadState::apply`. The five text variants take the same road, so an injected `Text`, `ImePreedit`, `ImeCommit`, `Paste` or `KeyRepeat` reaches `TextInputState` exactly as a typed one does, and a headless app (no runner, no clipboard) reads and writes `TextInputControl` with no window. Injection is limited to `InputEvent` on purpose: a reflected `Resized`, `Focused` or `CloseRequested` would let an MCP call feed a huge size to the renderer or close the game. `InputState::apply` itself ignores a non-finite `CursorMoved` or `Scroll` and clamps one `Scroll` to 1,000 lines, so a hostile injected value cannot poison the state.

### Threading

- Game code runs on the main thread and on the `exitium_tasks` pool. `Update` and `PostUpdate` use the parallel executor, so their systems may run on pool workers (see "Executors and the thread pool"); every other schedule runs its systems on the main thread (a fixed-step system's own `par_iter_mut` still uses the default pool, so repeatable runs need `ThreadBudget::single()` or order-independent bodies), and the web has no threads (the pool is one inline thread there, and `Parallel` resolves to `SingleThreaded`). The pool is created by the facade's `ThreadingPlugin`, not by this spec's crates: `exitium_app` and `exitium_platform` create no thread, take no lock and use no `unsafe`. A system must follow the tasks spec's job rule (never block on another system), and `PrimaryWindow` is `Send + Sync` for that reason. `exitium_app` uses no atomic. `exitium_platform` has exactly one, the `AtomicBool` that coalesces `WakeHandle::wake` calls (native only in effect; the web `wake` is a no-op). The `WakeHandle` also holds winit's `EventLoopProxy`, which is thread-safe by itself.
- The winit event loop owns the main thread on Windows (required by winit on every desktop OS) and the JS event loop on the web. `App` is not `Send`.
- Besides the pool, two other threads can exist in a game process, neither of them ours to schedule. #110's live-control server never touches the world: it queues requests, and its boundary hook drains them at step 1 of the frame (it calls `WakeHandle::wake` to get a frame). On Windows, `gilrs-core`'s WGI backend runs one reader thread that sends device events over a channel (force feedback is off, so it is the only gilrs thread); the platform only drains that channel on the main thread ("Gamepad").
- **Text input (#177) adds no thread.** `arboard` on Windows makes its Win32 calls on the calling thread and starts none, and `Clipboard` is not `Send`: the runner owns it and calls it on the main thread only, between `run_frame` and the next event. The web text bridge is JS closures on the single web thread; its queue is a `thread_local!`, never shared. `TextInputState` and `TextInputControl` are plain resources written in `First` and by the glue on the thread that runs those systems. (A later Linux port of `arboard` would start a clipboard-serving thread on X11; that is the port's review, and it would not touch an engine type.)
- `World` is `Send`, so a future runner on another thread is possible, but nothing in the MVP does it.

### Facade glue (listed here, owned by the facade)

C1 forces these into `crates/exitium/` (a hotspot, one issue at a time). They are not edits to `exitium_app` or `exitium_platform`.

1. **Window to render:** `PreStartup` copies `PrimaryWindow` into render's window resource, and `First` (after `INPUT`) copies `WindowInfo` into it each frame (render D2). The systems take `Option<Res<PrimaryWindow>>` and `Option<Res<WindowInfo>>` and do nothing when they are `None`, so a headless app (no window, no renderer: the MCP end-to-end test) does not panic.
2. **Cursor to world:** `First`, after `INPUT`: use render's camera resolve to fill `CursorWorld` from `InputState::cursor_logical` (logical pixels, as render's `screen_to_world` takes) and the primary camera's view. Like the window hand-off it reads `Option<Res<PrimaryWindow>>` and `Option<Res<..>>` of render's resources, so a headless app (no window, no renderer) skips it instead of panicking, and `DefaultPlugins` adds it only with `PlatformPlugin`.
3. **UI input and viewport:** a `First` system, `after_set(INPUT)` and ordered before the UI plugin's `ui_input` system (which is in `UI_INPUT`), converts `InputState` (frame view) into the UI plugin's `UiInputFrame` **resource** (UI-logical pixels = `cursor_logical / ui_scale`) and syncs `UiViewport` from `WindowInfo`. `ui_input` only reads that resource and stores `UiCapture`; it names no platform type, because C1 forbids a UI to platform edge. `ui-mvp.md` is amended in this PR to say so (U11). With no platform plugin the resource keeps its default (no pointer, nothing pressed), so a headless or UI-only app works. The slot (`UI_INPUT` after `INPUT`, in `First`, before every tick) is this spec's.
4. **The default task pool:** `ThreadingPlugin` (F4), which builds the pool and installs it with `TaskPool::set_default` ("Executors and the thread pool"). It also reports `ResolvedBudget::env_warning`, because the tasks crate prints nothing and the facade is the side that resolves the budget (`exitium_app` has no `exitium_tasks` edge, so it cannot read the budget).
5. **`DefaultPlugins`** adds `ThreadingPlugin` first and `PlatformPlugin` second among the engine's plugins, and re-exports the app, platform and threading API (`ThreadBudget` included) through the facade.

## MCP / editor surface

Reflection is the source of truth (rule 2) and mutation is by command (rule 3). **This spec files no issue in `exitium_mcp` or `exitium_editor`.** It lists the surface that #110 builds the generic tools and panels from (C4), and adds **no new command** to the bus.

**Reflected components.**

| Type | Access | Notes |
|---|---|---|
| `Transform2d` | read, write | Edited through the ECS component-field and insert commands (storage spec). The editor's gizmo writes it. |
| `GlobalTransform2d` | read only (`derived`) | Shown in the inspector, skipped by scene save (open question 3). |

**Reflected resources.**

| Type | Access | Notes |
|---|---|---|
| `Time` | read | The loop rewrites it every frame, so a write would be overwritten. Marked read-only by its docs. |
| `TimeConfig` | read, write | `fixed_hz`, `max_ticks_per_frame`, `max_frame_seconds`, `time_scale`, `paused`, `step_ticks`. The generic `SetResourceField` (#22) writes it ("slow down" is `time_scale`). In an editor build, pause, resume and step go through the `play_*` tools (below), which also own the play snapshot. |
| `SimulationMode` | read, write | `Running` or `Frozen`. Written by the editor's `play_*` tools. A hand write with `ecs_set_resource_field` works and skips the snapshot, so an agent in an editor build uses `play_*`. |
| `GamepadConfig` | read, write | Stick and trigger deadzones and the trigger press threshold. Takes effect at the next `First` (`reprocess_gamepad`). |
| `GamepadSnapshot` | read | The connected pads, their held buttons, and processed sticks and triggers. |
| `FrameStats` | read | Frames, ticks, stalls, dropped time. |
| `CursorWorld` | read | |
| `WindowInfo` | read | Physical and logical size, scale factor, focus. The agent's window info. |
| `WindowConfig` | read, write | Title, cursor visibility, fullscreen apply live. `size`, `resizable`, `canvas_id` and `gamepad` apply only at creation. |
| `InputSnapshot` | read | What is pressed now and where the cursor is. |
| `TextInputControl` (#177) | read | Whether text entry is on, the IME area in logical px, whether a keyboard is asked for, and the **pending clipboard write** (`clipboard_write`). Written each frame by the facade glue, so a write by an agent is overwritten. A headless app has no runner to take the pending write, so after a Copy an agent reads the copied text here. |

**Reflected events** (sent through the generic `SendEvent` command, #22; each is registered with `add_reflected_event`):

| Event | Use |
|---|---|
| `InjectedInput` | **Input injection.** An agent sends `InjectedInput(Key { key: Space, pressed: true })`, then the release, or `CursorMoved` and `MouseButton`, or a virtual pad (`GamepadConnected`, `GamepadButton`, `GamepadAxis`). It reaches `InputState::apply` or `GamepadState::apply` in `First`, `INPUT`, the same as real input, so a game cannot tell the difference, and the edge rules above apply. It carries an `InputEvent` only; window events (`Resized`, `Focused`, `CloseRequested`) are not injectable. **Text (#177):** the same event types the keyboard produces, in the order sent: type `héllo` with `Text { text: "héllo" }`; press Backspace with `Key { key: Backspace, pressed: true }` then the release (or `KeyRepeat { key: Backspace }` for a repeat); Ctrl+A is `Key { ControlLeft, true }`, `Key { KeyA, true }` and the two releases; compose with `ImePreedit { text: "にほ", cursor: Some((0, 6)) }` then `ImeCommit { text: "日本" }` (or an empty `ImePreedit` to cancel); paste with `Paste { text }` (no clipboard is read, so a headless test needs none). `Key` produces no text and `Text` produces no key edge, so a test says which it means. Text longer than 4,096 bytes is cut, control characters in `Text` are dropped, and a bad `cursor` becomes `None` ("Text input, IME and clipboard"). On a real keyboard Space gives a `Key` and a `Text { text: " " }`, while Enter and Tab give only a `Key`; an injection sends what it means. This is the whole of the `input_inject` preset (see "Tool names"): the call is `ecs_send_event`. |
| `AppExit` | Graceful quit. |

**Tool names** (amended, #139; the `<domain>_<verb>` convention of the ECS spec). The generic tools already cover everything above (`ecs_get_resource`, `ecs_set_resource_field`, `ecs_send_event`), and **no preset is built**. The first draft of this spec proposed four presets (`app_pause`, `app_resume`, `app_step`, `input_inject`); `editor-mcp-mvp.md` (D9, AM2 and AM3) supersedes them:

| Draft preset | Replaced by | Why |
|---|---|---|
| `app_pause`, `app_resume`, `app_step` | the editor's `play_start`, `play_pause`, `play_resume`, `play_step`, `play_advance` and `play_stop` | They write `TimeConfig.paused` and `step_ticks` and `SimulationMode`, and they **also own the play snapshot** (scene text, opted-in resources, the live entity set) that `play_stop` restores. A bare field write skips the snapshot, so a preset that only wrote the fields would be a trap. |
| `input_inject` | `ecs_send_event` of `exitium_platform::InjectedInput` | The generic event tool already sends any reflected event, and `InjectedInput` is one. A preset would add a name and no behavior. |

Without the editor (a headless game) the generic tools are the surface: write `TimeConfig` with `ecs_set_resource_field`, send `InjectedInput` with `ecs_send_event`. A tool that "advances N frames and returns" in a **windowed** live game is `play_advance` (a `Wait` on `Time::tick_count`, `editor-mcp-mvp.md`). **`play_advance` works in the headless host too**: a headless app with the live-control plugin (the editor spec's end-to-end test, XT1) runs the same `Wait`, and each frame of the headless runner is one tick, so the reply comes after that many frames. A bare headless `App` with no live-control plugin calls `App::run_frames` directly.

**Editor surface** (amended, #139). The editor builds on these pieces and no others:
- It **reads `PrimaryWindow` and `WindowInfo`** (the egui screen size, the scale factor, focus) and gets a `WakeHandle` from `PrimaryWindow` in `Startup` for its server thread. It creates egui-winit's `State` from `PlatformWindow::as_winit`.
- It **installs its hook through `PlatformPlugin::with_raw_event_hook`**, which gives egui every `WindowEvent` first (above). #110 owns the egui side; the platform provides the hook and the wake handle.
- Its toolbar (play, pause, step, stop, speed) is the `play_*` tools and `TimeConfig.time_scale`; `play_*` set `SimulationMode` (`Frozen` in Edit, `Running` in Play) and `TimeConfig.paused`.
- The transform gizmo writes `Transform2d`; an input and window panel reads `InputSnapshot`, `GamepadSnapshot`, `WindowInfo` and `TextInputControl`.
- **IME in the editor (#177).** The hook may consume `Ime::Preedit` with text and `Ime::Commit` while an egui text field has focus, and it never keeps an IME event that ends a composition from the game ("Text input, IME and clipboard", "The editor hook and IME events"). The platform calls `set_ime_allowed` only when `TextInputControl::enabled` changes, so egui-winit's own calls are not undone. How the editor decides whether egui or the game view owns the keyboard is #110's (open question 19).

## Performance

Min-spec is 4 cores and 8 GB (CLAUDE.md). Benchmarks live in `crates/exitium_app/benches/frame.rs` and `crates/exitium_platform/benches/input.rs` under the 5% gate (`cargo xtask bench-ci`). **As in the ECS specs, ratios against baselines are binding and the absolute figures are provisional ceilings**, re-baselined by the `perf` agent from the first benchmark PR. Single thread, release, `lto = "thin"`.

| Metric | Budget |
|---|---|
| Frame driver overhead, all schedules empty, 1 tick (8 schedule runs, time update, two `update_events`) | <= 10 us |
| One schedule run, empty (remove, sync node, reinsert) | <= 1 us |
| Time update and `FixedClock::advance`, per frame | <= 150 ns |
| Extra tick in a catch-up frame (3 empty schedules and `update_events(Fixed)`) | <= 3 us |
| `propagate_transforms`, flat roots, per entity (compare, write only if different) | <= 6 ns; 2,000 sprites <= 12 us; 20,000 <= 120 us |
| `propagate_transforms`, hierarchy node (depth 3, per node) | <= 40 ns; 5,000 nodes <= 200 us |
| `ensure_global_transforms`, nothing to add | <= 0.5 us (archetype-level, no row scan) |
| `ButtonInput::pressed` / `just_pressed` | <= 3 ns |
| `InputState::apply` (one event) | <= 20 ns, no allocation |
| `end_frame` / `end_tick` | <= 15 ns each |
| `InputState::snapshot` with 10 keys down | <= 200 ns, no allocation after warm-up |
| winit to `PlatformEvent` translation, per event | <= 100 ns, no allocation (a keypress that carries text builds one `String`: the text row below) |
| `InputState` size | <= 512 bytes, no heap |
| `GamepadState::apply` (one event; a stick event recomputes one pair with a square root) | <= 30 ns, no allocation |
| `GamepadState` `end_frame` / `end_tick` (4 pads) | <= 60 ns each |
| `GamepadState::snapshot`, one pad with 4 buttons down | <= 300 ns, no allocation after warm-up |
| `GamepadState` size | <= 1 KiB, no heap |
| gilrs value to `InputEvent` translation, per event | <= 50 ns, no allocation |
| `GamepadPoller::poll`, nothing pending (not CI-gated, recorded by the gamepad example) | <= 5 us native; on the web <= 100 us per `getGamepads()` call, one call on an idle frame and two on a frame with events (a drain, see "Gamepad") |
| Gamepad event to `GamepadState`, latency | the same frame: polled before `frame`, applied in `First` |
| **Text input (#177).** `InputState::apply` and `GamepadState::apply` of a text variant (an ignored arm) | within the budgets of their own rows above |
| `TextInputState::apply`, a `Key` press or `KeyRepeat` (an entry with no heap data, modifiers read from the key bitset) | <= 30 ns, no allocation after warm-up |
| `TextInputState::apply`, a `Text` of 8 bytes (one `String`) | <= 150 ns including the allocation (typing rate, so exempt from the no-allocation rows) |
| `TextInputState::end_frame`: empty, and with 256 pending events | <= 10 ns, and <= 15 us |
| One frame of 256 `Text` events through `apply` (the flood cap) | <= 50 us |
| `TextInputState` size | <= 64 bytes, heap only for pending events |
| Key translation with text, per event | <= 250 ns (one `String`); a key with no text stays at the row above |
| `apply_text_requests`, nothing changed | <= 30 ns, no window and no clipboard call |
| `Clipboard::set_text` and `get_text` on Windows (an OS call) | not CI-gated, recorded by the text example; <= 5 ms each |
| Web bridge, a keystroke from the DOM event to `First` | the same frame (queued, then drained before `frame`); recorded by the text example, not gated |
| `Frozen` frame, all schedules empty (`First`, `PostUpdate`, `Extract`, `Last`: 4 schedule runs, time update) | <= 6 us |
| Frame driver overhead with `Update` and `PostUpdate` set to `Parallel` on a one-thread (inline) pool, all schedules empty | within 5% of the `SingleThreaded` row above (the executor choice costs nothing when no worker exists) |
| `exitium_app::frame` span and `mark_frame` with the `profiling` feature off | no measurable change to the frame-driver rows (the span expands to nothing) |
| `WakeHandle::wake` while a wake is already pending (one atomic swap) | <= 50 ns |
| app and platform share of the Stage 2 sample frame (2,000 sprites) | <= 0.5% of 16.6 ms (83 us) |
| Window created to first `frame` call (not CI-gated, recorded by the examples) | <= 150 ms native, <= 100 ms on the web after the wasm has loaded |

**Complexity.** The loop is O(ticks) plus the systems. Propagation is O(roots + hierarchy nodes) per frame. Input is O(1) per event and per query. The driver keeps no per-frame `Vec`; `FrameReport` is `Copy`, and the transform stack is a reused `Local`. The no-allocation claims are reviewed until the counting allocator of the profiler spec (#64, a designated `unsafe` module with Miri tests; restored by `mvp-roadmap.md`) lands. Then the `apply`, `snapshot` and translation rows gain a counting assertion in the same benchmark files.

## Test plan

- **Time and loop (headless, `exitium_app`).** 60 Hz with frames of 6.9 ms (144 Hz) run 0 or 1 ticks (never 2: a frame is shorter than the 16.7 ms step) and, with frames of 33 ms (30 Hz), 1 or 2 ticks, and `fixed_alpha` stays in `[0, 1)` in both; a 2 s frame is clamped by `max_frame_seconds` and by the tick cap, and `dropped_seconds` and `stalled_frames` report it; NaN and negative `frame_seconds` act as 0; `time_scale` 0.5 and 2.0; `paused` runs no ticks and zero `delta` while `Update` still runs; `step_ticks` runs exactly that many and resets; **`SimulationMode::Frozen`** (a recording test over all four combinations of the mode table): `FixedFirst`, `FixedUpdate`, `FixedLast` and `Update` do not run, `First`, `PostUpdate`, `Extract` and `Last` run once each; `elapsed`, `tick_count`, `step_ticks`, `fixed_alpha` and the clock remainder are unchanged and `frozen_frames` counts; a `Transform2d` written by a boundary hook is propagated and seen in `Extract` the same frame; `Startup` runs once on a first frame that is already Frozen; a hook that sets the mode takes effect in the same frame; unfreezing after a long real-time gap runs no catch-up burst; `Frozen` plus `step_ticks` runs no tick and keeps the step; the type reflects, round-trips and has its pinned name; `run_frames` honors the mode; a hostile `TimeConfig` (zero, NaN, huge) is clamped, counted, and never panics; changing `fixed_hz` mid-run rebuilds the clock; `tick_count` inside a tick includes it.
- **Schedule order.** A recording test registers a system in every schedule and asserts the exact order for 0, 1 and 3 ticks, `Startup` once, `PreStartup` before `Startup`, and `UI_INPUT` after `INPUT` and before the first `FixedFirst`; `EXTRACT` before `RENDER`; a `PostUpdate` system `before_set(PROPAGATE)` is seen by the propagation of the same frame; `Commands` from `FixedUpdate` are applied before `FixedLast`.
- **Threads and repeatability (A1 and F4).** A recording test over the executor choice: `Update` and `PostUpdate` report `Parallel`, the other eight `SingleThreaded`. On a pinned four-thread pool two disjoint `Update` systems run on two threads, and every `FixedUpdate` system runs only on the calling thread, in plan order. **Determinism test (F4):** a `FixedUpdate` system with `par_iter_mut` and an order-dependent floating-point body is bit-identical over 20 runs with `ThreadBudget::single()`; the same system with an order-independent body (disjoint writes, fixed batching, partials combined in chunk order) matches the single-thread result on a four-thread default pool. The order-dependent body on four threads is not asserted to differ. `Schedule::set_task_pool` on `FixedUpdate` is shown not to pin the nested call (the documented limit of "Executors and the thread pool").
- **Events.** An event sent in `FixedUpdate` with the `Fixed` clock is read once by a `FixedUpdate` reader; a `Frame`-clock event sent in `Update` is read in the next `First` and in a `FixedUpdate` of the next frame when a tick runs; `AppExit` ends `run_frame` with the frame completed, including `Last`.
- **Plugins.** Registration order; a duplicate unique plugin panics with its name; `is_unique == false` allows two; `PluginGroupBuilder::set`, `disable`; a plugin inserting resources in `build` is visible to a game `Startup` system.
- **`App` API.** `build()` reports a cycle and an access conflict before any frame; `add_systems` with a function, a tuple and `chain`; `run_frames` returns the last report; the headless runner exits on `AppExit`; boundary hooks run first, in order, before `Startup` on the first frame and outside any schedule (a hook may call `world.run_schedule` on a label of its own without `AlreadyRunning`).
- **Transforms.** Identity and composition (scale, rotation, translation order); shear from non-uniform parent scale; a three-level tree; reparent through the #49 helper and detach through `remove_child` both update, and a stale `Children` entry (a child listed by a former parent) is ignored and does not make `Changed<GlobalTransform2d>` fire every frame; direct write to a child; a root with no `GlobalTransform2d` gets one in the same frame; a grouping entity with `Children` and no `Transform2d` gets an identity transform, and its transformed children propagate through it; a despawned child in `Children` is skipped; a dangling `Parent` keeps its last global; `Changed<GlobalTransform2d>` is false after a no-op `Transform2d` write and true after a real change; reflect round trip of both types, the pinned type names, and a `DynamicStruct` with `scale` missing rebuilt through `FromReflect` gets `Vec2::ONE` (scene loading itself is #111's).
- **Input (Stage 1, no window).** Press, release, repeat press ignored; edge rules in both views (a press on a frame with no tick is visible to the next tick once; a press and release inside one interval gives both edges and `pressed` false; two ticks in a frame give the edge to the first only); `end_frame` and `end_tick` clear only their own set; `release_all` emits edges; cursor physical to logical with scale 1.0, 1.5 and 2.0; scroll accumulation and the pixel-to-line constant; `unmapped` counts an unknown key; a property test applies random event sequences and checks that `pressed` equals the last event per button.
- **Translation.** Every `KeyCode` against winit's by name; mouse buttons; both `MouseScrollDelta` forms; fractional physical positions.
- **Gamepad (Stage 1, no device).** Connect, disconnect and reconnect: a held button gives one release edge on disconnect; an event for an unconnected slot or an out-of-range `GamepadId` is dropped and counted in `ignored`; edge rules in both views for pad buttons (the keyboard table, repeated for a pad); the stick deadzone table (inside the deadzone is `(0, 0)`, at `stick_outer` is length 1, past it clamps, the direction is kept on a diagonal, the result never exceeds length 1); trigger deadzone and scale, and the digital trigger button with its hysteresis (a value oscillating around the threshold gives one press and one release; a `trigger_press` of 0.05, 0.08 and 0.1 each releases when the trigger returns to 0, and a button never stays down at rest); a non-finite axis is ignored and an out-of-range one is clamped; `reprocess` after a config change; a property test (random event sequences: `pressed` equals the last event per button, stick length at most 1); a table test of every gilrs `Button` and `Axis` variant through the translation functions; the poller's slot table with fake gilrs ids (lowest free slot, a disconnect frees the slot at once, a returning pad takes the lowest free slot, a fifth pad is ignored until a slot frees); a consumed-cursor sequence into `InputState` (`CursorLeft` makes the position `None`, the next `CursorMoved` sets it with no `cursor_delta`).
- **Text input state (Stage 1, no window; #177).** `Key` press and `KeyRepeat` entries carry the modifiers read from the key bitset, a release pushes nothing, and Shift, Control, Alt, Super and Caps Lock are never recorded; `Text` drops `"\r"`, `"\u{8}"`, `"\u{7f}"` and `"\u{1b}"`, drops a text that is empty after the filter, is dropped with Ctrl or Super held and not Alt, and types with Ctrl and Alt both held (AltGr); `ImeCommit` and `Paste` keep a newline; a string over 4,096 bytes is cut on a `char` boundary (a test with 3-byte characters, so a cut at exactly 4,096 would split one); an `ImePreedit` cursor table (valid, `start > end`, past the end, inside a multi-byte character: the last three become `None`); an empty `ImePreedit` pushes only while one is live, an `ImeCommit` clears the live state (a lone web `ImeCommit` followed by `focus_lost` pushes nothing), a composition-ending event is kept at the 256-event cap while an ordinary one is dropped, and `focus_lost` pushes one empty `ImePreedit` when a composition is live and nothing otherwise; the 257th event of a frame is dropped and counted; order is kept across `Key`, `Commit`, `Preedit` and `Paste`; `end_frame` clears the events and keeps the capacity; `InputState::apply` and `GamepadState::apply` leave their state and counters unchanged for every text variant; a property test (random event sequences) checks order, the two caps and that no stored string exceeds `MAX_TEXT_BYTES`.
- **Text translation (no window).** `translate_key` table: a press with text gives `Key` then `Text`; a repeat gives `KeyRepeat` then `Text`; a release gives `Key` only; a press whose text is only control characters gives no `Text`; **a key outside the `KeyCode` list that produced text gives `Text` and no `Key`** (typing must work on every key). `translate_ime` over every `Ime` variant, with the byte range cast to `u32` and an oversized range becoming `None`.
- **Text requests (fake window and in-memory clipboard).** `apply_text_requests`: a change of `enabled` makes one `set_text_entry` call and the next frames make none; an area is sent only while `enabled`, again when `enabled` turns on, and a `None` area sends nothing; a pending clipboard write is taken once and lands in the clipboard; a paste request with text in the clipboard sends one `Paste` event, with an empty clipboard none, and the clipboard is **never read while `enabled` is false**, including a request set in a frame whose glue then cleared `enabled` and a direct `request_paste()` with `enabled == false`, and that request is gone afterwards (a counting backend); `set_clipboard_text` cuts at `MAX_CLIPBOARD_BYTES` on a `char` boundary; a backend constructor that fails (a fake that returns `Err`) gives a working in-memory `Clipboard` and one `take_error` message. The paste chord table: Ctrl+V and Ctrl+Shift+V request a paste, Shift+Insert does, Ctrl+Alt+V (AltGr) and V alone do not, each with `enabled` on and off.
- **Raw event and wake (fake driver, no window).** The consumption rules are tested on engine-owned types, because winit's `KeyEvent` and `ScaleFactorChanged` cannot be built: **(a)** `translate_after_hook` over the whole `kind x consumed x cursor_known` table (a consumed `KeyPress`, `MousePress`, `Wheel` and `ImeInput` give `No`; a consumed `CursorMoved` gives `AsCursorLeft` once and `No` after; every release, `CursorLeft`, `ImeClear`, `Resized`, `ScaleFactorChanged`, `Focused`, `CloseRequested`, `Occluded` and `Other` give `Yes` whatever `consumed` says); **(b)** `classify` against every winit value a test can construct (`Ime::Preedit` with and without text, `Commit`, `Disabled` and `Enabled` among them), with the `KeyboardInput` and `ScaleFactorChanged` arms checked by review; **(c)** PL4a's fake driver, fed `WindowEventKind` values (so it covers the two arms of (b) that no test can construct), checks the `Translate` result against (a); PL4b's extension of it (with the `WindowHandler` and `Flow` calls) checks the resulting `PlatformEvent`s; AM2's extension also records that `raw_event` is called once per event, first, for every kind (focus, IME, modifiers, scale, occlusion, resize, close, redraw). The hook compiles with the exact signature of `with_raw_event_hook`; `WakeHandle: Clone + Send + Sync + 'static` (compile assertion, also for wasm32); a burst of `wake()` calls sends one event (the flag logic is tested against a fake sender); the driver's `user_event` runs a frame directly when the window is minimized or occluded and requests a redraw otherwise (the fake window reports both); the web `wake` is a no-op.
- **Window and loop (manual, recorded in each PR).** The example on Windows (125% and 100% scale, drag a window across monitors if available, resize, minimize, restore, alt-tab with a key held) and in Chrome (canvas by id, created canvas, browser zoom, window resize, hidden tab and return, the panic hook on a forced panic).
- **Gamepad (manual, recorded in the GP2b PR).** The gamepad example on Windows with an Xbox-layout pad (connect, hot-unplug and replug (the pad takes the lowest free slot, its old one when no other pad moved), both sticks at the centre, the edge and a diagonal, both triggers, every button, alt-tab with a button held) and in Chrome at `localhost` (the pad appears after a button press; stick up reads positive on both targets, which GP2b asserts; Process Explorer on Windows shows no force-feedback thread, only gilrs's one reader thread). The PR body names any non-Xbox pad tried and what it did. A `compile`-only assertion that `PlatformWindow` is `Send + Sync`, built for wasm32.
- **Text input plugin (Stage 2, headless; #177).** Injected text drives `TextInputState` through `First`: a typing script (`Text`, a Backspace press and release, `Text`) is read in order by a system in `UI_INPUT` and by an `Update` system in the same frame; a composition script (`ImePreedit` twice, then `ImeCommit`) and a cancelled one (`ImePreedit`, then an empty `ImePreedit`) arrive as `Preedit`, `Preedit`, `Commit` and `Preedit`, `Preedit(empty)`; `Paste` and `KeyRepeat` arrive; the events are gone after `Last`, **also on a `Frozen` frame**; `Focused(false)` ends a live composition; the paste chord in injected `Key` events sets the paste request only while `enabled`; `TextInputControl` and `ImeArea` reflect and round-trip with their pinned names, and so do the five new variants through `InputEvent`'s existing pin (`exitium_platform::InputEvent`), and a generic tool can read the control and send each variant through `InjectedInput`; `set_clipboard_text` is readable from `TextInputControl::clipboard_write` in a headless app. With no runner, nothing reads a clipboard or a window.
- **Plugin (Stage 2, headless where possible).** Injected gamepad events (a virtual pad connected, a button pressed, a stick pushed) drive `GamepadState` through `First` in a `FixedUpdate` system and an `Update` system, with the edge rules of both views; `Focused(false)` releases pad buttons too; a changed `GamepadConfig` is reprocessed the same frame; `GamepadSnapshot` refreshes only when dirty; `with_raw_event_hook` reaches the runner's `raw_event` and the runner returns false when no hook is set. Injected `InjectedInput` events drive `InputState` through `First` (a non-finite cursor and an oversized scroll are ignored or clamped, and a `Resized` cannot be sent through reflection); `Focused(false)` releases keys; `CloseRequested` sends `AppExit` when `exit_on_close`; a changed `WindowConfig` is applied only for the live fields; the runner's `WindowHandler` is tested with a fake window (the handler logic is separate from the winit loop).
- **Text input (manual, recorded in the TX7 PR).** Windows with Microsoft IME in Japanese: compose, see the candidate window at the caret, commit, cancel with Escape, switch window mid-composition (the composition ends, no key stays down); a layout with AltGr (Polish or German) types an AltGr character; US-International dead keys (`'` then `e` gives `é`); a held Backspace and a held arrow repeat at the OS rate; copy in the example and paste in another program and the reverse; a 100,000-character clipboard pastes as 4,096 bytes. Chrome at `localhost`: composition and candidate window position, paste, copy, a click on the canvas while typing (typing continues), alt-tab while typing (keys released, composition ended), a key held across the hand-over, and Copy on a page served over plain `http://` on a non-local host (one console error, the write is lost, and nothing else breaks). The PR body names the IME and the browser versions tried.
- **wasm32 and Linux.** `cargo build --target wasm32-unknown-unknown` for both crates (and `--examples` for the platform, proposed in the wiring). Neither crate is in `NATIVE_ONLY`. The platform crate also builds and tests on the Linux CI image with no `libudev`, because `gilrs` is target-gated and the gamepad backend is a stub there.
- **Benchmarks.** Every row of the Performance table, each against a hand-written baseline (a bare loop over the same data).

## Open questions

1. **`Time` duplicates the core `Time`.** Core is frozen, cannot derive `Resource` or `Reflect`, and has no alpha. The app's `Time` has the same four fields plus three. When core may change (a later chore), core's `Time` can gain `fixed_alpha` and the app's resource can wrap it. Until then there are two types of the same name in different crates; the facade exports only the app's.
2. **Full propagation versus changed-only.** This spec visits every root and hierarchy node each frame (value compare) so that detaching a child is always correct without a hook. If a game has tens of thousands of parented entities, the optimization is the changed-only pass with a `Changed<Parent>` check and a removal-aware helper in #49. Confirm the budgets are acceptable for the MVP.
3. **Skipping derived components on save.** This spec marks `GlobalTransform2d` with `custom(derived = true)` and expects the scene spec (#111) to skip such components. If #111 chooses another rule (a list, or not registering `ReflectComponent`), only the attribute on `GlobalTransform2d` changes. `custom` on a type must be allowed by the reflect derive (reflect-model lists `custom` among the attributes, without saying where); if not, #111 owns the marker.
4. **Two winit types are public.** `WindowHandler::raw_event` (and `PlatformPlugin::with_raw_event_hook`, which takes the same `&WindowEvent`) exposes `winit::event::WindowEvent` and `PlatformWindow::as_winit` exposes `winit::window::Window`, both for the editor's egui-winit. Settled by #139: egui-winit needs every winit event and the window (IME and modifier events are not in `PlatformEvent`), so both stay. They are the only two, and the editor spec's X2 relies on them.
5. **Windows modal resize loop.** Frames stall while the title bar is held. A fix needs a timer-driven redraw during the modal loop (winit has no portable hook for it). Accepted for the MVP: the game stays correct, because the next frame's `Time::delta` is clamped.
6. **Interpolation of non-physics movers** (render open question 3). Not in the MVP. The additive path is an opt-in `PreviousTransform2d` (saved in `FixedFirst`) and a `PostUpdate` blend into `GlobalTransform2d` by `Time::fixed_alpha`. It touches no signature in this spec.
7. **`Plugins` for tuples and groups** is a small marker-trait trick (as `IntoSystem`). If a basic-level reviewer finds it too clever, the alternative is `add_plugin` and `add_plugin_group` as two methods. Same behavior.
8. **A real-time headless runner** (the dedicated server) needs a native sleep. It belongs to the server runtime of `net-server.md` (SP16), which is in the roadmap. The `run_frame(seconds)` entry point already accepts any measured time, so that runner is a loop around it and needs no change here.
9. **Defaults for `max_ticks_per_frame` (8) and `max_frame_seconds` (0.25).** They are the author's. Lower values drop simulation time sooner on a slow machine; higher values risk longer stalls. The owner may tune them with the sample's p99 frame budget.
10. **ECS items to confirm.** `ScheduleLabel::new` and `SystemSet::new` must be `const fn` (the sets here are `const`s). `register_reflected_event::<E>` takes the clock (#22 item 13 lists it without one). `Children` exposes its slice (`as_slice` or `Deref`) and `Parent` its entity (`get`) (#49).
11. **Gamepad: non-Xbox pads and the web read cost.** gilrs normalizes stick Y to up-positive on both backends, so the engine passes it through, and GP2b asserts it on both targets. Pads that do not use the standard layout (some generic HID pads, a web pad whose browser mapping is empty) may report buttons the translator drops; the example run records which pads were tried. A per-device remap table is additive and not specified here. The web backend's second `getGamepads()` call on a frame with events cannot be removed without a change inside `gilrs-core` ("Gamepad", web behavior); GP2b records its cost in Chrome, and the owner may then choose to poll every other frame.
12. **Gamepad on Linux and macOS.** `gilrs` needs `libudev` on Linux and IOKit on macOS, and neither is a tested target, so the backend is a stub there. The Linux and macOS ports enable it by widening the target `cfg` in the manifest and installing `libudev-dev` on the CI image; no API changes.
13. **`Update` systems that should run while authoring.** Frozen skips all of `Update`, including a game camera that follows a target, so in Edit mode that camera does not move on its own. The editor's scene view is its own camera (`SceneView`), so this is intended. If a game has a frame-rate system that must run in Edit mode, it moves to `PostUpdate`; a finer split (a second schedule that ignores Frozen) is additive. **Engine glue is not in this category:** it must never be in `Update` at all ("`SimulationMode`", the rule and the table of systems that move).
14. **Who moves the glue systems.** The rule that engine glue runs in `First` or `PostUpdate` is stated here, and the systems it moves are owned by the SP4 (#140, assets, scene and audio; PR #166 already does it) and SP6 (#142, UI) amendments, which also choose the exact schedule and set. If either amendment keeps a system in `Update`, the editor's Edit mode shows stale textures or a scene that never loads; the table in "`SimulationMode`" and the cross-spec rows are the checklist for their reviewers.
15. **Parallel `PostUpdate`.** `PostUpdate` runs `Parallel`, so two independent `PostUpdate` systems (physics interpolation and the facade's glue, for instance) may run in either order. Where order matters the systems already declare it (`before_set(PROPAGATE)`), and the transform propagation is itself an ordered chain. If the sample game finds a `PostUpdate` ordering bug, the remedy is an explicit edge, or `SingleThreaded` for that one schedule (a one-line change in `App::new`); the owner confirms the choice after the first parallel sample run.

16. **Web text bridge: the focus hand-over and browser variance (owner to confirm the fallback).** winit 0.30's web backend has no IME support (`set_ime_allowed` and `set_ime_cursor_area` are empty in `winit-0.30.13/src/platform_impl/web/window.rs`, and it sends no `Ime` events), so the web needs the hidden-element bridge of "Text input, IME and clipboard". It is the least certain part of #177: browsers differ in the order of `compositionend` and `input`, and moving focus between the canvas and the element interacts with winit's own focus handling. TX7's run in Chrome is the proof. **Fallback if it proves unreliable:** drop the bridge and take web text from winit's `KeyEvent::text` alone. Latin text, dead keys and accents then work, IME composition does not, and paste falls back on `navigator.clipboard.readText()` behind the browser's permission prompt (the one place a read is allowed). The events and the API do not change, only `web/text.rs` and one sentence here. The owner decides, after TX7, whether web IME (Japanese, Chinese, Korean input in the browser build) is a requirement or Latin-only text on the web is acceptable for the MVP.
17. **A rejected clipboard write on the web is lost.** `writeText` needs a secure context and a focused page, and `Clipboard::set_text` does not await the promise, so a rejection shows only in the console and the text never reaches the clipboard. There is no in-process fallback because a web paste delivers the browser's clipboard (the DOM `paste` event), not ours. A game served from `localhost` or HTTPS (itch.io is HTTPS) is unaffected. Accepted for the MVP.
18. **The native clipboard crate (`arboard` 3.7.0).** It is a high-risk dependency (licensing and a new FFI-heavy tree), so intake 1 runs `cargo deny check` and records the `Cargo.lock` diff ("Intake wiring"). Its Windows tree is `clipboard-win` (BSL-1.0, already on `deny.toml`'s allow list), `windows-sys` (a range of versions; `multiple-versions` is `warn`) and `log`. **Fallback:** `clipboard-win` directly, Windows only, the same `Clipboard` API. The Linux and macOS ports would then add their own crate. No type of the engine changes either way.
19. **Who owns the keyboard in the editor.** Both egui (its own text fields) and the game's UI (a field in the game view, in Play mode) can want text and IME at once. This spec supplies the pieces: the hook can consume key and IME events, an IME event that ends a composition always reaches the game, and the platform calls `set_ime_allowed` only on a change of its own request. The rule that decides which side has the keyboard (for instance, the game view owns it only while it has pointer focus and `UiCapture::text_input` is true) is #110's (ED8), and `editor-mcp-mvp.md` should say so when SP8 (#149) patches it.
20. **The Steam overlay keyboard (SP15).** `keyboard_visible` is data, and `exitium_steam` is its only consumer. Steam's floating keyboard sends its text as key input to the window, which this crate already turns into `Text`. If SP15 finds that Steam instead reports one final string when the keyboard is dismissed, that spec injects it as `ImeCommit` (a text that replaces the preedit and inserts at the caret) and not through a new platform path. The decision is SP15's, and no edit to this crate is expected.

## Implementation issues

After this spec merges the architect files these into the Jam MVP milestone with the `file-issue` skill. The labels `PL1` to `PL4a`, `PL4b`, `PL5`, `GP1a`, `GP1b`, `GP2a`, `GP2b` (Stage 1 gamepad), `A1` to `A4`, `PP1`, `PP2`, `GP3` (Stage 2 gamepad), `F1` to `F4` and `TX1` to `TX7` (text input, #177) are placeholders, replaced by issue numbers when filed. `AM2` and `AM3` are the two code halves of the editor spec's amendments, filed in Stage 3's pre-editor lane (see the end of this section). `intake-1` and `intake-2` are the intake PRs of the roadmap. Each issue edits one crate (or, for `F*`, only the facade hotspot), has about 600 changed lines or fewer (the estimate is next to it), a full labelled footprint and acceptance criteria. No issue is filed in `exitium_mcp` or `exitium_editor` (ruling b).

**Dependency rules.** Every Stage 1 issue is `Blocked by intake-1`. Every Stage 2 issue is `Blocked by intake-2` (rule d, C6). `exitium_platform` issues share a crate, so the factory runs one at a time and the list is in dependency order; the same holds for `exitium_app`. The two chains are independent of each other until the plugin issues. The `exitium_ecs` issues named below are the numbered items of `ecs-scheduler.md`.

**Common acceptance criteria:** `cargo xtask ci all` passes; new behavior has tests; each hot-path change ships its benchmark with the numbers in the PR body; every module has `//!` docs; no `unsafe`; no winit type is public except `WindowHandler::raw_event` (with `with_raw_event_hook`) and `PlatformWindow::as_winit`, and no gilrs type is public; the crate builds for `wasm32-unknown-unknown` and on the Linux CI image (gamepad stub, no `libudev`).

**Stage 1: `exitium_platform` (depends on `exitium_core`, `winit` and `web-time`).**

**PL1. `feat(platform): KeyCode, MouseButton and ButtonInput`** (about 450 lines)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `input/key.rs`, `input/button.rs`, and the crate `CLAUDE.md` (module map, the two-public-winit-types rule, the one-path-for-input rule). The benchmark and its `[[bench]]` stanza are in PL2, to keep this issue under the size limit.
- Acceptance:
  - [ ] `KeyCode` has the variants listed, with `name()` and `from_name()` on the W3C strings and a dense index; every variant round-trips by name; `K::COUNT <= 256` is asserted at compile time.
  - [ ] `ButtonInput` implements the two edge sets and the `EdgeView` rules exactly as specified, including repeat ignore, `release_all` and the per-view clears; the table and property tests of the Test plan.
- Blocked by: intake-1.

**PL2. `feat(platform): InputEvent, InjectedInput, InputState and input benchmarks`** (about 550 lines)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `input/event.rs`, `input/state.rs`, `benches/input.rs` (the `[[bench]]` stanza is added here and does not change `Cargo.lock`): `InputEvent`, `PlatformEvent`, `InjectedInput`, `apply` (ignoring non-finite cursor and scroll values and clamping one scroll to 1,000 lines), cursor physical and logical, scroll, `cursor_delta`, `unmapped`, `snapshot` into a reused `InputSnapshot`, the scale factor.
- Acceptance:
  - [ ] Every `InputEvent` variant applies as specified; the cursor converts for scales 1.0, 1.5 and 2.0; `Scroll` accumulates and `end_frame` clears it.
  - [ ] The property test (random sequences, `pressed` equals the last event per button) passes; NaN and infinite cursor and scroll values leave the state unchanged, and an oversized scroll is clamped.
  - [ ] The benchmark covers `pressed`, `just_pressed`, `press`, the clears, `apply` and `snapshot`, within the budgets; `apply` and `snapshot` are allocation-free after warm-up (reviewed).
- Blocked by: intake-1, PL1.

**PL3. `feat(platform): window config, info, PlatformWindow and winit translation`** (about 500 lines)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `window/mod.rs`, `window/handle.rs`, `window/translate.rs`: `WindowConfig`, `WindowInfo`, `PlatformWindow` with the two raw handle impls and `as_winit`, the pure translation functions.
- Acceptance:
  - [ ] Every `KeyCode` is produced from winit's `KeyCode` by a table test, with the reverse by name; unknown keys return `None`.
  - [ ] Both `MouseScrollDelta` forms, all mouse buttons and fractional positions translate.
  - [ ] `PlatformWindow: HasWindowHandle + HasDisplayHandle + Clone + Send + Sync + 'static` is asserted at compile time and the assertion builds for `wasm32-unknown-unknown` (the Send and Sync assumption on the web is checked here, not assumed).
  - [ ] `WindowInfo::logical_size` and `is_minimized` have tests, including zero size.
- Blocked by: intake-1, PL2.

**PL4a. `feat(platform): event routing and the raw_event consumption table`** (about 300 lines; separate from PL4b because the router, its table test and the fake driver would push the loop issue past 600 lines)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `window/route.rs`: `WindowEventKind`, `classify`, `translate_after_hook` and the whole consumption table (a consumed keyboard press, mouse press or wheel is not translated; a consumed cursor move becomes one `CursorLeft`; a release and `CursorLeft` always are; the other events are unaffected by the return value), with the table test and a minimal fake driver (`#[cfg(test)] pub(crate)`) that feeds `WindowEventKind` values to `translate_after_hook`, keeps `cursor_known`, and checks `classify`'s output for the winit values a test can build; it stops at the routing result and names no `WindowHandler` or `Flow`. PL4b extends it with those calls.
- Acceptance:
  - [ ] `translate_after_hook` is tested over the whole `kind x consumed x cursor_known` table, and `classify` against every winit value a test can construct (its `KeyboardInput` and `ScaleFactorChanged` arms cannot be built and are reviewed; the fake driver covers them with `WindowEventKind` values).
  - [ ] The module docs state the consumption rules and the `cursor_known` bookkeeping.
- Blocked by: intake-1, PL3.

**PL4b. `feat(platform): event loop, frame timing and web canvas`** (about 500 lines)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `run.rs`, `run/native.rs`, `run/web.rs`, `web.rs`: `WindowHandler`, `FrameInfo`, `Flow`, `run`, `PlatformError`; `resumed` creates the window; redraw-driven frames with `web_time::Instant`; `max_fps` through `WaitUntil` on native; canvas lookup, creation and `prevent_default` on the web; `Resized` emission from the window's own size; the driver calls `classify` and `translate_after_hook` from PL4a; `install_console_panic_hook`. PL4b offers `raw_event` the keyboard, mouse and cursor events and the translated window events; delivering **every** `WindowEvent` and the wake handle are the AM2 code issue's.
- Acceptance:
  - [ ] The handler's logic (event order, `Resized` after scale change, exit on `Flow::Exit`) is tested with PL4a's fake driver, extended here with the `WindowHandler` and `Flow` calls, which needs no window; the winit glue is a thin layer around it.
  - [ ] The crate builds for Windows and `wasm32-unknown-unknown`; the web driver uses `spawn_app` and returns at once.
  - [ ] The Windows modal-resize behavior is documented in the module docs (open question 5).
- Blocked by: intake-1, PL4a.

**PL5. `feat(platform): window example for Windows and Chrome`** (about 300 lines)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `examples/window.rs` and `examples/web/index.html`. The example opens a window with `run`, prints the window info, key and mouse events, the cursor in physical and logical pixels, resize and scale changes and `ButtonInput` edges (`println!` on Windows, `console.log` on the web through `web-sys`), caps at 60 frames per second on native, and exits on Escape. A header comment gives the exact commands: `cargo run --example window` on Windows, and for Chrome `cargo build --example window --target wasm32-unknown-unknown --release`, then `wasm-bindgen --target web` with the CLI at the **locked** `wasm-bindgen` version (`cargo install wasm-bindgen-cli --version <locked version>`), then a static file server on `examples/web/`. It uses only this crate's own dependencies, never `exitium_render`, `exitium_ecs` or `exitium_app` (C1).
- Acceptance:
  - [ ] The PR body records a run on Windows (scale 100% and a higher scale, resize, minimize, alt-tab with a key held) and in Chrome (an existing canvas and a created canvas, browser zoom, window resize, a forced panic shown in the console).
  - [ ] `cargo build --example window` and `cargo build --example window --target wasm32-unknown-unknown` both pass.
  - [ ] The wasm-bindgen recipe is reproducible from the header comment alone.
- Blocked by: intake-1, PL4b.

**GP1a. `feat(platform): gamepad types, InputEvent variants and GamepadConfig`** (about 300 lines)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `input/gamepad.rs` (types only): `MAX_GAMEPADS`, `GamepadId` (with `new` and `index`), `GamepadButton`, `GamepadAxis`, `GamepadConfig` (data, `Default` and the clamping function), the `GamepadSnapshot` data type; the four `InputEvent::Gamepad*` variants in `input/event.rs`; `InputState::apply` ignoring them. No state and no gilrs yet. The crate `CLAUDE.md` gains the gamepad rules (separate state, the poller sits in the driver, deadzones live in `GamepadConfig`).
- Acceptance:
  - [ ] `GamepadId::new` rejects 4 and above; the two enums have the listed variants (17 and 6) with a dense index; `GamepadConfig::clamped` follows the rules of "Gamepad" (non-finite is the default, `stick_outer >= stick_deadzone + 0.05`).
  - [ ] `InputState::apply` ignores the four gamepad variants (tested) and a `CursorMoved` that arrives while the cursor is `None` sets it with no delta (tested).
- Blocked by: intake-1, PL2.

**GP1b. `feat(platform): GamepadState and gamepad benchmarks`** (about 450 lines)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `GamepadState` in `input/gamepad.rs`: `apply`, `reprocess`, the readers, the per-view edge handling (`ButtonInput<GamepadButton>`), the deadzones, the trigger hysteresis, `release_all`, `snapshot`; the gamepad rows added to `benches/input.rs`.
- Acceptance:
  - [ ] Every gamepad test of the Test plan that needs no backend passes: connect and disconnect edges, ignored events counted, edge rules in both views, the stick deadzone table, trigger scaling and hysteresis (including `trigger_press` of 0.05 to 0.1), non-finite and out-of-range values, `reprocess`, and the property test.
  - [ ] `GamepadState::apply` ignores every non-gamepad `InputEvent` (tested).
  - [ ] The benchmarks cover `apply` (button, stick and trigger events), `end_frame`, `end_tick` and `snapshot` within the budgets; `GamepadState` is at most 1 KiB (asserted by a size test) and `apply` and `snapshot` allocate nothing after warm-up (reviewed).
- Blocked by: intake-1, GP1a.

**GP2a. `feat(platform): gilrs backend, translation and hot-plug slots`** (about 450 lines)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `gamepad/translate.rs` (pure functions) and `gamepad/backend.rs` (cfg `any(windows, target_family = "wasm")`, a stub otherwise): `build_gilrs()` with the builder chain of "The poller", `GamepadPoller::new(&WindowConfig)`, `poll`, the slot table, the 256-event cap, and `WindowConfig::gamepad`. The `gilrs` dependency itself is added by intake 1 ("Intake wiring"). No driver call and no example yet.
- Acceptance:
  - [ ] The translation table test covers every gilrs `Button` and `Axis` variant (stick Y passes through unchanged); the slot-table tests of the Test plan pass with fake ids.
  - [ ] `build_gilrs()` is the only place that builds gilrs, and its chain is exactly `with_default_filters(false)`, `set_update_state(false)`, `add_env_mappings(false)` and `with_force_feedback(false)`; a comment names why force feedback is off (a second permanent thread). A test cannot see inside gilrs, so the review checks the chain against the spec.
  - [ ] The crate builds for Windows, for `wasm32-unknown-unknown` and on the Linux CI image with no `libudev` (the stub); no gilrs type is public.
  - [ ] `GamepadPoller::new` with `WindowConfig::gamepad = false` returns `None` and costs nothing per frame.
- Blocked by: intake-1, GP1b.

**GP2b. `feat(platform): gamepad driver calls and example for Windows and Chrome`** (about 400 lines)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- The driver calls in `run/native.rs` and `run/web.rs` (drain at most 256 events before `frame`, drop button and axis events while unfocused), and `examples/gamepad.rs` (prints connect and disconnect, buttons, processed sticks and triggers; `println!` on Windows, `console.log` on the web; reuses PL5's `examples/web/index.html`; exits on Escape or the `Start` button; on the web it also prints the time of each drain, to record the `getGamepads()` cost).
- Acceptance:
  - [ ] The PR body records the manual run of the Test plan on Windows and in Chrome, **asserts that stick up reads positive on both targets** (and says what happened if it did not), records the web drain cost (one call idle, two with events), shows that Windows has no force-feedback thread (gilrs's one reader thread only), and names any non-Xbox pad tried.
  - [ ] The example builds for Windows and for `wasm32-unknown-unknown`.
  - [ ] Starting with no pad connected, and with `WindowConfig::gamepad = false`, is silent and costs nothing per frame.
- Blocked by: intake-1, GP2a, PL4b, PL5.

**Stage 2: `exitium_app` (the spine; depends on `exitium_core`, `exitium_ecs`, `exitium_reflect`).**

**A1. `feat(app): App, Plugin, PluginGroup, schedule labels and sets`** (about 550 lines)
- Footprint:
  - Edits: `crates/exitium_app/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `app.rs`, `plugin.rs`, `schedule.rs`; the crate `CLAUDE.md` (the schedule order table, "plugins insert resources in `build`", the set table). The ten labels, the five sets, `IntoSystemConfigs`, `Plugins`, `PluginGroupBuilder`, `App` construction and the registration methods, `AppTypeRegistry` insertion, `build()`, and `run` with `set_runner` and the headless runner (`run_frames`).
- Acceptance:
  - [ ] Every `App` method of the sketch exists and is tested, including duplicate-plugin panics, group `set` and `disable`, `add_systems` with a function, a tuple and `chain`, and `build()` reporting a cycle and an access conflict.
  - [ ] `App::new()` creates all ten schedules with the set ordering and registers its types, with `ExecutorKind::Parallel` on `Update` and `PostUpdate` and `SingleThreaded` on the other eight (asserted through `Schedule`'s executor getter). A test with a pinned four-thread pool (`Schedule::set_task_pool`) runs two disjoint `Update` systems on two threads and a `FixedUpdate` system only on the calling thread; with `ThreadBudget::single()` the results are identical, and with no pool installed at all the app runs. (This tests system placement. Repeatability of a system's own `par_iter_mut` is F4's determinism test.)
  - [ ] The labels convert into `ScheduleLabel`; a label name is unique and `crate::name`.
  - [ ] The `INPUT`, `UI_INPUT`, `PROPAGATE`, `EXTRACT` and `RENDER` ordering is tested.
- Blocked by: intake-2, the ECS executors (item 12 and the parallel executor of #48, which `ecs-scheduler.md` (SP2) lists as item 20), the ECS derives re-export (item 16), `ReflectResource` and `ReflectEvent` (item 13).

**A2. `feat(app): Time, TimeConfig and the frame driver`** (about 550 lines)
- Footprint:
  - Edits: `crates/exitium_app/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `time.rs`, `frame.rs`, `cursor.rs`: `Time`, `TimeConfig`, `FrameStats`, `AppExit`, `CursorWorld`, `run_frame`, `FrameReport`, boundary hooks, `update`, the headless runner.
- Acceptance:
  - [ ] The frame order of the spec holds for 0, 1 and 3 ticks (the recording test); `Startup` runs once; `tick_count` inside a tick includes it.
  - [ ] Every time test of the Test plan passes: the 0-or-1 tick pattern at 144 Hz and the 1-or-2 pattern at 30 Hz, both clamps, scale, pause, step, config clamping and counting, clock rebuild on `fixed_hz` change.
  - [ ] Both event clocks update at the specified points; `AppExit` completes the frame.
  - [ ] Boundary hooks run first, outside any schedule.
  - [ ] With the `profiling` feature, `run_frame` opens the `exitium_app::frame` span (step 0) before the hooks and closes it after step 8 and calls `exitium_profiler::mark_frame()` once per call, including a `Frozen` frame (a test with a recording `tracing` subscriber; the profiler's `testing::capture` helper (#168 item 1) is an alternative and not a blocker); with the feature off, neither exists (checked by `cargo build` without the feature and by a `cfg` test). The frame-driver benchmark with the feature off is A4's.
  - [ ] All new resources and `AppExit` are reflected with the pinned type names and ranges.
- Blocked by: intake-2, A1.

**A3. `feat(app): Transform2d, GlobalTransform2d and propagation`** (about 550 lines)
- Footprint:
  - Edits: `crates/exitium_app/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `transform/mod.rs`, `transform/propagate.rs`: the two components, `ensure_global_transforms` (both queries), `propagate_transforms` with the disjoint write queries, the `Parent` check in the descent and the reused scratch stack, registration in `App::new`.
- Acceptance:
  - [ ] Every transform test of the Test plan passes, including detach through `remove_child`, reparent through the #49 helper, a stale `Children` entry ignored, a transform-less grouping parent, shear, the dangling `Parent`, and the `Changed<GlobalTransform2d>` contract.
  - [ ] Both types are reflected, the type names are pinned, and a `DynamicStruct` with `scale` missing rebuilt through `FromReflect` gets `Vec2::ONE` (no scene file and no `exitium_serial` dependency; scene loading is #111's).
  - [ ] The system is accepted by the scheduler's conflict check (the filter-disjoint queries), and its `SystemAccess` is asserted by a test.
- Blocked by: intake-2, A2, #49 (hierarchy), #50 (the reflect hook for components).

**A4. `perf(app): frame driver and propagation benchmarks`** (about 300 lines)
- Footprint:
  - Edits: `crates/exitium_app/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `benches/frame.rs` (the `[[bench]]` stanza is added here) for the frame-overhead, schedule-run, time-update, catch-up and propagation rows of the Performance table, each against a hand-written baseline.
- Acceptance:
  - [ ] Every row has a benchmark within the 5% gate and the numbers are in the PR body.
  - [ ] The flat 20,000-entity and 5,000-node hierarchy cases are included, with a case where every transform changes and one where none does.
  - [ ] The frame-driver rows are measured with the `profiling` feature off, so the A2 span and `mark_frame` calls are compiled out, and stay within the 5% gate of their hand-written baseline (the `exitium_app::frame` row of the Performance table).
- Blocked by: intake-2, A3.

**Stage 2: `exitium_platform::plugin` (depends on `exitium_ecs`, `exitium_app`, `exitium_reflect`).**

**PP1. `feat(platform): PlatformPlugin, platform events and input systems`** (about 550 lines)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `plugin/mod.rs`, `plugin/systems.rs`; `cfg_attr(feature = "reflect", derive(Reflect))` with pinned type names on `KeyCode`, `MouseButton`, **`GamepadId`, `GamepadButton`, `GamepadAxis`** (the field types of the gamepad `InputEvent` variants, so `InputEvent` can derive `Reflect` here and not one issue later), `InputEvent` (all variants, gamepad included), `InjectedInput`, `WindowConfig`, `WindowInfo`, `InputSnapshot` (`PlatformEvent` is not reflected); until GP3 the gamepad variants reach `InputState::apply`, which ignores them; `PlatformPlugin`, the resources, the reflected event registration, `apply_platform_events`, the view switch, `end_tick`, `end_frame`, `InputSnapshot` refresh.
- Acceptance:
  - [ ] Injected `InjectedInput` events drive `InputState` through `First` in a headless app; a non-finite cursor and an oversized scroll are ignored or clamped; `PlatformEvent` has no reflection registration; the edge rules hold in a `FixedUpdate` system on a frame with no tick and on a frame with two ticks.
  - [ ] `Focused(false)` releases keys; `CloseRequested` sends `AppExit` only when `exit_on_close`.
  - [ ] Every type in the surface list reflects and round-trips, **including `GamepadId`, `GamepadButton`, `GamepadAxis` and an `InputEvent::GamepadButton`**; an out-of-range `GamepadId` built through reflection round-trips and is not rejected by the type (GP3's state drops it); the injected event schema is readable by a generic tool.
  - [ ] The `Last` system calls `end_tick` on `InputState` while `SimulationMode` is `Frozen`, before `end_frame` (a key pressed on a Frozen frame is not `just_pressed` in the first `FixedUpdate` after the mode changes to `Running`); this needs `SimulationMode`, so PP1 is blocked by AM3.
  - [ ] `INPUT` is a set the UI glue can order after (a test orders a system `after_set(INPUT)`).
  - [ ] With `default-features = false` the crate still builds with no ECS dependency (the Stage 1 build).
- Blocked by: intake-2, PL5, GP1a, A2, AM3.

**PP2. `feat(platform): windowed runner, window config and panic hook`** (about 550 lines)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `plugin/runner.rs`, the live `WindowConfig` application in `Last`, the panic hook with `current_system()` on native and web, `PlatformPlugin::with_raw_event_hook`, and `examples/plugin_window.rs` (`App::new().add_plugins(PlatformPlugin::default())` with systems that print input in `Update` and `FixedUpdate`, so both edge views are visible).
- Acceptance:
  - [ ] The runner's `WindowHandler` is tested with a fake window: `ready` inserts `PrimaryWindow` and `WindowInfo` before `PreStartup`; `frame` returns `Exit` on `AppExit`; `with_raw_event_hook` has the exact signature `FnMut(&PlatformWindow, &winit::event::WindowEvent) -> bool + 'static`, the runner's `raw_event` forwards to it, and it returns false when none is installed.
  - [ ] A forced panic in a system prints the schedule and system names on native and in the Chrome console.
  - [ ] The PR body records a run of the example on Windows and in Chrome, including pressing a key on a frame with no tick (hold the display at a rate above the fixed rate) and seeing it once in `FixedUpdate`.
  - [ ] `PrimaryWindow` implements `Resource` and is the only window resource; its handle satisfies wgpu's surface target bound (asserted without depending on wgpu).
- Blocked by: intake-2, PP1, A2.

**GP3. `feat(platform): gamepad plugin systems, GamepadConfig and GamepadSnapshot`** (about 450 lines)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `plugin/` additions: `GamepadState`, `GamepadConfig` and `GamepadSnapshot` inserted in `build`; `cfg_attr(feature = "reflect", derive(Reflect))` with the pinned type names on `GamepadConfig` and `GamepadSnapshot` (the id, button and axis types and the gamepad variants of `InputEvent` are reflected by PP1); `apply_platform_events` dispatching to `GamepadState::apply`; `reprocess_gamepad`; the view, `end_tick` and `end_frame` calls (including `end_tick` in `Last` while `SimulationMode` is `Frozen`) and the dirty-gated snapshot refresh; `release_all` on focus loss; `examples/plugin_window.rs` gains a gamepad printout so both edge views are visible for a pad.
- Acceptance:
  - [ ] Injected gamepad events drive `GamepadState` through `First` in a headless app, seen by an `Update` system and by a `FixedUpdate` system with the specified edges, on a frame with no tick and on a frame with two ticks.
  - [ ] `Focused(false)` releases pad buttons; a changed `GamepadConfig` is reprocessed the same frame; `GamepadSnapshot` refreshes only when dirty; a pad button pressed on a `Frozen` frame is not `just_pressed` in the first `FixedUpdate` after the mode changes to `Running`.
  - [ ] `GamepadConfig` and `GamepadSnapshot` reflect and round-trip; an `InjectedInput` carrying a gamepad variant is readable and sendable by a generic tool; an out-of-range `GamepadId` sent that way is dropped and counted.
  - [ ] With `default-features = false` the crate still builds with no ECS dependency (the gamepad types and state are Stage 1).
- Blocked by: intake-2, GP2b, PP1, PP2, A2, AM3.

**AM2 and AM3: the code halves of the editor spec's amendments** (Stage 3 pre-editor lane; filed with the other lane issues from `editor-mcp-mvp.md` "Downstream adjustments", each `Blocked by` intake 2, listed here so the contract has one home). Neither adds a crate edge.

**AM2. `feat(platform): raw_event for every WindowEvent, the hook signature and a wake handle`** (blocks ED8 and FH1)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- The driver offers every `WindowEvent` to `raw_event` first (PL4b and PP2 already deliver the input events and own the signature); `WakeHandle`, `PlatformWindow::wake_handle`, the `EventLoop::<WakeUp>` user event and the `user_event` rule of "The wake handle"; the web no-op.
- Acceptance:
  - [ ] The pure translation tests still pass; a fake driver fed every `WindowEventKind` calls `raw_event` first, once, for each (focus, IME, modifier, scale, occlusion, resize, close and redraw included).
  - [ ] The consumption table of PL4a (`window/route.rs`) still passes with the fake driver now offering every kind, and the driver behaves as it says: a consumed keyboard press, mouse press or wheel never reaches `InputState`; a consumed cursor move becomes one `CursorLeft` and then nothing, and the next unconsumed move sets the cursor with no delta; a consumed release and `CursorLeft` still reach it; a consumed `Resized`, `ScaleFactorChanged`, `Focused` or `CloseRequested` is still processed. The `KeyboardInput` and `ScaleFactorChanged` arms of `classify` cannot be built in a test and are reviewed (the fake driver covers them with `WindowEventKind` values).
  - [ ] `WakeHandle` is `Clone + Send + Sync`, builds for wasm32, coalesces a burst into one event, and `user_event` runs a frame directly when the window is minimized or occluded (on Windows only the minimized case can occur: `Occluded` is not sent there). The PR body records a manual run on Windows: minimize the window, `wake()` from another thread, see the frame run.
- Blocked by: intake-2, PP2.

**AM3. `feat(app): SimulationMode in the frame driver`** (**blocks ED6**, which sets it, and PP1, whose `Last` system reads it)
- Footprint:
  - Edits: `crates/exitium_app/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `SimulationMode` in `time.rs`, its registration in `App::new`, the step 3 and step 7 changes of "`SimulationMode`", `FrameStats::frozen_frames`, and its row in `benches/frame.rs`.
- Acceptance:
  - [ ] Every `SimulationMode` test of the Test plan passes.
  - [ ] `SimulationMode` is reflected with its pinned name; the frame-driver benchmark holds for a `Running` frame (the new read costs nothing measurable) and the `Frozen` row is within budget.
- Blocked by: intake-2, A2, A4 (`benches/frame.rs` and its `[[bench]]` stanza are created by A4; PP1 and GP3 already wait on AM3, so there is no cycle).

**Facade glue (not an edit to either crate).**

**F1. `feat(exitium): window and cursor glue for the renderer`** (about 200 lines)
- Footprint:
  - Edits: none
  - Governs: none
  - Hotspots: `crates/exitium/` (the facade)
  - New crate edges: none (`exitium -> exitium_app`, `exitium -> exitium_platform` and `exitium -> exitium_render` are in intake-2)
- The `PreStartup` and `First` systems that fill render's window resource from `PrimaryWindow` and `WindowInfo`, and the `First` system that fills `CursorWorld` from the cursor and the primary camera.
- Acceptance:
  - [ ] A window opens, the renderer takes the surface, and a resize reaches the renderer within one frame.
  - [ ] `CursorWorld` is correct for a camera with zoom, offset and rotation, and for scale factors 1.0 and 1.5 (it is built from `cursor_logical`); it is `None` outside the window.
  - [ ] A headless app (no `PrimaryWindow`, no renderer) runs a frame with the glue installed and does not panic; the glue systems read `Option<Res<..>>`.
  - [ ] Nothing in the glue is wasm-gated except what the render and platform APIs already gate.
- Blocked by: intake-2, PP2, A2, the render plugin issue that adds the window resource and the camera resolve (#107's issues).

**F2. `feat(exitium): UI input and viewport glue`** (about 200 lines)
- Footprint:
  - Edits: none
  - Governs: none
  - Hotspots: `crates/exitium/` (the facade)
  - New crate edges: none
- The `First` system (`after_set(INPUT)`, before the UI plugin's `ui_input`) that turns `InputState` (frame view) into the UI plugin's `UiInputFrame` resource, and syncs `UiViewport` from `WindowInfo`. The UI's own `ui_input` (set `UI_INPUT`) then processes it before any tick.
- Acceptance:
  - [ ] A button click through injected `InjectedInput` events is seen by a game `Update` system and by a `FixedUpdate` system in the same frame (this resolves the UI spec's "previous-frame capture" case).
  - [ ] `UiCapture.pointer` is true on the press, the held and the release frames of a UI press, and false for a gameplay press.
  - [ ] With no platform plugin the `UiInputFrame` resource keeps its default and no UI event fires; the glue reads `Option<Res<InputState>>`.
- Blocked by: intake-2, F1, PP2, the UI plugin issue U11 (#109's issues).

**F3. `feat(exitium): app and platform re-exports and DefaultPlugins entry`** (about 150 lines)
- Footprint:
  - Edits: none
  - Governs: none
  - Hotspots: `crates/exitium/` (the facade)
  - New crate edges: none
- Re-export `App`, `Plugin`, `PluginGroup`, the ten schedule labels, `Time`, `TimeConfig`, `SimulationMode`, `Transform2d`, `GlobalTransform2d`, `AppExit`, `KeyCode`, `MouseButton`, `InputState`, `WindowInfo`, `GamepadState`, `GamepadConfig`, `GamepadId`, `GamepadButton`, `GamepadAxis`, **`TextInputState`, `TextEvent`, `Modifiers`, `TextInputControl`, `ImeArea` and `Clipboard` (#177: a game reads the text stream, and the UI glue and a game's own text code write the control, so they are game-facing; `Clipboard` is for a plain `WindowHandler` and is not a resource)**, `ThreadBudget` and `ThreadingPlugin` (F4); add `ThreadingPlugin` and then `PlatformPlugin` to `DefaultPlugins`, first and second.
- Acceptance:
  - [ ] A game that depends only on `exitium` builds a window app with a `FixedUpdate` system that reads `ButtonInput`.
  - [ ] A facade doc test builds a headless app and runs one frame through `exitium::` paths only.
  - [ ] A game that depends only on `exitium` names `exitium::ThreadBudget` and builds `ThreadingPlugin { budget: Some(ThreadBudget::single()) }`; `DefaultPlugins` lists `ThreadingPlugin` first and `PlatformPlugin` second (asserted by a test of the group's order).
  - [ ] The facade API change gets the extra reviewer scrutiny of ADR-0005 (high-risk area).
- Blocked by: intake-2, A3, PP2, F4, and the facade issue that creates `DefaultPlugins`.

**F4. `feat(exitium): ThreadingPlugin, the default task pool`** (about 150 lines; amended, #139, from the SP2 review)
- Footprint:
  - Edits: none
  - Governs: none
  - Hotspots: `crates/exitium/` (the facade)
  - New crate edges: none (`exitium -> exitium_tasks` is named in intake-2: the facade depends on every runtime crate)
- `ThreadingPlugin { budget: Option<ThreadBudget> }`: in `build`, resolve the budget (`ThreadBudget::detect()` when `None`), build `exitium_tasks::TaskPool::from_resolved(..)` and install it once with `TaskPool::set_default(Arc<TaskPool>)`, before any schedule runs; no system, no resource. When the resolved budget carries an `env_warning` (`EXITIUM_THREADS` was present but invalid), the plugin prints it once with `eprintln!` (the tasks crate prints nothing, and `exitium_app` has no `exitium_tasks` edge, so the facade, which resolves the budget, is the side that reports it). It is the first plugin of `DefaultPlugins` (F3).
- Acceptance:
  - [ ] After the plugin builds, `exitium_tasks::current_threads()` equals the resolved budget on a thread outside the pool, and a `Parallel` `Update` schedule runs two disjoint systems on two threads on a machine with at least two (the test skips with a message on one).
  - [ ] `budget: Some(ThreadBudget::single())` makes every schedule run inline, and the app's results equal the multi-threaded run for ECS-only communication (a small generated app).
  - [ ] **Determinism test** (the Test plan's "Threads and repeatability" row): a `FixedUpdate` system that calls `par_iter_mut` with an order-dependent body (a floating-point running sum over a column) gives bit-identical results on 20 runs under `ThreadBudget::single()`; the same system with an order-independent body (disjoint per-row writes, `Batching::Fixed(n)`, partials combined in chunk order) gives the single-thread result on a four-thread pool. The test does not assert that the order-dependent body differs on four threads (it may not on a given run); the module docs say why.
  - [ ] **Pool isolation.** Every F4 test touches the process-global default pool: all but the "App without the plugin" test build a `ThreadingPlugin` and install a pool (the determinism test switches it between `ThreadBudget::single()` and four threads), and the "App without the plugin" test reads the default pool and expects the inline one. `TaskPool::set_default` is an `RwLock` that nothing resets, so a sibling that installed a pool first breaks it. Each F4 test therefore takes the one serial guard or runs in its own integration-test binary, because two of them in one test binary race under `cargo test`.
  - [ ] An invalid `EXITIUM_THREADS` is reported once and does not stop the app (the print is checked against the plugin's own message sink in a test).
  - [ ] An `App` without the plugin runs every schedule on the calling thread and does not panic (the inline pool of the tasks crate).
  - [ ] It builds for `wasm32-unknown-unknown`, where the pool is one inline thread.
- Blocked by: intake-2, A1 (and through it the ECS parallel executor and `par_iter_mut`, items 20a and 20b of `ecs-scheduler.md`), the `exitium_tasks` pool issue that adds `TaskPool::set_default`.
- The facade API change gets the extra reviewer scrutiny of ADR-0005 (high-risk area), like F3.

**Text input, IME and clipboard (#177): `exitium_platform` only.** Seven issues, all in one crate, so the factory runs them one at a time in this order. **They sit after GP3 in the platform lane** and are `Blocked by` it: the critical path (PP1, PP2, GP3 and AM2, which the UI, the editor and the sample game wait on) is never delayed by text input, and nothing waits on these seven issues except F3 of `ui-mvp.md` (the UI glue) and the web exit. `exitium_app` has no issue: it is unchanged. `Cargo.lock` and the manifest change only in intake 1 ("Intake wiring"). Each issue has the common acceptance criteria above, and none of them adds `unsafe`.

**TX1. `feat(platform): text events, TextInputState and the five InputEvent variants`** (about 550 lines)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `input/text.rs` (`Modifiers`, `TextEvent`, `TextInputState`, the two caps), the five variants in `input/event.rs` (`KeyRepeat`, `Text`, `ImePreedit`, `ImeCommit`, `Paste`; `InputEvent` loses `Copy` if PL2 derived it, and the fix to every caller is part of this issue), `InputState::apply` and `GamepadState::apply` ignoring them, the text rows of `benches/input.rs`, and the crate `CLAUDE.md` (text is events in `TextInputState`, never in `InputState`; one path for real and injected text).
- Acceptance:
  - [ ] Every "Text input state" test of the Test plan passes, including the control-character, Ctrl and Super, AltGr, byte-cap, cursor-validation, flood-cap and order cases and the property test.
  - [ ] `InputState::apply` and `GamepadState::apply` ignore all five variants (tested), and their benchmark rows hold.
  - [ ] The benchmark rows for `TextInputState::apply` (a `Key` and an 8-byte `Text`), `end_frame` (empty and 256 events) and the 256-event flood are within budget; `TextInputState` is at most 64 bytes (size test).
  - [ ] Every type has `//!` docs, and the module docs state the rules of `apply` and the order guarantees.
- Blocked by: intake-1, PL2, GP3.

**TX2. `feat(platform): key text and repeat translation, IME translation and the IME routing kinds`** (about 400 lines)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `window/translate.rs` (`translate_key` takes `repeat` and `text` and returns `KeyTranslation`; the existing tests are updated), `window/ime.rs` (`translate_ime`), and `window/route.rs` (`ImeInput` and `ImeClear` in `WindowEventKind`, their arms in `classify` and `translate_after_hook`, the table test and the fake driver's rows).
- Acceptance:
  - [ ] The "Text translation" tests pass: press with text, repeat, release, control-only text, and a key outside the `KeyCode` list that still gives `Text`; every `Ime` variant through `translate_ime`.
  - [ ] `translate_after_hook` is tested over the whole new table (`ImeInput` consumable, `ImeClear` never), and `classify` against every `Ime` value a test can construct.
  - [ ] The translation benchmark rows hold (a key with no text stays allocation-free; a key with text is within its row).
- Blocked by: intake-1, TX1, PL3, PL4a.

**TX3. `feat(platform): Clipboard, TextInputControl and apply_text_requests`** (about 550 lines)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `clipboard.rs` (`Clipboard`, the private backend trait, the in-memory backend, the `arboard` backend under `cfg(windows)`), `TextInputControl` and `ImeArea` in `input/text.rs` (data and methods only; the reflection attributes are TX5's), the private `TextWindow` trait and `apply_text_requests`, and the paste-chord function (`is_paste_chord(key, mods)`).
- Acceptance:
  - [ ] Every "Text requests" test of the Test plan passes with the fake window and the counting in-memory clipboard, and the paste chord table passes.
  - [ ] `Clipboard::new()` returns the `arboard` backend on Windows and the in-memory backend elsewhere with no `cfg` in the public API; the crate builds on Windows, on the Linux CI image (in-memory) and for `wasm32-unknown-unknown` (the web backend is TX6's, so the wasm build uses the in-memory backend until then).
  - [ ] `arboard` is used with `default-features = false`; no `image` crate appears in the lock because of it (checked in the PR body).
  - [ ] A manual note in the PR body: a write then a read round-trips on Windows.
- Blocked by: intake-1, TX1.

**TX4. `feat(platform): native text entry in the driver and PlatformWindow`** (about 400 lines)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `run/native.rs` (and the shared driver code): `KeyboardInput` goes through the new `translate_key` and sends `key` then `text`; `WindowEvent::Ime` is offered to `raw_event` first, classified, and translated with `translate_ime` when `translate_after_hook` says `Yes`; `PlatformWindow::set_text_entry` (`set_ime_allowed`) and `set_ime_area` (`set_ime_cursor_area` with logical values); on wasm both are empty until TX6.
- Acceptance:
  - [ ] The fake driver (PL4a's, extended by PL4b) fed a key with text, a repeat, a composition (`Preedit`, `Preedit`, `Commit`), an `Ime::Disabled` and a consumed `Ime::Commit` produces the `PlatformEvent`s of the spec in order, and `raw_event` sees each `Ime` event first.
  - [ ] `set_text_entry` and `set_ime_area` call winit only through these two methods; a game that never calls them never has IME enabled (a test over the fake window).
  - [ ] The crate builds for Windows and `wasm32-unknown-unknown`; `PlatformWindow` stays `Send + Sync` (the existing assertion still builds).
- Blocked by: intake-1, TX2, TX3, PL4b.

**TX5. `feat(platform): text input in the plugin, the runner and reflection`** (about 500 lines; it runs **before** the web bridge and the example, so F3 can be tested headless)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `plugin/` additions: `TextInputState` and `TextInputControl` inserted in `build`; `apply_platform_events` also feeds `TextInputState` (modifiers from `InputState::keys` after `apply`) and requests a paste on the chord while `enabled`; `focus_lost` on `Focused(false)`; `end_frame` in `Last` in every mode; the runner's `frame` calls `apply_text_requests` after `run_frame` and sends the `Paste` event for the next frame; `cfg_attr(feature = "reflect", derive(Reflect))` with pinned type names on `TextInputControl`, `ImeArea` and the five `InputEvent` variants; the plugin example `examples/plugin_window.rs` prints the text stream.
- Acceptance:
  - [ ] The "Text input plugin" tests of the Test plan pass in a headless app: typing, composition and cancel scripts, paste, repeat, `Frozen` clearing, focus loss, the chord only while `enabled`, reflection round trips and generic injection of every variant.
  - [ ] The runner's text handling is tested with a fake window and the in-memory clipboard: `enabled` applied once, a pending write taken, a paste request answered with one `Paste` event, no clipboard read while not `enabled`.
  - [ ] With `default-features = false` the crate still builds with no ECS dependency (the text types and state are Stage 1).
  - [ ] No edit to `exitium_app`.
- Blocked by: intake-2, TX1, TX3, TX4, PP2, GP3.

**TX6. `feat(platform): web text bridge and web clipboard`** (about 550 lines)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `web/text.rs` (the hidden element, its listeners, the `thread_local!` queue, the focus rules, the web `Clipboard` backend with `writeText`), `run/web.rs` (the per-frame drain before `frame`, the re-focus check while text entry is on, the focus-state rule), and the web arms of `PlatformWindow::set_text_entry` and `set_ime_area`.
- Acceptance:
  - [ ] Pure parts are tested without a browser: the DOM-event-to-`InputEvent` mapping (`code`, `repeat`, `inputType`, `isComposing`, composition data) as functions over plain values, the queue cap, and the rule that only `insertText` outside a composition gives `Text`.
  - [ ] The crate builds for `wasm32-unknown-unknown` with only the `web-sys` features of "Intake wiring"; no `js-sys` or `wasm-bindgen-futures` entry is added; `PlatformWindow` stays `Send + Sync` on wasm32.
  - [ ] `web.rs` and `web/text.rs` hold no `unsafe`.
- Blocked by: intake-1, TX1, TX2, TX3, TX4, TX5, PL5.

**TX7. `feat(platform): text example for Windows and Chrome`** (about 300 lines)
- Footprint:
  - Edits: `crates/exitium_platform/`
  - Governs: none
  - Hotspots: none
  - New crate edges: none
- `examples/text.rs` (a `WindowHandler` that turns text entry on, prints every `Key`, `KeyRepeat`, `Text`, `ImePreedit`, `ImeCommit` and `Paste` it receives, keeps one line of text with a caret and a preedit, sends the caret rectangle with `set_ime_area`, copies on Ctrl+C and pastes on Ctrl+V through `Clipboard`), reusing PL5's `examples/web/index.html` and the header-comment recipe.
- Acceptance:
  - [ ] The PR body records the whole "Text input (manual)" run of the Test plan on Windows and in Chrome, names the IME and browser versions, and **says plainly whether the web bridge's focus hand-over worked** (open question 16).
  - [ ] The example builds for Windows and for `wasm32-unknown-unknown`, and uses only this crate's own dependencies (C1).
  - [ ] The PR records the measured `Clipboard::set_text` and `get_text` times on Windows and the web key-to-frame path.
- Blocked by: intake-1, TX6.

**Adjustments to existing issues** (the architect edits the bodies after this spec merges):

- **#49 (hierarchy):** its Context says transform propagation is "scene crate, Phase 2". It is `exitium_app` (A3). Add the ECS-side needs: `Children` exposes its slice and `Parent` its entity, and `despawn_recursive` and the helpers keep `Children` consistent, since propagation trusts them.
- **#22 items 11 and 13 (the ECS scheduler):** `ScheduleLabel::new` and `SystemSet::new` are `const fn`; `register_reflected_event::<E>` takes the clock. Both are one line in the issue bodies.
- **UI (#109), U11:** `ui_input` takes a UI-owned `UiInputFrame` resource and stores `UiCapture`, and names no platform type (`exitium_ui` has no edge to `exitium_platform`, C1). F2 fills the resource from `InputState`. U11's headless tests write a `UiInputFrame` into the resource. `ui-mvp.md` is amended in this PR to match (the Stage 2 text, open questions 3 to 5 and U11).
- **Physics (#108) and UI (#109) issues:** their plugin issues are `Blocked by` A1 and A2 and use the `FixedFirst`, `FixedLast`, `PostUpdate` (before `PROPAGATE`) and `UI_INPUT` slots; resources are inserted in `build`.
- **Render (#107) issues:** `Extract` with the `EXTRACT` and `RENDER` sets, `Startup` for renderer init, `PreStartup` for the facade's window hand-off; no interpolation in v1.
- **`editor-mcp-mvp.md` AM2 and AM3.** Their spec halves are this amendment; their code halves are the `AM2` and `AM3` entries above. ED6 is `Blocked by` AM3, ED8 and FH1 by AM2. The editor spec's own sentence "(the supersession of the presets is recorded by AM2/AM3)" is satisfied by "MCP / editor surface, Tool names".
- **`editor-mcp-mvp.md` lines that this spec contradicts, until SP8 (#149) patches them** (#149's acceptance gets the patch). All three say a consumed event never reaches the game, and this spec narrows that: releases and `CursorLeft` always reach `InputState`, and a consumed cursor move becomes one `CursorLeft`. The lines (at the head of this PR's base): **line 284** (the event-flow sketch, "consumed events never reach the game"), **line 796** (the acceptance of ED8, "an event over an egui panel is consumed and never reaches `InputState`"), and **line 968** (the acceptance of the AM2 code issue, "a consumed keyboard or pointer event never reaches `InputState`"). **On a conflict this spec wins**, and the `AM2` entry above is the issue text to implement; an implementer who finds the older sentence in ED8 or in the editor's AM2 text follows this one.
- **SP4 (#140) and SP6 (#142) move their `Update` glue.** The rule and the table of systems are in "`SimulationMode`" (engine glue never lives in `Update`): the asset delivery and hot reload swap (FA1, FA5), the clip feeding (FA2), `LoadScene` (FA3), `apply_audio_settings` and `audio_events` move to `First` after `ASSETS` (the request scan to `PostUpdate`), and the UI `Headless` driver moves to `PostUpdate`, set `UI`, after `PROPAGATE`. #140 (PR #166) already makes the first move and cites this spec; the architect of #142 is told to make the second. The rule is this spec's; the schedule each system lands in is its owner's.
- **SP2 (#138, `ecs-scheduler.md`):** its parallel executor and `par_iter_mut` are only useful if a pool is installed and a schedule asks for it. "Executors and the thread pool" decides both: `Update` and `PostUpdate` are `Parallel`, everything else is `SingleThreaded`, the facade's `ThreadingPlugin` (F4) installs the pool with `TaskPool::set_default`, and `exitium_app` opens the `exitium_app::frame` span and calls `exitium_profiler::mark_frame()` (feature `profiling`). SP2's open question 12 is answered by that section, and `ecs-scheduler.md` (merged in #168) already says the facade installs the pool, so it needs no edit. `tasks-job-system.md` ("Thread budget") still has one stale sentence: that `exitium_app` reports `ResolvedBudget::env_warning` at startup becomes "the facade's `ThreadingPlugin` reports it" (a one-line edit owned by #184, its N-F criterion).
- **UI (#109): U31 and F3 (#177).** U31's `Blocked by #177` is satisfied when this amendment merges (the API it needs is specified; the code arrives with TX5). **F3 gains `Blocked by` TX5** (the plugin issue, so the glue is testable headless; TX6 and TX7 are web-only and block only the web exit). Two sentences of F3 change: **keyboard repeat is the platform's** (`TextEvent::Key { repeat }`, so the glue needs no clock for keys, and keeps its own repeat only for the D-pad and the stick), and the glue **does not map Ctrl+V** (the platform detects the chord and delivers `TextEvent::Paste`). F3 maps `Commit(s)` and `Paste(s)` to `Edit(Insert(s))` and `Preedit` to `UiTextEvent::Preedit`, sets `TextInputControl::enabled` from `UiCapture::text_input` and `ime_area` from `UiTree::ime_area()` divided by `dpi_scale` after `process_input`, calls `set_clipboard_text(&text)` for `take_clipboard_write()`, and sets `keyboard_visible` when a pad is the active device. The UI spec's own text needs no other change.
- **After this spec merges:** `needs-spec` is lifted from the gamepad, AM2 and AM3 issues and from the platform and app issues that waited on it.

## Intake wiring

For the Stage 1 and Stage 2 intake PRs (C5: the union of every merged spec's list), so that no implementation issue touches `Cargo.lock`, a manifest's dependency list or features, or `xtask/`.

**Intake 1 (Stage 1).**

- Workspace crate edge: `exitium_platform -> exitium_core`. No other edge. In particular `exitium_platform` has no edge to `exitium_ecs`, `exitium_app`, `exitium_reflect` or any other runtime crate in Stage 1.
- `[workspace.dependencies]` (declared once; versions checked 2026-11-18):

| Crate | Version | Features | Licence | wasm32 | Why not std |
|---|---|---|---|---|---|
| `winit` | `0.30.13` | `default-features = false`, `["rwh_06", "x11"]` | Apache-2.0 (allowed by `deny.toml`) | yes (`spawn_app`, canvas) | std has no window or event loop. 0.31 is beta. The version matches what `wgpu` 30 and `egui-winit` 0.37 need. `x11` is there so the Linux CI build compiles: winit 0.30 needs one of `x11` or `wayland` on Linux, and `x11` loads libX11 at run time (`x11-dl`), so no system library is needed to build, and the Linux runners never open a window. Intake verifies that the Linux image builds it, and falls back to `wayland` if it does not. |
| `web-sys` | `0.3.107` | `Window`, `Document`, `Element`, `HtmlCanvasElement`, `console`; **#177 adds** `Navigator`, `Clipboard`, `ClipboardEvent`, `DataTransfer`, `FocusOptions`, `Event`, `EventTarget`, `HtmlElement`, `HtmlInputElement`, `Node`, `CssStyleDeclaration`, `DomRect`, `KeyboardEvent`, `CompositionEvent`, `InputEvent`, `FocusEvent` | MIT OR Apache-2.0 | wasm only | The canvas lookup and the console panic hook need the DOM. winit already depends on `web-sys` with all of the first five features, so the lock gains no package and no feature there. The #177 features are a feature-set change on a package already in the tree, not a new package (intake 1 records which of them winit already enables and which are new to the build). |
| `wasm-bindgen` | `0.2.130` | default | MIT OR Apache-2.0 | wasm only | `JsCast` for the canvas element, and the `wasm-bindgen` CLI recipe of the examples. Also already in winit's wasm tree. The CLI used by the recipe must equal the locked version. |
| `web-time` | `1.1.0` | default | MIT OR Apache-2.0 | yes (it re-exports `std::time` on native, so one code path serves both) | `std::time::Instant::now()` panics on `wasm32-unknown-unknown`. Also already in winit's wasm tree. |
| `arboard` (amended, #177) | `3.7.0` (crates.io, 2026-11-29; the newest, published 2026-10-15) | `default-features = false` (no `image-data`, so no `image` crate and no bitmap code) | `MIT OR Apache-2.0` | **not built for wasm32**: the dependency is target-gated to `cfg(windows)`, and the web has its own clipboard path (`web-sys`) | std has no clipboard API. The Win32 clipboard calls are FFI, and `unsafe` is denied workspace-wide, so a bespoke wrapper would need a designated unsafe module and Miri tests. `arboard` makes them behind one safe text API and also covers the Linux and macOS ports, which widen the target `cfg` and change nothing else. Windows tree: `clipboard-win` 5 (`BSL-1.0`, on `deny.toml`'s allow list), `windows-sys` (`>=0.52, <0.62`; `multiple-versions` is `warn`) and `log`. Not chosen: `clipboard-win` alone (Windows only, so each port would add a crate), and hand-written code. Fallback in open question 18. |
| `gilrs` (amended, #139) | `0.11.2` | `default-features = false`, `["wgi"]` | `Apache-2.0 OR MIT` (`gilrs-core` 0.6.8 the same) | yes (browser Gamepad API through `web-sys`; polling) | std has no gamepad API; native WGI and XInput are FFI and `unsafe` is denied; the SDL bindings need a C library and have no wasm32 build. Windows backend: `wgi` (Windows 10 and later). `xinput` and `serde-serialize` stay off. MSRV 1.84 (the pinned toolchain is newer). It starts one reader thread on Windows with force feedback off (see "Gamepad"). It also pulls the `log` crate (a dependency of `gilrs` and `gilrs-core`; the intake records whether the lock already had it through winit or wgpu). `wgi` and `xinput` are mutually exclusive. |

- `crates/exitium_platform/Cargo.toml`: `[dependencies] exitium_core.workspace = true, winit.workspace = true`; `web-time.workspace = true` (all targets); `[target.'cfg(target_family = "wasm")'.dependencies] web-sys.workspace = true, wasm-bindgen.workspace = true`; **`[target.'cfg(any(windows, target_family = "wasm"))'.dependencies] gilrs.workspace = true`** (target-gated because `gilrs-core` needs `libudev` to build on Linux, and Windows and Chrome are the tested targets); **`[target.'cfg(windows)'.dependencies] arboard.workspace = true`** (#177, gated for the same reason, and because `arboard` has no wasm32 backend); `[dev-dependencies] criterion.workspace = true`. **No other dev-dependency:** the examples use the crate's own dependencies and never `exitium_render` (C1). The `[[bench]]` stanza for `benches/input.rs` is added by PL2 (PL1 adds none), and A4 adds the one for `benches/frame.rs`.
- **`gilrs` checks for the intake PR (C5, licensing is a high-risk area).** `cargo deny check` (the file has `all-features = true` and checks every target, so the Linux and macOS crates in `gilrs-core`'s tree are checked even though they are not built): every transitive licence must be on `deny.toml`'s allow list, and an advisory on a transitive crate (an unmaintained one, for example) is handled in `deny.toml` with a stated reason, or this decision is reopened. The PR body records the `Cargo.lock` diff, the `windows` crate version the resolver picks (`gilrs-core` accepts `>=0.44, <=0.62`; `multiple-versions` is `warn`) and that the Linux CI image still builds the platform crate with no `libudev`. `gilrs-core` enables `web-sys` features (`Gamepad`, `GamepadButton`, `GamepadMappingType`, `Window`, `Navigator`, `DomException`) by unification, so the workspace `web-sys` entry does not change. No new crate edge.
- `raw-window-handle` is **not** a direct dependency: `winit` re-exports `raw_window_handle` (0.6) under `rwh_06`, which is the version `wgpu` 30 uses.
- **`arboard` checks for the intake PR (#177; a new dependency is a high-risk area).** `cargo deny check` over the whole graph (`all-features = true` also checks the Linux and macOS crates of `arboard`, `x11rb`, `objc2` and others, although they are not built): every transitive licence must be on the allow list, and an advisory on a transitive crate is handled in `deny.toml` with a stated reason, or open question 18's fallback is taken. The PR body records the `Cargo.lock` diff (no `image` crate), the `windows-sys` version the resolver picks, and that the Linux CI image still builds the platform crate with nothing to install.
- `deny.toml`: no change expected (every licence is MIT, Apache-2.0 or BSL-1.0, which is allowed; winit's Windows tree is `windows-sys` and similar). Intake runs `cargo deny check`.
- `xtask`: no `NATIVE_ONLY` entry for either crate. Proposed, optional: the wasm step also runs `cargo build --examples --target wasm32-unknown-unknown -p exitium_platform`, so the example's web build is checked in CI and not only by hand (this is a change to the `xtask/` hotspot, so it belongs in the intake PR).
- `exitium_app` gains **no** Stage 1 change: it has no workspace dependency until intake 2.

**Intake 2 (Stage 2 to 4).**

- Workspace crate edges: `exitium_app -> exitium_core`, `exitium_app -> exitium_ecs`, `exitium_app -> exitium_reflect`, and (amended, #139) the **optional** edge `exitium_app -> exitium_profiler`, behind the `profiling` feature (default off; the `frame` span and `mark_frame`). **No** edge `exitium_app -> exitium_tasks`: the facade installs the pool (F4), and the app only names `exitium_ecs::ExecutorKind`. `exitium_platform -> exitium_ecs`, `-> exitium_app`, `-> exitium_reflect`, as optional dependencies behind features. Facade: `exitium -> exitium_app`, `exitium -> exitium_platform` and (spelled out) `exitium -> exitium_tasks`, which F4's `ThreadingPlugin` needs (the facade depends on every runtime crate, so the roadmap's intake already covers it).
- `crates/exitium_platform/Cargo.toml`: optional dependencies `exitium_ecs`, `exitium_app`, `exitium_reflect`; features `reflect = ["dep:exitium_reflect"]`, `plugin = ["reflect", "dep:exitium_ecs", "dep:exitium_app"]`, `default = ["plugin"]`. Standalone (Stage 1 style) use is `default-features = false`; xtask should check that build too (a `--no-default-features` check for the platform crate, if the intake finds that `FEATURE_CHECKS` cannot express it, a note in the PR).
- `crates/exitium_app/Cargo.toml`: `[dependencies] exitium_core.workspace = true, exitium_ecs.workspace = true, exitium_reflect.workspace = true`; `[dev-dependencies] criterion.workspace = true`; `[dependencies] exitium_profiler = { workspace = true, optional = true }` and `[features] profiling = ["dep:exitium_profiler"]` (amended, #139; `FEATURE_CHECKS` gets a `profiling` entry for `exitium_app`, like the ECS one in SP2, and `cargo xtask ci wasm` builds it). **No crates.io dependency.** The ECS derives (`Resource`, `Component`, `Event`) are re-exported by `exitium_ecs` (item 16), and `Reflect` by `exitium_reflect`, so no derive crate is named.
- **Editor hooks and `SimulationMode` need no wiring.** `PlatformPlugin::with_raw_event_hook` and `WakeHandle` add no dependency and no crate edge: the editor reuses this workspace's `winit` entry (below) and reaches the hook through `exitium_platform`'s own API. `SimulationMode` is inside `exitium_app`. The editor's `egui-winit` entry is #110's intake-2 list.
- **Not added, on purpose:** the `xinput` feature of `gilrs` (and with it `rusty-xinput` and `winapi`), `gilrs`'s `serde-serialize`, `libudev` on Linux, any edge from `exitium_app` or `exitium_platform` to `exitium_render`, `exitium_physics`, `exitium_audio`, `exitium_assets`, `exitium_ui`, `exitium_scene`, `exitium_command`, `exitium_mcp` or `exitium_editor` (C1, C3); an edge from `exitium_app` to `exitium_platform` (the platform plugin depends on the app, never the reverse); an edge from `exitium_app` to `exitium_tasks` (the facade installs the default pool); `console_error_panic_hook` (a 20-line function replaces it); `wasm-bindgen-futures` and `js-sys` (nothing here is awaited: the clipboard promise is dropped, #177); `raw-window-handle` (through winit); `egui-winit` and a direct `winit` entry for the editor (#110's intake list; it reuses this workspace entry, which keeps one winit version).
- **Crate graph rule:** `exitium_app` and `exitium_platform` stay runtime crates that build for `wasm32-unknown-unknown` and are not in `NATIVE_ONLY`. A change that would break C1 or C3 is a spec error, not intake input.

**Known graph after both intakes** ("A -> B" means A depends on B):

```
exitium_app             -> exitium_core, exitium_ecs, exitium_reflect, exitium_profiler (optional, feature `profiling`)
exitium_platform        -> exitium_core                                   (Stage 1)
exitium_platform        -> exitium_core, exitium_ecs, exitium_app, exitium_reflect   (Stage 2, feature `plugin`)
exitium (facade)        -> exitium_app, exitium_platform, exitium_tasks, ... (every runtime crate)
```

## Cross-spec resolutions

Each open dependency that another merged or open spec names on this one, and where it is resolved here.

| From | Dependency | Resolution |
|---|---|---|
| Physics (#108) | Ordering before and after the game's `FixedUpdate` systems, and late in `Update` before propagation | `FixedFirst` (`reconcile`), `FixedLast` (`sync_in`, `step`, `write_back`), `PostUpdate` with `before_set(PROPAGATE)` (`interpolate`, `reconcile`, `clear_events`, `debug_draw`). See "Schedules and the frame loop". |
| Physics | Fixed-step alpha | `Time::fixed_alpha`, valid in `Update` and later; `Time::fixed_step`. |
| Physics | `Transform2d` and `GlobalTransform2d` shape | Translation `Vec2`, rotation radians, scale `Vec2`; the global is an `Affine2`, written only when it changes. |
| Physics | Open question 1 (units and the y axis) | y up, counter-clockwise radians; units belong to the game, the camera and `units_per_meter`. |
| Physics | Open question 3 (event channel) | ECS events with the `Fixed` clock serve per-tick delivery; the driver updates both clocks. |
| UI (#109) | `ui_input` after platform input and before `FixedUpdate` | Sets `INPUT` then `UI_INPUT` in `First`, which runs before every tick. The conversion is facade glue (F2) that fills a UI-owned `UiInputFrame` resource, because C1 forbids a UI to platform edge; `ui-mvp.md` is amended to match. |
| UI | Open question 3 (platform input shape) | `InputState` in the `Frame` view: `cursor_logical`, `mouse`, `keys`, `scroll_lines`. |
| UI | Open question 4 (consumption) | The platform never masks. `UiCapture` is the contract. |
| UI | Open question 5 (ordering, extraction glue position) | `UI_INPUT` in `First`; facade glue in `Extract`, set `EXTRACT`. |
| Render (#107) D1 | `GlobalTransform2d` as a 2D affine, propagated before extraction; `render_frame` after `extract_*` and glue | `GlobalTransform2d(Affine2)`; propagation in `PostUpdate`, which runs before `Extract`; sets `EXTRACT` before `RENDER`. |
| Render D2 | A window resource for the surface, size, scale factor and resize events | `PlatformWindow` (raw handle traits), `PrimaryWindow`, `WindowInfo`, `PlatformEvent::Resized`. Facade glue (F1) fills render's own resource (C1). |
| Render | Open question 3 (interpolation) | Not in the MVP; additive path in open question 6. |
| ECS (#22) | The labels, the per-frame order, the `Time` swap, `update_events` calls | Ten labels and the order above; no swap; both clocks driven by the loop. |
| Roadmap (`jam-mvp.md`) | `exitium_app` ownership list; C1; C5 and C6; Stage 1 platform lane; Windows and Chrome only | As above; the lane ends with PL5 and GP2b, which run on both. |
| Roadmap (`mvp-roadmap.md`) SP3 | Platform gamepad: one more `InputEvent` source, native and web, mapping, deadzones, the plugin systems | "Gamepad": `gilrs` 0.11.2 decided, GP1a to GP3. The roadmap's gamepad budget ("event to `InputState` in the same frame, no allocation") is the Performance rows. |
| Editor (`editor-mcp-mvp.md`) X2 and AM2 | `raw_event` for every `WindowEvent`, the exact hook signature, a wake handle | "The editor's raw-event hook" and "The wake handle"; `PlatformPlugin::with_raw_event_hook(impl FnMut(&PlatformWindow, &WindowEvent) -> bool + 'static)`; the `AM2` issue. |
| Editor X3 and AM3 | A way to freeze `Update` in Edit mode | "`SimulationMode`"; the `AM3` issue. |
| Assets (SP4, #140; `assets-scene-export.md` FA1, FA2, FA3, FA5 and `AudioPlugin`'s `apply_audio_settings` and `audio_events`) | Frozen skips `Update`, where the asset feeding glue, the audio feeding glue, `LoadScene`, `apply_audio_settings` and `audio_events` run today | "`SimulationMode`", engine glue never lives in `Update`: delivery, the hot reload swap, FA2, FA3, `apply_audio_settings` and `audio_events` move to `First` after `ASSETS`, and the FA1 request scan to `PostUpdate`; the autoplay unlock stays in `First` and `audio_update` in `Last`. #140 (PR #166) makes the move and cites this section; its schedule choices are the ones in the table. |
| UI (SP6, #142; `ui-mvp.md` `UiPlugin` `Headless` driver) | The headless driver runs at the end of `Update` | The same rule: it moves to `PostUpdate`, in the set `UI` (declared by `ui-mvp.md`, ordered `after_set(PROPAGATE)`). #142 makes the move. |
| Editor (`editor-mcp-mvp.md` lines 284, 796 and 968) | Say a consumed keyboard or pointer event never reaches `InputState` (the event-flow sketch, the ED8 acceptance, the editor's AM2 code issue) | **This spec wins** until SP8 (#149) patches those three lines: a consumed press, wheel or cursor move never reaches `InputState`, a release and `CursorLeft` always do, and a consumed cursor move becomes one `CursorLeft` ("The editor's raw-event hook"). |
| ECS scheduler (SP2, #138; `ecs-scheduler.md` parallel executor, "Open question 12" and the `exitium_tasks` process pool) | Who installs `TaskPool::set_default`, which schedules are `Parallel`, where `mark_frame` is called and the `frame` span opened | "Executors and the thread pool": the facade's `ThreadingPlugin` (F4) installs the pool and reports `ResolvedBudget::env_warning` (`tasks-job-system.md`, "Thread budget", is edited to say so by #184); `Update` and `PostUpdate` are `Parallel`, the other eight `SingleThreaded`; `run_frame` opens the `exitium_app::frame` span and calls `mark_frame()` once per call (feature `profiling`, edge `exitium_app -> exitium_profiler`, no edge to `exitium_tasks`). |
| Editor D9 and "MCP / editor surface" | The `app_*` and `input_inject` presets are replaced by `play_*` and `ecs_send_event` of `InjectedInput` | "MCP / editor surface, Tool names": no preset is built. |
| Editor, "Other edits to existing issue bodies" | The editor reads `PrimaryWindow` and `WindowInfo` and installs the hook through `PlatformPlugin` | "MCP / editor surface, Editor surface". |
| UI (SP6, `ui-mvp.md`; #175, the cross-spec row "`app-platform.md` amendment #177") | The platform side of `TextInput`: (1) committed text, (2) IME enable and disable, preedit, commit and the cursor area in logical px, (3) clipboard write and paste as an event, (4) a press-or-repeat edge for Backspace, Delete, arrows, Home and End, (5) the same events through input injection, (6) a request to show or hide the on-screen keyboard | "Text input, IME and clipboard", item by item. **(1)** `InputEvent::Text` and `ImeCommit`, delivered as `TextEvent::Commit` by `TextInputState::events()` in `First`. **(2)** `TextInputControl::enabled` (the switch), `TextInputControl::ime_area: Option<ImeArea>` (logical px), `InputEvent::ImePreedit { text, cursor: Option<(u32, u32)> }` delivered as `TextEvent::Preedit` (same fields as the UI's `UiTextEvent::Preedit`), and `ImeCommit`. **(3)** `TextInputControl::set_clipboard_text(&str)` and `InputEvent::Paste`, delivered as `TextEvent::Paste` (always an event, on both targets). **(4)** `InputEvent::KeyRepeat` and `TextEvent::Key { key, repeat, mods }` for **every** key (so the arrow keys' repeat also feeds `nav` y), and the platform detects the paste chord itself, so the glue does not map Ctrl+V. **(5)** the five variants are injectable through `InjectedInput`. **(6)** `TextInputControl::keyboard_visible` (data; the consumer is SP15). The UI names no platform type, and F3 converts. |
| UI (`ui-mvp.md`, cross-spec rows "SP3 gamepad, #139 and #177" and "stale text") | Gamepad state for the glue: D-pad and left-stick edges with a 0.5 threshold, confirm, back and two shoulder buttons as edges; "if SP3 lacks any, #177 adds it"; and the two stale sentences that called pad-driven UI navigation a UI non-goal | **Nothing is lacking, and #177 adds none.** `GamepadState::buttons(pad)` gives `just_pressed` edges for `DPadUp` to `DPadRight`, `South` (confirm), `East` (back) and `LeftBumper` and `RightBumper` (page), and `left_stick(pad)` gives the processed stick, so the glue computes the 0.5 crossing and owns the pad's repeat. Both stale sentences ("Non-goals" and the end of "Gamepad") are replaced in this PR. |
| UI (`ui-mvp.md` open question 17, the gamepad text entry default) | The glue shows the platform's overlay keyboard when a field gains focus on a pad | "The on-screen keyboard": a request flag, no backend in the MVP, consumed by `exitium_steam` (SP15). Open question 20 records what SP15 decides. |
| Editor (`editor-mcp-mvp.md` ED8, SP8 #149) | egui-winit's own IME and text fields next to the game's | "The editor hook and IME events": the hook can consume `ImeInput` but never `ImeClear`; the platform calls `set_ime_allowed` only on a change. The keyboard-ownership rule is open question 19, for #110 and SP8. |
| Facade glue F2 of this spec | The `First` system that fills `UiInputFrame` | It also reads `TextInputState::events()` for `UiInputFrame::text` (the UI spec's F3 owns that code). |
