# Spec: Assets, scenes, audio and export (Windows exe and web)

- Issue: #111
- Crates: `exitium_assets`, `exitium_scene`, `exitium_audio`, `exitium_cli` (touchpoints: `exitium_serial`, `exitium_reflect`, `exitium_ecs`, the `exitium` facade, `exitium_render`, `exitium_ui`, and `exitium_editor` and `exitium_mcp` through #110)
- Status: draft. Owner-approved: the contract in `docs/specs/jam-mvp.md` (Rust only, WebGPU only on the web, kira for audio, the editor as a feature of the game binary, Windows and Chrome as the only tested targets). Everything else here is the author's proposal. The owner has decided one licensing point: a narrow `deny.toml` exception for kira's MPL-2.0 crate `triple_buffer`. Its ADR is its own PR (AD1, #137) and intake 1 (#156) carries only the `deny.toml` entry (see "Licence decision"). Amended by SP4 (#140) for the full-MVP roadmap (`docs/specs/mvp-roadmap.md`, the plan of record): asset hot reload is restored to the MVP (see "Hot reload"), and the editor and MCP surface follows AM9 of `docs/specs/editor-mcp-mvp.md`. Amended by #183: the round 3 review follow-ups of PR #166, the UI cross-spec fixes of PR #175 (ui-mvp.md, merged by #142) and the export loader contract for Luau (ADR-0007, `docs/decisions/0007-luau-on-wasm-route.md`, merged by #145). Amended by #205: the alignment with data assets and prefabs (SP10, `docs/specs/data-assets-prefabs.md`, #146): the `Data` and `Prefab` asset kinds, prefab instances in scene files, and the scene API plumbing they need. SC1 to SC5 are unchanged in scope. Amended by #248: how `play_stop` discards the scene loads the game left pending (`SceneLoadHook` in `exitium_scene`, the discard rule of the "Scene loading" row, the new issue FA6).

## Goal

Specify everything a game needs between "a file on disk" and "a running game that can be shipped": how assets are named, loaded and decoded on Windows and in the browser; how a scene is saved to and loaded from a text file through reflection; how sound and music play, including the browser's autoplay rule; how a file edited on disk reaches a running native game (hot reload) and what the web does instead; and how `exitium new` and `exitium export` create a game project and package it as a zipped Windows exe or an itch.io-ready web build.

Four crates are involved. `exitium_assets`, `exitium_audio` and `exitium_scene` are runtime crates (they build for wasm32). `exitium_cli` is native Windows only (already in `NATIVE_ONLY`). By cross-spec ruling (a) and rule C1, none of the three runtime crates has an edge to another runtime crate. Loaded data reaches render, audio and UI through glue in the `exitium` facade, which this spec describes as a contract and files as facade issues.

## Non-goals

- Streaming audio, MP3 and other codecs, JPEG and WebP, texture compression, atlas packing, a pack file, a content hash cache. This spec does not build them, and the design leaves their path open.
- Other specs own these, and `docs/specs/mvp-roadmap.md` restores them to the MVP: Luau (SP9), data assets and prefab variants (SP10, #146, `docs/specs/data-assets-prefabs.md`; a scene places prefab instances, see "Instances in a scene file" below), and the binary container for saves (#24, SP14). Scenes here are text only. This spec says where each plugs in: the `AssetKind` variants a later kind adds, and the rules every reload consumer follows ("Hot reload").
- On the web: file watching (a browser has none), and live-patching a running world from a changed scene file on any target. Both are explained in "Hot reload".
- `AssetRef<T>`. The MVP uses plain `Guid` fields (decision D1). The typed wrapper is a later, additive change.
- Building the MCP tools, editor panels and commands. #110 builds them. This spec lists the plain Rust functions they call and the behaviour they must expose ("MCP / editor surface"). It files no issue in `exitium_mcp` or `exitium_editor`.
- The default engine font, the facade re-export lists, `DefaultPlugins` entries and the sample game. They are facade work (render-v1.md open question 7, app-platform.md F3).
- Publishing to itch.io (`butler`), Steam, release workflows, macOS and Linux export, installers, code signing.
- Spatial audio, audio effects (reverb, filters), audio ducking, voice stealing. kira supports them and the API leaves room.

## Design

### Decisions at a glance

| Id | Decision | Why |
|---|---|---|
| D1 | An asset reference in a component is a plain `Guid`. No `AssetRef<T>` in the MVP. | Core is frozen and `AssetRef<T>` in `exitium_assets` would need an edge from render and ui (C1). Render's `Sprite.image` and the UI's image and font fields are already `Option<Guid>`. This settles reflect-model.md open question 13 and render-v1.md open question 1. |
| D2 | One manifest file, `assets/assets.manifest`, in the text format, maps `Guid` to path, kind and import settings. | The web cannot list a directory. One sorted text file diffs well and is the allow-list for loading and for export. |
| D3 | The loader decodes and **hands the payload to the consumer**; it keeps no copy. | Render keeps the GPU copy, audio keeps the frames. A retained CPU copy would double memory for every texture. |
| D4 | Native: two worker threads read and decode. Web: `fetch`, then decode on the main thread under a per-frame time budget. | The web has no threads in the MVP. Native decode must not stall a frame. |
| D5 | Formats: PNG; WAV and Ogg Vorbis; TTF and OTF; UTF-8 text. | Permissive licences, pure Rust, wasm32. Everything else is an open question. |
| D6 | A scene is a reflected text file: a list of entity records with `@label` ids and tagged components. Loading is atomic. | Uses the serial hooks exactly as designed (serial-text-format.md, "References"). Agents and humans both edit it. |
| D7 | `exitium_scene` has **no edge to `exitium_app`**. Plugins and resources are registered by the facade glue. | The scene API is functions over `&World` and `&TypeRegistry`. Dropping the edge lets the scene lane run beside the `exitium_app` spine (R3). This refines the roadmap's known-wiring line. |
| D8 | Audio is kira with default features off. No kira type is public. On the web the audio device is created at the first user gesture. | kira is the owner's choice. Hiding it keeps the engine's audio API independent of the library. Browsers keep an `AudioContext` created before a gesture suspended. |
| D9 | The CLI uses no `clap` and no TOML or JSON crate. The project file is text format read through `exitium_serial`'s syntax tree. Archives are written with the `zip` crate. | Two subcommands do not need a parser crate. One grammar for every authored file. `Compress-Archive` on Windows PowerShell 5.1 writes backslash paths that break on the web. |
| D10 | Web export needs `wasm-bindgen-cli` at exactly the locked `wasm-bindgen` version, **0.2.130**. No CI change is required. | The `wasm-bindgen` schema must match the library in the wasm file. |
| D11 | Hot reload is a std polling thread (default 4 Hz) that stats only the **loaded** assets. Native only. No `notify`, no new dependency. On the web there is no watcher, and an explicit `reload` still works. | The budget is 500 ms from file write to texture on screen; a 250 ms poll plus decode fits (about 484 ms worst case at 2,000 loaded assets, and the formula in "Latency budget" says where it stops fitting). Nothing to add to `Cargo.lock`, `deny.toml` or the wasm tree. Watching only loaded assets means editor temp files and unregistered files cost nothing. |
| D12 | A reload that fails never replaces a good value. The asset stays `Ready`, the consumer keeps its copy, and the error is reported. A consumer swaps a reloaded value at one point in the frame. | Saving a half-written file is the normal case for an agent or an editor. The running game must not lose a texture, a tree or a pipeline because of it. |
| D13 | A reload is the same `Loaded` item as a first load, with `generation >= 2`. The server re-reads files. What a reload means is the consumer's: textures and fonts replace, clips replace for new plays, `.ui` trees swap, scenes only notify. | One path for every kind, so data assets (SP10), scripts (SP9) and any later kind need no change in this crate. |

### Crate map

```
exitium_assets/ (paths relative to src/ except examples/)       Stage 1 unless marked
  lib.rs
  path.rs        AssetPath, AssetKind, extension table
  error.rs       AssetError
  registry.rs    AssetInfo, ImageSettings, AssetRegistry, Guid minting
  image.rs       PNG decode, edge bleed, PNG encode
  audio.rs       WAV and Ogg Vorbis decode
  font.rs        font validation, UTF-8 text
  source.rs      AssetSource trait (read; stat from A6), Stamp, FsSource, MemorySource   (native)
  server.rs      AssetServer, Clock, states, Loaded, Payload, limits; HotReload, HotReloadState, WatchKey (both targets)   (native threads)
  web.rs         fetch source and budgeted decode                    (wasm32)
  native.rs      scan, copy-in, downscale, atomic write, trash       (not wasm32)
  manifest.rs    Manifest, read and write on the text format         Stage 2, feature `manifest`
  edit.rs        import, rename, remove, settings, undo records      Stage 2, feature `manifest`
  watch.rs       polling watcher thread, the watch set, WatchEvent      Stage 1 (not wasm32)
  plugin/        AssetPlugin, AssetStatus, AssetSettings, events, poll and reload systems   Stage 2, feature `plugin`
  examples/      assets_demo.rs, web/index.html, fixtures

exitium_audio/ (paths relative to src/ except examples/)        Stage 1 unless marked
  lib.rs   clip.rs (ClipData, ClipId)   engine.rs (AudioEngine, buses, voices, music, state)
  plugin/  AudioPlugin, ClipStore, AudioSettings, AudioStats, events    Stage 2, feature `plugin`
  examples/audio_demo.rs, examples/web/index.html

exitium_scene/ (src/)                                           Stage 2 only
  lib.rs   components.rs (Name, SceneMember, Scenes)   label.rs   write.rs   parse.rs   instantiate.rs   refs.rs (TextRefs)   error.rs
  load_hook.rs   SceneLoadHook, DiscardedLoads (#248: the editor's way to drop the facade's pending loads, no crate edge)
  (SP10 adds the prefab modules after SC5, `prefab/`, `instance/`, `patch`, `refresh`: data-assets-prefabs.md "Prefabs in `exitium_scene`")

exitium_cli/ (src/, and template/ beside it)                     Stage 4, native only
  main.rs  args.rs  project.rs  new.rs  export/{mod,stage,zip,windows,web,tools}.rs  serve.rs      (template/ holds the embedded files)
```

### Assets

#### Identity

- **`Guid`** (from `exitium_core`) names an asset for good. It survives a rename, a move and a re-import. A saved scene stores the `Guid`, never the path.
- **`AssetPath`** is a validated `String`, relative to the asset root, `/`-separated. Rules: ASCII letters, digits, `_`, `-`, `.` and `/` only; no empty, `.` or `..` segment; no segment that starts with `.`; at most 200 bytes; no two paths in one manifest that differ only by case (Windows is case-insensitive and the web is not, so the exporter would otherwise ship a game that works only on one of them); the name `assets.manifest` is reserved. `AssetPath::sanitize(file_name)` returns a legal suggestion (`Hero Portrait (1).png` becomes `hero_portrait_1.png`), used by the import error message. The restriction keeps URLs, zip entries and Windows names safe without escaping.
- **`AssetKind`** is chosen by extension (case-insensitive): `png` is `Image`; `ttf`, `otf` are `Font`; `wav`, `ogg` are `Audio`; `scene` is `Scene`; `txt`, `ui` are `Text`; **`data` is `Data` and `prefab` is `Prefab`** (SP10, added by its issue AK1, `docs/specs/data-assets-prefabs.md`). `Scene`, `Text`, `Data` and `Prefab` are all UTF-8 text payloads (`Payload::Text`). They are separate kinds so tools can list scenes, data assets and prefabs, and so that `Data` and `Prefab` each have **one consumer** that drains the kind with `take_loaded(kind)` ("Hand-off to consumers"). SC1 to SC5 and the stage 1 and 2 assets lane do not depend on the two kinds: AK1 adds them after AP4 as two `#[non_exhaustive]` variants and the two extension rows. A `.ui` file holds the text form of a `UiDocument` (ui-mvp.md, "Markup and hot reload"; the plugin also accepts a bare `UiNodeDesc` as the root, read as a one-root document); the UI plugin, not this crate, parses it. `AssetKind` is `#[non_exhaustive]`: data assets and prefabs (SP10, `Data` and `Prefab` above), scripts (SP9) and user shaders (SP12, if it adds them) are other specs' kinds, each adding a variant and an extension row, and hot reload needs nothing else from them.
- **Minting.** `exitium_core` has no random source (its `guid.rs` says the asset database mints them). `AssetRegistry::mint(path)` returns a UUID-shaped value (version nibble 8, variant bits `10`) from FNV-1a 128 over `path`, a zero byte and a `u32` attempt counter, and increments the counter while the value is already in the registry. It is deterministic, needs no crate, and is pinned by golden vectors. The same path in two projects mints the same value, which is harmless: a `Guid` is only meaningful inside one project.

```rust
pub enum AssetKind { Image, Font, Audio, Scene, Text /* , Data, Prefab: added by SP10's AK1 */ }
pub enum ImageFilter { Linear, Nearest }
pub struct ImageSettings { pub filter: ImageFilter, pub mips: bool, pub edge_bleed: bool }   // Linear, true, true; pixel art: Nearest, false, false
pub struct AssetInfo { pub guid: Guid, pub path: AssetPath, pub kind: AssetKind, pub image: Option<ImageSettings> }   // `image` is Some only for Image

pub struct AssetRegistry { /* BTreeMap<AssetPath, Guid>, HashMap<Guid, AssetInfo> */ }
impl AssetRegistry {
    pub fn get(&self, guid: Guid) -> Option<&AssetInfo>;
    pub fn guid_of(&self, path: &AssetPath) -> Option<Guid>;
    pub fn iter(&self) -> impl Iterator<Item = &AssetInfo>;                       // sorted by path
    pub fn mint(&self, path: &AssetPath) -> Guid;                                  // see Minting; does not insert
    pub fn register(&mut self, path: AssetPath, kind: AssetKind) -> Result<AssetInfo, AssetError>;   // mint, then insert
    pub fn insert(&mut self, info: AssetInfo) -> Result<(), AssetError>;          // duplicate guid, path, case-clash, kind/extension mismatch
    pub fn rename(&mut self, guid: Guid, to: AssetPath) -> Result<(), AssetError>; // the Guid stays
    pub fn remove(&mut self, guid: Guid) -> Option<AssetInfo>;
    pub fn set_image_settings(&mut self, guid: Guid, s: ImageSettings) -> Result<ImageSettings, AssetError>;  // returns the old value
}
```

`ImageSettings` maps to render's `TextureDesc` in the facade glue (`filter`, address mode `Clamp`, `mips`). `edge_bleed` is applied by the decoder (below).

#### The manifest (Stage 2, feature `manifest`)

```
%exitium-text 1 root exitium_assets::Manifest
(
  assets: [
    (
      guid: "0b1c2d3e-4f50-8061-a273-8495a6b7c8d9",
      path: "scenes/main.scene",
      kind: Scene,
      image: None,
    ),
    (
      guid: "67e55044-10b1-826f-9247-bb680e5fe0c8",
      path: "sprites/hero.png",
      kind: Image,
      image: Some((filter: Nearest, mips: false, edge_bleed: false)),
    ),
  ],
)
```

This is the writer's exact output (serial-text-format.md "Writer: canonical output"): every field is written, a record whose members are not all leaf-like is broken (`image: Some(..)` is not leaf-like) and a flat record would pass column 100 here anyway, entries are sorted by path (`scenes/main.scene` before `sprites/hero.png`), and the trailing commas are the writer's.

`Manifest { assets: Vec<AssetInfo> }` derives `Reflect`, so the text, the schema and the MCP view come from reflection (design rule 2). **How `AssetPath` reflects:** it is a hand-written `Value` kind with an invariant (reflect-model.md, "Value kinds with an invariant"), stable name `exitium_assets::AssetPath`, `repr: String`, no text form, implemented in the `manifest` feature. Every write routes through `AssetPath::new`, so a path that breaks the rules can never be stored: `set_value`, `from_reflect`, `apply` and the text binder all fail with `ValueError::Invalid`, which serial reports as `InvalidValue` at the literal's span (`value "../x.png" is not valid for type AssetPath`). A transparent `String` wrapper would have skipped the rules on manifest load. Because the type cannot hold a bad path, `AssetRegistry::insert` has no path error; it reports duplicates, case clashes and a kind that does not match the extension. The schema hash sees `String` only. Entries are written sorted by path (UTF-8 byte order), so a diff shows one changed line per change. A manifest is read with `UnknownFields::Warn` (an older build reads a newer file). Loading validates every `AssetInfo` through `AssetRegistry::insert` and reports all failures at once. On native a missing manifest is an empty registry (a fresh project). On the web a missing manifest is `ManifestState::Failed` and the game shows it. The CLI reads the same file through the syntax tree only (see "CLI").

#### Loading

```rust
pub struct AssetConfig {
    pub root: PathBuf,                    // native. discover(): $EXITIUM_ASSET_DIR, else <exe dir>/assets if it exists, else <cwd>/assets
    pub web_base: String,                 // web, "assets", relative to the page
    pub threads: u8,                      // native, default 2
    pub limits: AssetLimits,
    pub auto_register: bool,              // default false. true: an unknown path under `root` is registered on first request (examples, tests)
    pub max_undelivered_bytes: usize,     // default 128 MiB: workers pause above this
    pub max_fetches: u8,                  // web, default 6 in flight
    pub decode_budget_ms: f32,            // web, default 4.0: decode at least one asset per frame, more while under budget
    pub hot_reload: HotReload,            // native only, default off ("Hot reload")
    pub max_reload_deliveries: u8,        // default 2: reload payloads that `take_loaded` releases per frame
    pub max_reload_bytes: usize,          // default 16 MiB: decoded bytes of reload payloads that `take_loaded` releases per frame (at least one payload always)
}
pub struct AssetLimits { pub max_file_bytes: usize /*64 MiB*/, pub max_image_dim: u32 /*8192*/, pub max_audio_frames: u32 /*16 Mi*/, pub max_text_bytes: usize /*16 MiB*/ }

pub enum AssetState { Unloaded, Loading, Ready, Failed(AssetError) }
pub enum Payload { Image(DecodedImage), Font(Vec<u8>), Audio(DecodedAudio), Text(String) }
pub struct DecodedImage { pub width: u32, pub height: u32, pub rgba8: Vec<u8> }   // straight alpha, sRGB-encoded, row-major, top-left origin: render's ImageData
pub struct DecodedAudio { pub sample_rate: u32, pub frames: Vec<[f32; 2]> }      // mono is duplicated
pub struct Loaded { pub guid: Guid, pub kind: AssetKind, pub payload: Payload, pub generation: u32 }   // generation 1: first load; 2 and up: a reload

impl AssetServer {
    pub fn new(config: AssetConfig, registry: AssetRegistry) -> AssetServer;   // native: FsSource over `config.root`; web: fetch. Uses WallClock
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_source(config: AssetConfig, registry: AssetRegistry, source: Arc<dyn AssetSource>) -> AssetServer;   // A4: the tests build a server over `MemorySource`. Uses WallClock
    pub fn with_clock(config: AssetConfig, registry: AssetRegistry, clock: Arc<dyn Clock>) -> AssetServer;   // A8b: tests inject a manual clock
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_parts(config: AssetConfig, registry: AssetRegistry, source: Arc<dyn AssetSource>, clock: Arc<dyn Clock>) -> AssetServer;   // A8b: both injected; the A8b, A9 and FA1 tests use it. On native `new`, `with_source` and `with_clock` are `with_parts` with the other half defaulted
    #[cfg(not(target_arch = "wasm32"))]
    pub fn epoch(&self) -> SystemTime;                                   // A8b: the `SystemTime` recorded when the server was built ("The clock"); tests script `Stamp`s as `epoch() + d`
    pub fn registry(&self) -> &AssetRegistry;      pub fn registry_mut(&mut self) -> &mut AssetRegistry;
    pub fn request(&mut self, guid: Guid) -> AssetState;                 // idempotent: starts a load when Unloaded
    pub fn request_path(&mut self, path: &str) -> Result<Guid, AssetError>;
    pub fn state(&self, guid: Guid) -> AssetState;
    pub fn retry(&mut self, guid: Guid);                                 // Failed to Loading
    pub fn retry_after(&mut self, guid: Guid, delay: Duration);          // `retry(guid)` when the server's clock passes now + delay; `poll` runs it. `forget` or a later `retry` or `request` cancels it. Used by the FA1 glue (A8b)
    pub fn forget(&mut self, guid: Guid);                                // Ready to Unloaded; the consumer drops its own copy
    pub fn reload(&mut self, guid: Guid) -> bool;                        // re-read a Ready asset, both targets ("Hot reload"); false when Unloaded or Failed
    pub fn reload_all(&mut self, kind: Option<AssetKind>) -> usize;      // every Ready asset, optionally of one kind; returns how many started
    pub fn reload_pending(&self, guid: Guid) -> bool;                    // server-wide: true while any reload job of the `Guid` is queued, running, waiting on a timer (a read retry or a settle wait) or marked dirty, or an undelivered reload payload waits, whoever asked for it. FA3 uses it to know that a chain is over, never to decide whether to call `reload`
    pub fn generation(&self, guid: Guid) -> u32;                         // 0 Unloaded, 1 after the first load, +1 per successful reload
    pub fn last_reload_error(&self, guid: Guid) -> Option<&AssetError>;  // cleared by the next successful reload
    pub fn poll(&mut self);                                              // once per frame, main thread: collect finished jobs (and, native, the watcher's changes)
    pub fn take_loaded(&mut self, kind: AssetKind) -> impl Iterator<Item = Loaded> + '_;   // each payload is delivered exactly once
    pub fn take_loaded_guid(&mut self, guid: Guid) -> Option<Loaded>;   // for a consumer that owns specific Guids (several consumers share `Text`)
    pub fn pending(&self) -> usize;                                      // Loading plus undelivered
    pub fn stats(&self) -> AssetStats;
}
```

State machine: `Unloaded --request--> Loading --> Ready | Failed(e)`; `Failed --retry--> Loading`; `Ready --forget--> Unloaded`. `Ready` means the payload has been decoded and queued for delivery. After `take_loaded` hands it out the server holds only the state. Unloading is manual in the MVP (no reference counts): the facade glue calls `forget` and destroys the texture or clip when a game asks.

**The clock.** `pub trait Clock: Send + Sync { fn now(&self) -> Duration }` (time since the server was built). `WallClock` is the default (`std::time::Instant` on native, `web_time::Instant` on wasm32) and is **wall time, never the app's `Time`**: `Time` does not advance in `SimulationMode::Frozen` (app-platform.md, SP3 #139), so a timer on it would never fire in Edit mode. Every timer of this crate (the reload read retry, `retry_after`, the settle wait) runs on this clock from `poll`, which runs in `First` in every mode. Tests inject a manual clock.

**Comparing the clock with a file stamp (native).** A `Stamp.modified` is a `SystemTime` and `Clock::now()` is a `Duration`, so the server records `epoch: SystemTime = SystemTime::now()` when it is built (`AssetServer::epoch()`) and treats `epoch + clock.now()` as "now" whenever it compares the two. Tests build their `MemorySource` stamps as `server.epoch() + d` and advance the manual clock, so the settle wait is testable with no real sleep. `WallClock` is monotonic and the file system clock is not, so a system clock change moves the comparison; the only effect is that one settle wait is too short or too long (a stamp in the future skips the wait, "Reload flow").

**The settle wait is a not-before time that `poll` checks, never a sleep.** A worker never sleeps. The reload job starts by taking the stamp. It computes `age = (epoch + clock.now()).duration_since(modified)`; an `Err` means the stamp is in the future, and then there is no wait. When `age < settle_ms`, it reads nothing and returns `Outcome::Wait { until }` with `until = clock.now() + (settle_ms - age)` (a clock time, `Duration` arithmetic only: `modified - epoch` is never taken, because it is negative for a file saved before the server was built, and `SystemTime::duration_since` returns `Err` for that). `poll` keeps that job in the same timer list as the read retries and `retry_after`, and puts it on the worker queue when `clock.now() >= until`. The same return serves the restart after a stamp moved during a read ("Reload flow"). A stamp older than `settle_ms` or in the future does not wait. The restart uses the same formula with the stamp it just took.

`AssetError` is `Clone` and `#[non_exhaustive]`: `NotRegistered`, `BadPath(String)`, `NotFound { path }`, `Io(String)`, `Http { status }`, `Network(String)`, `TooLarge { what, size, max }`, `Decode { kind, message }`, `Unsupported { what }`, `Utf8`, and, from SP10's AK1, `InUse { referrers: Vec<Guid> }` (`remove_asset` refuses a `Data` or `Prefab` asset that others name, "MCP / editor surface"). Every message says what failed and what to do (`image is 9000 x 4000, the limit is 8192; downscale it, import does this for you`).

Requesting an asset needs `&mut AssetServer`. A scene load returns the `Guid`s it references (below) and the glue requests them. For assets that components reference later (an inspector edit), render's and UI's glue request any `Guid` that is not in their store, once per `Guid` until it fails.

#### Native source and the worker threads

`AssetSource` is a blocking trait (`fn read(&self, path: &AssetPath) -> Result<Vec<u8>, AssetError>`, `Send + Sync`) with `FsSource { root }` and `MemorySource` (tests). `read` enforces `max_file_bytes` before reading (file length). **A6 adds `fn stat(&self, path: &AssetPath) -> Result<Stamp, AssetError>`** to the trait, with `pub struct Stamp { pub modified: SystemTime, pub len: u64 }` in `source.rs`: `FsSource` implements it with `fs::metadata`, and `MemorySource` makes it scriptable (`set(path, bytes)` moves the stamp, `set_stamp(path, Stamp)` and `fail_reads(path, error, n)` let a test move the stamp between a read and the next stat, or fail a read). A8a (the stamp per `Ready` asset), A8b (settle wait, re-stat) and A9 (watcher) all build on it, so none defines it. A worker takes a job (guid, path, kind, settings), reads, decodes and sends `Done { guid, outcome }` over an `mpsc` channel, where `outcome` is `Outcome::Ready { payload, stamp }`, `Outcome::Failed(AssetError)` or (from A8b) `Outcome::Wait { until }` ("The clock"). `poll` drains the channel on the main thread. `Drop` stops and joins the workers. Back-pressure: a worker waits while undelivered payload bytes exceed `max_undelivered_bytes`. The only shared state is the job queue (`Mutex` plus `Condvar`), an atomic byte counter, the channel and, from A8b, the read-only `Arc<dyn Clock>` and `epoch` that a worker reads to decide whether a stamp is too young ("The clock"). Workers never see the world, the registry or a consumer.

#### Web source

On `wasm32` there is no `AssetSource` and no thread. `request` calls `window.fetch(url)` from `wasm_bindgen_futures::spawn_local`, where `url = web_base + "/" + path`. Up to `max_fetches` run at once. A response that is not `ok` is `Http { status }`; a thrown error is `Network`. The body becomes a `Vec<u8>` and is pushed into a `Mutex<VecDeque>` (uncontended: one thread). `poll` decodes from that queue: at least one asset per frame, then more while `decode_budget_ms` has not elapsed (`web_time::Instant`). A single large decode can still exceed the budget. Chrome budget: a 2048 x 2048 PNG decodes in at most 400 ms (see "Performance"). Web workers for decoding need threads and are out of the MVP.

The server type holds only `Send + Sync` data on both targets (`Mutex` wrappers, no `Rc`), so it can be an ECS resource (`Resource: Send + Sync`).

#### Decoders

All decoders are pure functions on `&[u8]` plus limits, so tests and benchmarks need no server.

| Kind | Crate | Accepts | Output | Errors |
|---|---|---|---|---|
| Image | `png` 0.18 | PNG, any colour type and bit depth, interlaced, tRNS. Only the default image of an APNG. Gamma and ICC chunks are ignored: pixels are treated as sRGB. | `DecodedImage` | dimension over `max_image_dim` is `TooLarge`; corrupt data is `Decode` |
| Audio | `hound` 3.5, `lewton` 0.10 | WAV PCM 8, 16, 24, 32 bit and float 32; Ogg Vorbis. 1 or 2 channels. Sample rate 8,000 to 192,000 Hz. | `DecodedAudio` (`i16` and others scaled to `[-1, 1]`) | more than 2 channels is `Unsupported`; over `max_audio_frames` is `TooLarge` (16 Mi frames, about 6 minutes at 44.1 kHz) |
| Font | `skrifa` 0.40 (see "Font validation" below) | One TrueType or OpenType face. A `.ttc` collection is rejected. | The original bytes, after `validate_font` succeeds | invalid is `Decode`; over 16 MiB is `TooLarge` |
| Scene, Text | std | UTF-8, a leading BOM is dropped | `String` | invalid UTF-8 is `Utf8` |

`image::decode_png` writes straight into the final `Vec<u8>` (one allocation), expands palettes, grey and 16-bit data to RGBA8, and then, when `edge_bleed` is set, **bleeds colour into fully transparent pixels**: it repeats 8 passes, each copying the colour of a neighbouring pixel with non-zero alpha into a transparent pixel (alpha stays 0). This removes the dark fringe that linear filtering and mips show at sprite edges, which resolves render-v1.md open question 5 without a premultiplied pipeline. It is a no-op for an image with no transparent pixel. Pixel art turns it off together with `Nearest` filtering. `image::encode_png(width, height, rgba8)` is the one encoder, used for screenshots (render returns RGBA8 and does not encode, render-v1.md).

Decode is the whole cost of "decoding fonts": render's `FontStore::insert_font(guid, bytes)` rebuilds the face itself. The assets crate only guarantees the bytes are a font, so a bad file fails at load with a path and not later inside the shaper.

**Font validation (RUSTSEC-2026-0192, #292).** `ttf-parser` is marked unmaintained, with no fix, and its advisory names `skrifa` as the replacement. `validate_font` therefore uses `skrifa`, not `ttf-parser`. It is the same dependency family that render's text stack already compiles for wasm32 (`cosmic-text` 0.19 depends on `skrifa` 0.40), so it adds no new package to `Cargo.lock` (licence `MIT OR Apache-2.0`; "Dependencies" has the row). `validate_font(bytes: &[u8]) -> Result<(), AssetError>` returns `Decode` unless all of these hold, in this order:

1. `skrifa::FontRef::new(bytes)` succeeds. It reads the sfnt table directory and accepts the TrueType (`0x00010000`), `OTTO` (CFF) and `true` versions. It rejects a `ttcf` collection and any other magic, so the "Not `.ttc`" rule is now enforced by the bytes and not only by the file extension.
2. The table directory is sorted by tag in ascending order (`font.table_directory().table_records()`, compare `tag()`). The OpenType spec requires it, and `ttf-parser` finds tables by binary search, so on an unsorted directory it can report an existing table as missing. `skrifa` falls back to a linear scan and would accept it, so the check is explicit.
3. The `head`, `hhea` and `maxp` tables are present and parse (`TableProvider::head`, `hhea`, `maxp`).
4. `head.units_per_em` is in `16..=16384`, and `head.index_to_loc_format` is 0 or 1.
5. `maxp.version` is `Version16Dot16::VERSION_0_5` (`0x00005000`, CFF) or `VERSION_1_0` (`0x00010000`, TrueType), and `maxp.num_glyphs` is at least 1.

Rules 2 to 5 are what `ttf_parser::Face::parse` 0.25.1 checked, read from its source: a sorted directory (`RawFace::table` binary search), `head`, `hhea` and `maxp` present, `Table::parse` for `head` (`units_per_em` in that range, `indexToLocFormat` 0 or 1) and for `maxp` (version `0x5000` or `0x10000`, non-zero glyph count). Rule 1 is the one intended difference: `Face::parse(bytes, 0)` accepts a `.ttc` and reads its first face, which the spec never wanted. Nothing else is read, so a font with a broken `glyf`, `loca`, `cmap` or `name` table passes validation and fails later in the shaper; this was already so before.

Checked on 2026-11-30 with a scratch crate outside the repo (`skrifa` 0.40.0 with `default-features = false, features = ["std"]`) on the host and on `wasm32-unknown-unknown`. On Windows system fonts, `arial.ttf` and `segoeui.ttf` pass in both parsers, `msgothic.ttc` is `Decode` in `skrifa` and accepted by `ttf-parser`, and a text file is `Decode` in both. Patching `arial.ttf`: `indexToLocFormat` 7, `maxp` version 3.0 and `units_per_em` 8 are `Decode` in both; swapping two directory records is `Decode` with the rule-2 check (`ttf-parser` happened to accept that particular swap, which is why the rule is explicit and not left to it).

**Truncation.** Validation reads only the table directory and the three tables `head`, `hhea` and `maxp`. Let `end` be the largest `offset + length` of those three records. A file cut at any length below `end` is `Decode`; a file cut at `end` or later still validates in both parsers (a missing tail `glyf` or `name` is not noticed here). On `arial.ttf` `end` is 520 of 1,045,956 bytes, and the sweep over every length below it was `Decode` in both parsers. A3's tests use the sweep and the cut-at-`end` acceptance, plus the cases above on the OFL fixture: a collection built by prefixing a `ttcf` header, a text file, a swapped pair of directory records, a zeroed `head` table, `units_per_em` of 8 and of 16385, `indexToLocFormat` of 7, `maxp` version 3.0, and a zero glyph count.

#### Hand-off to consumers

`take_loaded(kind)` is how each consumer gets its data, so each facade glue system takes its own kind and nothing is cloned:

| Consumer | Takes | Does |
|---|---|---|
| Render glue | `Image`, `Font` | `TextureStore::insert(guid, ImageData { size, rgba8 }, TextureDesc)` and `FontStore::insert_font(guid, bytes)` (render-v1.md D3). `insert` queues the image for upload and render's `flush` system uploads it under its own per-frame cap (render-v1.md, "Textures", "Upload queue"); a loading screen, a test or an agent that must see the texture now uses `TextureStore::{pending, is_ready, flush_all}`, or a screenshot's default `wait_for_uploads`. A `Guid` that is already stored is **replaced** in place (same handle), which is what a reload relies on |
| Audio glue | `Audio` | `ClipStore::insert(guid, ClipData { sample_rate, frames })` |
| Scene glue | `Scene` | parse and instantiate (below) |
| The facade glue for `.ui` (ui-mvp.md **F2**); whoever requested it for the rest | `Text` | F2 picks the `.ui` payloads among the `Text` payloads by the path's extension, takes them with `take_loaded_guid` and fills the `UiMarkupStore` resource (an entry of `{ text, generation }` per `Guid`, ui-mvp.md "Markup and hot reload"). The UI plugin then parses the stored text (`ui_markup`). `exitium_ui` has no edge to this crate (C1), so it never takes a payload itself |
| Data glue (SP10, FD1) | `Data` | `take_loaded(AssetKind::Data)` and `DataStore::load_text` (`data-assets-prefabs.md`, "Facade glue"). The kind has one consumer, so it drains the kind and needs no `take_loaded_guid` |
| Prefab glue (SP10, FD2) | `Prefab` | `take_loaded(AssetKind::Prefab)` and `PrefabStore::load_text`. One consumer, as for `Data` |

A payload nobody takes stays queued. The plugin warns once per kind after 120 frames and `AssetStats.undelivered_bytes` shows it. A reload payload (`generation >= 2`) is handed out the same way, at most `max_reload_deliveries` payloads and `max_reload_bytes` per frame, and what each consumer does with it is in "Hot reload". `Text` has more than one consumer (the UI glue, and later whoever requests a text file), so a consumer that knows its own `Guid`s takes them with `take_loaded_guid` instead of draining the kind. `Data` and `Prefab` are kinds of their own because each has one consumer, so they are drained with `take_loaded(kind)`; SP10 says why `take_loaded_guid` is not needed for them.

#### Native-only helpers (`native.rs`, not wasm32)

Pure file functions used by import and save (composed in Stage 2): `scan(root, &registry) -> Vec<Unregistered { path, kind }>` (files under `root` not in the registry, skipping names that fail `AssetPath`); `copy_in(src, root, dest)`; `downscale_png(rgba, w, h, max_dimension)` (box filter by an integer factor, so no resampling blur; render's `TextureTooLarge` contract in render-v1.md); `write_atomic(root, path, bytes)` (write a temp file in the same directory, then rename); `move_to_trash(root, path) -> PathBuf` (into `<root>/.trash/`, which `scan` skips, so a removal can be undone). Nothing here touches the world.

### Scenes

#### File format

A scene file is text with the header `%exitium-text 1 root exitium_scene::SceneFile` and extension `.scene`. `SceneFile` is **not** a registered reflected type: a generic `from_text` of a scene file returns `UnknownType`, and tools use the scene API instead. The envelope is read and written by this crate; every component is written and read by `exitium_serial` (`write_tagged`, `bind_tagged`).

```
%exitium-text 1 root exitium_scene::SceneFile
(
  entities: [
    (
      id: @main_camera,
      parent: None,
      components: [
        exitium_scene::Name("Main camera"),
        exitium_app::Transform2d(
          translation: (x: 0.0, y: 0.0),
          rotation: 0.0,
          scale: (x: 1.0, y: 1.0),
        ),
        exitium_render::Camera2d(
          scaling: PixelsPerUnit(1.0),
          zoom: 1.0,
          viewport: (
            min: (x: 0.0, y: 0.0),
            max: (x: 1.0, y: 1.0),
          ),
          pixel_perfect: false,
          clear: Some((r: 0.05, g: 0.05, b: 0.08, a: 1.0)),
          layers: 1,
          order: 0,
          active: true,
        ),
      ],
    ),
    (
      id: @hero,
      parent: None,
      components: [
        exitium_scene::Name("Hero"),
        exitium_app::Transform2d(
          translation: (x: 12.5, y: -3.0),
          rotation: 0.0,
          scale: (x: 1.0, y: 1.0),
        ),
        exitium_render::Sprite(
          image: Some("67e55044-10b1-826f-9247-bb680e5fe0c8"), // sprites/hero.png
          rect: None,
          size: None,
          anchor: (x: 0.5, y: 0.5),
          tint: (r: 1.0, g: 1.0, b: 1.0, a: 1.0),
          flip_x: false,
          flip_y: false,
          layer: 2,
          z: 0.0,
          mask: 1,
          visible: true,
        ),
      ],
    ),
    (
      id: @hero_shadow,
      parent: Some(@hero),
      components: [
        exitium_scene::Name("Hero shadow"),
      ],
    ),
  ],
)
```

The example is the writer's exact output for those components (field lists from render-v1.md and app-platform.md as of this spec), so it also loads. The layout rules that produce it, from serial-text-format.md "Layout": a struct is **flat** only when every member is leaf-like and it has at most 4 members (`(x: 12.5, y: -3.0)`, `Some((r: .., g: .., b: .., a: ..))`); anything with a non-leaf member (`Transform2d`, `Camera2d`'s `viewport`) or more than 4 members is **broken**, one member per line with a trailing comma. The envelope's own layout is fixed by this crate: `entities`, each record and each `components` list are always broken, so one component edit is one hunk in a diff. Because every field is written (serial writes defaults too), an agent that writes a scene by hand must also write every field, **unless** the component marks the field `#[reflect(default)]`; the separate issue RA1 does that for render's components (see "Downstream adjustments"), so a hand-written `Sprite(image: Some(".."))` loads, with a `DefaultedField` warning per filled field.

Rules:

- **Envelope.** The root group has a required field `entities`, a list of entity records. An unknown envelope field is a warning (forward compatibility). An entity record has `id` (required, an `@label`), `parent` (`None` or `Some(@label)`, default `None`) and `components` (a list of tagged groups, default empty), and, **from SP10, an optional `prefab`** (`None` or `Some((asset: Guid, patch: ..))`, default `None`: "Instances in a scene file"). The writer always writes `id`, `parent` and `components` for an ordinary record; an instance record has `prefab` instead of `components`. The new field is optional, so every scene file that `write_scene` wrote before SP10 loads unchanged, and "an unknown envelope field is a warning" keeps its meaning. (A hand-written file is different: an `id: @a.b` that loaded before is now `InvalidLabel`, see "Labels".)
- **Labels.** `id: @label` **declares** a label. Every other `@label` in the file is a use and must be declared (`UnknownLabel`, with the closest declared names), **with two exceptions (SP10), both inside an instance patch: (1) the `@label`s inside the patch's values are not checked at parse** (they are checked at bind, and a dead one makes that entry stale, "Instances in a scene file"), **and (2) the `node:` and `removed:` tokens are exempt**: they are prefab-local ids (`node: @root`, `removed: [@weapon]`), not scene labels, so they are not counted as label uses and are never `UnknownLabel`; a token the prefab no longer has is a stale `MissingNode` at bind, like any other stale entry. The wording is `data-assets-prefabs.md`'s ("Instances in a scene", "Parse and load"). Declared labels are unique (`DuplicateLabel`, with the first span). Forward references are fine. The writer derives a label from the entity's `Name`: lowercase, every character outside `[a-z0-9_]` becomes `_`, runs of `_` collapse, empty becomes `e`; a collision appends `_2`, `_3` and so on. An entity without a `Name` is `@e<n>`, where `n` is the 1-based position of **its record** among the file's entity records (an instance record is one record, however many entities it expands to, and its nodes get dotted labels, not `@e<n>`; so the numbers a write assigns and a read-write-read reproduces are the same). Labels are derived on every write, so renaming an entity renames its label (a one-line diff plus its uses). **An authored `id` contains no `.`** (`InvalidLabel`, a parse error; added for SP10, D12 and D14 of `data-assets-prefabs.md`): the derivation above already maps `.` to `_`, so a written label never has one. A dotted label (`@goblin_1.weapon`, `@goblin_1.shield.rim`) is produced only by instance expansion and may appear only as a use, never as an `id`.
- **Components** are tagged groups, `exitium_app::Transform2d(..)`. Each type must be registered with `ReflectComponent`. A type appears at most once per entity (`DuplicateComponent`). A component is written in this order: `exitium_scene::Name` first, then the rest by stable type name (UTF-8 bytes). `Name` is a plain tuple struct (`Name(pub String)`, not `transparent`), so its tagged form is unambiguous.
- **Order.** Entities are written in pre-order of the hierarchy: roots in `Entity` index order, children in their parent's `Children` order. Loading spawns in file order and re-parents in file order, so sibling order survives a round trip. Index order of roots is a diff-noise heuristic only (open question 6).
- **Skipped silently on save** (by design, nothing is lost): a component whose `TypeInfo` carries `custom(derived = true)` (`GlobalTransform2d`, app-platform.md); `SceneMember`; **`exitium_scene::InstanceOrigin`** (SP10: the non-reflected component of a prefab instance root, defined by this crate, so `write_scene` skips it by its Rust type as a built-in rule beside the derived-component rule; it gives no `UnsavedComponent` warning, **also under `strict`**, and the instance record carries what it holds); and `Parent` and `Children` (matched by the stable names `exitium_ecs::Parent` and `exitium_ecs::Children`, checked by a test against the registry). The parent relation is the record's `parent` field, and `Children` is rebuilt by #49's `Commands` helpers on load.
- **Reported, never silent.** A component on a member entity whose type has **no `ReflectComponent`** cannot be written. `write_scene` returns one `SceneWarning::UnsavedComponent { type_name, entities }` per such type (the ECS-registered type name and the number of entities; an agent that forgot `#[reflect(Component)]` sees it in the `scene_save` result). `SaveOptions::strict` turns it into an error (`SceneErrorKind::UnsavedComponent`). Known internal state that is rebuilt by its own systems (physics `BodyLink` and `ColliderLink`, "the physics world is derived state and is never saved", physics-2d.md) is listed in `SaveOptions::ignore_unreflected` by name, so the facade passes a constant `INTERNAL_COMPONENTS` and a save of a physics scene stays quiet while any other unreflected type is reported. **The facade lists `exitium_scene::InstanceOrigin` in `INTERNAL_COMPONENTS`** (FD2 of SP10, in addition to the silent skip above), because the editor builds `CommandConfig.internal_components` from the same constant, and its component-by-component snapshot must ignore the origin too ("MCP / editor surface").
- **Parent outside the scene.** A saved root whose `Parent` is not a member is written `parent: None` and becomes a root on reload. In `SaveScope::Scene` this also gives `SceneWarning::ParentOutsideScene { entity }` (a member authored under a runtime entity loses that link, and so does an instance that was attached with `InstantiateOptions::parent`). In `SaveScope::Entities` the listed entities are the roots by definition, so there is no warning.
- **Entity references** in components (`Attack(target: @boss)`) use the serial `TextRefs` hook: the writer maps an entity's canonical text to its label and refuses an entity that is not in the file (`ReferenceOutsideScene`, naming the component and field), so a saved scene never contains `"42v1"`.
- **Asset references** are `Guid` fields, written as the UUID string with the asset's path in a comment (`// sprites/hero.png`), from the `asset_path` callback below. The comment is regenerated on every write and ignored on read.
- **Author-time convenience (decided here, serial-text-format.md leaves it to #111).** When the caller passes `resolve_asset`, a `Guid` field may be written as a path (`image: Some("sprites/hero.png")`). The reader maps it to the registered `Guid`; an unknown path is a `Reference` error. The next write normalizes it to the UUID. Without a resolver a path is a `TextForm` error. An agent that hand-writes a scene can therefore name assets by path.
- **Unknown fields** in a component use the serial file default `Warn`. An unknown component type is always an error with up to 3 suggestions: dropping it silently would lose data on the next save. **SP10 relaxes this for instance patch entries only** (`data-assets-prefabs.md` D14): an unknown component type in the `set`, `add` or `remove` list of an instance patch's `overrides` entry is a **stale entry** (`SceneWarning::StaleInstanceEntry`, with up to 3 suggestions), which is kept and written back on save unless `SaveOptions::drop_stale` is set, so the same reason (nothing is dropped silently) is met another way. The `components` list of an ordinary scene record keeps the error.

#### Instances in a scene file (SP10)

A scene may place **prefab instances**. The semantics (the patch format and its failure classes, nesting, the instance origin, refresh) are SP10's and stay in `data-assets-prefabs.md` ("Instances in a scene", "Patch semantics", "Instance origin", "Writing: instances and prefabs"). This section fixes only how they meet SP4's format and API. They are built by SV2b, SV2c, SV3a and SV3b after the edge PR EP1; **SC1 to SC5 do not build them and their scope is unchanged.** An instance record has `prefab` and no `components`:

```
(
  id: @goblin_1,
  parent: None,
  prefab: Some((
    asset: "3c6e5d2a-91b4-8d0e-a3f1-5b7c2d9e4a10", // prefabs/goblin.prefab
    patch: (
      overrides: [
        (
          node: @root,
          set: [
            exitium_app::Transform2d(
              translation: (x: 4.0, y: 2.0),
            ),
          ],
        ),
      ],
    ),
  )),
),
(
  id: @goblin_hat,
  parent: Some(@goblin_1.weapon),
  components: [
    exitium_scene::Name("Hat"),
  ],
),
```

- **Shape.** The record's `id` is the instance root label. `components` must be empty or omitted (`InstanceHasComponents`, a parse error). The instance `patch` has `overrides` and `removed` only: an `added` list is `AddedInInstancePatch` (a parse error), because a new child is an ordinary record whose `parent` is an instance label (`@goblin_hat` above), saved with the scene's own `SceneMember`. `node:` names a prefab-local (flat) node id, not a scene label, and so do the tokens of `removed:`; both are exempt from the label check ("Labels" below).
- **Labels.** The instance `@goblin_1` declares `@goblin_1` (the prefab root) and `@goblin_1.<n>` for every node `n` of the flat resolved prefab, nested content included (`@goblin_1.weapon`, `@goblin_1.shield.rim`). A use `@x.y` is split at the first `.` into instance and node id. `ParsedScene::parse` accepts it as declared by instance `@x` without resolving the prefab (the prefab may not be loaded yet); **if `@x` is not declared, or is declared by an ordinary record (not an instance), the use is `UnknownLabel` at parse**, with the closest declared names; `instantiate` resolves the prefab and reports `UnknownLabel` (with suggestions) for an inner label it does not have. A record whose `parent` names an instance node that the current prefab no longer has attaches to the instance root and records `SceneWarning::MissingPrefabNode { label }`. **The `node:` and `removed:` tokens of an instance patch are not label uses and are not checked at parse** (`node: @root` in an instance of `@goblin_1` parses although the scene declares no `@root`; a missing one is a stale `MissingNode` at bind). **A label inside an instance patch's values is not checked at parse either**: patch values use scene labels and are bound after the instance's entities exist, and a label that does not resolve makes **that entry stale**, so a dangling label in a kept entry never aborts the load.
- **Three failure classes (SP10 D14).** (1) Parse and shape errors fail the load: `InvalidLabel`, `InstanceHasComponents`, `AddedInInstancePatch` and the existing kinds for malformed text. (2) A **patch conflict** (the patch contradicts itself, for example an override on a node the same patch removes) fails the load with `PatchConflict`, even inside an instance: no base change can cause it. (3) A **stale entry** (a node, component, field or key the prefab no longer has, a value that no longer binds, an unknown component type, a dead label) is skipped with `SceneWarning::StaleInstanceEntry`, kept in the instance's origin, and written back on save unless `SaveOptions::drop_stale`.
- **Prefabs come from a store.** A prefab that is not in the `PrefabStore` fails `instantiate` with `PrefabNotLoaded { guid }` **before anything is spawned**. A scene that holds an instance, read with `prefabs: None`, fails with `PrefabStoreMissing`. `ParsedScene::prefab_guids()` returns the direct prefab `Guid`s so the glue can request them first.
- **Atomic, and the entity order.** `instantiate` follows the load algorithm below. In phase one an instance record spawns its surviving nodes (the flat resolved prefab minus the patch's `removed`) in place of one empty entity per label; values are bound in phase two; the patch is applied to the live entities in phase three; any hard error rolls the whole scene back, a stale entry only warns. **`SceneInstance.entities` stays in file order, and an instance record contributes its nodes in flat prefab pre-order, root first, at the record's position.** `SceneInstance.labels` lists the dotted labels too.
- **Writing.** For each live entity with `PrefabInstance`, `write_scene` diffs the subtree against `InstanceOrigin.prefab` and writes the instance record with only the differences, plus the stale entries the load kept. A node moved out of the instance, or reparented inside it, is written as an ordinary record with `SceneWarning::PrefabNodeDetached { entity }` and listed in the patch's `removed`. An instance root with no `InstanceOrigin` is written as plain entities with `InstanceOriginMissing { entity }`, never as a guess. A kept stale entry whose label is not declared in the output, or that a live entry now covers, or that `drop_stale` removes, is dropped with `StaleEntryDropped { instance, reason }`. **`SavedScene.entities: Vec<Entity>` lists the saved entities in file order** (an instance's nodes in flat prefab pre-order, root first, the same order as `SceneInstance.entities`), so the editor's play snapshot, which records the scene entities in file order (editor-mcp-mvp.md), builds the `EntityRemap` of `play_stop` by pairing the two lists.

#### Components and resources (reflected)

```rust
#[derive(Component, Reflect, Clone, Default)] #[reflect(Component, Default, type_name = "exitium_scene::Name")]
pub struct Name(pub String);
#[derive(Component, Reflect, Clone, Copy)] #[reflect(Component, type_name = "exitium_scene::SceneMember", custom(derived = true))]
pub struct SceneMember(pub SceneId);                  // which scene instance an entity belongs to. Not saved.
#[derive(Reflect, Clone, Copy, PartialEq, Eq, Hash)] #[reflect(transparent, type_name = "exitium_scene::SceneId")]
pub struct SceneId(pub u32);
#[derive(Resource, Reflect, Default)] #[reflect(Resource, Default, type_name = "exitium_scene::Scenes")]
pub struct Scenes { pub next: u32, pub scenes: Vec<SceneInfo>, pub active: Option<SceneId> }   // SceneInfo { id, source: Option<String> asset path }
```

**Membership is the save scope.** Only entities with `SceneMember(id)` are written for scene `id`. Instantiating a scene tags every entity it spawns. Entities that game code spawns at runtime (bullets, particles, editor helpers) carry no `SceneMember` and are never saved by accident. The editor registers a `SpawnHooks` entry (editor-mcp-mvp.md) that calls `mark_member`, so `ecs_spawn_entity` from MCP and "Create entity" in the hierarchy mark the new entity the same way. This is the one rule the editor has to honour (see "MCP / editor surface").

#### API

```rust
pub struct ParsedScene<'a> { /* Syntax<'a>, header, entity table: label, parent label, component nodes */ }
impl<'a> ParsedScene<'a> {
    pub fn parse(text: &'a str, limits: &Limits) -> Result<ParsedScene<'a>, SceneErrors>;     // syntax, envelope and label checks; no registry, no world
    pub fn entity_count(&self) -> usize;
    pub fn prefab_guids(&self) -> Vec<Guid>;                                                   // SP10 (SV2c): the direct prefabs of the instance records, deduplicated, so the glue requests them before `instantiate`
    pub fn instantiate(&self, world: &mut World, registry: &TypeRegistry, opts: &InstantiateOptions<'_>)
        -> Result<SceneInstance, SceneErrors>;
}
pub struct InstantiateOptions<'a> {
    pub scene: Option<SceneId>,                                // None: allocate a new SceneId in the `Scenes` resource (inserted if absent)
    pub parent: Option<Entity>,                                // attach the scene's roots to this entity (prefab-like use)
    pub resolve_asset: Option<&'a dyn Fn(&str) -> Option<Guid>>,
    pub unknown_fields: UnknownFields,                         // default Warn
    pub prefabs: Option<&'a PrefabStore>,                      // SP10 (SV2b): where instance records find their prefab; None with an instance is PrefabStoreMissing
}
pub struct SceneInstance {
    pub scene: SceneId, pub entities: Vec<Entity> /* file order; an instance record's nodes in flat prefab pre-order, root first */, pub roots: Vec<Entity>,
    pub labels: Vec<(String, Entity)>, pub asset_refs: Vec<Guid> /* deduplicated, first-use order */,
    pub warnings: Vec<SceneWarning>,
}

pub enum SaveScope<'a> { Scene(SceneId), Entities(&'a [Entity]) }          // Entities: these and their descendants
pub struct SaveOptions<'a> {
    pub asset_path: Option<&'a dyn Fn(Guid) -> Option<String>>,
    pub strict: bool,                                          // default false: unreflected components are warnings, true: errors
    pub ignore_unreflected: &'a [&'a str],                     // ECS type names that are internal state (see "Reported, never silent")
    pub prefabs: Option<&'a PrefabStore>,                      // SP10 (SV2c): the resolved prefabs an instance is diffed against
    pub drop_stale: bool,                                      // SP10 (SV2c, default false): do not write back the stale instance entries the load kept
}
pub struct SavedScene { pub text: String, pub warnings: Vec<SceneWarning>, pub entities: Vec<Entity> /* SP10 (SV2c): the saved entities in file order, an instance's nodes in flat prefab pre-order, root first */ }
pub enum SceneWarning {
    UnsavedComponent { type_name: String, entities: u32 }, ParentOutsideScene { entity: String }, Text(TextWarning) /* load side: binder warnings */,
    // SP10 (added by SV2b to SV3b; "Instances in a scene file"):
    MissingPrefabNode { label: String },                       // a parent label names an instance node the prefab no longer has; the entity attaches to the instance root
    PrefabNodeDetached { entity: String },                     // a node moved out of its instance or reparented inside it is saved as an ordinary record
    StaleInstanceEntry { instance: String, node: String, reason: StaleReason },   // skipped on load (and reported on save); `StaleReason` is SP10's (`exitium_data`)
    StaleEntryDropped { instance: String, reason: StaleDropReason },              // not written back: `DanglingLabel` (the label is not declared in the output), a live entry covers it, or `drop_stale`
    InstanceOriginMissing { entity: String },                  // `PrefabInstance` without `InstanceOrigin`: written as plain entities
}
pub fn write_scene(world: &World, registry: &TypeRegistry, scope: SaveScope<'_>, opts: &SaveOptions<'_>) -> Result<SavedScene, SceneErrors>;
pub fn validate_scene(text: &str, registry: &TypeRegistry, resolve_asset: Option<&dyn Fn(&str) -> Option<Guid>>,
                      prefabs: Option<&PrefabStore> /* SP10 (SV2c): the store its scratch-world instantiate uses */) -> ValidationReport;  // instantiates into a scratch World
pub fn despawn_scene(world: &mut World, scene: SceneId) -> usize;         // #49's despawn_recursive for every member root, applied through World::run_system_once before returning; returns the count
pub fn mark_member(world: &mut World, entity: Entity, scene: SceneId);
// load_hook.rs (#248): the editor's way to drop the facade's pending loads; the facade's ScenePlugin inserts the resource
pub struct SceneLoadHook { pub discard_pending: fn(&mut World) -> DiscardedLoads }            // Resource, Clone, not reflected
pub struct DiscardedLoads { pub unread: u32, pub pending: u32, pub waiting_for_prefabs: u32 }  // reflected, Default; the three counts are disjoint
pub fn register_types(world: &mut World, registry: &mut TypeRegistry);    // Name, SceneMember, SceneId, Scenes, DiscardedLoads (the facade glue calls it; no Plugin here)

pub struct SceneErrors { pub errors: Vec<SceneError>, pub truncated: bool }       // up to 16, never empty
pub struct SceneError { pub kind: SceneErrorKind, pub entity: Option<String> /* label */, pub component: Option<String>, pub text: Option<TextError>, pub message: String }
pub enum SceneErrorKind {
    Syntax, Envelope, InvalidParent, DuplicateLabel, UnknownLabel, UnknownComponentType, DuplicateComponent, Bind, ReferenceOutsideScene, UnsavedComponent, ParentCycle, TooLarge, Insert,
    // SP10 (added by SV2b to SV3b; "Instances in a scene file"):
    InvalidLabel,            // an authored `id` contains a `.`
    PrefabNotLoaded { guid: Guid },   // the prefab is not in the store; nothing was spawned
    PrefabStoreMissing,      // the scene has an instance and `prefabs` is `None`
    InstanceHasComponents,   // an instance record also has `components`
    AddedInInstancePatch,    // an instance patch has an `added` list
    PatchConflict,           // the instance patch contradicts itself, which no change of the prefab can cause
}
```

All the SP10 lines in this block are additions. SC1 to SC5 build the types as they stood before them; SV2b to SV3b add the rest (SP10's "Implementation issues" splits them, and SV2c lists the new variants as a whole). `StaleDropReason` is a new enum in `exitium_scene`, not an SP10 type: SP10 names only its case `DanglingLabel`, and the other two cases (a live entry covers the stale one, and `drop_stale`) get their names in SV3b.

`ParsedScene::parse` and `instantiate` take no `Plugin` or `App`. The caller holds the registry read guard for the whole call (serial threading rule).

#### Load algorithm (atomic)

1. `parse`: `exitium_serial::parse_syntax` (limits per caller), then the envelope check: record shape, declared labels (unique), every used `@label` declared (`Syntax::refs()`; **SP10: the `node:` and `removed:` tokens and the labels inside the values of an instance patch are left out of this check**, and a dotted use `@x.y` needs `@x` declared by an instance record), no parent cycle.
2. `instantiate`, phase one. First, if `opts.parent` is `Some(p)`, check `world.contains(p)` (ecs-storage-queries.md); a dead `p` is a caller mistake and returns `InvalidParent` ("`opts.parent` is not a live entity") before anything is spawned or bound. Then spawn **one empty entity per declared label** with `world.spawn(())`, the empty bundle (the entity is placed in the empty archetype, ecs-storage-queries.md). The storage spec says "tuple impls up to arity 8" without stating arity 0, so this is recorded as a downstream note for #41 ("Downstream adjustments"). Reserving without spawning would leave unflushed ids that `flush_entities` turns into phantom entities if the load fails (ecs-scheduler.md, abandonment), so the scene spawns real empty entities and despawns them on failure. Build `SceneRefs` (below) over the label table.
3. Phase two: for every component node in file order, `bind_tagged` with `ReadOptions { unknown_fields, refs: Some(&mut SceneRefs), partial: false, limits }`. Errors are collected (up to 16 across the file). No component has been inserted yet.
4. If there was any error: despawn the entities of phase one and return. The world is unchanged except for entity index and generation churn.
5. Phase three: `ReflectComponent::insert` for each bound component (a failure here is `Insert`; no parent link exists yet, so the loader rolls back with `world.despawn` on every entity it created and returns). Then `SceneMember` on every entity.
6. Hierarchy. #49 defines `set_parent`, `remove_child` and `despawn_recursive` as `Commands` helpers (ecs-scheduler.md: `despawn_recursive` "applies through `Commands`"), not as `World` methods. The scene applies them with **`World::run_system_once`** (ecs-scheduler.md, "`Schedules` and running by label": "initialize, run, apply deferred"), which already exists and needs no ECS change. It runs one closure that takes `Commands`: `let report = world.run_system_once(move |mut cmds: Commands| { for (child, parent) in &links { cmds.entity(*child).set_parent(*parent); } });` (the exact call shape is #49's; the closure is `Send + 'static` and owns its `links` list: `(child, parent)` for every record with a `parent` in file order, plus `(root, p)` for every root when `opts.parent` is `Some(p)`). The deferred commands are applied inside the call, so nothing outlives it and the caller never sees a half-parented scene. The returned `ApplyReport` has only `applied` and `skipped_dead_entity`, so **the only failure the loader can observe is a skipped command** (`skipped_dead_entity > 0`; the entities were just created and `opts.parent` was checked alive in step 2, so a skip means the world changed underneath the call or a bug, and is reported as `Insert`). On a skip the loader rolls back: one more `run_system_once` closure first calls `remove_child(p, root)` for every root it attached to `opts.parent` (so the parent's `Children` list holds no dead id; `World::despawn` never touches `Children`, ecs-storage-queries.md) and then `despawn_recursive` on every root it created; entities that never got a parent are removed with `world.despawn`. `despawn_scene` uses the same pattern for `despawn_recursive`. No change to #45 or #49 is needed.
7. Return `SceneInstance`.

**With instances (SP10).** The order of the steps and the atomicity are unchanged, with two changes to what counts as an error. (1) Step 1 does not check the `node:` and `removed:` tokens or the labels inside instance patch values (above). (2) **In step 3, a bind failure inside an instance patch entry is not an error:** a dead label, a value that no longer binds, a missing node, component or field, and an unknown component type in that entry make it a stale entry and a `SceneWarning::StaleInstanceEntry`, and step 4 does not roll back for it. A bind failure in an ordinary record's component still fails the scene as before, and so does a patch conflict (`PatchConflict`) or a shape error in an instance record. Before step 2 spawns anything, every prefab of an instance record must be in `opts.prefabs` (`PrefabNotLoaded`, `PrefabStoreMissing`); step 2 spawns an instance record's surviving nodes in place of its one empty entity; step 3 binds the instance's patch values as well; step 5 applies the patch to the live entities.

`SceneRefs` implements `TextRefs`. `read_ref`: for `Entity`, an `@label` maps to the spawned entity's canonical text (`ReflectTextForm::to_text` through the registry); a plain `"42v1"` string is rejected in a scene (raw ids have no meaning in a file); for `Guid`, a UUID passes through and is recorded in `asset_refs`, a path goes through `resolve_asset`. `write_ref` is a pure function of `(site, canonical text)` (serial-text-format.md, "Hook calls"): labels are assigned before writing starts, so it never numbers by call order. The labels of the scene being saved live in a `HashMap<String, String>` from canonical entity text to label.

**Why not reserve entities.** The serial spec suggests `reserve_entity` for forward references. Spawn-empty costs one extra archetype move per entity, which the instantiate budget below includes, and removes a whole class of leak on failure. If the ECS later adds a safe `release_reserved`, the loader may switch.

**Writing** collects members with a query over `SceneMember`, orders them (pre-order), assigns labels, then for each entity writes the record text itself and each component with `write_tagged` into a scratch `String`, re-indented by 8 columns (entities 2, record 4, record fields 6, component items 8). Serial's layout (flat or broken, the 100-column cap) is computed from the component's own first column, so a long flat component may reach column 108. This is deterministic and only a safety valve (serial-text-format.md "Layout"); a base-indent option in serial would remove it and is not required.

**Validate.** `validate_scene` instantiates into a scratch `World` with a copy of no resources (components are inserted by type data, so no resource is needed) and drops it. It is how a read-only MCP tool checks a file or a pasted text without touching the live world. **With instances (SP10)** it runs its scratch-world instantiate with the `prefabs` store it is given; with `None`, a scene that holds an instance reports `PrefabStoreMissing`.

**Large scenes on the web.** Parse, bind and instantiate run on the main thread inside one call. Budget: 10,000 entities of 5 components load in at most 150 ms native and 300 ms in Chrome, so a scene load happens behind a loading screen. An incremental loader (`instantiate_step(n)` over the entity table) is additive and is open question 7.

### Audio

#### Engine

`AudioEngine` wraps kira's `AudioManager`. **No kira type is public.** The API speaks `f32` volumes in `[0, 1]` (linear amplitude; the crate converts to decibels, and `0` is silence) and seconds.

```rust
pub enum AudioState { Locked, Ready, Unavailable(String) }
pub enum Bus { Music, Sfx, Ui }                          // each is a kira sub-track of the main (master) track
pub struct ClipData { pub sample_rate: u32, pub frames: Vec<[f32; 2]> }
pub struct ClipId(/* core Handle<Clip> */);
pub struct Voice(/* generational */);
pub struct PlayOptions  { pub volume: f32 /*1*/, pub pitch: f32 /*1, 0.25..=4*/, pub pan: f32 /*0, -1..=1*/, pub looped: bool, pub bus: Bus /*Sfx*/, pub fade_in: f32 /*0*/ }
pub struct MusicOptions { pub volume: f32 /*1*/, pub looped: bool /*true*/, pub fade_in: f32 /*1.0*/, pub crossfade: f32 /*1.0: the old track fades out over this*/ }
pub enum AudioOutput { Device, Null { sample_rate: u32 } }   // Null: no device; the mixer runs but plays nowhere (tests, CI, headless runs)
pub struct AudioConfig  { pub max_voices: u16 /*64, global*/, pub output: AudioOutput /*Device*/, pub start_locked: Option<bool> /*None: true only for Device on wasm32*/ }
pub struct AudioStats   { pub state: AudioState, pub voices: u16, pub clips: u32, pub dropped_locked: u64, pub dropped_limit: u64, pub dropped_missing: u64 }

impl AudioEngine {
    pub fn new(config: AudioConfig) -> AudioEngine;       // Device on native: opens the default output now. Device on the web: starts Locked, no device. Null: Ready at once unless `start_locked`
    pub fn unlock(&mut self) -> AudioState;               // web: creates the device, idempotent. native: no-op
    pub fn state(&self) -> &AudioState;
    pub fn insert_clip(&mut self, data: ClipData) -> Result<ClipId, AudioError>;   // 1..=16 Mi frames, 8,000..=192,000 Hz
    pub fn remove_clip(&mut self, id: ClipId) -> bool;                              // stops its voices
    pub fn replace_clip(&mut self, id: ClipId, data: ClipData) -> Result<(), AudioError>;   // hot reload: same id; new plays use `data`, voices in flight finish on the old frames, the music slot crossfades to it
    pub fn play(&mut self, clip: ClipId, opts: &PlayOptions) -> Option<Voice>;      // None: locked, unavailable, limit reached or missing clip (counted)
    pub fn stop(&mut self, voice: Voice, fade: f32);        pub fn stop_all(&mut self, fade: f32);    pub fn is_playing(&self, voice: Voice) -> bool;
    pub fn play_music(&mut self, clip: ClipId, opts: &MusicOptions);   // the same clip already playing is left alone
    pub fn stop_music(&mut self, fade: f32);
    pub fn set_master_volume(&mut self, v: f32);   pub fn set_bus_volume(&mut self, bus: Bus, v: f32);
    pub fn update(&mut self);                                           // once per frame: reap finished voices, start pending music, refresh stats
    pub fn advance_null(&mut self, frames: u32) -> f32;                 // test helper: runs the Null mixer for `frames` and returns the peak absolute sample; 0.0 for a Device output
    pub fn stats(&self) -> AudioStats;
}
```

- **Mixer.** The main track is master; `Music`, `Sfx` and `Ui` are sub-tracks. A sound plays into its bus's track. **Voice limit.** kira's `sound_capacity` is **per track** (128 by default on the main track and on every sub-track), so it cannot express one global cap. The engine therefore counts voices itself: one counter over every bus, incremented by `play` and decremented in `update` when a voice has stopped. A `play` at `max_voices` is dropped and counted in `dropped_limit` (no stealing in the MVP). `play_music` ignores the cap, so music never fails, but its voices (at most two during a crossfade) are counted. The engine sets each track's `sound_capacity` to `max_voices + 2`, so kira's own limit is never the first one to trigger, and `AudioStats.voices` is the global counter.
- **Music** is one slot. `play_music` with a different clip fades the old one out over `crossfade` and the new one in over `fade_in`. The same clip does nothing. While `Locked`, the latest `play_music` request is **remembered** and started by `unlock`, so title music begins at the first click. `play` (a sound effect) while `Locked` is dropped and counted in `dropped_locked`.
- **No device is not a crash.** On Windows a missing output device, or in CI, gives `Unavailable(reason)` and every call is a counted no-op. **The test and headless path is public and kira-free:** `AudioOutput::Null { sample_rate }` runs the mixer on kira's `MockBackend` (which builds for wasm32 too), so engine logic and the facade's headless tests run with no sound card, and `advance_null(frames)` renders audio into nowhere and returns the peak sample, so a test can assert that a sound was audible without naming a kira type. `AudioPlugin` carries an `AudioConfig`, so a headless app builds `AudioPlugin { config: AudioConfig { output: AudioOutput::Null { sample_rate: 48_000 }, ..Default::default() } }`. `start_locked: Some(true)` with `Null` reproduces the web's `Locked` start on the host.
- **Decoded clips are shared.** `insert_clip` converts `Vec<[f32; 2]>` into kira's `Arc<[Frame]>` in one pass and frees the source. Peak memory for that clip is 2x for the duration of the call.

#### The web autoplay rule

A browser keeps an `AudioContext` that was created before any user gesture in the `suspended` state. kira's web backend (cpal) creates the context inside `AudioManager::new` and calls `resume()` once, so a manager created at startup may stay silent forever. The design therefore **creates the manager at the first gesture**: `AudioEngine::new` on wasm32 returns `Locked` and makes no cpal call, and `unlock()` creates the manager. The facade audio glue (FA2) calls `unlock()` from a system that runs in `First`, after `INPUT`, whenever `InputState` reports any key, mouse button or touch press edge in the frame, and until the state is no longer `Locked`. Chrome's autoplay policy lets a page start audio once the user has interacted with it (the activation is sticky), so the delay of one frame between the event and the frame callback is expected to be harmless. This is the part of the design that cannot be proved by a unit test: the audio example (AU3) must run in Chrome, press a key or click, and hear the tone, and its PR records that. The risk and the fallback are open question 4. Audio on the web is mixed on the main thread (cpal's WebAudio backend schedules buffers from timers), so its cost counts against the frame (budget below).

#### Plugin (Stage 2, feature `plugin`)

`AudioPlugin` inserts `Audio` (a resource wrapping the engine; kira's `AudioManager` is `Send + Sync`) and `ClipStore` (`Guid -> ClipId`, `insert(guid, ClipData)`, `get(guid)`; `insert` on a `Guid` that already has a clip calls `replace_clip`, so a reloaded clip keeps its `ClipId`), and registers the reflected types below. Systems: `apply_audio_settings` in `First` (pushes `AudioSettings` to the engine when it `is_changed`), `audio_events` in `First` (reads `PlayAudio`, `StopAllAudio`, `PlayMusic`, `StopMusic`), and `audio_update` in `Last`; none is in `Update`, so the editor's play button and volume sliders work in Edit mode ("Hot reload", "Schedules") (`update()` and the `AudioStats` copy). Game code uses `ResMut<Audio>`: `audio.play_guid(guid, &PlayOptions::default())` looks the clip up in the `ClipStore` (a clip that is not loaded is `dropped_missing`).

| Reflected type | Kind | Fields |
|---|---|---|
| `AudioSettings` | resource, `Default` | `master`, `music`, `sfx`, `ui`: `f32`, `range(min = 0.0, max = 1.0)`, default `1.0`. The source of truth for volumes. |
| `AudioStats` | resource, read-only | the fields of `AudioStats` above |
| `PlayAudio` | event | `clip: Guid`, `bus: Bus`, `volume: f32`, `pitch: f32`, `pan: f32`, `looped: bool` |
| `StopAllAudio`, `PlayMusic { clip: Guid, volume, fade_in, crossfade }`, `StopMusic { fade }` | events | |
| `Bus` | enum | `Music`, `Sfx`, `Ui` |

### Hot reload

Restored to the MVP by `mvp-roadmap.md` (SP4; "Asset hot reload", Stages 1 and 2). The goal: save a PNG, WAV, Ogg, font or `.ui` file and see or hear the change in the running native game, with no restart, **including in the editor's Edit mode** (`SimulationMode::Frozen`, "Schedules"). Budgets (roadmap "Performance"): file write to new texture on screen at most 500 ms on Windows, and no frame over 20 ms while it reloads. "Latency budget" computes the first and says for which loaded-set size it holds; "Spreading" says when the second holds.

```rust
pub struct HotReload { pub enabled: bool /*false*/, pub interval_ms: u32 /*250 (4 Hz), 50..=5000*/, pub settle_ms: u32 /*50, 0..=1000*/ }   // in AssetConfig; ignored on wasm32
pub enum HotReloadState { Off, Polling, Unavailable /* wasm32 */ }
// AssetServer (on wasm32 these exist and are no-ops that report Unavailable, so callers need no cfg):
//   fn set_hot_reload(&mut self, cfg: HotReload);          // starts, retunes or stops the watcher; AssetPlugin's apply_asset_settings calls it when AssetSettings changes
//   fn hot_reload_state(&self) -> HotReloadState;
//   fn watch_manifest(&mut self, path: PathBuf);           // the plugin registers the manifest file once it has read it, and again after every read: it stats the file and stores the manifest's stamp (watcher on or off)
//   fn take_manifest_changed(&mut self) -> bool;           // true once per detected manifest change; the plugin then re-reads it
//   fn note_own_write(&mut self, key: WatchKey);           // "the write I just made is mine": call it right after native::write_atomic. Callers: `scene_save` (WatchKey::Asset(the scene's Guid)) and `save_manifest` (WatchKey::Manifest; AP3, which takes the `&mut AssetServer` for it), nothing else
pub enum WatchKey { Asset(Guid), Manifest }       // `AssetPath` cannot name the manifest (the name is reserved), so a key does
pub enum WatchEvent { Changed { key: WatchKey, stamp: Stamp }, Missing(WatchKey), Restored(WatchKey) }   // thread to main thread; native only, in watch.rs. WatchKey, HotReload and HotReloadState are in server.rs on both targets
```

An import that **replaces a file that is already loaded** is not an own write: it calls `reload(guid)` after the write (the picture on screen must change), and the dedupe rule in "Detection" drops the watcher's later report of the same stamp.

The default is **off** in the crate. `DefaultPlugins` (FA5) turns it on for debug builds and for the `editor` feature, so an exported game (a release build with `--no-default-features`, never `editor`) spawns no thread. Examples set it explicitly.

#### What reloads, and what the consumer does

| Source | On change | Swap owned by |
|---|---|---|
| `Image` | Decoded again with the registry's `ImageSettings`. The render glue calls `TextureStore::insert` with the same `Guid`, which **replaces** the texture in place (same handle; the old image keeps showing until the new one is uploaded, so a reload never flashes: render-v1.md "Textures", "Upload queue"). Sprites and UI images show it at the next extract after the upload. A changed size goes to the UI: the glue compares `TextureStore::size(guid)` before and after and, when it differs, calls `UiTree::image_changed(guid)` once (ui-mvp.md, "Asset changes"; a same-size reload needs no call). **FA5 makes this call for a replace only (`generation >= 2`).** The call for the first load of an image that the tree already names is ui-mvp.md F2's ("Who calls what"). | FA5, on **SP5 (#141)**: render-v1.md I21 (stores, replace, upload queue) and I22 (`replace_texture`); and **SP6 (#142)**: ui-mvp.md U5 (`image_changed`, `font_changed`) |
| `Font` | Validated, then `FontStore::insert_font` replaces the face in place (same `FontId`). **Render rebuilds the shaped-text cache and glyph atlas inside `replace_font`**, so a font replace needs **no caller flush** and the glue touches nothing else (render-v1.md, "Text", "Replacing a font"). The store then emits `RenderAssetReplaced { guid, kind: Font }`; the glue answers it with `UiTree::font_changed(Some(guid))` so UI text re-measures (the parameter is `Option<Guid>` and `None` is the theme default font, so FA5 always passes `Some`). **FA5 makes this call for a replace only (`generation >= 2`);** the call for the first load of a font that the tree names is ui-mvp.md F2's. | FA5, on SP5 (#141, render I21) and SP6 (#142, ui-mvp.md U5) |
| `Audio` | `AudioEngine::replace_clip(id, data)` keeps the `ClipId`. New plays use the new frames. Voices already playing finish on the old frames. If the music slot is playing that clip, it crossfades to the new frames over its `crossfade`. | AUP2, FA5 |
| `Text` (`.ui`) | **The facade glue (ui-mvp.md F2) takes the payload** with `take_loaded_guid` and writes it into the `UiMarkupStore` resource (`generation >= 2` replaces the entry; a failed reload is ignored and the store keeps the last good text). The UI plugin's `ui_markup` system then parses it as a `UiDocument` (a bare `UiNodeDesc` root is accepted) and swaps the tree at a frame boundary under the `.ui` swap rule of SP6 (#142; ui-mvp.md U25, system `ui_markup` in set `UI_MARKUP` of `First`; markup hot reload budget 100 ms). A parse error keeps the old tree. `exitium_ui` has no edge to this crate (C1), so FA1 and FA5 never touch a `.ui` payload either. | F2 (ui-mvp.md) for the take and the store fill; the UI plugin, on SP6 (#142, U25), for the parse and swap |
| `Scene` | **A change on disk is never applied to the live world.** The glue drops a reload payload (`generation >= 2`) that **no pending `LoadScene` wants**, adds the path to the `SceneDiskChanges` resource, sends `SceneFileChanged { path, scene }` and logs one warning line ("Events, status and the agent surface"). A running scene holds state the file does not (physics, gameplay, unsaved editor edits), and patching it would destroy that silently. An agent or a human decides (`scene_load` with `mode: replace`). **That call works on a scene that is already loaded:** the server keeps no copy of a delivered payload (D3), so the FA3 glue calls `reload(guid)` for a `LoadScene` of a `Ready` scene and consumes the next payload for that pending load; the load shows the new file, so it raises no notice. The editor's own `scene_save` is **not** reported (own writes, below). | FA3 (the pending load and the `reload` call), FA5 (the notice for a payload nobody wants; the payload of a discarded load's orphan chain, #248, raises none unless a watcher reload was in flight when the chain began) |
| `assets.manifest` | Re-read and diffed ("Manifest reload"). | AP4 |
| `Data`, `Prefab` (data assets, prefab variants) | **Answered by SP10** (`data-assets-prefabs.md`, "Hot reload and edits (relation to SP4)", #146). The kinds are `Data` and `Prefab` (AK1), each with one consumer that drains it with `take_loaded(kind)`. The server reloads the file like any other and delivers `generation >= 2`; it needs no other change. The dependency edge (a variant depends on its base, a container on the prefabs it nests, so a changed base re-resolves its dependents in topological order) is SP10's, inside the stores. Both consumers follow the two rules below, and SP10 adds one consumer rule: **a data asset with unsaved in-memory edits ("dirty") does not take a disk reload**; the text is parked and the editor shows "changed on disk" (a failed or parked text is never overwritten silently). A **prefab** reload updates the store and raises `PrefabChanged`; live instances change only on an explicit `prefab_refresh`, and a saved scene gets the new prefab on its next load. | FD1 (data) and FD2 (prefab), in `First` after `ASSETS`, on SP10 |
| Shaders | The engine's own shaders are embedded `&'static str` and never reload (render-v1.md non-goal). If SP12 adds user shaders or materials as `.wgsl` files, they are a text kind that reloads through this path. The render consumer compiles the new module first and keeps the old pipeline on a validation error (rule 2). | SP12 |
| Scripts | SP9 decides whether a `.luau` file is an asset kind. If it is, it follows the two rules below. | SP9 |

**Two rules for every consumer.**
1. **One swap point (D13).** A consumer applies a reloaded value in its own glue system, after `ASSETS`, in one step per asset, so no system in a frame sees half of a swap. It drops nothing until the new value exists: the old texture is released only after the new one is created.
2. **A bad reload keeps the good value (D12).** A decode, parse or validation failure leaves the consumer's copy as it was and is reported as `AssetFailed { reload: true }`. The consumer never reports success for a value it did not apply.

#### Schedules: authoring-time engine systems run in `First` or `PostUpdate`

The editor sets `SimulationMode::Frozen` in Edit mode, and a frozen frame skips `Update` and the tick loop but still runs `First`, `PostUpdate`, `Extract` and `Last` (app-platform.md, SP3 #139). Anything the editor needs **while authoring** therefore must not run in `Update`, or textures, fonts, clips and scenes would never reach their consumers in Edit mode and hot reload would not work there. This spec's rule, which cites SP3 (#139): **engine systems that feed assets, scenes and audio run in `First` (after `ASSETS`) or `PostUpdate`, never `Update`.** Game logic stays in `Update`.

| System | Schedule |
|---|---|
| `reload_assets`, `apply_asset_settings`, `poll_assets` (AP2, AP4) | `First`, set `ASSETS` (after `INPUT`); the first two run before `poll_assets` |
| Asset delivery to render, UI and audio, and the hot reload swap (FA1, FA2, FA5) | `First`, after `ASSETS`. **FA1's image and font delivery and FA5's swap are also `before_set(RENDER_WINDOW)`**, as render's G1a orders the resize glue (render-v1.md "Plugin"). Render's per-frame upload (`flush`, render-v1.md "Upload queue", PR #171) runs in or after that set, so the texture is created and uploaded in the frame of the swap. If the amendment as merged places the upload elsewhere, FA1 and FA5 order the swap before that system instead |
| Request scan for `Sprite`, `Text` and UI image and font `Guid`s (FA1) | `PostUpdate`, after the systems that write those components, before `Extract` |
| `LoadScene` and scene payload instantiation (FA3) | `First`, after `ASSETS` |
| `apply_audio_settings`, `audio_events` (AUP1) | `First`, after `ASSETS` |
| `audio_update` (AUP1), the autoplay unlock (FA2) | `Last`; `First`, after `INPUT` (as before) |

Every acceptance criterion of those issues states its schedule, and a headless test per glue runs with `SimulationMode::Frozen` and asserts the same result (FA1, FA2, FA3, FA5, AP2, AP4, AUP1).

#### Detection: std polling, native only (D11)

`watch.rs` is `#[cfg(not(target_arch = "wasm32"))]`. `set_hot_reload` with `enabled: true` starts one thread, `exitium-assets-watch`; `enabled: false`, or `Drop`, stops and joins it. The thread shares one watch set and one `mpsc` channel with the main thread, and never sees the world, the registry or a consumer.

- **Keys and messages.** `enum WatchKey { Asset(Guid), Manifest }` (the manifest has no `Guid`, and `AssetPath` rejects its reserved name, so it has its own key). The thread sends `WatchEvent::{Changed { key, stamp }, Missing(key), Restored(key)}` over the channel ("Hot reload", API block). `Stamp` and `AssetSource::stat` come from `source.rs` (A6); this module only imports them.
- **The server owns the truth, the thread owns a copy.** For every `Ready` asset the server keeps `(PathBuf, Stamp { modified: SystemTime, len: u64 })` **whether or not hot reload is on** (one `fs::metadata` per load, under 20 µs; A8a implements it, `watch_stamp(key)` reads it). The worker takes the stamp **before it reads the file** and returns it in `Done`, so a write during the first read gives a mismatch on the next sweep and another reload. The watch set is a `Mutex<Arc<Vec<Entry>>>` that the main thread replaces copy-on-write, at most once per `poll`. **Seeding:** when `set_hot_reload` turns the watcher on at run time, the new thread starts from a snapshot of all `Ready` entries, so a file edited between its load and the switch is reported on the first sweep. `forget`, a manifest removal and a rename change the set. An entry the thread has not seen starts from its stored stamp. **When a key leaves the set the thread drops its last-seen stamp for it** (it prunes against the set it just cloned), so `forget` followed by `request` starts again from the server's stored stamp and never from a stale one. Files that are not loaded (a new file, an editor temp file, `.trash/`) are never statted.
- **The sweep never holds the lock while it stats.** A tick clones the `Arc` under the lock (nanoseconds), releases it, and calls `fs::metadata` on each entry; paths are copied out of the clone, so `request`, `forget` and `poll` never wait for a sweep. Last-seen stamps live in the thread.
- **A tick** sends `Changed { key, stamp }` when the stamp differs from the last-seen one, and stores it. A missing file is **not** a change: editors save by writing a temp file and renaming it, so a gap of a tick or two is normal. After 4 consecutive misses (1 s at 4 Hz) the thread sends `Missing(key)` once. The file coming back resets the count; if `Missing` was sent, the file coming back sends `Changed` when its stamp differs and **`Restored(key)` when the stamp equals the one before the gap** (so a file that returns unchanged still clears the "file missing" entry, below).
- **What `poll` does with each event.**
  - `Changed` is dropped when its stamp **equals the stamp the last good reload (or first load) read** (`watch_stamp`), or matches a remembered own write (below). That stops a write that spans several ticks from causing a second 120 ms decode and a generation bump. Otherwise it calls `reload(guid)` and raises `AssetChanged`. If the asset is mid-retry it **cancels the pending retry timer** first ("Reload flow"). For `WatchKey::Manifest` it sets the flag that `take_manifest_changed` returns.
  - `Missing` records `AssetFailed { reload: true, message: "file missing: <path>; the loaded copy is kept" }` (error `NotFound`) and adds it to `AssetStatus.reload_failed_list`. State, generation and the consumer's copy do not change and nothing retries it by timer: the file coming back with a new stamp is an ordinary `Changed`. For the manifest it sets `manifest_reload_error` instead.
  - `Restored` removes that "file missing" entry (and clears `manifest_reload_error` when it was the missing-file message). It reloads nothing: the stamp is the one already read.
  - A result for an asset that is `Unloaded` (a `forget` raced it) is dropped.
- **The interval stretches.** The thread sleeps `max(interval_ms, 8 x the last sweep)`, so it uses at most about 11% of one core however many assets are loaded. "Latency budget" says what that does to the 500 ms budget.
- **Known limit.** The stamp is `(modified, len)`. NTFS moves `modified` once per system timer tick (about 15 ms on a default Windows timer, and as little as 0.5 ms when a program raises the timer resolution), so a same-length edit inside one tick of the previous one is missed (an in-place patch written in two chunks within one tick is read once, from the first chunk), and the first changed stamp of a write usually lands **before the write ends**. The settle rule and the re-stat in "Reload flow" cover the second; the limit of the first is **timer-tick granularity**, and the supported case is a save that changes the length or lands a tick or more after the previous one.
- **Known limit: a `Failed` entry is not watched.** The watch set holds `Ready` assets only. A first load that fails with `Decode` (a PNG that is still being written when a sprite first asks for it) therefore does not recover when the file is saved: nothing reports the new stamp, and FA1 never retries a permanent error. The recovery is `AssetServer::retry` (an editor action) or a fresh change of the component that names the asset (FA1). Watching `Failed` entries is the extension if this hurts: the worker already stats before it reads, so `Done` could carry the stamp of a failure too. It is not in the MVP.
- **Own writes.** `note_own_write(key)` stats the entry's file now and remembers the stamp, **keeping the last two per key** so two saves inside one tick are both recognised. **It also sets the entry's stored stamp (`watch_stamp`) to the stamp it just took**, with the watcher on or off: the copy the server holds now matches the file the editor wrote. An `Asset` key's stored stamp is the one of its `Ready` entry. **The manifest has no asset entry, so `watch_manifest(path)` creates its entry in the watch set and stats the file, whether or not the watcher is running; that is the manifest's stored stamp,** and the plugin calls `watch_manifest` again after each read of the file, so it always holds the stamp of the text the registry came from. `note_own_write(WatchKey::Manifest)` overwrites it like any other key. When `poll` drains `Changed { key, stamp }` and the stamp equals either remembered one, the change is dropped and that note and any older one are cleared. The stored stamp is set at the call, and not only when a note matches, for two reasons: a save made while the watcher is off is matched by no `Changed`, and with two saves in one tick the late match of the older stamp must not move the stored stamp back. Without it the stored stamp stays stale, and after `set_hot_reload` is turned off and on again the seed starts from it and reports the editor's own scene save as `SceneFileChanged`. Because `poll` and the saving system both run on the main thread, the note is always made before the `poll` that would drain the change. **Only `scene_save` and `save_manifest` (AP3) call it**, so neither the manifest nor a scene the editor saved is reported back as a disk change. An external edit has another stamp and is reported. A call for a key that is not in the watch set (a scene that is not loaded) does nothing, so a stale note can never hide a later edit. Import and replace are **not** own writes (see the API block).
- `AssetServer::poll` drains the channel as above, so a change costs nothing on the main thread until a frame polls.

#### Reload flow

`reload(guid)` works on **both targets** and is the only entry point; the watcher, `reload_all` and the `ReloadAssets` event all call it.

- State machine: a reload does not change `AssetState`. The asset stays `Ready` the whole time, because the consumer still holds the old value. `reload` returns `false` for `Unloaded` (nothing to reload; the next `request` loads fresh) and for `Failed` (use `retry`).
- A reload is a normal job (`reload: true`) on the same workers, with the same limits, source and back-pressure. On success the payload is queued with `generation + 1`. On failure the state and the generation stay, the error is stored for `last_reload_error`, `AssetStats.reload_failures` counts it, and `AssetFailed { reload: true }` is raised. The next successful reload clears the error.
- **Reading a file that may still be written (native).** The job (1) takes the stamp. When the file was modified less than `settle_ms` ago (default 50 ms), it reads nothing and returns `Outcome::Wait { until }`: **the wait is a not-before time that `poll` checks before it puts the job on the worker queue, never a sleep in a worker** ("The clock" gives the `Duration` formula; the comparison is `epoch + clock.now()` against `modified`, so a manual clock tests it, and a stamp in the future skips the wait). (2) It reads the file. (3) It takes the stamp again (`AssetSource::stat`, A6; the stamp from step 1 is the one stored for the asset when the job succeeds). If the stamp moved during the read, the bytes are discarded and the job starts over through the same `Outcome::Wait` (not before the new stamp's age reaches `settle_ms`), at most 3 times in a row, after which it fails with a retryable `Io("file kept changing")`. This stops a truncated file that decodes cleanly (a cut Ogg stream or WAV) from replacing a good one while the writer is still running; when the writer finishes, the stamp changes again and a normal `Changed` follows. The wait is absorbed by the detection delay in the worst case (the latency table: a change that the tick finds more than `settle_ms` old does not wait). On the web there is no stamp: the fetch is one request.
- **A failed read is retried, a failed decode is not.** For `Io`, `NotFound`, `Http` and `Network` the **server** retries the reload at 100, 200, 400, 800 and 1,600 ms (5 attempts, driven from `poll` on the server's wall clock, "The clock"; tests inject a manual one). That covers a Windows sharing violation (Defender, the search indexer, another editor holding the file) and a rename gap, which would otherwise leave the asset stale because the watcher has already stored the new stamp and will not report it again. **A `Changed` for the asset, or a `reload` call, cancels the pending retry timer** and starts a fresh job with the count reset. **Reporting:** `AssetFailed { reload: true }` and `AssetStats.reload_failures` fire **once per reload request**, after the fifth failed attempt or at once for a non-retryable error; the attempts in between only update `last_reload_error`, so a lock that clears within 100 ms makes no noise. After the fifth failure the asset keeps its old value with `last_reload_error` set, and the next edit or a `ReloadAssets` event tries again. `Decode`, `TooLarge`, `Unsupported` and `Utf8` are never retried by timer: the finishing write gives a new `Changed`. FA1's 1-to-16 s backoff concerns **first loads** (and also runs on this clock, below) and does not apply to reloads; FA5 retries nothing.
- **Last write wins.** A change that arrives while the asset is `Loading` or already reloading marks it dirty, and the mark remembers the newest stamp reported. When the job finishes, one more job starts at once, **unless the mark's stamp equals the stamp the finished job verified** (the change it recorded was already read). A burst of saves therefore costs at most one job running and one queued per asset, and the final bytes are the ones delivered. **An explicit `reload(guid)` call carries no stamp, so its dirty mark always starts one more job** after the one in flight; the "stamp already verified" exception is for the watcher's marks. This is what lets FA3 know its job reads the file after its call.
- **`forget` during a reload.** `forget(guid)` bumps the asset's epoch. The job in flight finishes, its `Done` carries the old epoch, and the server discards it: no delivery, no event, no error, no retry. A queued undelivered reload payload is dropped, the dirty mark, retry timer and retry count are cleared, the watch entry is removed and the generation returns to 0. A later `request` loads fresh. A `retry(guid)` or `retry_after` timer for a forgotten asset is dropped the same way.
- **Coalescing.** A reload payload that has not been taken yet is dropped when a newer reload of the same `Guid` finishes. Only the newest is delivered.
- **Spreading.** `take_loaded` releases reload payloads until it has released `max_reload_deliveries` (default 2) payloads **or** `max_reload_bytes` (default 16 MiB of decoded data) in this frame, whichever comes first, but **always at least one** when any waits. Extra payloads wait queued. A `git checkout` that touches 200 textures reloads over 100 or more frames instead of one hitch. First loads are not limited. A count alone is not a cost bound (two 8192 x 8192 textures are 512 MiB), so the byte cap bounds how much decoded data the glue hands to render in one frame. **The GPU work is capped again by render**: `TextureStore::insert` queues the image and render's `flush` system uploads it under `RenderSettings.max_upload_mpx_per_frame` (render-v1.md, "Textures", "Upload queue"; the first upload of a frame always runs). The two caps are independent and both only delay, never drop. A single payload larger than the cap is delivered alone, and the 20 ms frame promise does not cover it. Both settings are in `AssetConfig`.
- **Peak memory.** One reload holds the old value (in the consumer) and the new decoded payload, 2x for that asset, until the swap.
- **Web.** The same `reload` runs on `wasm32`: `fetch` with `cache: "reload"`, then the budgeted decode, then the same queue and rules. `cache: "reload"` bypasses the **browser's** HTTP cache only. It helps behind `exitium serve` or a dev server, which serve the new file; a CDN or itch.io may still return its cached copy.

#### Latency budget

The roadmap budget is 500 ms from the file write to the texture on screen. For a 2048 x 2048 PNG on Windows with the defaults, the worst case is a change that lands just after the entry was statted. **Formula:**

`total = max(interval, 8 x S) + S + 214 ms`, where S is the sweep time and 214 ms is the fixed part below.

| Step | ms | Basis |
|---|---|---|
| Wait for the next tick (`max(interval, 8 x S)`), plus the sweep S that reaches the entry | `max(250, 8 x S)` + S | `interval_ms`; S below. The settle wait (50) is inside this, because the tick that waits 250 ms finds a stamp older than `settle_ms` |
| `poll` drains `Changed` and starts the job | 17 | one frame at 60 Hz |
| File read (page cache) | 5 | 4 MiB at memory speed |
| `decode_png` | 120 | "Performance" budget |
| Edge bleed | 30 | "Performance" budget |
| `poll` collects the finished job (the next frame) | 17 | one frame |
| Texture create and upload, the glue in the same frame | 8 | **needs the ordering in "Schedules"** (the swap `before_set(RENDER_WINDOW)`; without it the upload slips to the next frame, +17 ms, and 484 ms at 2,000 assets becomes about 501 ms). Rounded up from render-v1.md's texture cost formula ("Performance", "Asset-cost budgets": a linear cost per Mpx plus a fixed part, with mips; the figure for this image is about 6.6 ms at the time of writing). The table uses 8 so a small change of render's figure does not move the total; FA5 measures it |
| The frame that draws it | 17 | one frame |
| **Fixed part** | **214** | 17 + 5 + 120 + 30 + 17 + 8 + 17 |

S is the number of loaded assets times the cost of one `fs::metadata` call. The 10 µs per call used below is an **assumption** (no measurement exists, and the sweep benchmark runs on the Linux runner, where `stat` is cheaper than NTFS through Defender). With it, 500 assets sweep in 5 ms and the total is about 469 ms.

| Loaded assets | S | interval | Total | Within 500 ms |
|---|---|---|---|---|
| 500 | 5 ms | 250 ms | about 469 ms | yes |
| 2,000 | 20 ms | 250 ms | about 484 ms | yes, 16 ms to spare |
| 3,125 | 31 ms | 250 ms (`8 x S` = 250) | about 495 ms | the edge |
| 5,000 | 50 ms | **400 ms** (`8 x S`) | about **664 ms** | **no** |

**The supported size is about 2,000 loaded assets** (a typical 2D game loads hundreds). Above it the interval stretches to keep the watcher under 11% of one core, and the 500 ms figure is not promised; it degrades to about `9 x S + 214` ms. If a project needs more, the later answer is a rotating sweep (stat a slice per tick, check recently-changed entries first) or `notify` (open question 13); neither is in the MVP. The reload promise is "within 500 ms up to about 2,000 loaded assets", not an unbounded one.

**The break-even is about 15 µs per call.** At 2,000 assets the formula gives 494 ms at 15 µs (S = 30 ms) and 502 ms at 16 µs (S = 32 ms, the interval stretches to 256 ms), so a cost above about 15 µs breaks the promise; at 20 µs the total is 574 ms (S = 40 ms, interval 320 ms). The supported size at a measured cost `c` is the largest N with `max(250, 8 x N x c) + N x c + 214 <= 500`. With S = N x c, the interval stays unstretched only while 8 x S <= 250 ms (S <= 31.25 ms), and the 500 ms bound on the stretched arm is 9 x S + 214 <= 500 (S <= 31.8 ms, from 286 / 9 = 31.78). So the limit is **S at most about 31.8 ms**. The unstretched arm alone would allow 36 ms, but it stops applying above 31.25 ms.

**A10 measures it** (its acceptance below): the real cost `c` of `fs::metadata` on Windows with Defender on, for 500 and 2,000 loaded files, and the real write-to-screen time. **Rewrite trigger:** if the formula, evaluated with the measured `c` at 2,000 assets, gives more than 500 ms (that is, `c` above about 15 µs, 1.5 x the assumed 10 µs), the table, the supported size and the Performance rows in this spec are rewritten in A10's PR before it merges. FA5 records the write-to-screen time of the whole path (through `TextureStore::pending() == 0`, not `size`, which answers before the upload) and the measured texture upload cost, and checks `max_reload_bytes` against it.

#### Manifest reload

The manifest file is watched as `WatchKey::Manifest`. `exitium_assets` without the `manifest` feature has no parser, so on a change the server only sets a flag. The plugin (AP4) registers the file with `watch_manifest` after it reads it, and calls `take_manifest_changed()` each frame in `poll_assets`; when it returns true it re-reads the file with `UnknownFields::Warn`, validates it as at startup, and diffs it against the registry:

- **Any error keeps the old registry** (rule 2) and sets `AssetStatus.manifest_reload_error`. A later good write clears it.
- **A new entry** is registered. It loads only when something requests it.
- **A changed path** renames the entry (the `Guid` stays), updates the watch set and reloads the asset when it is `Ready`.
- **Changed `ImageSettings`** reload the image, because the filter, mips and edge bleed change the decoded result and the texture.
- **A removed entry** is unregistered. The consumer's copy stays until its owner calls `forget`, since unloading is manual in the MVP. The removal is logged once.
- **The editor's own save** is dropped before it gets here by `note_own_write(WatchKey::Manifest)`. **`save_manifest` (AP3) is the one caller:** it takes the `&mut AssetServer` it needs, so no other crate makes the call. If a second call comes from elsewhere it is harmless, and if one save slips through, the diff is empty and does nothing.

#### Web behaviour

A browser cannot watch files, and the web build has no file system: assets arrive by `fetch`. So on `wasm32`:

- `watch.rs` is not compiled. `set_hot_reload` is a no-op, `HotReload` is ignored, `HotReloadState` is `Unavailable`, `AssetSettings.hot_reload` stays `false`, and one debug log line says so. Nothing else changes: the types, events, `generation`, `reload`, `reload_all`, `ReloadAssets` and the two consumer rules compile and behave the same, so game code and the facade glue need no `cfg`.
- **An explicit reload works.** Game code, or a dev page that calls into the game, may call `reload(guid)`; nothing calls it by default. The dev loop on the web stays rebuild, `exitium export` (or `cargo build` plus `wasm-bindgen`), and a page reload. `exitium serve` sends no-cache headers so the reload sees the new files.
- This adds no wasm-only crate and does not touch WebGPU. It does need **one more `web-sys` feature, `RequestCache`**, for `RequestInit::set_cache` (the "Dependencies" `web-sys` row and "Wiring for the intake PRs" list it). `cargo build --workspace --target wasm32-unknown-unknown` and the `--no-default-features` build of this crate check it (A8a, A9, AP4 acceptance).

#### Events, status and the agent surface

Reflected, so the editor and MCP read them without code (design rule 2):

| Item | Fields |
|---|---|
| event `AssetChanged` | `guid`, `path: String`. Raised when the watcher reports a change (not an own write), or when `reload` is called. |
| event `AssetLoaded` | `guid`, `kind`, `generation`. `generation >= 2` means a reload payload was released to consumers. |
| event `AssetFailed` | `guid`, `kind`, `message`, `reload: bool`. A failed reload leaves the asset `Ready`. |
| event `ReloadAssets` | `guid: Option<Guid>`, `kind: Option<AssetKind>`. Both `None` reloads everything `Ready`. Read by the plugin's `reload_assets` system. |
| resource `AssetSettings` | `hot_reload: bool`, `poll_interval_ms: u32` (`range(min = 50, max = 5000)`, default 250). Declared **`custom(history = false)`** (editor-mcp-mvp.md): an `ecs_set_resource_field` on it is journal-only, so `command_undo` never switches the watcher on or off behind the user's back. `apply_asset_settings` passes it to `AssetServer::set_hot_reload` when `is_changed`. **Initial value:** `AssetPlugin::build` inserts it from `AssetConfig.hot_reload` (`hot_reload = enabled`, `poll_interval_ms = interval_ms`), so the first frame's `is_changed` pushes the configuration the app already chose (FA5's debug-build default) instead of switching it off; `settle_ms` stays in `AssetConfig`. |
| resource `AssetStatus` (added fields) | `hot_reload: HotReloadState`, `reloaded: u64`, `reload_failures: u64`, `reload_failed_list: Vec<AssetFailure>`, `manifest_reload_error: Option<String>` |
| resource `SceneDiskChanges` (FA5) | `changed: Vec<SceneDiskChange { path: String, scene: Option<SceneId>, at_frame: u64 }>`. A loaded scene file that changed on disk adds its path (once). FA5's glue removes the path when it sees `SceneLoaded` for it, so a `LoadScene` or an MCP `scene_load` clears it. **A `scene_save` does not clear it:** the editor crates have no edge to the facade (C1, C2), so they cannot name this facade type, and the save echo is dropped silently. So a notice from an earlier external edit stays listed until the scene is loaded again, which is the safe direction (the agent or human sees "this file was edited outside"); the Console line and the panel say "not reloaded". |
| event `SceneFileChanged` (FA5) | `path`, `scene: Option<SceneId>`. |

**A scene changed on disk is visible to an agent in two ways** (agent parity; `ecs_list_events` returns counters only, so an event alone would be invisible to an MCP agent): `ecs_get_resource` on `SceneDiskChanges` lists the paths, and FA5 writes one `warn` log line, `scene "<path>" changed on disk; the running scene was not reloaded (use scene_load with mode replace)`, which `log_tail` and the editor Console show. The advice works for a loaded scene because FA3 turns a `LoadScene` of a `Ready` scene into a `reload` ("Facade glue").

No new MCP tool is needed (AM9's approach): `ecs_send_event` of `ReloadAssets` reloads from MCP and the editor, `ecs_set_resource_field` on `AssetSettings` turns the watcher on and off, and `ecs_get_resource` on `AssetStatus` and `SceneDiskChanges` reads the outcome. `asset_list` and `asset_get` also show `generation` and the last reload error. `ecs_send_event` is a bus command that is `UndoKind::NotUndoable` (journal only), which is right for a reload.

### Facade glue (contract)

By ruling (a) the facade holds every cross-crate system. These are issues FA1 to FA6 below (FA6 added by #248), each listing `crates/exitium/` under `Hotspots`. **FA1 is render-v1.md's G1b, not a second issue:** the architect files one issue (FA1, cross-linked as G1b), and adds this spec's blockers to it. The same holds for any other overlap with a peer spec's facade issue (the architect files each system once).

| Glue | Runs | Behaviour |
|---|---|---|
| Asset to render and UI (FA1, `AssetGluePlugin`) | **Delivery: `First`, after `ASSETS` and `before_set(RENDER_WINDOW)`. Request scan: `PostUpdate`, before `Extract`.** Neither runs in `Update`, so both work in Edit mode ("Schedules") | `take_loaded(Image)` becomes `TextureStore::insert(guid, ImageData, TextureDesc { filter, address: Clamp, mips })` built from the registry's `ImageSettings`; `take_loaded(Font)` becomes `FontStore::insert_font`. **Requests are change-driven, never a per-frame scan:** `Query<&Sprite, Changed<Sprite>>` and `Query<&Text, Changed<Text>>` (an `Added` row counts as `Changed`, so a spawn is seen) feed a `Local<HashSet<Guid>>` of `Guid`s already requested; the UI part calls `UiTree::referenced_assets` only when `UiTree::asset_refs_revision()` is newer than the glue's last seen value (ui-mvp.md U5, "Which assets the tree names"), and requests each image and font `Guid` it lists; it never walks the `UiDrawList` and does not look at `paint_revision`. `.ui` assets are requested the other way round: the glue drains `UiMarkupStore::wanted` every frame into requests (ui-mvp.md U24, "Markup and hot reload"), so a `ui_build_tree { markup }` of a `Guid` that has not loaded gets its text. A `Guid` that is not in a store and not yet requested is requested once. **Failures are retried by a separate, bounded rule**, because a change-driven scan never revisits an unchanged row: when a `Guid` reaches `Failed` with a transient error (`NotRegistered`, `NotFound`, `Io`, `Http`, `Network`), the glue counts the attempt in a `Local<HashMap<Guid, u8>>` and calls `AssetServer::retry_after(guid, delay)`, so the **server's wall clock** runs the timer from `poll` ("The clock"), not the app's `Time`, which does not advance in `SimulationMode::Frozen` and would leave a missing file unretried in Edit mode (the case of an agent adding a sprite and importing its file afterwards); the delays are 1, 2, 4, 8 and 16 seconds (5 attempts), after which the `Guid` stays `Failed`, is logged once, and only an editor `retry` or a fresh change of the referencing component (which removes it from the `requested` set on the final failure) requests it again. A permanent error (`Decode`, `TooLarge`, `Unsupported`, `Utf8`, `BadPath`) is never retried automatically. The retry map is empty in the normal case, so the system costs one `is_empty` check per frame. After a `forget` the glue drops the `Guid` from its `requested` set, so a later change of a sprite that names it requests it again; nothing else does, which is intended (unloading is a deliberate act in the MVP). Cost is proportional to the rows that changed, and 20,000 unchanged sprites cost one filter check per archetype chunk (budget below). A `Failed` state logs once with the path. |
| Asset to audio (FA2, `AudioGluePlugin`) | `First`, after `ASSETS` (not `Update`: the editor's play button must sound in Edit mode) | `take_loaded(Audio)` becomes `ClipStore::insert(guid, ClipData)`. In `First`, after `INPUT`: the autoplay unlock above. |
| Scene loading (FA3, `ScenePlugin`) | `First`, after `ASSETS` (not `Update`: `scene_load` must work in Edit mode) | An event `LoadScene { path: String, mode: LoadMode (Replace or Additive), parent: Option<Entity> }` is recorded in a facade-private `PendingSceneLoads` list (path, mode, parent), and the glue gets the text by the asset's state: `Unloaded` is `request`, `Loading` waits, `Failed` is `retry` (each served by the first payload, through the chain below with `reload` never called), and **`Ready` is `reload(guid)`**. `request` of a `Ready` asset does nothing and the server holds no copy of a delivered payload (D3), so without the `reload` a re-open of a loaded scene (an agent's `scene_load` with `mode: replace` after an external edit) would never get text. **Two decisions, kept apart.** **(a) Who calls `reload`: the glue's own bookkeeping, never the server's state.** `PendingSceneLoads` keeps one chain record per `Guid`, created by the first `LoadScene` for it: `recorded: u32` (the `generation(guid)` read at that moment, 0 for an asset that is not loaded) and `held: Option<String>` (the newest payload text so far). The glue calls `reload(guid)` **once per `Guid`**, when it creates the chain record of a `Ready` scene, **whatever `reload_pending(guid)` says**; it reads `recorded = generation(guid)` at that call. Two `LoadScene` events for one scene in a frame (an `Additive` pair), or a second one while the chain runs, join the chain and make no second call. If a watcher reload is already in flight, the server's dirty-again rule gives the glue's call a job of its own that starts after it (an explicit `reload` has no stamp to compare, so it always starts one, "Reload flow"), so the glue's job reads the file after the `LoadScene` arrived. **(b) Which payload serves the entries: the last of the chain.** The glue takes the `Scene` payloads each frame (`generation` 1 or `>= 2`). A payload for a `Guid` with a chain record and `generation > recorded` is **held** (it replaces `held`; it is never parsed yet and never raised to FA5, because it may be the older job of an in-flight pair and predate the change the `LoadScene` is meant to pick up). When `reload_pending(guid)` is **false** after the glue has taken the frame's payloads, the chain is over and `held` is the newest bytes read: it is parsed and instantiated with `resolve_asset` from the registry for each entry, in event order, the glue requests `SceneInstance.asset_refs`, sends `SceneLoaded { scene, path }` or `SceneLoadFailed { path, errors: String }` (reflected events) and removes the entries and the chain record. A payload with `generation <= recorded` predates the call, is not part of the chain, and takes the ordinary path below. **Failure.** An `AssetFailed { reload: true }` for a `Guid` with a chain record ends the entries with `SceneLoadFailed`, drops `held`, and leaves the world alone, **only when it came after the call and `reload_pending(guid)` is false afterwards**, that is, nothing else is on its way. A failed in-flight watcher reload therefore does not fail the load while the glue's own job is still pending (`reload_pending` is true, and the entries keep waiting for its payload). If the glue's own job is the one that fails, the load fails even when an older payload is held: the newest read failed, and the world keeps its scene. A load never waits for a payload that cannot arrive and never fails for a reload that is not the last of its chain. A first-load failure (`AssetFailed { reload: false }`, the `Unloaded`, `Loading` and `Failed` paths) ends the entries the same way. **Everything else.** A reload payload for a `Guid` with no chain record, or with `generation <= recorded`, goes to FA5's notice (until FA5 merges, FA3 drops it). `Replace` calls `despawn_scene` for the active scene first. The glue lives in a facade `ScenePlugin`, which inserts `Scenes` and calls `scene::register_types` (D7: `exitium_scene` has no `Plugin`). **Scenes with prefab instances (SP10, FD2; FA3 is not reopened):** FD2 adds one more state to a `PendingSceneLoads` entry, **`WaitingForPrefabs`**. It is **facade-private**: not a public type, not an event, not a field of a status resource (FA3 has none, and the re-export list does not name it); it is seen only from outside as the delay before `SceneLoaded` or `SceneLoadFailed` (and, in the editor, as `scene_load`'s `PrefabsPending`). When the chain's payload has been chosen and parsed (rules (a) and (b) above), the glue requests `ParsedScene::prefab_guids()`. If every one of them is `Ready` in the store it instantiates at once, with `prefabs: Some(&PrefabStore)`; otherwise **the chain record is removed and the entries move to `WaitingForPrefabs`, each holding the text it parsed**, and they instantiate when the last prefab is `Ready`. A newer payload for that scene during the wait has no chain record, so it takes the existing path (`generation <= recorded` or no record: FA5's `SceneFileChanged` notice) and **never retargets a waiting entry**: the load shows the file as it was read when `LoadScene` was served. A second `LoadScene` for the same scene during the wait starts its own chain and entry. `Replace` calls `despawn_scene` when an entry instantiates, not when it starts waiting, so a prefab that fails leaves the old scene in place. A prefab that fails, or stays `NotFound` after the FA1 retry schedule, ends the load with the existing `SceneLoadFailed { path, errors }`, with `PrefabFailed(guid)` in the text of `errors`, and nothing is instantiated. **No event shape changes.** The wait starts after the chain is over, so the `reload` and `reload_pending` rules (a) and (b) are unchanged. **Discard (#248, FA6; FA3 is not reopened).** `play_stop` (editor-mcp-mvp.md "Stop and pending loads") drops every load the game left pending by calling `exitium_scene::SceneLoadHook::discard_pending`, a function pointer in a resource that `ScenePlugin` inserts, so the editor reaches the facade-private list with no crate edge. For this the glue reads `LoadScene` through an `EventCursor` that it keeps inside `PendingSceneLoads` (not as an `EventReader` parameter, whose cursor is system state). The function, called with `&mut World` outside the schedule: (1) reads that cursor to the end of `Events<LoadScene>` and counts what it skipped (`unread`); (2) removes every entry that is not in `WaitingForPrefabs` (`pending`); (3) removes every `WaitingForPrefabs` entry with its held text (`waiting_for_prefabs`); and returns the three counts as `DiscardedLoads`. An entry is in exactly one state, so the counts are disjoint and `unread + pending + waiting_for_prefabs` is the number of loads dropped. It does not despawn, does not touch `Scenes` and sends no `SceneLoadFailed`: nobody is waiting for the answer, because the game that sent the `LoadScene` is the run Stop ended. **A chain record outlives its entries as an orphan** (a record with no entry) and is removed when `reload_pending(guid)` is false, so the payload of the glue's own `reload` is not mistaken for a disk change. The chain record also keeps `watcher_in_flight: bool`, the value of `reload_pending(guid)` read when the record was created (before the glue's own call). **An orphan's last payload is dropped** (no instantiation) **unless `watcher_in_flight` is true**, and then it goes to FA5's notice path (`SceneFileChanged`, a `SceneDiskChanges` entry, the `warn` line), because a real disk change was on its way and no entry is left to consume it. An `AssetFailed { reload: true }` for an orphan is dropped (the assets plugin has already reported it), and so is an `AssetFailed { reload: false }` that arrives for a `Guid` with no record and no entry. A `LoadScene` for the same `Guid` that arrives while an orphan runs joins it like any second `LoadScene` (rule (a)), and the chain is live again. A first payload (`generation` 1) that no entry wants, because the load was `Loading` at Stop, is dropped; the asset is then `Ready`, so the next `LoadScene` for it takes the `reload` path and reads the file again. **Limits:** an asset job in flight is not cancelled (the asset ends up cached, which is not world state). A real disk change whose watcher reload **starts after the chain began** (between Stop and the end of the glue's own job) is dropped with the orphan's payload and raises no `SceneFileChanged`, because the glue cannot tell that payload from its own; only a watcher job already in flight at creation is recorded (`watcher_in_flight`). The window is small, and the next change of the file raises the notice. A `LoadScene` sent after the call is served as usual: the cursor is past the old events and the list is empty. |
| Hot reload (FA5, in `AssetGluePlugin`, `AudioGluePlugin` and `ScenePlugin`) | `First`, after `ASSETS` and (the image and font swap) `before_set(RENDER_WINDOW)`: the swap, and the UI marks in the same system | Applies the rules of "Hot reload" to `generation >= 2` payloads: images and fonts go through `TextureStore::insert` and `FontStore::insert_font`, which **replace in place** (the old texture is released only after the new one exists and is uploaded; render rebuilds a replaced font's text state itself, so there is no caller flush; render-v1.md "Textures"); a clip goes to `replace_clip`, and the music slot crossfades if it plays that clip; a `Scene` reload payload **that no pending `LoadScene` wants** (FA3) is dropped, its path is added to `SceneDiskChanges`, `SceneFileChanged { path, scene }` is sent and one `warn` line is logged (FA5 drops only those; a payload a pending `LoadScene` wants, or that a discarded load's orphan chain still waits for (#248), is FA3's and raises no notice, except an orphan whose chain began with a watcher reload in flight: its last payload takes the notice path). UI, **replace only (`generation >= 2`)**: when `TextureStore::size(guid)` changed across an image replace the glue calls `UiTree::image_changed(guid)` once, and a font replace (`RenderAssetReplaced { kind: Font }`) calls `UiTree::font_changed(Some(guid))` (the parameter is `Option<Guid>`, ui-mvp.md "Asset changes"). The first-load calls (`generation == 1`) are ui-mvp.md F2's, so one event never gets two calls ("Who calls what" in ui-mvp.md). The glue removes a scene path from `SceneDiskChanges` when it sees `SceneLoaded` for it. It also sets `HotReload.enabled` from `cfg!(debug_assertions)` and the `editor` feature when it builds `DefaultPlugins`. A failed reload is already reported by the assets plugin and the glue leaves the stores alone. Reload failures are **not** retried by the FA1 rule: the server retries a failed read itself ("Reload flow"). |
| Save to disk (#110, not facade) | editor | `write_scene` then `native::write_atomic` then `AssetServer::note_own_write(WatchKey::Asset(guid))` (so the save is not reported back as a disk change) then `AssetRegistry::register` for a new file. The manifest is different: `edit::save_manifest` (AP3) makes its own `note_own_write(WatchKey::Manifest)` call, so #110 composes no call for it. The editor depends on all three crates, so #110 composes it; no facade code is needed. |

### CLI

`exitium` (`exitium_cli`, native Windows only, already in `NATIVE_ONLY`) has three subcommands in the MVP.

```
exitium new <name> [--dir <parent>] [--engine-path <dir> | --engine-git <url> [--engine-rev <rev>]]
exitium export --target windows|web [--project <dir>] [--out <dir>] [--check] [--json]
exitium serve <dir> [--port 8080]
```

Arguments are parsed by hand (about 150 lines): no `clap`. Exit codes: 0 ok, 1 failure (a message on stderr that names the cause and the fix), 2 usage. With `--json` the command prints exactly one JSON object on stdout at the end (hand-written, flat, about 30 lines) so that the MCP export tool can parse it.

#### `exitium new <name>`

`name` is `[a-z][a-z0-9_]*` (snake case; one name for the package, the binary and the wasm file, so no hyphen ambiguity). The command refuses to overwrite an existing directory. Layout (the files are embedded in the CLI with `include_str!` from `crates/exitium_cli/template/`):

```
<name>/
  Cargo.toml            [package] name, edition 2024; [dependencies] exitium (path or git, see below);
                        [features] editor = ["exitium/editor"], luau = ["exitium/luau"] (declared and never enabled by a manifest, ADR-0007 rule 1.3; the facade declares `luau`, intake 2); target.'cfg(target_arch = "wasm32")'.dependencies wasm-bindgen = "=0.2.130"
  rust-toolchain.toml   channel = the engine's pinned toolchain; targets = ["wasm32-unknown-unknown"]
  exitium.project       the project file (below)
  .gitignore            /target, /dist
  CLAUDE.md             a short guide for an agent: build, run with the editor, MCP, export commands, the rules of the engine's parity design
  src/main.rs           App::new().add_plugins(DefaultPlugins).add_systems(Startup, load_main_scene).run();
                        load_main_scene sends LoadScene { path: "scenes/main.scene", mode: Replace, parent: None }
  assets/
    assets.manifest     the manifest with one entry, scenes/main.scene (a minted Guid, written in the canonical layout)
    scenes/main.scene   one entity, the `@main_camera` record of the example above with its full
                        Name, Transform2d and Camera2d field lists, so it loads with no defaults involved
```

`cargo run --features editor` starts the game with the editor and the live-control server (the `editor` feature lives in the facade, C2). `cargo run` starts the plain game. The `wasm-bindgen` pin makes the game's lock file resolve the same library version as the engine's workspace, so the one CLI version in "Export tools" is the right one. The engine reference defaults to a **path dependency on the checkout the CLI was built from** (`CARGO_MANIFEST_DIR/../..` baked in at compile time), because nothing is published (jam-mvp.md open question 5). `--engine-git <url> [--engine-rev <rev>]` writes a git dependency instead (the repository is public); `--engine-path` writes another path. The generated project must pass `cargo check` and `cargo check --target wasm32-unknown-unknown` (a CLI test does this when the toolchain is present).

The **project file** is `%exitium-text 1 root exitium_cli::Project`:

```
%exitium-text 1 root exitium_cli::Project
(
  name: "my_game",        // package and binary name
  title: "My Game",       // the exported page's title
  width: 1280,            // the exported page's canvas size
  height: 720,
  background: "#101018",  // the exported page's background colour
  export_features: [],    // extra cargo features for `exitium export`, never "editor"
)
```

**What reads it, and when.** Only `exitium` itself reads the project file, and only in `exitium export` (step 1, before anything is built). `exitium new` writes it. Nothing reads it at run time: the game binary never parses it, and the editor does not. The window title and size of the running game come from the game's own `WindowConfig` in `src/main.rs`; `exitium new` writes the same title, width and height into both files, so they agree at creation and are independent afterwards (an edit to one is not picked up by the other). `export_features` is a list of cargo feature names passed as `--features` together with `--no-default-features`; the exporter refuses a list that contains `editor`. Its default is the empty list. **A list that contains `luau` turns scripts on for the web export** ("`exitium export --target web`"): `luau` is the forwarding feature of ADR-0007 rule 1.3, which only a command line enables. On the Windows target it changes nothing.

It is read through `exitium_serial::parse_syntax` and a walk over the syntax tree (fields by name, `leaf::unescape_string` for strings). The CLI derives no `Reflect` (`exitium_cli` is in the reflect derive's `NOT_DERIVE_USERS`, reflect-model.md), and the root type name is a label, not a registered type. The export reads each manifest entry's `path` from `assets/assets.manifest` the same way. Unknown fields are ignored with a warning.

#### `exitium export --target windows`

1. Read `exitium.project`; locate the crate (`--project`, default the current directory). Refuse a non-Windows host: `export --target windows` is Windows only in the MVP.
2. `cargo build --release --bin <name> --no-default-features` (plus the project's optional `export_features`, default none; `luau` among them changes nothing on this target and needs no SDK, because native always builds Luau, ADR-0007 rule 1). **`editor` is never enabled**, so the exe contains no editor and no live-control server.
3. Stage `dist/<name>-windows/`: `<name>.exe`, and `assets/` holding `assets.manifest` and only the files the manifest lists, copied with their relative paths. A manifest entry whose file is missing is an error that lists all of them. A file under `assets/` that the manifest does not list is a warning and is not shipped.
4. Write `dist/<name>-windows.zip`: a deterministic archive (entries sorted by path, forward slashes, fixed timestamp 1980-01-01, deflate through `zip` with the `deflate-flate2` feature, one top folder `<name>-windows/`). Two exports of the same inputs give the same bytes.
5. Report: file count, total bytes, zip bytes, warnings.

The exe finds its assets next to itself (`AssetConfig::discover`: `<exe dir>/assets`).

#### `exitium export --target web`

**Scripts off and scripts on (ADR-0007 rules 1.3 and 7).** A web export has scripts **on** exactly when the project file's `export_features` contains `luau`, and **off** otherwise. No manifest enables the feature, so it only ever arrives on the command line. **Scripts off** is the default and builds the SDK-free stub: it needs no wasi-sdk, and its page has no WASI shim, import map or `exnref` probe, so the floor stays Chrome or Edge 113. **Scripts on** builds the real Luau VM and needs the pinned wasi-sdk, the shim, and a browser with `exnref` (Chrome or Edge 137). The steps below say where each differs.

1. **Preflight** (also `--check`, which stops here): the `wasm32-unknown-unknown` standard library exists (`rustc --print target-libdir --target wasm32-unknown-unknown`); `wasm-bindgen --version` is on `PATH` and equals the `wasm-bindgen` version in the game's `Cargo.lock`; `wasm-opt` is optional. **Scripts on adds the SDK row:** `WASI_SDK_PATH` names a directory that holds the pinned wasi-sdk 34.0 (ADR-0007 "Pins"), checked by the files the build needs (`bin/clang` and the library directories that ADR-0007 rule 4 links from; C4b confirms the exact layout on a real SDK). A missing or wrong SDK makes **both `exitium export` and `exitium export --check` fail** (exit 1), and neither falls back to the stub: a script game built without Luau would run with its scripts silently doing nothing. The CLI downloads nothing (D9: no network code), so the fix text names the pinned release file for the host, its SHA-256 (both from ADR-0007 "Pins"), and the steps: unpack it and `set WASI_SDK_PATH=<dir>`. Each failure prints the exact command to fix it (below).
2. `cargo build --release --target wasm32-unknown-unknown --bin <name> --no-default-features`, plus `--features <export_features>` as for Windows. **Until C4b merges, C4a refuses a web export whose `export_features` contains `luau`** (exit 1, "scripts on needs the SDK check of C4b"), because C4a has no SDK check and ADR-0007 rule 7 forbids building the stub for a script game. C4b removes the refusal. **Scripts on** therefore passes `--features luau` **on the command line** (ADR-0007 rule 1.3), and sets `WASI_SDK_PATH` and the target-scoped compiler variables of ADR-0007 rule 3 (`CC_`, `CXX_`, `AR_`, `CFLAGS_`, `CXXFLAGS_`, `CXXSTDLIB_wasm32_unknown_unknown`, derived from the SDK directory) for the child `cargo` only. It sets no `RUSTFLAGS` and no global `LUAU_CXXFLAGS`.
3. `wasm-bindgen --target web --no-typescript --out-dir <stage> --out-name <name> target/wasm32-unknown-unknown/release/<name>.wasm`. This writes `<name>.js` and `<name>_bg.wasm`. The platform and render examples already use this recipe with a `main` entry (app-platform.md PL5, render-v1.md I12), and C4a confirms it for the template. `main` returns after `run()` on the web (app-platform.md, "Runner contract").
4. `wasm-opt`. **Whether `exitium export` runs `wasm-opt` at all, and which Binaryen version it pins, is #155's decision** (SP18, `export-examples.md`; ADR-0007 "Consequences"). Until it decides, C4a runs `wasm-opt -Oz` on `<name>_bg.wasm` when it is on `PATH` (the implementer verifies the flags on a real run) and skips the step with a note otherwise. Two rules hold either way (ADR-0007 rule 7 and "Pins"): the call uses **an explicit feature list, never `--all-features`** (Chrome 158 rejects the compact imports that flag turns on), and **a failing `wasm-opt` falls back to the unoptimised `<name>_bg.wasm` with a warning and never breaks the export** (the warning is in the report and in the `--json` output, and the exit code stays 0).
5. Write `index.html` from an embedded template: the title, a `<canvas id="exitium-canvas">` (the platform's default canvas id, app-platform.md) sized from the project file, the background colour, a "Loading" text that the module removes, and a module script `import init from "./<name>.js"; await init();`. If `navigator.gpu` is missing, the page shows "This game needs WebGPU (Chrome or Edge 113 or later on Windows)" and does not load the module. Any error from `init` is shown in the page and in the console.
   - **Scripts off: that is the whole page.** It has no WASI shim, no import map, no memory capture and no `exnref` probe, and its floor stays Chrome or Edge 113.
   - **Scripts on: the browser floor is Chrome or Edge 137** (ADR-0007 rule 8, decided; luau-wasm-spike.md "Browser floor"). The Luau wasm module uses WebAssembly exception handling with `exnref`, and the 113 check alone would pass on a Chrome that then fails inside `init` with an opaque `CompileError`. So the page tests the **feature, not a version**: before it loads the module it runs `WebAssembly.validate` on a 28-byte module with one `try_table` (opcode `0x1f`; the bytes are in the spike's Appendix A) and, on `false`, shows "This game needs a browser with WebAssembly exception handling (Chrome or Edge 137 or later)" and does not load the module. The legacy exception ABI is not built, so Chrome and Edge 113 to 136 are out for script games. The probe's negative case was not run in the spike; C4b's PR runs it.
   - **Scripts on: the loader contract** (ADR-0007 rule 5). The generated loader (a) carries an **import map for the bare specifier `wasi_snapshot_preview1`**, which `wasm-bindgen --target web` emits, pointing at a shim file `wasi_shim.js` of the eight imports (`environ_get`, `environ_sizes_get`, `clock_time_get`, `fd_close`, `fd_fdstat_get`, `fd_seek`, `fd_write`, `proc_exit`) that the export copies next to `index.html`; and (b) **captures `instance.exports.memory` as soon as the instance exists** and gives it to the shim, because `_initialize` writes to linear memory before `init()` returns (the spike wraps `WebAssembly.instantiateStreaming` before it imports the glue). **The game's `bin` `main` is the single start function:** `wasm-bindgen` runs it, and its first statement is the once-guarded `_initialize` (SP9's code, ADR-0007 rule 5), so the loader declares no start function and does not call `_initialize` itself.
6. Copy the manifest and its files to `<stage>/assets/` as in the Windows export. **Scripts on** also writes `wasi_shim.js` to the stage, so it is in the zip.
7. Write `dist/<name>-web.zip` with `index.html` at the **root of the zip** (itch.io requires it), the same deterministic rules, and report raw and compressed wasm sizes (the entry's deflate size stands for the gzip size; budget 10 MB, jam-mvp.md) and the file count. The implementer checks itch.io's current HTML5 limits on file count and size and puts them in a constant that produces a warning.

The page must be served over HTTP (browsers do not run wasm modules from `file://`). `exitium serve <dir>` is a std-only static server (one thread per connection, `GET` only, loopback only, `Content-Type: application/wasm` for `.wasm`, `text/javascript` for `.js`, no cache) for testing in Chrome without Python or Node. It is the last CLI issue and is optional for the MVP exit.

#### Export tools

| Tool | For | Version | How to get it | How the CLI checks |
|---|---|---|---|---|
| Rust toolchain | both | the game's `rust-toolchain.toml` (same as the engine, 1.100.0) | rustup | cargo itself |
| MSVC build tools | windows | any VS 2022 Build Tools with the "Desktop development with C++" workload | Microsoft | cargo's link error is passed through |
| `wasm32-unknown-unknown` target | web | from `rust-toolchain.toml` (`targets`) | rustup installs it with the toolchain | `rustc --print target-libdir --target wasm32-unknown-unknown` exists |
| **`wasm-bindgen-cli`** | web | **exactly 0.2.130** (the workspace `wasm-bindgen`; it must equal the library version in the game's `Cargo.lock`) | `cargo install wasm-bindgen-cli --version 0.2.130 --locked` (builds from source, a few minutes) | `wasm-bindgen --version` against the lock |
| `wasm-opt` (Binaryen) | web, optional (smaller wasm) | any recent release; whether the export runs it, and the pinned version, is #155's decision | a Binaryen release on `PATH` | `wasm-opt --version`. A failing run is a warning and the unoptimised module ships (step 4) |
| **wasi-sdk** | web, **only when scripts are on** (`export_features` has `luau`) | exactly 34.0 (ADR-0007 "Pins" gives the release file and SHA-256 per host) | download the pinned release, unpack it, `set WASI_SDK_PATH=<dir>` | `WASI_SDK_PATH` names a directory with `bin/clang` and the SDK library directories. Missing: `export` and `--check` both fail with the fix text and never build the stub (step 1) |
| Chrome or Edge 113 or later with WebGPU (137 or later when the game runs scripts: `exnref`, ADR-0007 rule 8) | to run the web build | | | the generated page tests WebGPU and, for a game with scripts, exception handling ("`exitium export --target web`", step 5) |

Not needed: Node, npm, `trunk`, `wasm-pack`, a system `zip`, Python, and (for a game without scripts) wasi-sdk. `exitium_cli` has a constant `WASM_BINDGEN_VERSION = "0.2.130"`, and a test fails when it differs from the `wasm-bindgen` version in the workspace `Cargo.lock` and in the template, so a version bump in the engine cannot leave the CLI behind. If the game's lock names another version, the error says: `this game locks wasm-bindgen X; install the CLI with the same version: cargo install wasm-bindgen-cli --version X --locked` and, for a game created by `exitium new`, `cargo update -p wasm-bindgen --precise 0.2.130`.

#### Does CI have to change?

**No `.github/workflows/` change is required for the MVP.**

- `cargo xtask ci wasm` already builds every non-`NATIVE_ONLY` crate for wasm32, and `exitium_cli` is already `NATIVE_ONLY`. `exitium_assets`, `exitium_audio` and `exitium_scene` build for wasm32 and are covered.
- The Linux runner image already has `libasound2-dev` (`ci/runner/linux/Dockerfile`), which kira's `cpal` needs on Linux. Audio tests use `AudioOutput::Null`, so no sound card is needed.
- `wasm-bindgen-cli` is not on the runners. The export tests use a fake `wasm-bindgen` script and a fake `cargo` shim (a plan test: the CLI builds a list of commands and the test checks it), and the real web export is the Stage 4 rehearsal, run by hand on Windows. A real export test is `#[ignore]`d.
- **Scripts on needs the wasi-sdk, which is outside this spec's CI scope.** The SDK layer of the Linux image, its provisioning and the linked Luau check are ADR-0007 follow-up 1 (`xtask/`, `ci/runner/linux/Dockerfile`; the owner pushes any workflow change). C4b's tests use a fake SDK directory and the fake tools, so they need none of it, and the workspace wasm build stays SDK-free (ADR-0007 rule 1).
- The `deny` job runs automatically on the new dependencies. It needs the `deny.toml` exception for `triple_buffer` (below), which is a hotspot file in intake 1, not a workflow. The ADR behind it is AD1 (#137), a separate PR that merges first.
- If the owner later wants a CI web-export smoke job, that is a change to `.github/workflows/ci.yml` (the owner pushes it) plus `cargo install wasm-bindgen-cli --version 0.2.130 --locked` in `ci/runner/linux/Dockerfile` (not a workflow, but the runner image must be rebuilt by the owner). It is not proposed for the MVP.
- Intake should extend the xtask wasm step to `cargo build --examples --target wasm32-unknown-unknown` for `exitium_assets` and `exitium_audio` (as app-platform.md proposes for platform), so the two web examples are checked in CI. That is an `xtask/` edit, which intake holds.

### Threading

- **Main thread.** Every public function of `exitium_assets`, `exitium_audio` and `exitium_scene` is called from the main thread, inside a system. ECS execution is single-threaded in the MVP.
- **Assets, native.** Two worker threads (`exitium-assets-0`, `-1`) read and decode. They share the job queue, an atomic byte counter and the result channel with the main thread, and nothing else. They never touch the world, a registry or a consumer. The roadmap says the live-control server is the only extra thread (jam-mvp.md, Threading); that line did not count these workers or the audio device thread (cpal's). Both are listed here. Workers exit on drop. The web has no worker. **Hot reload adds one more native thread**, `exitium-assets-watch`, only while `HotReload.enabled` is true (a debug build or the `editor` feature, never an exported game). It shares the watch set (a mutex-guarded `Arc` that the main thread replaces copy-on-write; the thread clones it and stats outside the lock) and an `mpsc` channel with the main thread and nothing else ("Hot reload").
- **Audio.** The device callback runs on the audio thread (native) or on the main thread from timers (web). The engine communicates with it through kira's lock-free command queues. Game code never blocks on audio.
- **Scene.** Pure synchronous functions. Parsing may run on any thread (serial's `Syntax` is `Send + Sync`), but binding and instantiation need `&mut World`, so a scene load is a main-thread step.
- **CLI.** A single thread. It spawns `cargo`, `wasm-bindgen` and `wasm-opt` as child processes and waits. `serve` uses one thread per connection.

## MCP / editor surface

Per cross-spec rule C4, this section is the list of what the three runtime crates expose. #110 builds every tool and panel generically from reflection and commands. A capability is parity-complete when the editor action and the MCP tool call the same function.

**Reflected surface.** `AssetKind`, `ImageFilter`, `ImageSettings`, `AssetInfo`, `Manifest`; resource `AssetStatus` (`manifest: ManifestState`, `requested`, `loading`, `ready`, `failed` counts, `failed_list: Vec<AssetFailure { guid, path, message }>`, and the hot reload fields of "Hot reload"); resource `AssetSettings` (`hot_reload`, `poll_interval_ms`; `custom(history = false)`); resource `SceneDiskChanges` and its record type `SceneDiskChange` (FA5); events `AssetChanged { guid, path }`, `AssetLoaded { guid, kind, generation }`, `AssetFailed { guid, kind, message, reload }`, `ReloadAssets { guid?, kind? }`, and `SceneFileChanged { path, scene }` (FA5). `Name`, `SceneMember` (`derived`), `SceneId`, resource `Scenes`; events `LoadScene`, `SceneLoaded`, `SceneLoadFailed` (FA3). `AudioSettings`, `AudioStats`, `Bus`, events `PlayAudio`, `StopAllAudio`, `PlayMusic`, `StopMusic`. Inspector fields: `Name` (text), `ImageSettings` (enum and two checkboxes), `AudioSettings` (four sliders). Components that hold a `Guid` asset reference (`Sprite.image`, `Text.font`, UI images) show an **asset picker**: the field carries `custom(widget = "asset", kind = "image")` (or `"font"`), which render and UI add to their derives; the picker lists `asset_list` for that kind. **The editor builds the picker generically** (ED10 in editor-mcp-mvp.md, which is `Blocked by` RA1 and UA1): it reads the field's `custom("widget")` and `custom("kind")` from `TypeInfo`, shows the registered assets of that kind (with a thumbnail for images), and writes the chosen `Guid` through `SetField`; a field of type `Guid` without the widget stays a text box. The attribute is added by the issues RA1 (render) and UA1 (ui), see "Downstream adjustments".

**Commands and tools #110 builds.** Names follow `<domain>_<verb>`. "Undo" says what the bus records.

| Capability | Plain Rust function (this spec) | Tool | Kind and undo |
|---|---|---|---|
| List assets with state, error, kind, settings, and optionally the unregistered files | `AssetRegistry::iter`, `AssetServer::state`, `native::scan` | `asset_list` (filters: kind, state, `include_unregistered`) | read |
| One asset in detail (info, state, error, generation, last reload error, decoded size and duration, which scenes reference it; **from AK1 (SP10) also which data assets and prefabs**) | `AssetRegistry::get`, `edit::find_references` | `asset_get` | read |
| Import a file (copy into `assets/`, or register in place when it is already inside), set kind and settings, downscale an image to `max_dimension` (default 4096) | `edit::import_asset` | `asset_import` | command. Undo removes the registration and deletes the copy it made. |
| Register a file that is already under `assets/` | `edit::register_asset` | `asset_register` | command. Undo unregisters. |
| Change image settings | `edit::set_image_settings` | `asset_set_settings` | command. Undo restores the old value. |
| Rename or move (the `Guid` stays, so no scene changes) | `edit::rename_asset` | `asset_rename` | command. Undo renames back. |
| Remove (the file goes to `<root>/.trash/`); the result lists the scenes that still reference the `Guid` | `edit::remove_asset`, `edit::find_references` | `asset_remove` | command. Undo moves the file back and re-registers. **AK1 (SP10) changes two things, and the second is new behaviour, not an extension of an existing guard (SP4 has none: `remove_asset` removes and the result lists referrers).** (1) `find_references` also reads `Data` and `Prefab` files. (2) For an asset of kind `Data` or `Prefab` **only**, `remove_asset` first calls `find_references`; when anything names the `Guid` (a base, a nested instance, a scene instance, or any other mention), it **refuses**: it returns `Err(AssetError::InUse { referrers })` (`referrers` is the `Guid`s found, sorted), moves no file, and leaves the registry and the manifest as they were. For `Image`, `Font`, `Audio`, `Scene` and `Text` nothing changes: the removal proceeds and the result lists the scenes that still reference the `Guid`. The `asset_remove` tool result for a refusal is an error that carries the referrer list (guid, path and kind of each), so an agent sees what to change first (remove or change the referrers, or flatten a variant); the removal cannot be forced, so no variant or container is left dangling. Undo of an allowed removal is as before. |
| New, open (load), save, save as; list; validate text | `Scenes`, `write_scene`, `ParsedScene`, `validate_scene`, `despawn_scene` | `scene_new`, `scene_load` (`mode`, `parent`), `scene_save` (`path?`, `scope?`), `scene_list`, `scene_validate` (`text` or `path`) | `scene_load` and `scene_new` are commands: additive undo despawns the instance; replace keeps the previous scene's text and undo reloads it. `scene_save` is a command that writes a file, not the world, so it has **no undo** (editor-mcp-mvp.md: kind C, undo "none"); its result carries the `SceneWarning` list (unsaved components, out-of-scope parents), so an agent that forgot `#[reflect(Component)]` is told. `scene_list`, `scene_validate` are read-only. **Prefab instances (SP10, `editor-mcp-mvp.md` and SP8 own the wiring):** `scene_load`, `scene_validate` and `scene_save` pass the `PrefabStore` as `prefabs`; `scene_load` requests the prefabs that are missing and returns `PrefabsPending { guids }` so the agent can retry; **`scene_save` gains `drop_stale`** (parity: an agent must be able to clean a stale instance entry), and `scene_load` and `scene_save` surface `StaleInstanceEntry`. `InstanceOrigin` is in `INTERNAL_COMPONENTS`, and undo of a despawn, copy and paste of an instance go through `write_scene` (`SaveScope::Entities`) and `instantiate`, never component by component. |
| Create an entity for authoring | `mark_member(world, entity, active_scene)` | `ecs_spawn_entity` and the hierarchy's "Create entity" (editor-mcp-mvp.md) | command. The editor's **`SpawnHooks` entry calls `mark_member`** (and creates an "Untitled" scene when `Scenes.active` is `None`), or the entity is not saved. |
| Play a sound or music, stop, set volume, read the stats | the events and resources of `AudioPlugin` | **No `audio_*` tool is built** (AM9). `ecs_send_event` with `PlayAudio`, `PlayMusic`, `StopMusic` or `StopAllAudio`; `ecs_set_resource_field` on `AudioSettings`; `ecs_get_resource` on `AudioStats` | The four events go through `ecs_send_event`, a bus command that is `UndoKind::NotUndoable`: the audio actions are **journal-only** (recorded in the journal, not undone). The volume edit is `ecs_set_resource_field` on `AudioSettings`, an ordinary undoable resource edit, and it replaces the old `audio_set_volume`. The schema and `ecs_list_events` give an agent discovery, so the named tools were not needed. |
| Reload assets, turn hot reload on or off | `AssetServer::{reload, reload_all}`, the `AssetSettings` resource | `ecs_send_event` with `ReloadAssets`; `ecs_set_resource_field` on `AssetSettings`; `ecs_get_resource` on `AssetStatus` | The event goes through `ecs_send_event` (`UndoKind::NotUndoable`, journal only). `AssetSettings` is `custom(history = false)`, so editing it is **journal-only**, never undone: undo must not toggle the watcher. No named tool (AM9's approach). |
| Create a project, export | the CLI (`exitium new`, `exitium export --json`, `--check`) | `project_new`, `project_export_check`, `project_export` (`target`, `out?`) | **MCP ops tools only** (editor-mcp-mvp.md): they are not bus commands, so they have no `UndoKind` and no journal entry. They start the `exitium` binary as a process and return its JSON (no `exitium_mcp` to `exitium_cli` edge, jam-mvp.md Stage 4). Export is long: the tool reports progress lines and the final JSON. |

Parity on the editor side: an asset browser panel (list, import path field, settings inspector, rename, remove, a play button on audio assets that sends `PlayAudio`) and a scene menu (new, open, save, save as). **The audio panel is the generic Resources tab** (`AudioSettings` as four sliders, `AudioStats` read-only) **plus the play button and the toolbar's "Stop all audio"** (sends `StopAllAudio`). **There is no Export menu in the MVP.** Export and project creation are the three MCP ops tools above, and a human runs `exitium export` in a terminal. Each editor action is a front end of the tools above.

## Performance

All numbers are initial targets on the min-spec reference runner (4 cores, 8 GB), native release, single thread unless stated. Benchmarks use criterion, IDs `<crate>/<area>/<case>/<size>` (docs/benchmarks.md), held by the 5% gate once baselined; the first benchmark PR may re-baseline with a note to the owner. Chrome numbers are recorded by the examples and are not CI-gated.

| Operation | Budget |
|---|---|
| `decode_png`, 2048 x 2048 RGBA (16 MiB), `exitium_assets/image/decode_png/2048` | <= 120 ms native; <= 400 ms Chrome |
| `edge_bleed`, 2048 x 2048, 30% transparent | <= 30 ms |
| `decode_wav`, 60 s stereo 44.1 kHz 16 bit, `exitium_assets/audio/decode_wav/60s` | <= 60 ms |
| `decode_ogg`, 60 s stereo 44.1 kHz, `exitium_assets/audio/decode_ogg/60s` | <= 1.0 s native; <= 3 s Chrome |
| Font validation, 500 KB | <= 2 ms |
| `AssetServer::poll`, nothing pending | <= 300 ns |
| `poll` handing out one payload | <= 3 µs (the payload moves, never copies) |
| Registry lookup by `Guid` / by path / `mint` | <= 50 ns / <= 80 ns / <= 200 ns |
| Manifest, 5,000 entries (about 600 KB): read and bind / write | <= 25 ms / <= 15 ms |
| Native load latency, 64 KB file, request to ready, excluding decode | <= 3 ms |
| Memory: server idle | <= 64 KB plus 120 B per registered asset |
| Memory: peak per load | image: compressed bytes plus 1x decoded; audio: compressed bytes plus 2x decoded (one conversion) |
| Web: concurrent fetches | at most `max_fetches` = 6 |
| Hot reload, file write to new texture on screen (2048 x 2048 PNG, 250 ms poll, Windows) | <= 500 ms (roadmap) **for up to about 2,000 loaded assets**. The formula and its derivation are in "Latency budget": `max(interval, 8 x S) + S + 214 ms`, about 469 ms at 500 assets and 484 ms at 2,000; at 5,000 the interval stretches to 400 ms and the total is about 664 ms. The texture step comes from render-v1.md's "Asset-cost budgets" formula (rounded up to 8 ms). The 10 µs per `stat` is an assumption; A10 records the real cost on Windows and the real write-to-screen time, and rewrites the section if the cost is above about 15 µs; FA5 records the whole path (to `TextureStore::pending() == 0`). Not CI-gated. |
| Hot reload, watcher sweep, `exitium_assets/watch/sweep/500`, `/2000` and `/5000` | <= 5 ms, <= 20 ms and <= 50 ms on the watcher thread (at the assumed 10 µs per `stat`; the Linux runner is a floor, so A10 repeats it on Windows). The interval stretches to 8x the sweep, so the thread uses at most about 11% of one core. |
| Hot reload, main thread | `poll` idle with hot reload on, the channel in place and nothing changed: <= 300 ns, `exitium_assets/server/poll/idle_watching` (A9; the plain `poll` idle benchmark is A4's, and A9 repeats the same criterion with the watcher on). One reload payload released: <= 3 µs, `exitium_assets/server/poll/reload_payload` (A8a). Per frame at most `max_reload_deliveries` = 2 payloads **and** `max_reload_bytes` = 16 MiB of decoded data (always one) leave the assets crate; render's own upload cap (`RenderSettings.max_upload_mpx_per_frame`, render-v1.md "Upload queue") bounds the GPU work. A frame with a reload therefore spends at most about one texture's upload plus the cap, which FA5 measures on Windows against the 20 ms frame promise. The promise does not cover a single payload larger than the caps (an 8192 x 8192 atlas), which is delivered and uploaded alone. |
| Manifest reload, 5,000 entries, one changed | <= 30 ms (read and bind 25 ms, diff 5 ms), `exitium_assets/manifest/reload_diff/5000` |
| Audio `replace_clip`, 1 Mi frames, `exitium_audio/replace_clip/1m_frames` | <= 12 ms (the same conversion as `insert_clip`) |
| Scene, 10,000 entities x 5 components (about 3 MB), `exitium_scene/parse/10000` read and bind | <= 100 ms (serial's budget) |
| Scene `instantiate`, 10,000 entities x 5 components, `exitium_scene/instantiate/10000` | <= 50 ms (<= 5 µs per entity) |
| Scene load, parse to instantiate | <= 150 ms native; <= 300 ms Chrome |
| Scene `write_scene`, 10,000 entities, `exitium_scene/write/10000` | <= 100 ms |
| `validate_scene`, 10,000 entities | <= 200 ms |
| Facade request scan (FA1), 20,000 unchanged sprites and 100 changed, `exitium/glue/request_scan/20000` | <= 1 µs unchanged; <= 150 ns per changed sprite |
| Audio `play` | <= 3 µs |
| Audio mix, 32 voices x 1,024 frames (`AudioOutput::Null`), `exitium_audio/mix/32voices` | <= 0.4 ms (about 2% of one core at 48 kHz); on the web it runs on the main thread, so <= 1 ms per chunk in Chrome |
| `insert_clip`, 1 Mi frames, `exitium_audio/insert_clip/1m_frames` | <= 12 ms |
| Audio clip memory | 8 bytes per frame (a 60 s stereo 44.1 kHz clip is about 21 MiB) |
| `exitium new` | <= 200 ms |
| Export packaging (stage and zip) of 1,000 files, 100 MB | <= 4 s, byte-identical on a second run |
| Cold export end to end | <= 10 min Windows, <= 15 min web on 4 cores (jam-mvp.md); `wasm-bindgen` <= 20 s, `wasm-opt` <= 60 s |

Complexity: scene parse and write are O(source bytes); instantiate is O(components); label lookup is a hash map; registry operations are O(log n) (path index) or O(1) (guid). Nothing is O(n²).

## Test plan

- **Paths and ids.** Every `AssetPath` rule, accept and reject (non-ASCII, `..`, leading dot, 201 bytes, case-only clash, the reserved name); `sanitize` table; the extension table; `mint` golden vectors, version and variant bits, collision bump, rename keeps the `Guid`.
- **Decoders.** Generated PNGs (every colour type and bit depth, interlaced, tRNS, 1 x 1, 8192 x 1 and 8193 x 1 limit cases, truncated and corrupt files); edge bleed (colour only under alpha 0, alpha untouched, opaque image unchanged, 8-pixel reach); `encode_png` then `decode_png` equals the input. WAV through `hound`'s writer for every depth and float, mono duplicated, 3 channels unsupported, over-limit; an Ogg Vorbis fixture (a small CC0 file with its licence beside it) decodes to the expected frame count and sample rate; font fixture (an OFL face under 100 KB with its licence); bad bytes for each kind give `Decode` and never panic. A truncation sweep and a seeded random-bytes sweep for every decoder (std xorshift, as in serial). The font sweep is bounded as in "Font validation" ("Truncation"): only lengths below the end of `head`, `hhea` and `maxp` must fail, and the random-bytes sweep only asserts no panic.
- **Server.** With `MemorySource`: state machine for every transition; `request` is idempotent; `retry`; `forget`; delivery exactly once per payload; `take_loaded` by kind; back-pressure pauses workers above `max_undelivered_bytes`; 1,000 requests across 2 workers all complete; `Drop` joins the workers; `auto_register`; `NotRegistered`. A web test module compiles for wasm32 (run by hand in Chrome).
- **Manifest.** `AssetPath` reflects as a validated `String` Value: a manifest with `path: "../x.png"` reads as `InvalidValue` at the literal and an `apply` of a bad string leaves the value unchanged. Round trip and fixed point (`write(read(write(x))) == write(x)`); sorted output; duplicate guid, duplicate path, case clash and kind-mismatch each reported together; unknown field warns; a golden file.
- **Edit API.** Import copies and registers; import in place; import an image over 4096 downscales and the manifest keeps the `Guid`; every `AssetEdit::undo`; remove then undo restores file and entry; `find_references` finds a `Guid` in a scene and a `.ui` file and in no other file (AP3's scope; SP10's AK1 then adds `.data` and `.prefab` files, the `AssetError::InUse` refusal of `remove_asset` for `Data` and `Prefab` (a test that it moves nothing and that the other kinds still remove), and keeps "remove then undo restores file and entry" unchanged for the kinds that may be removed).
- **Scene.** Round trips in a world with test components (derive-free ones plus `Parent`, `Name`, an `Option<Entity>`, a `Vec<Entity>`, a map keyed by `Entity`, a `Guid` field): write, read into a fresh world, write again, the two texts are identical, with the entity ids differing between loads; every envelope error (missing `id`, duplicate label, unknown label with a suggestion, parent cycle, duplicate component, unknown component type with suggestions); `ReferenceOutsideScene`; the unreflected-component warning, `strict` and `ignore_unreflected`, and the out-of-scope parent rule; **atomic failure**: a scene whose last component fails leaves the world with the same entity count and no `SceneMember`; forward reference; `parent` option attaches roots; sibling order preserved; skipped components (`derived`, `Children`, no `ReflectComponent`); path convenience on and off; `asset_refs` deduplicated; comments are regenerated and ignored on read; CRLF input; a `.scene` for every golden. Entities that are not members are never written. The real plugin components (`Transform2d`, `Sprite`) round-trip in a facade test (jam-mvp.md Stage 2), not here, since `exitium_scene` has no edge to them (C1). **Instance records are tested by SP10's issues** (`data-assets-prefabs.md` "Test plan"; SV2b to SV3b), not by SC1 to SC5: an authored `.` in an `id` is `InvalidLabel`; **an instance patch with `node: @root` and `removed: [@weapon]` parses with no `UnknownLabel` although the scene declares neither label, while a dead `@label` in an ordinary record is still `UnknownLabel`** (SV2b); an instance with `prefabs: None` is `PrefabStoreMissing` and an unloaded prefab is `PrefabNotLoaded` with the entity count unchanged; a dead label in a patch value loads with `StaleInstanceEntry`; a scene with instances writes no `UnsavedComponent` warning, also under `strict`; `SavedScene.entities` is in file order with an instance's nodes in flat prefab pre-order and equals the order of `SceneInstance.entities` after a reload; a stale entry is written back, and dropped with `drop_stale`.
- **Audio.** With `AudioOutput::Null`: play and the voice limit; stop and `is_playing`; bus volumes (dB conversion, `0` is silence); music crossfade and "same clip is a no-op"; **locked behaviour**: SFX dropped and counted, music remembered and started by `unlock`; `Unavailable` makes every call a no-op; `remove_clip` stops its voices; sample-rate conversion is kira's, so a test only checks the frame count and duration; an invalid clip is an error. Examples are not tests.
- **CLI.** `new`: file list and contents, name validation, overwrite refusal, the three engine-reference modes, and (toolchain present) `cargo check` and the wasm32 check of the output. `export`: the plan (command lists) with a fake `cargo`, `wasm-bindgen` and `wasm-opt` for both targets; a missing manifest file is reported in one list; the zip is deterministic and has `index.html` at the root; backslash paths never appear; the `wasm-bindgen` version check (equal, different, missing); `WASM_BINDGEN_VERSION` equals the workspace lock and the template; `--json` output is checked by a small test-only JSON validator; **scripts** (C4a, C4b): scripts off needs no SDK and its page has no shim, import map or probe; scripts on with a missing SDK fails both `export` and `--check`, prints the fix and builds nothing (no stub); with a fake SDK the plan has `--features luau` on the command line and no `RUSTFLAGS`; the generated page has the import map, the memory capture and the `exnref` probe; a failing `wasm-opt` falls back with a warning, and its call has no `--all-features`; `serve` serves a file with the right MIME type and refuses non-loopback binds.
- **Examples (manual, recorded in the PR).** Assets example on Windows and in Chrome: loads a PNG, WAV, OGG and font, prints states and decoded sizes, a failing file shows `Failed`. Audio example on Windows and in Chrome: a tone, a music loop with a crossfade, volume keys, and in Chrome nothing sounds until the first click.
- **Hot reload.** With `MemorySource` (the test changes its bytes and scripts its stamps) and an injected clock: `reload` of a `Ready` asset delivers `generation` 2 and the state stays `Ready`; `reload` of `Unloaded` and `Failed` returns false; a failing reload keeps the state and generation, sets `last_reload_error`, counts in `AssetStats.reload_failures`, and the next good reload clears it; a change during `Loading` or a reload reloads once more and the last bytes win (three rapid changes: at most one job running and one queued, the final bytes delivered), and a dirty mark whose stamp equals the one the job verified starts no job; an undelivered reload payload is replaced by a newer one; `max_reload_deliveries` caps reload payloads per frame while first loads are unlimited; `take_loaded_guid` takes one `Guid` and leaves the rest; a failed read (`Io`, `NotFound`) is retried at 100 to 1,600 ms and then succeeds with no `AssetFailed` for the attempts in between, five failures give exactly one `AssetFailed { reload: true }` and keep the old value, a `Decode` error is not retried, and a `Changed` during the wait cancels the timer; a stamp younger than `settle_ms` is not read until the manual clock passes the `until` time (stamps built as `epoch() + d`, and no worker sleeps); a stamp that moves during the read re-reads through the same wait (at most 3 times); `forget` during a reload delivers nothing; the byte cap releases one payload when two exceed it; `retry_after` fires on the injected clock and `forget` cancels it. Watcher, on a temp directory: `Missing` reaches the consumer as `AssetFailed { reload: true }` and changes nothing else, and the file coming back with the same stamp sends `Restored` and clears that entry; a `Changed` whose stamp equals the last good reload's is dropped; after `forget` then `request` the thread starts from the server's stamp, not a stale one; a slow sweep never blocks `request`, `forget` or `poll`; turning the watcher on at run time reports a file edited before the switch; the manifest key sets `take_manifest_changed`; `note_own_write(key)` drops an own write, drops **two saves inside one tick**, reports a later external edit, and sets the entry's stored stamp, so switching the watcher off and on does not report the own write; an import that replaces a loaded file reloads it and the watcher's later report of that stamp is dropped; a changed file is reported once; a rewrite with the same stamp is not; write-temp-then-rename is reported once and a 1 to 3 tick absence is silent, a 4 tick absence gives one `Missing`; the interval stretches when the sweep is slow; `forget` and a manifest removal stop watching; turning the flag off joins the thread; nothing is spawned while it is off. Manifest reload: add, rename (keeps the `Guid`, reloads), image-settings change (reloads), removal (consumer copy stays), a bad file keeps the registry and sets the error, and the editor's own save is an empty diff (`save_manifest` makes the `note_own_write` call itself). Plugin, headless app: a changed `MemorySource` file gives `AssetChanged` then `AssetLoaded { generation: 2 }`; `ReloadAssets` with `guid`, `kind` and neither; `AssetPlugin` with `hot_reload` on starts with `AssetSettings.hot_reload == true` and the first frame leaves the watcher running. Audio, `Null` output: a voice playing during `replace_clip` keeps a non-zero peak, a new `play` uses the new frames, and the music slot crossfades. Facade (FA1, FA2, FA3, FA5), each also run with `SimulationMode::Frozen` so that Edit mode is covered (SP3, #139): FA1's retry of a `NotFound` asset runs in Frozen too (the server's clock, not `Time`); FA5, the roadmap's Stage 2 test: a PNG rewritten on disk changes `TextureStore::size` and, after the frames the upload queue needs, `TextureStore::pending()` is 0 (the texture is on screen, not only queued); a bad PNG keeps the old texture and sends `AssetFailed { reload: true }`; a changed `.scene` that nothing waits for sends `SceneFileChanged`, lists its path in `SceneDiskChanges`, logs one warning and leaves the world unchanged, a `SceneLoaded` for that path removes it, and a scene the editor saved itself is not reported; a `LoadScene` of a scene that is `Ready` (FA3) re-reads it through `reload` and shows the new text with no notice, and a failed reload gives `SceneLoadFailed`. Editor (the issue that implements `ecs_set_resource_field`, CB6): an undo after `ecs_set_resource_field` on `AssetSettings` does not change it. Example (A10), by hand on Windows: edit a PNG, a WAV and a font and see or hear each change; in Chrome: the watcher reports `Unavailable` and a key press calls `reload`.
- **Scene loading, discard (#248).** The facade tests of FA6 (headless app, `MemorySource` that can hold a file back): a `LoadScene` that is unread, one that waits for a held-back asset, one that waits for a `reload` and one that waits for a prefab (FD2) are each dropped by `SceneLoadHook::discard_pending` with the right count, and nothing is instantiated afterwards; an orphan chain raises no `SceneFileChanged`; a `LoadScene` after the call is served. The end-to-end case with `play_stop` is FH3's (editor-mcp-mvp.md, "`play_stop` with a load pending").
- **Platform.** `cargo build --workspace --target wasm32-unknown-unknown` passes for the three runtime crates; `--no-default-features` builds of assets and audio pass (Stage 1 shape).

## Dependencies

All versions were checked on crates.io on 2026-11-18. A scratch crate outside the repo (`kira` with `default-features = false, features = ["cpal"]`, `png`, `hound`, `lewton`, `ttf-parser` with `std` (replaced by `skrifa` on 2026-11-30: "Font validation" under "Decoders"), the wasm-only crates below, and `zip` on native) passed `cargo check` for the host and for `wasm32-unknown-unknown`, using the exact APIs this spec names (`png::Decoder`, `hound::WavReader`, `lewton::inside_ogg::OggStreamReader`, `ttf_parser::Face::parse` (now `skrifa::FontRef::new`), kira's `MockBackend`, sub-tracks and `StaticSoundData { frames: Arc<[Frame]>, .. }`).

| Crate | Version | Features | Used by | Licence | wasm32 | Why not std |
|---|---|---|---|---|---|---|
| `kira` | 0.12.6 | `default-features = false`, `["cpal"]` | `exitium_audio` | MIT OR Apache-2.0 | yes (cpal WebAudio, its own wasm-only `send_wrapper`) | Mixing, resampling, tracks, tweens and a lock-free command queue are a large library. No symphonia: the default features pull in `symphonia`, which is MPL-2.0. |
| `png` | 0.18.1 | default | `exitium_assets` | MIT OR Apache-2.0 | yes | PNG decode and encode (inflate, filters, Adam7). Chosen over `image` (0.25.10): `image` adds format abstraction, `moxcms` and more for formats the MVP does not read. Its `png` feature is this crate. |
| `hound` | 3.5.1 | default | `exitium_assets` | Apache-2.0 | yes | WAV parsing. Last release 2023. |
| `lewton` | 0.10.2 | default | `exitium_assets` | MIT OR Apache-2.0 | yes | Ogg Vorbis decode; brings `ogg` 0.8 (BSD-3-Clause), `byteorder`, `tinyvec`. Last release January 2021 with about 10 million downloads: maintenance risk, accepted for the MVP, and the decoder is behind one function so it can be replaced. |
| `skrifa` | 0.40.0 | `default-features = false`, `["std"]` | `exitium_assets` | MIT OR Apache-2.0 | yes (already in the wasm tree through `cosmic-text`) | Font validation without the layout tables ("Font validation"). **Replaces `ttf-parser`** (RUSTSEC-2026-0192, unmaintained). The version is the one `cosmic-text` 0.19 uses, so `Cargo.lock` gains no package (it already holds `skrifa` 0.40.0 and `read-fonts` 0.37.0, and `swash` brings 0.44.0 as a second version that the `multiple-versions = "warn"` policy already covers). When `cosmic-text` moves to a newer `skrifa`, this entry moves with it in the same PR. |
| `wasm-bindgen-futures` | 0.4.80 | default | `exitium_assets`, wasm32 | MIT OR Apache-2.0 | wasm only | `spawn_local` and `JsFuture` for `fetch`; std has no executor. Declared once in `[workspace.dependencies]` (render lists the same entry). |
| `js-sys` | 0.3.107 | default | `exitium_assets`, wasm32 | MIT OR Apache-2.0 | wasm only | `Uint8Array` and `Promise`. Already in the wasm tree. |
| `web-sys` | 0.3.107 | the workspace entry plus `Window`, `Response`, `Request`, `RequestInit`, `RequestMode`, `RequestCache`, `Headers` for assets (a superset, so the fetch code never needs a manifest edit; `RequestCache` is for hot reload's `cache: "reload"`); `Window`, `Document`, `Event`, `EventTarget`, `console` for the audio and assets examples | `exitium_assets`, `exitium_audio` (dev) | MIT OR Apache-2.0 | wasm only | `fetch` and the gesture listener in the example. Features are additive, so the workspace entry from app-platform.md is reused with `features = [..]` added per crate. |
| `web-time` | 1.1.0 | the workspace entry of app-platform.md | `exitium_assets`, wasm32 | MIT OR Apache-2.0 | yes | The decode budget measures time; `std::time::Instant::now()` panics on `wasm32-unknown-unknown`. |
| `wasm-bindgen` | 0.2.130 | the workspace entry | `exitium_assets`, `exitium_audio` (dev) | MIT OR Apache-2.0 | wasm only | Already declared by app-platform.md. |
| `zip` | 9.7.0 | `default-features = false`, `["deflate-flate2"]` | `exitium_cli` | MIT | native only (CLI) | Deterministic zip with forward-slash entries. Brings `flate2` with `miniz_oxide` (pure Rust), `crc32fast`, `indexmap` and others. The default features (aes, bzip2, zstd, xz, time) are not wanted. |

**The `ttf-parser` advisory.** Intake 1 (#156) shipped `ttf-parser` in `exitium_assets` and added an `[advisories] ignore` entry for `RUSTSEC-2026-0192` to `deny.toml`. Removing the dependency from `exitium_assets` does **not** remove it from the tree: `glyphon` 0.12 depends on `cosmic-text` 0.19, which depends on `fontdb` `^0.23`, which depends on `ttf-parser`. `fontdb` 0.24.0 (2026-07-29) no longer depends on `ttf-parser`, but `cosmic-text` 0.19.0 is the latest release and still asks for `^0.23` (checked 2026-11-30). So:

- Task AX1 swaps the `exitium_assets` dependency (below). The ignore **stays**, with its reason and comment rewritten to say that only the render tree uses `ttf-parser`, through `cosmic-text` -> `fontdb`.
- The ignore is removed by whichever PR first bumps `glyphon` or `cosmic-text` to a release that depends on `fontdb` 0.24 or newer. That is a render dependency bump, so it is the render lane's to do: it runs `cargo tree -i ttf-parser`, removes the entry when that prints nothing, and runs `cargo deny check`. `cargo deny` also warns about an ignore that matches no crate, so a stale entry shows up in CI after any later bump. Nothing blocks on it, because the advisory is "unmaintained", not a vulnerability, and it concerns only font files the project ships.

Dev-dependencies: `criterion` (workspace) for assets, audio and scene. `exitium_cli` also needs no test crate (a fake-tool shim is a few lines).

External tools (not Cargo dependencies): `wasm-bindgen-cli` 0.2.130 and optional `wasm-opt`, see "Export tools".

**Hot reload adds no crates.io dependency** (one `web-sys` **feature**, `RequestCache`, is added to the entry above; a feature is not a crate). The watcher uses `std::fs::metadata`, `std::thread`, `std::sync::mpsc` and `std::time`. The roadmap's dependency list (SP4 decides "`notify` or polling with std") is answered: **polling with std** (D11). `notify` was checked and not adopted:

| Crate | Version | Licence | wasm32 | Why not |
|---|---|---|---|---|
| `notify` | 9.0.0 (crates.io, 2026-11-24) | CC0-1.0, which `deny.toml` already allows, so it needs no licence decision | no. Its backends are `inotify`, `kqueue`, FSEvents and `windows-sys`, and it has none for the web, so it would sit behind `cfg(not(target_arch = "wasm32"))`. | It would bring `windows-sys`, `walkdir`, `mio`, `bitflags`, `log`, `notify-types` and `xxhash-rust` into the tree to save about 250 ms on a path that already fits its 500 ms budget (about 484 ms worst case at 2,000 loaded assets). A recursive watch of `assets/` also reports every editor temp file, so it would still need the loaded-asset filter. Only Windows and Chrome are tested targets. |

If detection latency ever becomes a complaint, `notify` replaces the body of `watch.rs` and nothing else: the watch set, the channel and the rest of "Hot reload" stay. That is open question 13. The CLI, `exitium_audio` and `exitium_scene` need no new dependency for this amendment either.

### Licence decision (owner, decided)

`kira` depends on **`triple_buffer` 9.0.1, licensed MPL-2.0** (not optional; it is in the tree for every kira feature set). `cargo deny` as configured in `deny.toml` would fail on it, and ADR-0003 says "copyleft stays banned". A check of the full scratch tree with `cargo metadata` against the `deny.toml` allow list found exactly this one non-permissive licence (`symphonia` and its codecs, also MPL-2.0, are avoided by the feature choice above). MPL-2.0 is file-level weak copyleft: linking it into an MIT program is permitted; the obligation is to keep the MPL-covered source files available and to publish changes to them. We do not modify the crate and it is available on crates.io.

**Decision (owner):** allow a narrow exception for `triple_buffer` only: MPL-2.0, unmodified, used through kira. It lands in two separate PRs, in this order (`mvp-roadmap.md`, Stage 0 group A). The ADR is **ADR-0006** (`docs/decisions/0006-triple-buffer-licence-exception.md`):

- **(a) AD1 (#137), its own PR (ADR-0006):** a new ADR in `docs/decisions/` that records why and amends ADR-0003's "copyleft stays banned" for this one crate. AD1 holds `docs/decisions/` (R2) and merges before intake 1.
- **(b) Intake 1 (#156), the `deny.toml` entry only:** a `[[licenses.exceptions]]` entry with `crate = "triple_buffer"` and `allow = ["MPL-2.0"]`, which allows no other crate and no other licence. Intake 1 writes no ADR and does not hold `docs/decisions/`. It is `Blocked by` AD1, so the entry never lands without its record.

The ADR (AD1) states the conditions: the crate stays unmodified, it is reached only through kira, a second MPL-2.0 (or other copyleft) dependency needs its own decision, and shipped games carry a licence notice (open question 2). **Alternative considered:** drop kira and write a small mixer on `cpal` (Apache-2.0, about 400 lines); rejected because it costs code the engine would have to maintain, and `exitium_audio`'s API exposes no kira type, so it stays possible later.

## Wiring for the intake PRs

Everything the implementation issues need from `Cargo.toml`, `Cargo.lock`, `deny.toml` and `xtask/` (C5). The intake PRs add the union of every merged spec's list.

**Intake 1 (Stage 1).**

- Workspace edges: `exitium_assets -> exitium_core` and `exitium_audio -> exitium_core`. Nothing else; in particular none to `exitium_serial`, `exitium_reflect`, `exitium_ecs`, `exitium_app` or another runtime crate in Stage 1.
- `[workspace.dependencies]` (each with a one-line comment: licence, wasm, why not std): `kira`, `png`, `hound`, `lewton`, `ttf-parser`, `wasm-bindgen-futures`, `js-sys` (from the table). `web-sys` and `wasm-bindgen` entries already come from app-platform.md.
- `crates/exitium_assets/Cargo.toml`: `[dependencies] exitium_core, png, hound, lewton, ttf-parser`; `[target.'cfg(target_arch = "wasm32")'.dependencies] wasm-bindgen, wasm-bindgen-futures, js-sys, web-sys (features Window, Response, Request, RequestInit, RequestMode, RequestCache, Headers), web-time`; `[dev-dependencies] criterion, and on wasm32 web-sys (feature console)`; `[[bench]]` stanzas are added by the first issue that adds a benchmark. `web-time` is the workspace entry (1.1.0) the app-platform spec declares.
- `crates/exitium_audio/Cargo.toml`: `[dependencies] exitium_core, kira`; `[dev-dependencies] criterion`; `[target.'cfg(target_arch = "wasm32")'.dev-dependencies] wasm-bindgen, web-sys (features Window, Document, Event, EventTarget, console)`. The audio example does not use `exitium_platform` (C1); on Windows it needs no window.
- `deny.toml`: the `triple_buffer`-only `[[licenses.exceptions]]` entry ("Licence decision"). Intake runs `cargo deny check` and records the result. **Intake 1 writes no ADR:** the ADR is AD1 (#137), its own PR, and intake 1 is `Blocked by` it.
- `xtask`: the wasm step also builds `--examples` for `exitium_assets` and `exitium_audio` (proposed, optional).
- **`ttf-parser` is superseded by `skrifa` (#292).** The two lists above name `ttf-parser` because intake 1 (#156) merged with it. Task AX1 (below) replaces it in `[workspace.dependencies]` and in `crates/exitium_assets/Cargo.toml` before A3 uses it. A reader of the lists above should read `skrifa` 0.40.0 (`default-features = false`, `["std"]`) wherever they say `ttf-parser`.
- **Intake 1's `## Footprint` lists `Hotspots: Cargo.toml, Cargo.lock, deny.toml`.** It does not list `docs/decisions/`; AD1 holds that directory.
- **Hot reload changes almost no wiring.** It adds no crate edge, no crates.io dependency and no `Cargo.lock`, `deny.toml`, `xtask` or `NATIVE_ONLY` entry (D11, "Dependencies"). **The one change is the `web-sys` feature `RequestCache`** (for `RequestInit::set_cache`, the web `reload`), which is in the `crates/exitium_assets/Cargo.toml` list above: intake 1 adds it, so no hot reload issue edits a manifest. `watch.rs` is gated by `cfg(not(target_arch = "wasm32"))` inside `exitium_assets`, and the existing wasm step and the `--no-default-features` check cover it. The new reflected types (`AssetSettings`, `AssetChanged`, `ReloadAssets`, `SceneDiskChanges`, `SceneFileChanged` in the facade) use edges that are already listed.
- **Intake 1 (#156) drops its "file-watch choice" dependency criterion.** Polling with std needs no dependency, so nothing is chosen there; the roadmap's `notify` candidate row is closed by D11.

**Intake 2 (Stage 2 to 4).**

- Workspace edges, with the optional-dependency and feature shape the platform crate uses (app-platform.md): 
  - `exitium_assets`: optional `exitium_reflect`, `exitium_serial`, `exitium_ecs`, `exitium_app`; `[features] manifest = ["dep:exitium_reflect", "dep:exitium_serial"]`, `plugin = ["manifest", "dep:exitium_ecs", "dep:exitium_app"]`, `default = ["plugin"]`. Stage 1 style use is `default-features = false`.
  - `exitium_audio`: optional `exitium_reflect`, `exitium_ecs`, `exitium_app`; `plugin = [..]`, `default = ["plugin"]`. **Dev-dependency `exitium_serial`** (AUP1's text round trip of the reflected types; a dev-dependency counts for R3, as in ui-mvp.md).
  - `exitium_scene -> exitium_core, exitium_ecs, exitium_reflect, exitium_serial` (normal). **No `exitium_app`** (D7). Dev-dependency: `criterion` only (its test components use the derives re-exported by `exitium_ecs` and `exitium_reflect`). **No `exitium_data` either: SP10's edge PR EP1 adds `exitium_scene -> exitium_data` (E1) after SC5 and the data lane, so intake 2 does not**, and SC1 to SC5 stay independent of the data lane.
  - `exitium_cli -> exitium_serial` (normal), and `zip`. No dev-dependency. No `exitium_assets`, `exitium_reflect` or `exitium_scene`: the CLI reads the manifest and the project file through the syntax tree.
  - Facade: `exitium -> exitium_assets, exitium_audio, exitium_scene`.
  - **`exitium_render`: dev-dependency `exitium_serial`** (RA1's text-binding test of `Sprite`, `Camera2d` and `Text`; render-v1.md's wiring says "no further dev-dependencies" because it predates RA1; a dev-dependency counts for R3, as for audio and in ui-mvp.md). `exitium_ui` already has `exitium_serial` as a dev-dependency (ui-mvp.md) for UA1. Both manifests and `Cargo.lock` change in intake 2, so RA1 and UA1 edit no manifest.
- `crates/exitium_reflect_derive/`: add `exitium_assets`, `exitium_audio` and `exitium_scene` to `ENGINE_CRATES` (each depends on `exitium_reflect` directly and derives `Reflect`; the `crate_paths.rs` drift test fails until they are classified) and `exitium_cli` to `NOT_DERIVE_USERS` (if the lane has not already). Intake 2 lists the derive crate under `Edits` for this.
- `xtask`: `--no-default-features` build checks for `exitium_assets` and `exitium_audio` (or a PR note if `FEATURE_CHECKS` cannot express it).
- No `NATIVE_ONLY` change (`exitium_cli` is already listed).
- **Not added, on purpose:** an edge among `exitium_assets`, `exitium_audio`, `exitium_scene`, `exitium_render`, `exitium_ui`, `exitium_physics`, `exitium_platform` (C1); `exitium_scene -> exitium_app`; `exitium_cli -> exitium_assets`; `clap`, `toml`, `serde_json`, `image`, `symphonia`, `rodio`, `getrandom`, `rand`.

## Open questions

2. **Exported-game licence notices.** MPL-2.0 and the MIT and Apache licences of every dependency need a notice file in a shipped game. This spec does not generate one (it would need `cargo metadata` JSON or `cargo about`). Recommendation: a follow-up issue before the first public export, owner's call on the wording.
3. **More formats.** JPEG and WebP (an agent's generated art often arrives as one of them) and MP3. Adding `image` features or symphonia is a dependency and licence decision. Until then import fails with "convert to PNG" and names the format found.
4. **Web audio unlock.** The design creates the device inside the frame after the first gesture, relying on sticky user activation. If Chrome leaves the context suspended, the fallback is to call `unlock` from a DOM listener registered by the audio example and by the facade (a `wasm-bindgen` closure on `pointerdown` and `keydown`), which makes the creation happen in the event handler itself. The audio example decides this with a real run.
5. **itch.io and WebGPU.** itch.io embeds a game in an iframe. Whether WebGPU is available there without extra permissions is not verified. The rehearsal (Stage 4) checks it; if it needs an `allow` attribute, the itch page setting is the owner's, and a fallback is the "open in a new tab" link.
6. **Root order in a saved scene.** Roots are written in entity index order, which is not creation order once indices are reused. An explicit `SceneOrder` component or a stored sibling index would make saves exactly stable. Recommendation: wait for a real diff-noise complaint.
7. **Incremental scene load.** A very large scene blocks a frame (150 ms at 10,000 entities). An `instantiate_step` that works through the entity table across frames is additive. Not in the MVP.
8. **Asset unloading and streaming music.** Unloading is manual and music is fully decoded (at most about 6 minutes). Reference counting, an LRU and kira's `StreamingSoundData` through a custom reader are the path; both need the data model to say who owns a clip. Not in the MVP.
9. **`AssetRef<T>`.** Typed references would help the inspector and catch a font in an image field. They need an `exitium_core` change (core is frozen) or an edge, so they wait for a core lane boundary. A `transparent` wrapper over `Guid` reads and writes the same text, so adding it later changes no file.
10. **Asset root layout for big games.** One flat manifest of 5,000 entries is fine for the MVP. A pack file (fewer web requests, one cache entry) and per-folder manifests are later work; the manifest is the only index, so a pack can sit behind `AssetSource`.
11. **Default font.** Still render-v1.md open question 7. The export copies assets only, so a game that needs a font imports one.
12. **`wasm-opt`.** Whether `exitium export` runs it at all, and which Binaryen version it pins, is #155's decision (ADR-0007 "Consequences"); this spec fixes only the failure mode and the flag rule (step 4). The flags and itch.io's current file-count and size limits are verified by the implementer on a real export, not assumed here.
13. **Faster change detection, and a web dev loop.** Polling detects a change within 250 ms and meets the 500 ms budget. If that feels slow, `notify` replaces the body of `watch.rs` ("Dependencies"). A live reload on the web needs a dev server that pushes changes (a websocket in `exitium serve`) and a listener in the page; it is not needed for the MVP, and `reload` already gives the web build the engine half. A project with more than about 2,000 loaded assets would also want a rotating sweep or `notify` ("Latency budget"). Recommendation: wait for a real complaint.

## Implementation issues

Each issue below is PR-sized (about 600 changed lines or fewer), edits exactly one crate (the facade issues edit none and hold the `crates/exitium/` hotspot), has a labelled Footprint, acceptance criteria and `Blocked by` lines, and goes into the MVP milestone. The architect files them with `file-issue` after this spec merges, labels `area:assets`, `area:audio`, `area:scene`, `area:cli` and `area:facade`, and `area:render` for RA1 and `area:ui` for UA1. `<intake-1>` and `<intake-2>` are the intake issues' numbers, filled in at filing. Stage 1 issues are `Blocked by <intake-1>` and Stage 2 to 4 issues by `<intake-2>` (C6). One crate has at most one issue in flight, so each lane runs in the order shown.

Every issue states its Footprint in the full labelled form (`Edits`, `Governs`, `Hotspots`, `New crate edges`), and at filing it becomes the `## Footprint` block of the `factory-run` skill, line for line. Lane headings repeat the form for the lane. The facade issues carry `Edits: none` and `Hotspots: crates/exitium/` (their manifest edges come from intake 2). Each issue updates its crate's `CLAUDE.md` (A1, AU1, SC1 and C1 create them), adds the benchmarks it names, and states the high-risk areas it touches in the PR Risk section.

### Stage 1: assets lane (`exitium_assets`, Footprint: Edits `crates/exitium_assets/`; Governs none; Hotspots none; New crate edges none)

**A1. `feat(assets): asset paths, kinds, errors and the registry`** (about 450 lines). Blocked by `<intake-1>`.
- Footprint: Edits `crates/exitium_assets/`; Governs none; Hotspots none; New crate edges none.
- Adds `AssetPath` and its rules, `sanitize`, `AssetKind` and the extension table, `AssetError`, `AssetInfo`, `ImageSettings`, `AssetRegistry`, Guid minting; creates `CLAUDE.md`.
- Acceptance criteria:
  - [ ] Every path rule has an accept and a reject test, including the case-only clash and the reserved name.
  - [ ] `mint` golden vectors, UUID version and variant bits, collision bump; `rename` keeps the `Guid`.
  - [ ] `exitium_assets/registry/*` benchmarks within budget; the wasm32 build passes; no `unsafe`.

**A2. `feat(assets): PNG decode, edge bleed and PNG encode`** (about 500 lines). Blocked by `<intake-1>`, A1.
- Footprint: Edits `crates/exitium_assets/`; Governs none; Hotspots none; New crate edges none.
- Adds `image.rs`: `decode_png` into one `Vec<u8>`, all colour types and depths, limits, `edge_bleed`, `encode_png`.
- Acceptance criteria:
  - [ ] The "Decoders" test group for images, including truncation and random-bytes sweeps with no panic.
  - [ ] `decode_png/2048` and `edge_bleed/2048` meet the budget.
  - [ ] An image over `max_image_dim` is `TooLarge` with the downscale hint.

**AX1. `chore(deps): replace ttf-parser with skrifa in exitium_assets (RUSTSEC-2026-0192)`** (#295, about 30 changed lines). Blocked by `<intake-1>` (merged, #293). An edge PR in the assets lane: it exists because intake 1 shipped `ttf-parser` and the swap edits the hotspot files `Cargo.toml` and `Cargo.lock`, so it must not share a PR with A3's code.
- Footprint: Edits `Cargo.toml`, `Cargo.lock`, `crates/exitium_assets/Cargo.toml`, `deny.toml`; Governs none; Hotspots `Cargo.toml`, `Cargo.lock`, `deny.toml`; New crate edges none.
- Replaces the `ttf-parser` entry in `[workspace.dependencies]` with `skrifa = { version = "0.40.0", default-features = false, features = ["std"] }` (with the one-line licence, wasm and why-not-std comment) and the `ttf-parser.workspace = true` line in `crates/exitium_assets/Cargo.toml` with `skrifa.workspace = true`. Rewrites the `RUSTSEC-2026-0192` entry in `deny.toml`: the comment and `reason` say that only the render tree reaches `ttf-parser` (`glyphon` -> `cosmic-text` -> `fontdb`) and that the entry goes when `cosmic-text` moves to `fontdb` 0.24 or newer ("Dependencies", "The `ttf-parser` advisory"). The entry itself stays.
- Nothing uses either crate yet (A3 writes `validate_font`), so no Rust code changes.
- Acceptance criteria:
  - [ ] `cargo tree -p exitium_assets` shows `skrifa` 0.40.0 and no `ttf-parser`; `cargo tree -i ttf-parser` shows only `fontdb`, `cosmic-text`, `glyphon` and `exitium_render`.
  - [ ] `Cargo.lock` gains and loses no package other than the `exitium_assets` dependency list (`ttf-parser` becomes `skrifa 0.40.0`); the PR body shows the `Cargo.lock` diff.
  - [ ] `cargo deny check` passes, and `cargo xtask ci all` including the wasm32 build passes.
  - [ ] The PR body records the licence (`MIT OR Apache-2.0`) and wasm32 support under Risk (new dependency).

**A3. `feat(assets): WAV, Ogg Vorbis, font and text decoding`** (about 450 lines). Blocked by `<intake-1>`, A2, AX1.
- Footprint: Edits `crates/exitium_assets/`; Governs none; Hotspots none; New crate edges none.
- Adds `audio.rs` and `font.rs`: `decode_wav`, `decode_ogg`, `validate_font` (over `skrifa`, with the three rules of "Font validation"), `decode_text`, limits, the small CC0 Ogg fixture and the OFL font fixture with licence files.
- Acceptance criteria:
  - [ ] Every depth and channel case, mono duplication, `Unsupported` and `TooLarge` cases, bad bytes for every decoder.
  - [ ] `validate_font` accepts the OFL fixture and returns `Decode` for each case listed in "Font validation" (a `ttcf` collection, a text file, a swapped pair of directory records, a zeroed `head`, `units_per_em` of 8 and of 16385, `indexToLocFormat` of 7, `maxp` version 3.0, a zero glyph count). The truncation sweep is every length below `end` (the largest `offset + length` of `head`, `hhea` and `maxp`) giving `Decode`, and the file cut at `end` giving `Ok`; it is not "every truncation".
  - [ ] `decode_wav/60s` and `decode_ogg/60s` meet the budget.
  - [ ] Fixture licence files are present; the PR body lists them under Risk (licensing).

**A4. `feat(assets): sources, the AssetServer and native worker threads`** (about 600 lines). Blocked by `<intake-1>`, A3.
- Footprint: Edits `crates/exitium_assets/`; Governs none; Hotspots none; New crate edges none.
- Adds `source.rs` and `server.rs`: `AssetSource`, `FsSource`, `MemorySource`, `AssetConfig` with `discover`, `AssetServer` (`new`, and `with_source`, which takes the `AssetSource` so the tests build a server over `MemorySource`), the state machine, `take_loaded`, back-pressure, stats.
- Acceptance criteria:
  - [ ] The "Server" test group with a server built by `with_source` over `MemorySource`, including exactly-once delivery, `Drop` joining the workers and back-pressure.
  - [ ] `poll` idle and `poll` with one payload meet the budget; `FsSource` refuses a file over `max_file_bytes` before reading it.
  - [ ] The server is `Send + Sync` (a compile-time assertion that also builds for wasm32).

**A5. `feat(assets): web fetch source and budgeted decode`** (about 400 lines). Blocked by `<intake-1>`, A4.
- Footprint: Edits `crates/exitium_assets/`; Governs none; Hotspots none; New crate edges none.
- Adds `web.rs` (wasm32): `fetch`, `max_fetches`, the `Mutex` queue, `poll` under `decode_budget_ms`, `Http` and `Network` errors, URL building.
- Acceptance criteria:
  - [ ] `cargo build --target wasm32-unknown-unknown` passes and the module has pure-logic unit tests that run on the host (URL building, error mapping, the budget loop with an injected clock).
  - [ ] The server type is shared with A4 (one public API on both targets).

**A6. `feat(assets): native scan, copy-in, downscale, atomic write, trash and file stamps`** (about 550 lines). Blocked by `<intake-1>`, A5.
- Footprint: Edits `crates/exitium_assets/`; Governs none; Hotspots none; New crate edges none.
- Adds `native.rs` (not wasm32) as described under "Native-only helpers". **Also adds `Stamp` and `AssetSource::stat` to `source.rs`** ("Native source and the worker threads"): `FsSource::stat` over `fs::metadata`, and a scriptable `MemorySource` (`set`, `set_stamp`, `fail_reads`), so that A8a (the stamp per asset), A8b (settle wait, re-stat) and A9 (watcher) can be built and tested without defining them.
- Acceptance criteria:
  - [ ] `scan` skips illegal names and `.trash`; `write_atomic` leaves no partial file when interrupted (a test kills the write at the rename step by a failing closure); `downscale_png` by an integer factor is exact on a checker image.
  - [ ] `FsSource::stat` returns `(modified, len)` of a temp file and `NotFound` for a missing one; `MemorySource` moves its stamp on `set` and a test can move it between a read and the next `stat`.
  - [ ] The module is gated out of the wasm32 build, which still passes.

**A7. `feat(assets): assets_demo example for Windows and Chrome`** (about 300 lines). Blocked by `<intake-1>`, A6.
- Footprint: Edits `crates/exitium_assets/`; Governs none; Hotspots none; New crate edges none.
- Adds `examples/assets_demo.rs`, `examples/web/index.html` and the fixtures: requests a PNG, a WAV, an OGG, a font and one missing file with `auto_register`, polls each frame, prints states, decoded sizes and the `Failed` error (console on Windows, `console.log` in Chrome). The header comment gives the Windows command and the Chrome recipe with `wasm-bindgen-cli` at the locked version (`cargo install wasm-bindgen-cli --version 0.2.130 --locked`).
- Acceptance criteria:
  - [ ] The PR body records a run on Windows and in Chrome, including the failed file.
  - [ ] `cargo build --example assets_demo` and the same with `--target wasm32-unknown-unknown` pass. The example uses no other runtime crate (C1).

**A8a. `feat(assets): reload API, generation, caps and last-write-wins`** (about 350 lines). Blocked by `<intake-1>`, A7 (which follows A6: `Stamp`, `AssetSource::stat` and the scriptable `MemorySource`). A8a and A8b together are the former A8, about 600 lines, split at the clock so that each half is one PR. A8b needs A8a, and A9 and FA1 need A8b.
- Footprint: Edits `crates/exitium_assets/`; Governs none; Hotspots none; New crate edges none.
- Adds `AssetServer::{reload, reload_all, reload_pending, generation, last_reload_error, take_loaded_guid}`, `Loaded.generation`, `HotReload`, `HotReloadState` and `WatchKey` (types only, both targets), **the stamp the server keeps for every `Ready` asset** (the worker stats before it reads and `Done` carries it; crate-private, native), the dirty-again rule, coalescing of undelivered reload payloads, `max_reload_deliveries` and `max_reload_bytes`, the `forget`-during-reload epoch rule, reload stats, `AssetKind` as `#[non_exhaustive]`, and the web `reload` (`fetch` with `cache: "reload"`, which needs the `RequestCache` feature intake 1 adds). A failed reload is final here (it keeps the old value and sets `last_reload_error`); the retry ladder is A8b's.
- Acceptance criteria:
  - [ ] The server half of the "Hot reload" test group with `MemorySource` (no clock needed): generation, `reload_pending` (true from the call until the payload is taken or the job has failed for good, and true across a chain of an in-flight job plus a dirty-again one), an explicit `reload` during a job always starts one more, state stays `Ready`, failed reload keeps the value, last write wins (and a dirty mark with the verified stamp starts no job), coalescing, the per-frame count and byte caps (always one), `take_loaded_guid`.
  - [ ] **`forget` during a reload:** nothing is delivered, no event, no error, no retry, and a later `request` loads fresh.
  - [ ] `exitium_assets/server/poll/reload_payload` (one reload payload released) is within 3 µs, the plain `poll` idle benchmark is still within 300 ns, and the server is still `Send + Sync`.
  - [ ] The wasm32 build passes, with `reload` compiled on both targets and pure-logic tests of the dirty-again and coalescing rules running on the host.

**A8b. `feat(assets): the server clock, read retry and the settle wait`** (about 300 lines). Blocked by `<intake-1>`, A8a.
- Footprint: Edits `crates/exitium_assets/`; Governs none; Hotspots none; New crate edges none.
- Adds the `Clock` trait and `WallClock`, `epoch` and `AssetServer::{with_clock, with_parts, epoch, retry_after}` ("The clock"), the timer list that `poll` runs (`retry_after`, the reload read retry, the settle `Outcome::Wait`), the read retry at 100 to 1,600 ms for `Io`, `NotFound`, `Http` and `Network` (once-per-request reporting, cancelled by a new change or `reload`), and, on native, the settle wait as a not-before time (`Outcome::Wait { until }`, no worker sleeps) and the re-stat of a file being written.
- Acceptance criteria:
  - [ ] **Retry:** an injected `Io` or `NotFound` on the first read is retried at 100, 200, 400, 800 and 1,600 ms on the manual clock and the reload then succeeds with no `AssetFailed` for the attempts in between (the sharing-violation case); five failures give one `AssetFailed { reload: true }`, leave the old value and set `last_reload_error`; a `Decode` error is not retried; a new `reload` resets the count and cancels the timer. `retry_after` fires on the manual clock and `forget` cancels it.
  - [ ] **Settle wait on the manual clock:** with stamps built as `epoch() + d`, a file modified less than `settle_ms` ago is not read until the clock passes `until`, and no worker thread sleeps; a stamp older than `settle_ms`, or in the future, starts the read at once.
  - [ ] **Partial write:** a file whose stamp moves during the read (scripted with `MemorySource::set_stamp`) is re-read through the same wait, at most 3 times, then fails with `Io("file kept changing")`.
  - [ ] The plain `poll` idle benchmark is still within 300 ns with the timer list in place (empty), the server is still `Send + Sync`, and the wasm32 build passes with the timers (`retry_after`, the read retry for `Http` and `Network`) compiled on both targets and the settle wait and re-stat native only.

**A9. `feat(assets): the polling watcher (hot reload, native only)`** (about 550 lines). Blocked by `<intake-1>`, A8b.
- Footprint: Edits `crates/exitium_assets/`; Governs none; Hotspots none; New crate edges none.
- Adds `watch.rs` (not wasm32): the copy-on-write watch set, `WatchEvent::{Changed, Missing, Restored}`, the thread, the last-seen pruning, the stretching interval, the missing-file rule and what `poll` does with each event (including the same-stamp dedupe); `AssetServer::{set_hot_reload, hot_reload_state, watch_manifest, take_manifest_changed, note_own_write}` (the same signatures on wasm32, as no-ops); `exitium_assets/watch/sweep/*` and `exitium_assets/server/poll/idle_watching` benchmarks. `Stamp` and `AssetSource::stat` already exist (A6) and the per-asset stamp exists (A8a); this issue only imports them. Adds **no dependency**.
- Acceptance criteria:
  - [ ] The watcher half of the "Hot reload" test group on a temp directory, including write-then-rename, the absence counts, what `poll` records for `Missing` (an `AssetFailed { reload: true }`, the copy and state unchanged) and `Restored` (clears it), the same-stamp `Changed` dropped, the stretching interval (manual clock), `forget` then `request` (no stale last-seen stamp), enabling the watcher at run time (a file edited before the switch is reported on the first sweep), the manifest key (`take_manifest_changed`), `note_own_write` (an own write is dropped, two saves in one tick are both dropped, an external edit after it is reported, a key not in the set is a no-op, and the call sets the entry's stored stamp, so after `set_hot_reload` off and on the seed does not report the own write, also when the write was made while the watcher was off), and joining the thread; nothing is spawned while disabled.
  - [ ] **A sweep running does not block `request`, `forget` or `poll`:** a test with a slow injected `stat` asserts that those calls return within 1 ms during a sweep.
  - [ ] `watch/sweep/500`, `/2000` and `/5000` meet their budgets, and **`server/poll/idle_watching` (hot reload on, the channel in place, nothing changed) is within 300 ns**, the same criterion as A4's `poll` idle with the watcher added. The module is gated out of the wasm32 build, which still passes, and `Cargo.toml` gains no dependency.

**A10. `feat(assets): hot_reload_demo example for Windows and Chrome`** (about 250 lines). Blocked by `<intake-1>`, A9.
- Footprint: Edits `crates/exitium_assets/`; Governs none; Hotspots none; New crate edges none.
- Adds `examples/hot_reload_demo.rs` and its web page: loads a PNG, a WAV and a font with `hot_reload` on, prints each change with its generation and the time from the file write to the delivered payload; a corrupt save prints the failed reload and keeps the old value. On the web it prints `Unavailable` and a key press calls `reload`.
- Acceptance criteria:
  - [ ] The PR body records a run on Windows (edit a PNG, a WAV and a font, then save a corrupt PNG) and in Chrome (`Unavailable`, then a manual reload), with the measured write-to-payload time.
  - [ ] **The PR body records the measured cost `c` of one `fs::metadata` call on Windows with Defender on, for 500 and 2,000 loaded files, and the measured write-to-screen time of a 2048 x 2048 PNG** (a frame counter in the example, not a stopwatch). **If the "Latency budget" formula, evaluated with the measured `c` at 2,000 assets, gives more than 500 ms (that is, `c` above about 15 µs), the PR rewrites "Latency budget", the supported size and the Performance rows in this spec with the measured numbers before it merges.** A `c` between 10 and 15 µs only updates the recorded numbers.
  - [ ] Both example builds pass. The example uses no other runtime crate (C1). This ends the Stage 1 assets lane.

### Stage 2: assets lane (feature `manifest` and `plugin`)

**AP1. `feat(assets): the manifest on reflection and the text format`** (about 450 lines). Blocked by `<intake-2>`, A7.
- Footprint: Edits `crates/exitium_assets/`; Governs none; Hotspots none; New crate edges none.
- Adds `manifest.rs`: `#[cfg_attr(feature = "manifest", derive(Reflect))]` on the registry types, `Manifest`, read and write on `exitium_serial`, validation, sorted output, `exitium_assets/manifest/*` benchmarks.
- Acceptance criteria:
  - [ ] The "Manifest" test group and a golden file; an empty and a missing manifest.
  - [ ] Read and write meet the 5,000-entry budget; the crate builds with `--no-default-features` and with `manifest` only.

**AP2. `feat(assets): AssetPlugin, status and events`** (about 500 lines). Blocked by `<intake-2>`, AP1, app-platform.md A1 (`exitium_app` Plugin, schedules and sets).
- Footprint: Edits `crates/exitium_assets/`; Governs none; Hotspots none; New crate edges none.
- Adds `plugin/`: `AssetPlugin` (inserts `AssetServer`, loads the manifest in `Startup`: synchronously on native, by fetch on the web with `ManifestState`; `AssetPlugin::with_server(server)` uses a server the caller built, for example over `MemorySource` with a manual clock, and skips the manifest read, so the headless tests here and in FA1 have a way to inject one), set `ASSETS` in `First` after `INPUT`, the `poll_assets` system, reflected `AssetStatus`, events `AssetLoaded` and `AssetFailed`, the untaken-payload warning.
- Acceptance criteria:
  - [ ] A headless-app test builds the plugin with `with_server` over `MemorySource`, loads an asset, and sees the events and the status counts; the manifest read is tested on a temp directory, and a missing manifest on native gives an empty registry.
  - [ ] **Schedule:** `poll_assets` is registered in `First`, in set `ASSETS`, after `INPUT`, and in no other schedule (a schedule-order test), so Edit mode (`SimulationMode::Frozen`, which skips `Update`) still polls. The behavioural Frozen test lives in FA1.
  - [ ] Idle `poll_assets` costs at most 300 ns; the reflected types register and round-trip through the text format.

**AP3. `feat(assets): edit API (import, register, rename, remove, settings, references)`** (about 550 lines). Blocked by `<intake-2>`, AP2, A9 (`note_own_write` and the watch keys).
- Footprint: Edits `crates/exitium_assets/`; Governs none; Hotspots none; New crate edges none.
- Adds `edit.rs` as in the MCP table: the functions, `AssetEdit` undo records, `find_references`, and `save_manifest(server: &mut AssetServer, ..)` (atomic: a temp file in the same directory, then a rename; then `server.note_own_write(WatchKey::Manifest)`). **`save_manifest` is the one caller of `note_own_write(WatchKey::Manifest)`**, which is why it takes the server ("Manifest reload").
- Acceptance criteria:
  - [ ] The "Edit API" test group, including every undo and the downscale at import.
  - [ ] `find_references` reads only `Scene` and `Text` assets and is bounded by `max_text_bytes` (SP10's AK1 extends it to `Data` and `Prefab` after AP4; AP3 does not build them).
  - [ ] **`save_manifest`** writes atomically and makes the `note_own_write(WatchKey::Manifest)` call itself: on a temp directory with the watcher on, `take_manifest_changed()` stays false after the save and becomes true after an external edit of the file; **and with the watcher off, a save, then `set_hot_reload` on, leaves `take_manifest_changed()` false** (the seed starts from the manifest's stored stamp, which `note_own_write` set).

**AP4. `feat(assets): hot reload in the plugin (settings, events, manifest reload)`** (about 450 lines). Blocked by `<intake-2>`, AP3, A10.
- Footprint: Edits `crates/exitium_assets/`; Governs none; Hotspots none; New crate edges none.
- Adds to `plugin/`: the reflected `AssetSettings`, the new `AssetStatus` fields, events `AssetChanged`, `ReloadAssets` and the changed `AssetLoaded` and `AssetFailed`; the systems `apply_asset_settings` and `reload_assets`; the manifest reload (read, validate, diff, keep the old registry on error); `exitium_assets/manifest/reload_diff/*` benchmark.
- Acceptance criteria:
  - [ ] The plugin, headless-app and manifest-reload halves of the "Hot reload" test group; a changed manifest and a changed asset each produce the documented events and status.
  - [ ] The reflected types register and round-trip through the text format. `HotReloadState` is `Unavailable` and the flag stays false on wasm32; the wasm32 build and the `--no-default-features` build pass.
  - [ ] **Schedule:** `reload_assets` and `apply_asset_settings` are registered in `First`, in set `ASSETS`, before `poll_assets` (a schedule-order test). `AssetSettings` carries `custom(history = false)`: a test asserts that its `TypeInfo` has `custom("history") == false` (the undo behaviour needs the command bus, which this crate has no edge to, C1; that test lives in CB6, the issue that implements `ecs_set_resource_field`). `AssetPlugin::build` inserts `AssetSettings` from `AssetConfig.hot_reload`, and a headless test shows the first frame leaves a watcher that was configured on running. The manifest reload takes `take_manifest_changed()` from `poll_assets` and registers the file with `watch_manifest`.
  - [ ] `reload_diff/5000` meets the budget; no `unsafe`.

### Stage 1: audio lane (`exitium_audio`, Footprint: Edits `crates/exitium_audio/`; Governs none; Hotspots none; New crate edges none)

**AU1. `feat(audio): clips, buses and the AudioEngine over kira`** (about 550 lines). Blocked by `<intake-1>` (which carries the `triple_buffer` `deny.toml` entry; its ADR is AD1, #137, merged earlier).
- Footprint: Edits `crates/exitium_audio/`; Governs none; Hotspots none; New crate edges none.
- Adds `clip.rs`, `engine.rs`: `ClipData`, `insert_clip`, buses, `play`, `stop`, voice limit, state and `Unavailable`, `AudioOutput::Null` and `advance_null`; creates `CLAUDE.md`.
- Acceptance criteria:
  - [ ] The play, stop, bus-volume and `Unavailable` tests run with `AudioOutput::Null` and no sound card; `advance_null` shows non-zero peak for a played clip and zero after it stops.
  - [ ] **The voice limit is global**: with `max_voices = 4`, a fifth `play` fails whichever buses the first four used, and `AudioStats.voices` equals the number of live voices (a test mixes the three buses).
  - [ ] No kira type is public (a doc test of the public API names); the wasm32 build passes.

**AU2. `feat(audio): music slot, crossfade, the web unlock and stats`** (about 450 lines). Blocked by `<intake-1>`, AU1.
- Footprint: Edits `crates/exitium_audio/`; Governs none; Hotspots none; New crate edges none.
- Adds `play_music`, `stop_music`, `unlock`, pending music while `Locked`, `update`, `AudioStats`.
- Acceptance criteria:
  - [ ] The crossfade, same-clip, locked and unlock tests (`AudioConfig { output: Null, start_locked: Some(true) }` simulates the web's `Locked` start on the host).
  - [ ] `play` meets 3 µs.

**AU3. `feat(audio): benchmarks and audio_demo example for Windows and Chrome`** (about 400 lines). Blocked by `<intake-1>`, AU2.
- Footprint: Edits `crates/exitium_audio/`; Governs none; Hotspots none; New crate edges none.
- Adds `benches/audio.rs` (`mix/32voices`, `insert_clip/1m_frames`, `play`), `examples/audio_demo.rs` and `examples/web/index.html`: a generated tone, a music loop with crossfade, volume keys; on the web a `pointerdown` and `keydown` listener (web-sys, no `exitium_platform`) calls `unlock`.
- Acceptance criteria:
  - [ ] The PR body records a run on Windows and in Chrome, stating that nothing sounds before the first click or key and sound starts after it.
  - [ ] The benchmarks meet their budgets; both example builds pass.

### Stage 2: audio lane

**AUP1. `feat(audio): AudioPlugin, ClipStore, settings and events`** (about 500 lines). Blocked by `<intake-2>`, AU3, app-platform.md A1.
- Footprint: Edits `crates/exitium_audio/`; Governs none; Hotspots none; New crate edges none.
- Adds `plugin/` as in "Plugin": `Audio`, `ClipStore`, `AudioSettings`, `AudioStats`, the four events, the three systems (`apply_audio_settings` and `audio_events` in `First`, `audio_update` in `Last`), `play_guid`.
- Acceptance criteria:
  - [ ] A headless-app test (`AudioOutput::Null`) plays through each event, changes a volume through `AudioSettings`, and reads `AudioStats`; the reflected types round-trip through the text format (`exitium_serial` is a dev-dependency of this crate, added by intake 2).
  - [ ] **Schedule:** `apply_audio_settings` and `audio_events` are in `First` and not in `Update` (a schedule-order test), so the editor's play button and volume sliders work in Edit mode; the Frozen behavioural test lives in FA2.
  - [ ] `--no-default-features` builds the Stage 1 shape.

**AUP2. `feat(audio): replace_clip for hot reload`** (about 250 lines). Blocked by `<intake-2>`, AUP1.
- Footprint: Edits `crates/exitium_audio/`; Governs none; Hotspots none; New crate edges none.
- Adds `AudioEngine::replace_clip` and the `ClipStore::insert` replace rule; a music-slot crossfade when the playing clip is replaced; the `replace_clip/1m_frames` benchmark.
- Acceptance criteria:
  - [ ] With `AudioOutput::Null`: a voice playing during `replace_clip` keeps a non-zero `advance_null` peak until it ends, a new `play` uses the new frames, the `ClipId` is unchanged, an invalid clip is an error that leaves the old clip, and the music slot crossfades over its `crossfade`.
  - [ ] `replace_clip/1m_frames` meets the budget; no kira type is public; the wasm32 build passes.

### Stage 2: scene lane (`exitium_scene`, Footprint: Edits `crates/exitium_scene/`; Governs none; Hotspots none; New crate edges none)

The scene crate does not depend on `exitium_app`, so SC1 may start right after intake 2, beside the `exitium_app` spine (R3 passes: no edge between them).

**SP10 and this lane (#205).** SC1 to SC5 are unchanged in scope. They build the API as "Scenes" above shows it **without** its SP10 lines: no `prefab` field on a record, no `prefabs` or `drop_stale` option, no `SavedScene.entities`, no `InstanceOrigin` skip, no `prefab_guids`, none of the new `SceneWarning` and `SceneErrorKind` variants and no `.`-in-id rule. SP10 adds them in its own scene issues after SC5 (`data-assets-prefabs.md`, "Implementation issues": the edge PR EP1 for `exitium_scene -> exitium_data` (E1), then SV1a to SV4b in the same crate), so SC1 to SC5 run beside the data lane and need no `exitium_data` edge.

**SC1. `feat(scene): Name, SceneMember, Scenes and type registration`** (about 400 lines). Blocked by `<intake-2>`.
- Footprint: Edits `crates/exitium_scene/`; Governs none; Hotspots none; New crate edges none.
- Adds `components.rs`, `register_types`, `mark_member`, label derivation (`label.rs`), **`load_hook.rs` (#248, about 50 lines with its test)**; creates `CLAUDE.md`.
- Acceptance criteria:
  - [ ] Label derivation table tests (collapse, empty, collisions, unnamed `@e<n>`).
  - [ ] The reflected types register and round-trip in a world built from `exitium_ecs` and `exitium_reflect` only.
  - [ ] **`load_hook.rs` (#248):** `SceneLoadHook { discard_pending: fn(&mut World) -> DiscardedLoads }` is a resource (`Clone`, not reflected, with a module doc that says who inserts it and who calls it) and `DiscardedLoads { unread, pending, waiting_for_prefabs: u32 }` is reflected with `Default` all zeros (three disjoint counts) and registered by `register_types` (it appears in the `play_stop` result schema). A test inserts a hook whose function counts its calls and returns `DiscardedLoads { unread: 1, pending: 2, waiting_for_prefabs: 3 }`, copies the pointer out of the resource, calls it with `&mut World`, and checks the counts and one call. The crate gains no dependency.

**SC2. `feat(scene): write_scene`** (about 550 lines). Blocked by `<intake-2>`, SC1.
- Footprint: Edits `crates/exitium_scene/`; Governs none; Hotspots none; New crate edges none.
- Adds `write.rs`, `refs.rs` (write side of `SceneRefs`), `error.rs`: member collection, pre-order, silent and reported skip rules, `SavedScene` with `SceneWarning`, `strict` and `ignore_unreflected`, component order, labels, `ReferenceOutsideScene`, out-of-scope parents, asset path comments, re-indent.
- Acceptance criteria:
  - [ ] Golden files for a small scene, a hierarchy, a map keyed by `Entity` and an asset comment; the goldens equal the examples in this spec for the same components; non-members never written; derived components absent.
  - [ ] A component without `ReflectComponent` gives one `UnsavedComponent` warning per type with the entity count, an error under `strict`, and nothing when listed in `ignore_unreflected`; a root whose parent is not a member is written `parent: None` and warns in `SaveScope::Scene` only.
  - [ ] Output is identical across two writes and across entity-id churn; `exitium_scene/write/10000` meets budget.

**SC3. `feat(scene): ParsedScene (syntax, envelope and label checks)`** (about 450 lines). Blocked by `<intake-2>`, SC2.
- Footprint: Edits `crates/exitium_scene/`; Governs none; Hotspots none; New crate edges none.
- Adds `parse.rs`: `ParsedScene::parse`, envelope shape, declared and used labels, parent cycles, error construction with spans.
- Acceptance criteria:
  - [ ] Every envelope error of the Test plan with its span and, for `UnknownLabel`, up to 3 suggestions.
  - [ ] A file in every accepted shape (defaults omitted, CRLF, comments) parses; `exitium_scene/parse/10000` syntax-only meets budget.
  - [ ] The label checks are SP4's as written. The instance exemption (the `node:` and `removed:` tokens of a patch, and the labels in its values, are not label uses) is **not built or tested here**, because SC3 parses no instance record; SV2b adds it and its test "an instance patch with `node: @root` parses" (Test plan, "Scene").

**SC4. `feat(scene): instantiate into a world (atomic, hierarchy, asset refs)`** (about 550 lines). Blocked by `<intake-2>`, SC3, and the Stage 1 hierarchy helpers (#49), `World::run_system_once` and `Commands` (#45, the scheduler issues) and `ReflectComponent` (#50).
- Footprint: Edits `crates/exitium_scene/`; Governs none; Hotspots none; New crate edges none.
- Adds `instantiate.rs` and the read side of `SceneRefs`: the load algorithm, `SceneInstance`, `InstantiateOptions`, `despawn_scene`, the path convenience.
- Acceptance criteria:
  - [ ] The "atomic failure", forward reference, parent, sibling-order, duplicate component, unknown type and path-convenience tests. Hierarchy is applied through `World::run_system_once` before return: after `instantiate` and after `despawn_scene` returns, `Parent` and `Children` are consistent.
  - [ ] A dead `opts.parent` returns `InvalidParent` before anything is spawned: the entity count and `Scenes` are unchanged.
  - [ ] **Rollback with `opts.parent = Some(p)`**: a forced failure after the roots were attached (a test hook makes the apply report a skip) leaves `p`'s `Children` equal to what it was before the call, with no dead entity in it, and the world has the original entity count.
  - [ ] Write, read into a fresh world, write gives identical text.
  - [ ] `instantiate/10000` meets budget.

**SC5. `feat(scene): validate_scene, large-scene tests and benchmarks`** (about 450 lines). Blocked by `<intake-2>`, SC4.
- Footprint: Edits `crates/exitium_scene/`; Governs none; Hotspots none; New crate edges none.
- Adds `validate_scene`, `ValidationReport`, the 10,000-entity round trip, the benchmarks.
- Acceptance criteria:
  - [ ] `validate_scene` leaves no trace in the live world and reports the same errors as `instantiate`.
  - [ ] A 50,000-entity round trip (write, read, instantiate, write) stays under 2 s in CI (the 1M-entity case is #67, a Stage 5 facade test, because it needs ECS, tasks, profiler, scene and save together: roadmap C7); `parse`, `instantiate`, `write` and `validate` benchmarks meet the budgets.

### Stage 2: facade glue (Footprint: Edits none; Governs none; Hotspots `crates/exitium/`; New crate edges none)

These six run alone, one after another (FA1, FA2, FA3, FA5, then FA4, which only re-exports, and FA6, which is blocked by FA5 only, in either order), and after the plugin lanes they glue (R2, R3). Their order relative to the other specs' facade issues (app-platform.md F1 to F3, render-v1.md G1 and I18, ui-mvp.md, physics) is the orchestrator's; the `Blocked by` lines below are only what each glue needs.

**FA1. `feat(exitium): asset feeding glue for render and UI`** (about 350 lines; this is render-v1.md's G1b, filed once). Blocked by `<intake-2>`, AP2, A8b (`retry_after`, `with_parts` and the server clock), render-v1.md I16 (plugin and renderer init), I21 (`TextureStore` and `FontStore`, with the replace rule and upload queue as numbered in the render amendment, #171) and I18, ui-mvp.md U11 (`UiPlugin` and the `UiTree` resource) **and U24** (`UiMarkupStore` with its `wanted` set, which FA1 drains; `referenced_assets` and `asset_refs_revision` come from U5, earlier in the same lane), and **AM3** (app-platform.md, "SimulationMode in the frame driver", SP3 #139), because the glue is tested in Edit mode. FA2, FA3 and FA5 inherit that blocker through FA1.
- Footprint: Edits none; Governs none; Hotspots `crates/exitium/`; New crate edges none.
- Acceptance criteria:
  - [ ] **Schedule (SP3, #139):** delivery runs in `First` after `ASSETS` and `before_set(RENDER_WINDOW)` (a schedule-order test, so the upload is not a frame late) and the request scan in `PostUpdate`, and neither in `Update`. A test with `SimulationMode::Frozen` and a counter in an `Update` system shows `Update` never ran, yet a PNG named by a new `Sprite` reaches `TextureStore` and a font named by a `Text` reaches `FontStore`.
  - [ ] A headless test (a server from `with_source`, handed to `AssetPlugin::with_server`) loads a generated PNG and a font through `MemorySource` and sees `TextureStore::size(guid)` and the font after `ASSETS`; `ImageSettings` reach `TextureDesc`; a `Sprite.image` set after load is requested once; a failed asset logs once.
  - [ ] A `NotFound` asset is retried at 1, 2, 4, 8 and 16 s on the server's manual clock (`AssetServer::with_parts`, handed to `AssetPlugin::with_server`) and then stays `Failed` with one log line, **in a test that runs with `SimulationMode::Frozen`** (an app `Time` that does not advance must not stop the retry: an agent adds a sprite, then imports its file, in Edit mode); a `Decode` failure is never retried; a `forget` followed by a sprite change requests it again.
  - [ ] A UI image and a UI font `Guid` in the `UiTree` are requested once, read from `UiTree::referenced_assets`, and a frame with an unchanged `asset_refs_revision` does not call it (a counter test); the system never walks the `UiDrawList`. A `Guid` that `ui_build_tree { markup }` pushed onto `UiMarkupStore::wanted` is requested once and the `wanted` list is drained.
  - [ ] `exitium/glue/request_scan/20000` (20,000 unchanged sprites, then 100 changed) stays within the budget; the system uses `Changed<..>` filters, not a full query.

**FA2. `feat(exitium): asset feeding glue for audio and the web unlock`** (about 300 lines). Blocked by `<intake-2>`, AUP1, FA1, app-platform.md PP1 (`InputState`).
- Footprint: Edits none; Governs none; Hotspots `crates/exitium/`; New crate edges none.
- Acceptance criteria:
  - [ ] **Schedule (SP3, #139):** delivery runs in `First` after `ASSETS` and the unlock in `First` after `INPUT`, none in `Update`; with `SimulationMode::Frozen` a `PlayAudio` event (the editor's play button) still plays and `AudioStats` updates in `Last`.
  - [ ] A headless test builds `AudioPlugin` with `AudioOutput::Null` (no kira type in the test), plays a loaded clip through `PlayAudio`, and asserts the peak from `advance_null` is above zero; with `start_locked: Some(true)` an injected key press calls `unlock` once (`Locked` becomes `Ready`) and not again.

**FA3. `feat(exitium): scene loading glue (LoadScene, SceneLoaded)`** (about 450 lines). Blocked by `<intake-2>`, SC5, FA1.
- Footprint: Edits none; Governs none; Hotspots `crates/exitium/`; New crate edges none.
- Acceptance criteria:
  - [ ] **Schedule (SP3, #139):** `LoadScene` is handled in `First` after `ASSETS`, not `Update`; with `SimulationMode::Frozen` a `LoadScene` sent from `PostUpdate` instantiates the scene by the next frame (the editor's `scene_load` in Edit mode).
  - [ ] `LoadScene` additive and replace; asset references of the scene are requested; `SceneLoaded` and `SceneLoadFailed` events; the real `Transform2d`, `Sprite` and `Camera2d` round-trip through a scene in a headless app (the test C1 puts in the facade).
  - [ ] **Re-open (the test for the `Ready` case):** a scene that is already loaded and whose file then changed (a scripted `MemorySource`) is opened again by `LoadScene` with `Replace`. The glue calls `reload(guid)`, the world shows the new text, `SceneLoaded` is sent, and `SceneDiskChanges` and `SceneFileChanged` stay empty. The same test runs with `SimulationMode::Frozen`. A reload that fails (with nothing else in flight) sends `SceneLoadFailed`, keeps the old scene and leaves no pending entry. A `LoadScene` of a `Failed` scene calls `retry`. **Two `LoadScene` events (an `Additive` pair) for one `Ready` scene in one frame make one `reload` call**, both entries are served by its one payload, and no `SceneFileChanged` or warning follows. **A watcher reload already in flight** when the `LoadScene` arrives (the test scripts `reload_pending` to be true): the glue still makes its one call and records the generation, the chain is the in-flight job plus the glue's. (i) If the in-flight job succeeds and the glue's job succeeds with newer bytes, the first payload is held and not instantiated, the second replaces it, and the scene shown is the **newest bytes** once `reload_pending` is false; no `SceneFileChanged` is raised for either. (ii) If the in-flight job **fails** and the glue's job succeeds, the load does not fail: it completes with the glue's bytes. (iii) If the in-flight job succeeds and the glue's job fails, the entries get `SceneLoadFailed` and the old scene stays. A payload with `generation <= recorded` goes to the notice path.

**FA5. `feat(exitium): hot reload glue (textures, fonts, clips, UI sizes, scene notice)`** (about 500 lines). Blocked by `<intake-2>`, AP4, AUP2, FA1, FA2, FA3, **render-v1.md I21** (stores: `TextureStore::insert` and `FontStore::insert_font` replace the entry of an existing `Guid`, the upload queue with `TextureStore::{pending, is_ready, flush_all}`, and `RenderAssetReplaced`; SP5 #141, PR #171) and **I22** (`replace_texture`, and the texture cost formula this spec cites), and **ui-mvp.md U5** (`UiTree::image_changed` and `font_changed`) and **U25** (`.ui` hot reload and the `ui_markup` system; SP6 #142, PR #175). The issue numbers are those of the amendment PRs as they stand; if an amendment renumbers them FA5 follows it. The UI names were re-checked against ui-mvp.md as merged by #142 (PR #175), so those rules are settled. The render rules are not: until PR #171 merges this spec does not treat them as settled.
- Footprint: Edits none; Governs none; Hotspots `crates/exitium/`; New crate edges none.
- Adds the "Hot reload" glue row: the replace-on-reload paths for images, fonts and clips, the music crossfade call, the `SceneFileChanged` event and the `SceneDiskChanges` resource (reflected, registered by `ScenePlugin`) with the one `warn` log line, the UI marks, **for a replace only (`generation >= 2`)** (`image_changed(guid)` when a texture size changed, `font_changed(Some(guid))` on a font `RenderAssetReplaced`; the first-load calls are ui-mvp.md F2's), the removal of a scene path from `SceneDiskChanges` on `SceneLoaded`, and the `HotReload.enabled` default for `DefaultPlugins` (debug builds and the `editor` feature).
- Acceptance criteria:
  - [ ] The facade tests of the "Hot reload" test group: a PNG rewritten on disk changes `TextureStore::size` and, once render's upload queue has run, `TextureStore::pending()` is 0 (the roadmap's Stage 2 test: on screen, not only queued); a corrupt PNG keeps the old texture and sends `AssetFailed { reload: true }`; a rewritten WAV reaches `replace_clip` and the music slot crossfades; a rewritten `.scene` that no `LoadScene` is waiting for sends `SceneFileChanged`, adds its path to `SceneDiskChanges`, logs the warning line once and leaves the world unchanged; a `LoadScene` for that path then takes the next payload (FA3's re-open) and a `SceneLoaded` for it removes the path from `SceneDiskChanges`; a payload that a pending `LoadScene` wants raises no notice; a scene the editor saved itself (`note_own_write`) does none of that.
  - [ ] **Schedule (SP3, #139):** the swap runs in `First` after `ASSETS` and (images and fonts) `before_set(RENDER_WINDOW)` (a schedule-order test), not `Update`; with `SimulationMode::Frozen` a PNG rewritten on disk still changes `TextureStore::size` and a WAV still reaches `replace_clip`. The same test shows the UI relayout mark is taken by a UI layout that runs in Frozen mode (SP6 states which schedule).
  - [ ] **Measured, recorded in the PR:** the create-and-upload time of a 2048 x 2048 texture on Windows, compared with render-v1.md's texture cost formula ("Performance", "Asset-cost budgets"), and the whole write-to-screen time of a 2048 x 2048 PNG (write to `TextureStore::pending() == 0`). `max_reload_bytes` is checked against it so a frame with a reload stays under 20 ms together with render's own upload cap.
  - [ ] A texture **replace** (`generation >= 2`) whose size changed calls `UiTree::image_changed(guid)` once (the nodes whose size depends on the image are marked for layout); a same-size reload makes no call; a font replace calls `font_changed(Some(guid))` once (`font_changed` takes an `Option<Guid>`). A first load (`generation == 1`) calls neither, because those calls are ui-mvp.md F2's, so one event never gets two calls. A reload failure is never retried by the FA1 rule.
  - [ ] A release build without `editor` has `HotReload.enabled == false` and spawns no watcher thread (a test with the flag forced). No frame in the test passes 20 ms with 2 reloads per frame, and a frame with two payloads over the byte cap releases only one.

**FA4. `feat(exitium): re-export the assets, audio and scene APIs`** (about 200 lines; high-risk review: facade API). Blocked by `<intake-2>`, FA5.
- Footprint: Edits none; Governs none; Hotspots `crates/exitium/`; New crate edges none.
- Adds three modules and **this complete list** (a compile test names every item; each is one `pub use`):
  - `exitium::assets`: `AssetPath`, `AssetKind`, `AssetError`, `AssetInfo`, `ImageFilter`, `ImageSettings`, `AssetRegistry`, `AssetConfig`, `AssetLimits`, `AssetServer`, `AssetState`, `AssetStats`, `Payload`, `DecodedImage`, `DecodedAudio`, `Loaded`, `Manifest`, `ManifestState`, `HotReload`, `HotReloadState`, `WatchKey`, `Clock`, `WallClock`, `AssetPlugin`, `AssetStatus`, `AssetSettings`, `AssetFailure`, `AssetChanged`, `AssetLoaded`, `AssetFailed`, `ReloadAssets`, `AssetGluePlugin`, the set `sets::ASSETS`, and the decoders as `decode::{decode_png, encode_png, decode_wav, decode_ogg, validate_font, decode_text}`.
  - `exitium::audio`: `AudioEngine`, `AudioConfig`, `AudioOutput`, `AudioState`, `AudioError`, `AudioStats`, `Bus`, `ClipData`, `ClipId`, `Voice`, `PlayOptions`, `MusicOptions`, `AudioPlugin`, `Audio`, `ClipStore`, `AudioSettings`, `PlayAudio`, `StopAllAudio`, `PlayMusic`, `StopMusic`, `AudioGluePlugin`.
  - `exitium::scene`: `Name`, `SceneId`, `SceneMember`, `SceneInfo`, `Scenes`, `ParsedScene`, `InstantiateOptions`, `SceneInstance`, `SaveScope`, `SaveOptions`, `SavedScene`, `SceneWarning`, `SceneErrors`, `SceneError`, `SceneErrorKind`, `ValidationReport`, `write_scene`, `validate_scene`, `despawn_scene`, `mark_member`, `register_types`, `SceneLoadHook`, `DiscardedLoads`, and the facade-defined `ScenePlugin`, `LoadScene`, `LoadMode`, `SceneLoaded`, `SceneLoadFailed`, `SceneFileChanged`, `SceneDiskChanges`, `SceneDiskChange` and the constant `INTERNAL_COMPONENTS`.
  - **Kept private** (not re-exported; the editor and tools depend on the crates directly): `exitium_assets::{source (AssetSource, Stamp, FsSource, MemorySource), native, edit, web, watch (WatchEvent)}`, the scene crate's `label` and `SceneRefs`, the parser internals, and every kira type and backend of `exitium_audio` (there is none in its public API).
  - Adds `AssetPlugin`, `AssetGluePlugin`, `AudioPlugin`, `AudioGluePlugin` and `ScenePlugin` to `DefaultPlugins`.
  - **SP10 extends this list in its own facade issues** (`data-assets-prefabs.md`, "Re-exports"): FD1 adds `exitium::data` and the data glue, FD2 adds the prefab items of its "Re-exports" list to `exitium::scene` (`PrefabStore` and the rest; `InstanceOrigin` is **not** among them), puts `exitium_scene::InstanceOrigin` in `INTERNAL_COMPONENTS`, and adds the facade-private `WaitingForPrefabs` state to the pending scene loads. FA3, FA4 and FA5 are not reopened.
- Acceptance criteria:
  - [ ] Every name above is reachable as `exitium::<module>::<Name>` and every kept-private name is not; no kira type is reachable (the compile test also builds an `AudioPlugin` with `AudioOutput::Null` using only `exitium::` paths); `cargo doc` has no broken re-export; high-risk review (facade API).

**FA6. `feat(exitium): discard pending scene loads for play_stop`** (about 350 lines; high-risk review: facade API). Blocked by `<intake-2>`, SC1, FA3, FA5. FH3 (editor-mcp-mvp.md) is its end-to-end test with `play_stop`. FA4 is not `Blocked by` FA6: the two types exist after SC1, which FA4 already follows through FA3, and `exitium::scene` re-exports them from `exitium_scene`.
- Footprint: Edits none; Governs none; Hotspots `crates/exitium/`; New crate edges none.
- Adds, in `ScenePlugin`: the `EventCursor` inside `PendingSceneLoads`, the `SceneLoadHook` resource whose function does the three steps of the "Scene loading" row (the discard rule), and the orphan chain record. Nothing changes for a game that never calls the hook.
- Acceptance criteria:
  - [ ] **Unit tests of the glue (headless app, `MemorySource`, no editor):** (i) a `LoadScene` sent and not yet read: `discard_pending` returns `unread: 1`, and the frames after it instantiate nothing and send no `SceneLoaded`; (ii) a `LoadScene` for an asset the source holds back (`Loading`): `pending: 1`, and after the source releases it the world, `Scenes` and the events are as before the load (the first payload is dropped, and a new `LoadScene` for the scene then loads it through `reload`); (iii) a chain for a `Ready` scene whose `reload` is in flight: `pending: 1`, the payload that arrives raises no `SceneFileChanged`, no `SceneDiskChanges` entry and no instantiation, and the orphan record is gone once `reload_pending` is false; with a **watcher reload already in flight** when the chain was created (`watcher_in_flight`), the same discard drops no change silently: the last payload raises one `SceneFileChanged` and one `SceneDiskChanges` entry and still instantiates nothing; a `LoadScene` that arrives while the orphan runs joins it and loads the newest payload; (iv) `Replace` is pending: `despawn_scene` is never called (the active scene's entities are unchanged); (v) an `AssetFailed { reload: true }` for an orphan, and an `AssetFailed { reload: false }` for a first load discarded while `Loading` (no record, no entry), each send no `SceneLoadFailed` and do not panic; (vi) a `LoadScene` sent after the call is served normally, and a second call with nothing pending returns all zeros.
  - [ ] **With `WaitingForPrefabs` (FD2's, which is `Blocked by` FA6):** a scene with an instance of a prefab that is `Loading`, discarded while the entry waits: `waiting_for_prefabs: 1`, and when the prefab becomes `Ready` nothing is instantiated. The FD2 PR adds this arm to the function and this test; until it merges the count is always 0.
  - [ ] The facade builds for wasm32 (the hook is a plain function pointer; the editor is not built there).
  - [ ] **Measured:** `discard_pending` with 1,000 pending entries and 1,000 unread events is recorded in the PR (it is not a hot path: it runs once per Stop).

### Stage 2: reflect defaults and the asset-picker attribute in render and UI

Two small issues in crates this spec does not govern, so that render I14 and ui-mvp.md U12 keep their sizes. Each edits one crate. They run in their crate's lane, after the issue that creates the types, and nothing in this spec's other issues needs them to merge first (the template and scenes in this spec write every field).

**RA1. `feat(render): reflect defaults and the asset-picker attribute on Sprite, Camera2d and Text`** (about 150 lines). Blocked by `<intake-2>` and render-v1.md I14 (which creates the types).
- Footprint: Edits `crates/exitium_render/`; Governs none; Hotspots none; New crate edges none.
- Adds `#[reflect(default = ..)]` to every field of `Sprite`, `Camera2d` and `Text` with the defaults listed under "Downstream adjustments", and `custom(widget = "asset", kind = "image")` on `Sprite.image`, `custom(widget = "asset", kind = "font")` on `Text.font`.
- Acceptance criteria:
  - [ ] `Sprite(image: Some("<uuid>"))` binds through `exitium_serial` with one `DefaultedField` warning per filled field and equals `Sprite { image: Some(..), ..default values }`; the same for `Camera2d()` and `Text(text: "x")`.
  - [ ] The attribute is readable through `TypeInfo` (`custom("widget")` and `custom("kind")`); the schema hash of the three types does not change (attributes are not hashed).

**UA1. `feat(ui): the asset-picker attribute on image and font Guid fields`** (about 80 lines). Blocked by `<intake-2>` and ui-mvp.md U12.
- Footprint: Edits `crates/exitium_ui/`; Governs none; Hotspots none; New crate edges none.
- Adds `custom(widget = "asset", kind = "image")` to `ImageData.image` and `kind = "font"` to the `font` fields of the reflected UI data.
- Acceptance criteria:
  - [ ] Each field's `TypeInfo` carries the attribute; the `UiDocument` text round trip is unchanged.

### Stage 4: CLI lane (`exitium_cli`, Footprint: Edits `crates/exitium_cli/`; Governs none; Hotspots none; New crate edges none)

**C1. `feat(cli): argument parsing, the project file and exitium new`** (about 550 lines). Blocked by `<intake-2>`, SC5, and the facade chain the template's `main.rs` compiles against: FA4 (the assets, audio and scene re-exports and their `DefaultPlugins` entries), app-platform.md F3 (`App`, `DefaultPlugins`, the `Startup` schedule re-exports), render-v1.md I18 and G1a to G1d (`RenderPlugin` and the window and UI glue that `DefaultPlugins` includes), the facade sample-game issue (jam-mvp.md Stage 2, item 5), and the Stage 3 facade hook issue of #110 (the `editor` feature of the game binary, C2). Stage 4 starts after the Stage 3 exit, so all of these have merged; they are listed so the template is never generated against a facade that lacks them.
- Footprint: Edits `crates/exitium_cli/`; Governs none; Hotspots none; New crate edges none.
- Adds `args.rs`, `project.rs`, `new.rs` and the embedded `template/`; creates `CLAUDE.md`.
- Acceptance criteria:
  - [ ] The project file round trips the six fields above, including `export_features`; the "CLI" `new` tests; the generated project passes `cargo check` and the wasm32 check when the toolchain is present; the project file is read through the syntax tree.

**C2. `feat(cli): export staging, manifest checks and the deterministic zip`** (about 500 lines). Blocked by `<intake-2>`, C1.
- Footprint: Edits `crates/exitium_cli/`; Governs none; Hotspots none; New crate edges none.
- Adds `export/{mod,stage,zip}.rs`: manifest-driven staging, missing and unlisted file reports, the deterministic zip, `--json` output.
- Acceptance criteria:
  - [ ] Byte-identical zips on two runs; sorted entries; no backslash; the 1,000-file packaging benchmark meets budget.

**C3. `feat(cli): exitium export --target windows`** (about 350 lines). Blocked by `<intake-2>`, C2.
- Footprint: Edits `crates/exitium_cli/`; Governs none; Hotspots none; New crate edges none.
- Acceptance criteria:
  - [ ] The command plan test with a fake `cargo` (never `editor`, `--no-default-features`); the PR body records a real export of the `exitium new` template and a run of the exe from the zip.

**C4a. `feat(cli): exitium export --target web (scripts off)`** (about 450 lines). Blocked by `<intake-2>`, C3.
- Footprint: Edits `crates/exitium_cli/`; Governs none; Hotspots none; New crate edges none.
- Adds `export/web.rs`, `export/tools.rs`, the `index.html` template (the WebGPU gate), preflight and `--check` for a game without scripts, **and the refusal of `luau` in `export_features` for the web target until C4b merges** (ADR-0007 rule 7), the explicit-flag and failure-mode rule for `wasm-opt`, the `WASM_BINDGEN_VERSION` constant and its test.
- Acceptance criteria:
  - [ ] The preflight tests (missing target, tool, wrong version, optional `wasm-opt`) each print the fix command; the command plan test for both with and without `wasm-opt`.
  - [ ] **`wasm-opt` failure mode (ADR-0007 rule 7):** with a fake `wasm-opt` that exits 1, the export still succeeds with the unoptimised `<name>_bg.wasm`, a warning in the report and in `--json`, and exit code 0; the plan's `wasm-opt` call has an explicit feature list and never `--all-features`.
  - [ ] A real export of the template, served and run in Chrome, is recorded in the PR; `index.html` is at the zip root; the `wasm-bindgen` version check reads `Cargo.lock`.
  - [ ] **`luau` is refused, never stubbed:** a project whose `export_features` contains `luau` makes both `exitium export --target web` and `--check` exit 1 with the message above and build nothing (the plan has no `cargo` call). The Windows target still accepts it. C4b removes this test with the refusal.
  - [ ] **The scripts-off page** is checked on its text: the WebGPU check is there, and there is no WASI shim, import map, memory capture or `exnref` probe, so the floor stays Chrome or Edge 113.

**C4b. `feat(cli): exitium export --target web with scripts (SDK, loader and the exnref gate)`** (about 350 lines). Blocked by `<intake-2>`, C4a. It **removes C4a's refusal of `luau`** and replaces it with the SDK check. Its contract is ADR-0007 (`docs/decisions/0007-luau-on-wasm-route.md`, rules 5, 7 and 8, merged by #145), which replaces the earlier blocker on the Luau route decision.
- Footprint: Edits `crates/exitium_cli/`; Governs none; Hotspots none; New crate edges none.
- Adds the scripts-on switch (`luau` in `export_features`), the SDK row of the preflight and `--check`, the build step with `--features luau` on the command line and the SDK compiler variables, the shim file and the loader contract of step 5, and the `exnref` probe.
- Acceptance criteria:
  - [ ] **SDK (ADR-0007 rule 7):** with scripts on and a fake `WASI_SDK_PATH` that is missing or wrong, both `exitium export` and `exitium export --check` exit 1, print the fix text (version, release file, SHA-256, `set WASI_SDK_PATH`), and the plan shows **no `cargo` call**, so the stub is never built; with a good fake SDK the plan has `--features luau` on the command line and the SDK variables on the child `cargo` only, and no `RUSTFLAGS`. Scripts off never reads `WASI_SDK_PATH`.
  - [ ] **The page gate is a feature test** (step 5): a test on the generated `index.html` text shows the WebGPU check always, and, exactly when scripts are on, the `WebAssembly.validate` exception-handling check with the "Chrome or Edge 137 or later" message, the import map for `wasi_snapshot_preview1`, the capture of `instance.exports.memory` and no start function of its own; `wasi_shim.js` is in the stage and the zip only when scripts are on and lists exactly the eight imports.
  - [ ] **The probe's negative case runs in this PR:** the PR body records the page on a browser without `exnref` (or with the check forced to fail) showing the message and not loading the module.
  - [ ] A real scripts-on export of the template, served and run in Chrome 137 or later, is recorded in the PR when SP9's wasm Luau VM has merged; until then the PR records the plan and page tests only, and the real run is the first scripted example of SP18 (#155).

**C5. `feat(cli): exitium serve (local static server)`** (about 250 lines, optional for the MVP exit). Blocked by `<intake-2>`, C4a.
- Footprint: Edits `crates/exitium_cli/`; Governs none; Hotspots none; New crate edges none.
- Acceptance criteria:
  - [ ] `.wasm` and `.js` MIME types, `404`, a path-traversal attempt is refused, loopback only.

### Downstream adjustments

Applied by the architect when this spec merges (the bullets are the contract):

- **#61 (world snapshot):** its text half is SC2 to SC4. Close it as superseded for the MVP; its binary half stays with #24.
- **reflect-model.md open question 13 and render-v1.md open question 1:** resolved by D1 (`Guid` fields, no `AssetRef<T>` in the MVP). **render-v1.md open question 5:** resolved by edge bleed in the decoder. **render-v1.md D3's "the importer downscales":** import downscales (default 4096); the decoder refuses over 8192 with the same hint.
- **app-platform.md open question 3 (derived components):** resolved. The scene skips `custom(derived = true)`, `SceneMember`, `Parent` and `Children` as described under "Skipped on save".
- **ui-mvp.md open question 8 (UI persistence):** resolved to match ui-mvp.md "Markup and hot reload": a UI tree is a `.ui` `Text` asset holding the text form of a **`UiDocument`** (header `root UiDocument`); the plugin also accepts a bare `UiNodeDesc` as the root, read as a one-root document, so a file written to this spec's earlier wording still loads. The UI plugin parses it. Scenes carry no UI nodes.
- **jam-mvp.md:** its known-wiring line "scene -> core, ecs, reflect, serial, app" is refined to drop `app` (D7), so the scene lane may start right after intake 2. Its Stage 2 count (scene about 2 PRs, plugins about 8) is replaced by this spec's list: assets 4 (AP1 to AP4), audio 2 (AUP1, AUP2), scene 5, facade 5 in Stage 2, plus RA1 in render and UA1 in ui; the scene lane (5) is the longest and runs beside the spine. **The Stage 2 critical path is one issue longer than before:** the facade chain after the scene lane is now FA3, FA5, FA4 (FA5 is new), and FA5 also waits for SP5 (#141) and SP6 (#142), so those two amendments are on the path. The roadmap's Stage 1 counts for assets and audio become 11 (A1 to A7 and the hot reload issues A8a, A8b, A9 and A10) and 3; its "about 9" for assets is therefore 11.
- **The editor and MCP (#110, as split by `editor-mcp-mvp.md`):** implements the tools and panels in "MCP / editor surface", including the generic asset-picker inspector widget keyed on `custom("widget") == "asset"` and `custom("kind")` (ED10, `Blocked by` RA1 and UA1). Its spawn path registers a `SpawnHooks` entry that calls `mark_member`. A command with "no undo" (`scene_save`) is `UndoKind::NotUndoable`, as `editor-mcp-mvp.md` plans for the `exitium_command` crate (it does not exist in the code yet). `project_new`, `project_export_check` and `project_export` are ops tools, not commands, and have no `UndoKind` at all. It builds **no `audio_*` tool and no Export menu** (AM9); the three ops tools start the `exitium` binary, and `project_export` is blocked by C3, C4a and C4b. Audio and hot reload are driven by `ecs_send_event`, `ecs_set_resource_field` and `ecs_get_resource` on the types in "Hot reload" and "Audio".
- **The editor shell (SP8, #149):** shows `SceneFileChanged` and `SceneDiskChanges` in the Console and in the Assets or scene panel ("scene changed on disk, not reloaded"), and **suppresses the save echo**: after `scene_save` it calls `AssetServer::note_own_write(WatchKey::Asset(guid))` so its own write is not reported. The manifest's call is `save_manifest`'s own (AP3), so the shell makes none; a second call would be harmless. Import and replace are not own writes: an import over a loaded file calls `reload(guid)`. It does not clear `SceneDiskChanges` on a save (the editor crates cannot name the facade type); a scene panel that wants to may do it with `ecs_set_resource_field`. It also shows `AssetStatus` reload counters and `manifest_reload_error`, and leaves `AssetSettings` out of undo (`history = false`; the undo test is CB6's).
- **render-v1.md and SP5 (#141, PR #171):** **requested, and recorded by the amendment as I21 and I22; not merged yet.** This spec uses these rules from it and cites its sections by name, not by number: `TextureStore::insert` and `FontStore::insert_font` replace the entry of an existing `Guid` in place ("Textures"); the upload queue and its per-frame cap, with the drain API `TextureStore::{pending, is_ready, flush_all}` and a screenshot's `wait_for_uploads` ("Textures", "Upload queue"); the `RenderAssetReplaced` event; a font replace rebuilds text state inside render, with no caller flush ("Text", "Replacing a font"); and the texture cost formula ("Performance", "Asset-cost budgets"), which replaces this spec's earlier "5 ms upload" assumption. If the amendment changes a cap, a number or a timing, this spec follows it and FA5 uses what merged. This spec does not edit `render-v1.md`.
- **ui-mvp.md and SP6 (#142, PR #175):** **merged.** #183 re-checked the names against the merged file: `UiTree::image_changed(guid)` and `font_changed(font: Option<Guid>)` (U5, "Reacting to asset changes"), `UiTree::referenced_assets` and `asset_refs_revision` (U5), `UiMarkupStore` and its `wanted` set (U24) and the facade issue F2 ("Who calls what"). FA5 uses `image_changed(guid)` and `font_changed(Some(guid))`, for a replace only (`generation >= 2`; the first-load calls are F2's), the `.ui` swap rule with its parse-error-keeps-the-old-tree behaviour (U25, `ui_markup` in set `UI_MARKUP` of `First`, which runs in Edit mode), and the `UiDocument` root. If the amendment renames a call, FA5 follows it.
- **SP3 (#139, `SimulationMode::Frozen`):** SP3's rule is that authoring-time engine systems do not run in `Update`, which Edit mode skips. This spec applies it: asset delivery, request scan, scene loading, audio events and settings, the hot reload swap and the plugin's `poll_assets`, `reload_assets` and `apply_asset_settings` run in `First` or `PostUpdate` ("Hot reload", "Schedules"), each issue states its schedule, and FA1, FA2, FA3 and FA5 test it with `SimulationMode::Frozen`. The facade glue table above gives each system's schedule. The code half is **AM3** (app-platform.md), which FA1 is `Blocked by`. Frozen also stops `Time`, so every timer in this crate (read retries, `retry_after`, the settle wait) runs on the server's own wall clock ("The clock"), never on `Time`.
- **SP10 (`data-assets-prefabs.md`, #146), SP9, SP12:** a script or a user shader adds an `AssetKind` variant and takes its payloads with `take_loaded_guid` or `take_loaded(kind)`. Each follows the two rules in "Hot reload". SP10 and SP12 are ordered after this spec (same crates, R1). **SP10 is aligned with this spec by #205** (this amendment). What it adds here, all additive, with SC1 to SC5 unchanged in scope:
  - the asset kinds `Data` and `Prefab` (extensions `data` and `prefab`, `Payload::Text`), each with one consumer taken by `take_loaded(kind)`, and the answer to the "Hot reload" row (the dirty-entry rule, `PrefabChanged`, explicit `prefab_refresh`);
  - the scene entity record's `prefab` field and the instance patch shape (`overrides` and `removed`, no `added`), the `.`-in-authored-id rule (`InvalidLabel`) and dotted instance labels;
  - `prefabs: Option<&PrefabStore>` on `InstantiateOptions`, `validate_scene` and `SaveOptions`, `drop_stale` on `SaveOptions`, `SavedScene.entities` and `ParsedScene::prefab_guids`;
  - the `SceneWarning` variants `MissingPrefabNode`, `PrefabNodeDetached`, `StaleInstanceEntry`, `StaleEntryDropped` and `InstanceOriginMissing`, and the `SceneErrorKind` variants `InvalidLabel`, `PrefabNotLoaded`, `PrefabStoreMissing`, `InstanceHasComponents`, `AddedInInstancePatch` and `PatchConflict`;
  - the silent skip of `InstanceOrigin` in `write_scene` (also under `strict`) and its entry in the facade's `INTERNAL_COMPONENTS`;
  - the relaxed "unknown component type" rule for instance patch entries only (D14), which become stale entries; the rule for ordinary `components` lists and "an unknown envelope field is a warning" are unchanged;
  - AK1 (assets lane, after AP4): `find_references` reads `Data` and `Prefab` files, and `remove_asset` gains a **new** refusal for those two kinds only (`AssetError::InUse { referrers }`; the other kinds keep list-only removal). AP3 itself is unchanged; SP10's wording "extends the guard" assumes a guard that SP4 does not have, and a follow-up issue corrects it there;
  - FD2: the facade-private `WaitingForPrefabs` state of FA3's `PendingSceneLoads` entries, with the chain record removed when the wait starts (FA3 is not reopened, no event shape changes). FD2 is also `Blocked by` FA6 and adds the waiting entries to what `SceneLoadHook::discard_pending` clears (`waiting_for_prefabs`), with FA6's test for it; the line in FD2's own issue text (`data-assets-prefabs.md`) comes from a follow-up (#248).
  The prefab issues SV1a to SV4b and the edge PR EP1 are SP10's, not this spec's issues, so this spec's issue list and its intake 2 wiring change only by the notes above.
- **#41 (archetypes and `World`):** `Bundle` is implemented for tuples of arity 0 to 8, and `()` is the empty bundle, so `world.spawn(())` creates an entity in the empty archetype (scene `instantiate` relies on it). One impl and one test.
- **reflect derive:** `SceneMember` and `GlobalTransform2d` rely on a type-level `custom(derived = true)` attribute, which app-platform.md open question 3 already asks the derive to allow.
- **render-v1.md I14 is not changed** (it is already about 600 lines). The `#[reflect(default)]` and `custom(widget)` work on `Sprite`, `Camera2d` and `Text` is the separate issue RA1 below, which edits `exitium_render` after I14 has created the types. G1b is FA1 of this spec: one issue, with `Blocked by` extended by ui-mvp.md U11. RA1 sets the defaults the spec's field comments already state (anchor (0.5, 0.5), tint white, `mask` 1, `visible` true, `layers` 1, `zoom` 1.0, `viewport` (0,0)-(1,1), `scaling` `PixelsPerUnit(1.0)`, `active` true, `align` Left, `wrap` None) and the zero, false or `None` value otherwise, so a hand-written scene may omit them, and adds `custom(widget = "asset", kind = "image")` to `Sprite.image` and `kind = "font"` to `Text.font`.
- **ui-mvp.md U12 is not changed.** The same attribute on the `Guid` fields of image and font data (`ImageData.image`, the `font` fields) is the separate issue UA1 below.
- **#49 (hierarchy):** optionally marks `Children` with `custom(derived = true)`; until then the scene's name list covers it.
- **intake 1 and intake 2:** add the lists in "Wiring for the intake PRs", including the `ENGINE_CRATES` edit. Intake 1 carries only the `deny.toml` entry of the licence decision; its ADR is AD1 (#137, ADR-0006), merged before it. **Intake 1 (#156) drops its "file-watch choice" dependency criterion** (polling needs no dependency) and adds the `web-sys` feature `RequestCache`. Hot reload adds nothing else to either intake.
- **mvp-roadmap.md:** the "Dependency candidates" row for `notify` is answered here: polling with std, no dependency (D11). The roadmap's lane table counts for assets (11, not about 9) and audio (3 in Stage 1, 2 in Stage 2) follow this spec.
