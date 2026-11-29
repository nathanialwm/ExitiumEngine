# Spec: Net and server (transport, replication, prediction, headless runtime)

- Issue: #144
- Crates: `exitium_net`, `exitium_server`. Touchpoints, each edited only by the issue named: `exitium_core` (the seeded RNG, CR1), the facade `crates/exitium/` (FN1, FN2), and intake 3 (#158) for `Cargo.toml`, `Cargo.lock`, `deny.toml` and `xtask/`.
- Status: draft. Decisions recorded in [ADR-0010](../decisions/0010-net-transport.md) (the transport) and [ADR-0011](../decisions/0011-seeded-rng.md) (the seeded RNG). Governs SP16 of [mvp-roadmap.md](mvp-roadmap.md) (Stage 6, the net lane and the server lane).

## Goal

Give a game an **authoritative server and thin clients** with no game-specific netcode: the server owns the simulation, the clients send inputs, and the engine replicates the components that a game marks through reflection. A native client uses UDP and a browser client uses WebSocket, and both talk to one server. The same crate also gives the client interpolation of remote entities and optional prediction of its own entity. `exitium_server` is the headless runtime around it: a real-time loop with no window, a lifecycle an orchestrator can drive, and a process that keeps no durable state, so a matchmaker can start and stop as many as it needs.

The design follows the project rules: replication is **derived from `#[derive(Reflect)]`** and never hand-written per type (rule 2), every runtime control is a typed command on the bus with an MCP tool (rules 1 and 3), the hot paths have numeric budgets and benches (rule 4), and nothing here blocks the six rehearsal games, which include `examples/netplay` (rule 5).

## Decisions at a glance

| Question | Chosen | Where |
|---|---|---|
| Native transport | UDP datagrams driven by `renet` (channels) and `renetcode` (connect tokens, per-packet encryption) | ADR-0010, "Transport" |
| Web transport | WebSocket, one binary message per netcode datagram. Browser: `web_sys::WebSocket`. Server: `tungstenite`. WebTransport later behind the same trait | ADR-0010 |
| Who authenticates | The netcode connect token, signed by a 32-byte private key that the backend and the server share. An `Unsecure` mode behind the `unsecure` feature, for development | "Connection and handshake" |
| Replication unit | A component, whole, marked with `#[reflect(custom(replicate = true))]` or registered in code. Entities carry the `Replicated` marker and get a `NetId` | "Replication marking" |
| Snapshot model | Per client, a delta **against the last snapshot the client acknowledged**, built from ECS change ticks. A full snapshot for a new client or a stale baseline | "Snapshots" |
| Wire encoding | A positional encoding walked from `TypeInfo`, with optional float quantisation. The container of `serial-binary-format.md` is not used per packet | "Wire codec" |
| Interpolation | A snapshot buffer per interpolated component, rendered 100 ms behind the newest snapshot | "Interpolation" |
| Input | A reflected input struct per tick, sent with 3 redundant earlier inputs, buffered by the server | "Input commands" |
| Prediction | The owned entity only, by **re-running a net-owned schedule `NetPredict`** from the server's acknowledged state. Not lockstep and not peer rollback | "Prediction" |
| Executors | Fixed schedules and `NetPredict` are `SingleThreaded` on both sides. `Parallel` only for `Update` and `PostUpdate`. Repeatable runs pin the pool | "Executors and repeatable runs" |
| RNG | Hand-written PCG32 in `exitium_core::rng`, shared with `exitium_sim` | ADR-0011 |
| Server shape | One process, one world. Stateless: all state is the match in memory. Scale by running more processes | "The headless runtime" |
| Secrets | Never reflected, never in a tool result. A canary test proves it | "Secrets" |

## Non-goals

- **Lockstep, deterministic simulation and peer-to-peer rollback.** INTERVIEW decision 10: determinism is not required. Prediction here is *reconciliation*: the client re-simulates its own entity from the server's state, and a mismatch is corrected, not forbidden.
- **Interest management, sharding, gateways and the 100M-concurrent target.** Phase 9 (epic #11) is out of the MVP. Every client sees every replicated entity, except components marked `net_owner_only`.
- **Lag compensation** (rewinding the world for a shot). A game can build it from the tick history later.
- **Replicating resources, events and the entity hierarchy** (`Parent` and `Children`). v1 replicates flat entities with components. A shared "game state" is a component on one replicated entity.
- **Client-authoritative state.** A client never writes replicated state of another entity, and its writes to its own are overwritten by the next snapshot unless prediction owns that component.
- **WebTransport, TLS inside the server, UPnP, NAT punch-through and relay servers.** The server expects a public UDP port and a TLS-terminating proxy for WebSocket (see "Hosting").
- **Provider SDK adapters** (Multiplay, Agones, GameLift). The MVP has a generic adapter that any of them can drive from a sidecar (see "Host adapters").
- **Backend, matchmaking and token minting.** `exitium_backend` (SP17, #154) mints tokens. This spec fixes only what a token must contain.
- **A game's own protocol messages.** v1 has no reflected RPC or event channel. A player action is part of the input struct, and a world fact is a replicated component (open question 8).

## Design

### Crate map and layout

`exitium_net` is a leaf crate. It is **not** `NATIVE_ONLY`: the client half builds for `wasm32-unknown-unknown`, and the native-only modules are `cfg`-gated. `exitium_server` is a leaf crate that depends on `exitium_net` (edge E4) and is `NATIVE_ONLY`. Neither depends on `exitium_backend`, `exitium_sim`, `exitium_save` or any other leaf crate (C1).

```
exitium_net/src/
  lib.rs            crate docs, re-exports
  consts.rs         NET_PROTOCOL_VERSION, channel ids, limits
  error.rs          NetError, PlanError, WireError, RejectReason
  secrets.rs        NetSecrets (not Reflect), redacted Debug
  conn/
    mod.rs          Connection driver: RenetServer/Client + NetcodeServer/Client over a DatagramIo
    io.rs           DatagramIo trait, Peer, the synthetic address rule
    udp.rs          UdpIo                                      (cfg not wasm)
    ws_native.rs    WsServerIo, WsClientIo over tungstenite    (cfg not wasm, feature `ws`)
    ws_web.rs       WsWebIo over web_sys::WebSocket            (cfg wasm32)
    loopback.rs     LoopbackIo (in-process pair, tests and listen servers)
    conditions.rs   LinkConditions: seeded loss, delay, jitter, duplication, reordering
  proto.rs          message kinds, Hello/Welcome/Reject, ClientTick, snapshot header
  plan/             FieldPlan, ReplicationPlan, attribute and code rules, digest
  wire/             leaf codecs, quantisation, encode.rs, decode.rs
  server/           ids.rs (NetId table), collect.rs (per-tick logs), snapshot.rs (assembly, encode cache), clients.rs
  client/           apply.rs, entity_map.rs, interp.rs (SnapshotBuffer), predict.rs (history, reconcile)
  input.rs          input registration, client commit, server queues
  plugin/           NetClientPlugin, NetServerPlugin, sets, schedules, systems       (feature `plugin`)
  command.rs        net_* commands and queries                                        (feature `plugin`)

exitium_server/src/
  lib.rs
  config.rs         ServerConfig, environment and argument parsing (std only)
  state.rs          ServerState lifecycle, drain
  runner.rs         the real-time loop (`run_server`), tick pacing, signal handling
  adapter.rs        HostAdapter trait, StandaloneAdapter, StdioAdapter
  health.rs         the /healthz response served by the WebSocket acceptor
  stats.rs          ServerStats
  command.rs        server_* commands                                                 (feature `plugin`)
```

Cargo features of `exitium_net`: `plugin` (adds `exitium_command` and the plugins, commands), `ws` (native WebSocket via `tungstenite`; default on for non-wasm targets), `unsecure` (the `Unsecure` netcode mode, off by default). Counters go through `NetStats` and `ServerStats`, not through `exitium_profiler`: the roadmap graph gives `net` and `server` no profiler edge, and adding one is a facade-level decision.

### Public API sketch

Names are placeholders where noted. The shapes are binding. No `renet` or `renetcode` type appears in any public signature (ADR-0010, decision 6).

```rust
// ---- exitium_net: marking and configuration ----

/// Marker on an entity the server replicates. Reflected unit struct. Added by the server's game code.
#[derive(Component, Reflect, Clone, Copy, Default)]
#[reflect(Component, Default, type_name = "exitium_net::Replicated")]
pub struct Replicated;

/// Server-assigned identity of a replicated entity. Never reused in a session. Reflected, replicated.
#[derive(Component, Reflect, Clone, Copy, PartialEq, Eq, Hash)]
#[reflect(Component, type_name = "exitium_net::NetId")]
pub struct NetId(pub u32);

/// Which client controls this entity. 0 is "no owner". Replicated.
#[derive(Component, Reflect, Clone, Copy, Default, PartialEq, Eq)]
#[reflect(Component, Default, type_name = "exitium_net::NetOwner")]
pub struct NetOwner(pub u64);

/// Added on the client to the one entity whose `NetOwner` is this client. Not replicated.
#[derive(Component, Reflect, Clone, Copy, Default)]
#[reflect(Component, Default, type_name = "exitium_net::NetLocalPlayer")]
pub struct NetLocalPlayer;

/// The input of a tick, as the owner's entity sees it. Added by the server (and by the client for prediction)
/// before `FixedUpdate`. `T` is the game's registered input type.
#[derive(Component, Clone)] pub struct NetInputOf<T>(pub T);

pub trait AppNetExt {
    /// Replicate the component `T` with the rules read from its reflected attributes, plus these overrides.
    fn replicate<T: Component + Reflectable>(&mut self) -> ReplicateBuilder<'_, T>;
    /// Register the game's input struct. `T: Reflectable + Clone + Default + PartialEq`.
    fn net_input<T: Reflectable + Clone + Default + PartialEq + 'static>(&mut self) -> &mut Self;
    /// Refuse to replicate the type with this stable name (`PlanError::Denied`). The facade uses it for physics body types.
    fn deny_replicate(&mut self, type_name: &str, reason: &str) -> &mut Self;
}
impl<T> ReplicateBuilder<'_, T> {
    pub fn quantise(self, field: &str, min: f64, max: f64, bits: u8) -> Self;   // bits 8 or 16
    pub fn interpolate(self, field: &str, how: Interp) -> Self;                  // Lerp | Angle | Snap
    pub fn skip(self, field: &str) -> Self;
    pub fn owner_only(self) -> Self;
    pub fn predict(self) -> Self;                                                // the owner's copy is predicted
}
pub enum Interp { Lerp, Angle, Snap }

// ---- exitium_net: configuration and status resources (all reflected) ----

pub struct NetConfig {            // resource, `Default`
    pub role: NetRole,            // Off | Client | Server       (default Off)
    pub game_id: String,          // folded into the netcode protocol id
    pub snapshot_divisor: u32,    // 3: one snapshot every 3 ticks (20 Hz at 60 Hz)
    pub interpolation_delay_ms: u32,   // 100
    pub max_extrapolation_ms: u32,     // 100
    pub input_redundancy: u32,    // 3
    pub input_delay_ticks: u32,   // 2 (server jitter buffer target)
    pub prediction: PredictionMode,    // Off | Tolerant | Strict    (default Off)
    pub despawn_on_disconnect: bool,   // true
    pub timeout_s: u32,           // 5
    pub autoconnect: bool,        // false; used by play-in-editor and tests
    pub repeatable: bool,         // false; pins every pool to one thread (tests, Strict prediction)
}
pub enum NetRole { Off, Client, Server }
pub enum PredictionMode { Off, Tolerant, Strict }

// ---- exitium_net: plugins ----
pub struct NetClientPlugin;      // role Client: transport, apply, interpolation, input, prediction
pub struct NetServerPlugin;      // role Server: transport, collect, snapshots, input queues
/// All in `FixedFirst` except `NET_PREDICT` (`FixedUpdate`, client) and `NET_INTERPOLATE` (`PostUpdate`, client).
pub mod sets { pub const NET_RECV; pub const NET_INPUT_COMMIT; pub const NET_PREDICT; pub const NET_COLLECT; pub const NET_SEND; pub const NET_INTERPOLATE; }
pub const NET_PREDICT_SCHEDULE: &str = "exitium_net::predict";   // the label of the schedule the net plugins create

// ---- exitium_net: server-side helpers a game's systems call ----
pub struct NetServer<'w> { /* SystemParam over the net resources */ }
impl NetServer<'_> {
    pub fn assign_owner(&mut self, entity: Entity, client: ClientId);       // inserts NetOwner and wires NetInputOf<T>
    pub fn kick(&mut self, client: ClientId, reason: &str);
    pub fn clients(&self) -> impl Iterator<Item = &ClientInfo>;
}
#[derive(Event, Reflect)] pub struct ClientConnected { pub client: ClientId, pub name: String }
#[derive(Event, Reflect)] pub struct ClientDisconnected { pub client: ClientId, pub reason: DisconnectKind }

// ---- exitium_net: connecting (client) ----
pub enum Credentials { Token(ConnectTokenBytes), #[cfg(feature = "unsecure")] Unsecure { client_id: u64 } }
pub struct ConnectRequest { pub address: String, pub transport: TransportKind /* Udp | WebSocket */, pub credentials: Credentials }
// The token is stored in NetSecrets by game code (the backend plugin does this). A command carries `use_stored_token`, never the bytes.

// ---- exitium_server ----
pub struct ServerPlugin { pub config: ServerConfig, pub adapter: Box<dyn HostAdapter> }
pub fn run_server(app: App) -> AppExit;          // the runner ServerPlugin installs: fixed rate, real clock, drain on signal
pub trait HostAdapter: Send {
    fn on_ready(&mut self, info: &ReadyInfo);                   // sockets are bound
    fn poll(&mut self) -> Vec<HostRequest>;                     // Drain | Shutdown { code }, read between ticks
    fn on_state(&mut self, state: ServerState);
    fn on_metrics(&mut self, stats: &ServerStats);              // every `metrics_interval_s`
}
```

### Transport

Decided in ADR-0010. In short:

- `exitium_net::conn::Connection` owns a `RenetServer` and a `NetcodeServer` (server role) or a `RenetClient` and a `NetcodeClient` (client role), and one or more `DatagramIo` values.
- `trait DatagramIo { fn recv(&mut self, buf: &mut [u8]) -> Option<(Peer, usize)>; fn send(&mut self, peer: Peer, data: &[u8]) -> Result<(), IoError>; fn close(&mut self, peer: Peer); }`. `recv` never blocks: it returns `None` when nothing is waiting. `Peer` is a `SocketAddr`. A UDP peer is its real address. A WebSocket peer is a **synthetic IPv6 address** `fd00:e71::<connection index>`, so a TCP port can never collide with a UDP port in the netcode client table. **The connection index is a monotonic counter (a `u64` kept in the `WsServerIo`) that is never reused in a process**: a netcode client slot outlives its TCP socket until the netcode timeout, so a reused index would let a new socket be matched to the old slot (and inherit its encryption state and sequence numbers). The counter is 64 bits, so it does not wrap in practice, and a test closes and reopens connections and asserts that no index repeats. The server's `NetcodeServer` is told its public addresses (UDP and, for token matching, the same list for WebSocket).
- **One datagram per message.** A UDP datagram and a WebSocket binary message each carry exactly one netcode packet of at most `NETCODE_MAX_PACKET_BYTES` (1400). A longer WebSocket message closes the connection.
- **The driver, once per frame at the fixed point** (see "Threading"): `update(dt)` the netcode and renet state machines, drain every `DatagramIo::recv` into `NetcodeServer::process_packet` (which yields renet payloads, connections and disconnections), then for each client move packets from `get_packets_to_send` through `generate_payload_packet` to `send`.
- **Channels.** Server to client: channel 0 `Unreliable` (delta snapshots), channel 1 `ReliableOrdered` (Welcome, Reject, Kick, full snapshots). Client to server: channel 0 `Unreliable` (`ClientTick`), channel 1 `ReliableOrdered` (Hello, Resync). The renet `available_bytes_per_tick` is 60,000 and the reliable channel's `max_memory_usage_bytes` is 256 KiB (a client that cannot drain 256 KiB of reliable data is disconnected).
- **Web.** A browser client uses `WsWebIo`: a `WebSocket` with `binaryType = "arraybuffer"`, and `onmessage`, `onclose` and `onerror` closures that push into a `Rc<RefCell<VecDeque<Vec<u8>>>>`. `recv` pops it. wasm32 is single-threaded, so no lock is needed. The whole client connection is a **`NonSend` resource** on every target: `web_sys::WebSocket` is `!Send`, so the systems that use it are barrier nodes on the main thread (ecs-scheduler.md, "Non-send resources"). The client dials `wss://host/path`, and the first message it sends is the netcode connection request, produced exactly as for UDP.
- **The server side of WebSocket** is `WsServerIo`: one **I/O thread** named `exitium-net-ws` owns the `TcpListener` and every WebSocket connection (non-blocking sockets, `tungstenite` handshake and framing), sleeps 1 ms when nothing is ready, and talks to the main thread through two `std::sync::mpsc` channels carrying whole datagrams. Limits: 64 connections, a 5 s handshake deadline, a 5 s deadline for the first netcode packet after the handshake, an `Origin` allow list (`ServerConfig.allowed_origins`, empty means any), at most 1400 bytes per message. A plain `GET /healthz` is answered with 200 by a handler the server crate installs (`HttpHandler`, below) and never reaches `tungstenite`.
- **In-process.** `LoopbackIo` joins a client and a server in one process with two queues, for tests and for a game that wants a local-play mode through the same code path.
- **Link conditioning.** `LinkConditions { latency_ms, jitter_ms, loss_pct, duplicate_pct, reorder_pct, seed }` wraps any `DatagramIo` on receive and on send, using the seeded `Pcg32` of ADR-0011, so a conditioned test is repeatable. It is also a reflected resource (`NetConditions`) and a command, so an agent can degrade a link by hand. It is compiled in every build and is a no-op at the default (all zero).

### Connection and handshake

1. **Token.** The matchmaker (SP17) creates a netcode `ConnectToken` for `(protocol_id, client_id, server addresses, expiry, timeout, user_data)` signed with the shared 32-byte private key. `user_data` (256 bytes) carries the player's display name and nothing secret. The token is valid for 30 s by default. The client holds it in `NetSecrets`.
2. **Protocol id.** `protocol_id = fnv1a64("exitium-net/" + NET_PROTOCOL_VERSION + "/" + NetConfig.game_id)`. A client of another game, or of another wire version, is rejected by the netcode layer before any engine code runs.
3. **Netcode connect.** Request, challenge, response, then payload packets, exactly as renetcode. The server holds no per-client state before a valid token (renetcode's own rule), and `max_clients` is enforced there.
4. **Hello (reliable, client to server), within 5 s of connecting.** `{ version: u16, schema_digest: u64, content_digest: u128, name: String }`. The server answers on the reliable channel with `Welcome` or `Reject`, and a client with no `Hello` in 5 s is kicked.
   - `schema_digest` is the FNV-1a 64 hash of: `NET_PROTOCOL_VERSION`, then for every replicated type in stable-name order its name, its deep `SchemaHash` bytes (reflect-model.md, "Schema hash") and its `FieldPlan` summary (the quantisation, skip, owner-only and interpolation choices that change the bytes), then the input type's name and hash. A client built from other types or other plan rules therefore cannot talk to this server, and the rejection says which type differs.
   - `content_digest` is **reserved**. `0` means "unchecked". A later issue fills it from the per-entry content hash of data assets and prefabs (#208, data-assets-prefabs.md "Downstream adjustments"). The server compares it only when both sides are non-zero.
5. **Welcome.** `{ client_id: u64, server_tick: u32, tick_hz: u16, snapshot_divisor: u8, epoch: u8 }`, followed on the same reliable channel by the first **full snapshot**. The client is `Connected` once `Welcome` arrives and `Synced` once it has applied the full snapshot.
6. **Reject.** `{ code: RejectReason, detail: String (at most 200 bytes) }` with `RejectReason` in `ProtocolVersion`, `SchemaMismatch`, `ContentMismatch`, `ServerFull`, `Draining`, `Banned`. A `SchemaMismatch` lists up to 16 differing type names. The client's `NetStatus` shows the reason.
7. **Disconnect.** Either side may send `Kick { reason }` on the reliable channel and then drop. A silent peer times out after `timeout_s` (the token's `timeout_seconds` decides for a secure connection). `ClientDisconnected` fires and, if `despawn_on_disconnect`, the entities whose `NetOwner` is that client are despawned.

`Unsecure` mode (feature `unsecure`) replaces step 1 with `Credentials::Unsecure { client_id }`. A server accepts it only when built with the feature **and** `ServerConfig.allow_unsecure` is true. `ServerConfig.allow_unsecure` defaults to `false`, and `ServerPlugin` refuses to start with `allow_unsecure = true` and a bind address that is not loopback or a private range, unless `--i-know-this-is-unsafe` is passed (a documented escape hatch for a LAN party).

### Replication marking

A component is replicated when **either** of these holds, and the plan resolves both once:

1. Its type carries the well-known `custom` key **`replicate = true`**: `#[reflect(Component, custom(replicate = true))]` (reflect-model.md, "Attributes", `custom(key = literal)`; no new attribute and no hash change).
2. Code registered it: `app.replicate::<Transform2d>()`. Engine types such as `Transform2d` (`exitium_app`) cannot carry a net attribute, so this is how a game replicates them.

Per-field and per-type rules come from **well-known `custom` keys**, or from the builder, and the builder wins when both name the same field:

| Key (on) | Builder | Meaning |
|---|---|---|
| `net_skip = true` (field) | `.skip("field")` | The field is not sent. The client keeps its local value (from `Default`). |
| `net_bits = 8 \| 16`, `net_min = f`, `net_max = f` (field of float, or of a struct or array of floats) | `.quantise("field", min, max, bits)` | Floats under the field are stored as an unsigned integer of that width over `[min, max]`. Without `net_min` and `net_max` a leaf `range(min, max)` supplies them. Without either it is a plan error. |
| `net_interp = "lerp" \| "angle" \| "snap"` (field) | `.interpolate("field", how)` | The field is interpolated on the client. `angle` is shortest-arc radians. A component with at least one interpolated field is an **interpolated component**. |
| `net_owner_only = true` (type) | `.owner_only()` | Sent only to the client named in the entity's `NetOwner`. |
| `net_predict = true` (type) | `.predict()` | The owner's copy is predicted (see "Prediction"). |

A field is addressed by its reflect path (`"translation"`, `"stats.health"`). A path to a struct or array applies to every leaf below it.

`Transform2d` in the reference setup, as a game writes it once:

```rust
app.replicate::<Transform2d>()
    .quantise("translation", -4096.0, 4096.0, 16)   // 0.125 world units of resolution
    .quantise("rotation", -PI as f64, PI as f64, 16)
    .skip("scale")
    .interpolate("translation", Interp::Lerp)
    .interpolate("rotation", Interp::Angle)
    .predict();
```

**The plan** (`ReplicationPlan`, built once, a reflected read-only resource) lists the replicated types in stable-name order, each with its type index (`u8`, at most 64 types in v1), its flattened leaf list (kind, offset path, quantisation, interpolation) and its flags. It is built on the first boundary hook of the first frame, after every plugin has registered its types, and rebuilt if the `TypeRegistry` count changes (never while connected: the change is refused with a `NetWarning`). **Building validates, and a failure refuses to start the role** (the plugin logs every `PlanError`, sets `NetStatus.state = Failed`):

| Rule | Error |
|---|---|
| The type is a registered component with `ReflectComponent`, `ReflectDefault` (the client builds a component from `Default` then applies the wire values), and change tracking on (not `untracked`) | `NotAComponent`, `NoDefault`, `Untracked` |
| Allowed leaf kinds: `bool`, integers, `f32`, `f64`, `char`, `String` (at most 256 bytes), `Guid`, `Num`, enums, `Option<T>`, fixed arrays, `Vec<T>` (at most 1024 items), tuples, structs, and a transparent wrapper of those | `UnsupportedKind { path, kind, hint }` for maps, trait objects, handles |
| An `Entity` appears only as `Option<Entity>` (sent as the `NetId` of the target, `None` when the target is not replicated) | `BareEntity { path }` |
| A quantised field is a float or an aggregate of floats, with `min < max` and finite bounds | `BadQuantisation` |
| At most 64 types and at most 1024 encoded bytes per component | `TooManyTypes`, checked again at run time for `Vec` growth |
| The type is not named in `AppNetExt::deny_replicate` (the facade denies the physics body types, so a client never gets a live body for a mirrored entity) | `Denied { type, reason }` |
| A `net_epsilon` is at least one quantisation step on a quantised leaf | `BadEpsilon { path }` |

Hierarchy components (`Parent`, `Children`) are rejected by name with a hint, because a raw overwrite of `Parent` is unsupported (app-platform.md).

### Wire codec

The codec is **positional**: both sides hold the same plan (the `schema_digest` proves it), so a component's bytes are its leaves in plan order with no names and no tags. It follows the byte rules of the binary format body (serial-binary-format.md, "Body"), because the choices are the same ones: fixed-width little-endian leaves, canonical varints for counts and ids, one encoding per value. It does **not** wrap packets in that format's container: the 64-byte header, the schema section and the string table are file features that would cost more than a whole snapshot (budget below). `exitium_net` uses `exitium_serial`'s `varint` module (the one public building block it needs) and nothing else of it.

| Leaf | Encoding |
|---|---|
| `bool` | 1 byte, 0 or 1 (other values are `WireError::BadBool`) |
| `i8..i128`, `u8..u128` | fixed width, little-endian |
| `f32`, `f64` | IEEE bits, little-endian. A non-finite value is rejected on decode (`WireError::NonFinite`) |
| quantised float | `round((clamp(v, min, max) - min) / (max - min) * (2^bits - 1))` as `u8` or `u16`. Decode: `min + q / (2^bits - 1) * (max - min)`. A NaN is sent as `min` and counted (`NetStats.nan_quantised`) |
| `char` | `u32`, a valid scalar value |
| `String` | varint length (at most 256), then UTF-8 |
| `Guid` | 16 bytes |
| `Num` | `f64` bits (never NaN, never `-0.0`; decode goes through `Num::from_f64`) |
| enum | varint variant index, then that variant's fields |
| `Option<T>` | 1 byte tag, then `T` when 1 |
| `Option<Entity>` | varint `NetId`, 0 for `None` |
| array, tuple, struct | the elements or fields in plan order |
| `Vec<T>` | varint length (at most 1024), then the elements |

**Decoding never panics and never trusts a length.** Every varint and length is checked against the remaining bytes and the limits before it allocates, a decode of a whole snapshot is a read-only pass that fills a small descriptor list, and only a fully valid snapshot is applied (see "Client apply"). A test truncates and corrupts every message kind, and feeds seeded random bytes (the std xorshift pattern of the other specs, or `Pcg32` once CR1 has landed), to prove no panic and no allocation beyond the limits.

Encoding a component writes into a reused `Vec<u8>`. Decoding writes **into the live component** by field index (`Struct::field_mut`, `set_value` on Value leaves), with no allocation for fixed-size components. A component that does not exist yet is built from `ReflectDefault`, written, then inserted with `ReflectComponent::insert`.

### Server tick: collecting what changed

The server runs one **collect** step per fixed tick, as an exclusive system in **`FixedFirst`** (`NET_COLLECT`), at the start of the **next** tick. It therefore sees the final state of the tick that just ended: every `FixedUpdate` system, and every `FixedLast` writer, including physics `sync_in`, `step` and `write_back` (app-platform.md puts those in `FixedLast`). The order comes from the schedules, not from system order: ten separate schedules give a total order for free, and each ends in a sync point (app-platform.md, "Why a schedule per phase"). This replaces an earlier idea of collecting inside `FixedLast`, where the only ordering against physics would have been plugin registration order, and where `exitium_net` cannot name a physics set (C1 forbids the edge, normal or dev).

The snapshot of tick `t` is the state **after** tick `t` was simulated, and it is collected and sent at the start of tick `t + 1`, so the first collect (before any tick ran) is a no-op. The cost is that a snapshot leaves up to one tick period (16.7 ms at 60 Hz) later than if it were collected at the end of `FixedLast`, which the 100 ms interpolation delay absorbs. A `FixedFirst` writer that runs before `NET_COLLECT` (physics `reconcile`, a game system) makes its change visible one tick early, which is harmless: the guarantee is that nothing from tick `t` is missed. Within `FixedFirst` the plugin orders `NET_COLLECT` `before_set` of `NET_RECV` and `NET_INPUT_COMMIT` (a within-schedule order the ECS does provide), so the commit of tick `t + 1` inputs cannot appear in snapshot `t`.

The test for this lives in two places. In `exitium_net`, a stand-in writer in `FixedLast` that changes `Transform2d` every tick must appear in the snapshot of **that** tick (a one-tick lag fails it), with a writer in `FixedUpdate` as well. In the facade (FN2, which may depend on physics in its tests), a physics-driven `Transform2d` replicates with no lag.

What it does, in this order:

1. **Assign ids.** Every entity that has `Replicated` and no `NetId` gets the next `NetId` (a `u32` counter that starts at **1**, because 0 is reserved for "no entity", and never wraps in a session; at 2^32 - 1 the server refuses new replicated spawns and logs it). The table `NetIdTable` maps both ways.
2. **Find changed components.** For each replicated type, one `query_dynamic` over entities with `Replicated`, using `DynSince::changed(cursor)` with the type's own `ChangeCursor` (ecs-storage-queries.md, "Dynamic queries"). A component added this tick counts as changed. The cursor is advanced after the scan, so a component is reported once per change.
3. **Find despawns and removals.** The ECS does not report removal to a query. The table keeps, per `NetId`, the entity and a `u64` **presence mask** of which replicated types it had at the last collect. Each tick the collector checks every table entry: `world.contains_entity` for despawns, then `ReflectComponent::contains` for each type to recompute the mask. A bit that went from 1 to 0 is a removal. This is O(replicated entities x types) per tick, and it is a budgeted cost (see "Performance"). Open question 1 asks the ECS for a removal log that would replace the scan.
4. **Write the tick log.** A `TickLog { tick, spawned: Vec<NetId>, changed: Vec<(NetId, u8)>, removed: Vec<(NetId, u8)>, despawned: Vec<NetId> }` goes into a ring of 128 ticks (about 2.1 s at 60 Hz). The ring is reused, so a quiet tick allocates nothing.
5. **Encode once, if this is a snapshot tick.** On every `snapshot_divisor`-th tick (default 3), every `(NetId, type)` that appears in the log window any client needs is encoded **once** into the tick's byte arena (a reused `Vec<u8>`, with an index `HashMap<(NetId, u8), Range<u32>>` that is a flat sorted `Vec` rebuilt per tick). The window a client needs runs from its acknowledged baseline tick to this tick.

The collector never touches a component a client may not see: the owner-only filter is applied while assembling, not while encoding.

### Snapshots

A **snapshot** is the server's state for tick `t`, relative to a baseline the client has confirmed. It travels as one or more **parts** on the unreliable channel, each small enough for one netcode packet.

```
Part:  kind u8 (=1) | epoch u8 | tick u32 | baseline u32 | ack_input u32 | input_margin i8 | part u8 | parts u8
       despawn_count varint, then that many NetId gaps
       record_count varint, then records
Record: NetId gap varint | present u64-as-varint (bit i = type i exists after this tick) | changed u64-as-varint (bit i = bytes follow)
        then, for each set bit of `changed` in type order, the component bytes (see "Wire codec")
```

The header is 17 bytes, plus the two counts. **NetIds are delta-coded**: the assembler sorts despawns and records by `NetId`. **The chain restarts in every part, separately for the despawn list and the record list**: the base is 0 at the start of each list in each part, so the first gap in a list is the id itself and every later gap is `id - previous id`, and a part decodes on its own whether or not any other part arrived (a lost part costs one packet, as in "Parts"). **`NetId` 0 is reserved** (0 is `None` for `Option<Entity>` in the wire codec) and the id counter starts at 1, so every gap is at least 1: a zero gap, or a running id past `u32::MAX`, is a decode error. The restart costs about one extra byte per list per part, which is inside the bandwidth margin. Ids are dense, so with 100 changed entities among 1,000 the typical gap is under 128 and costs one byte. `present` and `changed` are one byte while the plan has at most 7 types, and two bytes up to 14. A `Transform2d` record under the reference marking is therefore 1 + 1 + 1 + 6 = **9 bytes** (gap, present, changed, quantised translation and rotation).

- **Baseline and ack.** Each client has an `acked_tick`: the newest snapshot tick whose parts it has all received, reported in every `ClientTick`. The delta for tick `t` holds **everything that changed in the ticks after `acked_tick`**, with the **current** value at `t`. It is idempotent: a client that missed any number of snapshots still ends up consistent, because the next delta restates every change since its last confirmed one. This is why snapshots can ride an unreliable channel.
- **A spawn** is an entity whose `NetId` the client has not seen. Its record has `changed` equal to `present`, because a new entity's components all count as changed. An entity spawned and despawned inside the window is omitted. A **despawn** of an entity the client never saw is harmless (ignored).
- **Parts.** The assembler fills a part until it reaches `PART_BYTES` (1100), then starts the next, so every part fits one packet and a lost part costs one packet, not the whole snapshot. Records never span parts. Despawn ids go into the first parts. A message of at most 64 parts is allowed (`MAX_PARTS`). A `Vec` or `String` longer than a part is a plan error (the plan checks the encoded maximum against `PART_BYTES - header`).
- **When the baseline is unusable.** If a client's effective baseline is older than the oldest tick in the 128-tick ring (a client that stalled more than about 2 s), the server sends a **full snapshot** on the reliable channel instead: every replicated entity with every component, `epoch` incremented, `baseline = 0`. The client applies it as a replacement: entities not in it are despawned. The first snapshot after `Welcome` is always full.
- **Resync is a state, not an event.** Sending the full snapshot puts the client in `resync_pending { full_tick, epoch }` on the server. Until a `ClientTick` arrives with `ack_epoch == epoch` and `ack_snapshot >= full_tick`, the client's **effective baseline is `full_tick`**, not its old `acked_tick`. So in the round trip before the ack comes back, the next snapshot ticks send ordinary deltas with `baseline = full_tick` and the new epoch (never another full snapshot and never another epoch bump). This is safe because the reliable channel is ordered and certain to deliver: a delta that overtakes the full snapshot has the new epoch, is dropped by the client as "epoch not yet current" (it has not applied the full snapshot), and is covered by the next delta. **The pending state is bounded by the ring.** `full_tick` must never fall out of the 128-tick ring while the client is pending, or the ring rule above would send a second full snapshot. So the ack deadline is in ticks, not seconds: `RESYNC_ACK_TICKS = 96` (1.6 s at 60 Hz, 32 ticks inside the ring). If no matching ack has arrived 96 ticks after `full_tick`, the connection is closed with `Kick { ReliableStall }` rather than sending a second full snapshot, which also keeps the 256 KiB reliable-channel cap from being reached by repeated fulls. A pending client is therefore never subject to the ring rule, because it is kicked before the rule could fire. (`timeout_s`, 5 s, is the separate limit for a silent peer, and the resync deadline is the shorter one.) A client in `resync_pending` that goes quiet again simply runs into that deadline. A client that needs more than 1.6 s to receive one full snapshot (a world of hundreds of KB on a slow link) is out of scope for v1, and the kick reason says why.
- **Epoch.** A delta carries the epoch of its client's last full snapshot. A client drops a delta of another epoch, so a delta that was in flight when a resync began cannot be applied to the new state. The client acks full snapshots through `ClientTick` like any other, once the reliable message has been delivered, and the server accepts an ack only when `ack_epoch` equals the client's current epoch.
- **Owner-only.** While assembling for client `c`, a component whose type is `owner_only` is skipped unless the entity's `NetOwner` equals `c`. If the owner changes, the record carries the whole component for the new owner (the presence bit handles the old owner: the component is "removed" from its view).
- **`ack_input`** is the latest input tick of this client that the server applied, so the client can prune its history and reconcile (see "Prediction"). **`input_margin`** is how many ticks of this client's input the server holds ahead of the one it just used (negative: it ran dry), so the client can steer its send lead (see "Input commands").
- **Cadence.** `snapshot_divisor` is a server setting, copied to clients in `Welcome`. A snapshot tick **always sends at least one part** to every synced client, even when nothing changed (a 19-byte header and two zero counts): it carries the acks, `ack_input` and `input_margin`, and it is the stream's clock for interpolation (see "Interpolation"). The server may send the **same tick** to every client in the same frame, so the arena is shared. Parts for different clients differ only in the header and the baseline-specific selection of records.
- **Bandwidth.** A client's send rate is bounded by the records it needs, not by a rate limiter, in v1. The server tracks bytes per client per second in `ClientInfo` and exposes it. A world that needs more than 64 parts per snapshot trips `NetWarning::SnapshotTooLarge`, truncates the records of the highest `NetId`s and marks the snapshot incomplete (the client does not ack an incomplete one, so it keeps being retried). Open question 3 covers priority and interest management.

### Client apply

The client keeps `EntityMap { net_to_entity, entity_to_net }`, and a `NetApplyState { epoch, last_part_tick, newest_tick, pending_parts }`.

1. **Receive.** `NET_RECV` (in `FixedFirst`) drains the transport and the renet channels.
2. **Validate.** A part is decoded read-only. A decode error, a wrong epoch, a tick older than the part of the same entity already applied (`part tick < newest_tick`), or a baseline newer than the client's own latest ack, drops the part and counts it (`NetStats.dropped_parts`). The client never panics on a bad part.
3. **Apply the part.** Despawn ids despawn the mapped entities (via the command-free `World::despawn`, since this is engine-internal replication state and not an edit; see below). A record for an unknown `NetId` spawns an entity with `Replicated` and `NetId`, adds the components by `ReflectComponent::insert`, and a record for a known one writes into the live components (`set_value` per field, no allocation) and removes components whose present bit went to 0. `NetOwner` is a component like any other, and when it equals this client's id the entity gets `NetLocalPlayer`.
4. **Record, don't render.** For an interpolated component, the decoded values go into the entity's `SnapshotBuffer` keyed by `tick`, and the live component is **not** written by apply; interpolation writes it (below). For a predicted component of the local player, reconciliation decides (below). Everything else is written directly.
5. **Ack.** When every part of tick `t` has arrived (`pending_parts` is a bitset of at most 64), `acked_tick = t` (never decreasing) and the next `ClientTick` carries it.

**Mutation rule.** The design rule says all mutation goes through the command bus, because the bus is how an edit gets undo and a journal. Replication apply is not an edit by a user, an agent or Lua: the client world is a **mirror of the server**, and the write is engine-internal state sync, like the physics `write_back` and transform propagation, which also write components directly. Apply writes the world directly, under these constraints: it runs only in `NET_RECV`, it only touches entities that carry `Replicated`, it is **not** undoable and does not enter the editor's undo stack, and the editor, MCP and Lua can read a replicated entity but their commands cannot write a replicated component on a client (the **edit guard** below; the server world, where the server is the author, registers no guard and allows the same commands). Open question 4 records this deviation for the reviewer.

**The edit guard needs one small addition to `exitium_command`, which does not exist today.** editor-mcp-mvp.md has no veto hook on the bus, and its closed error-code list has no "denied". This spec therefore adds an issue in `exitium_command` (CG1) and uses only the existing code `validation_failed`:

```rust
// exitium_command (CG1). A guard is consulted before the built-in edit commands change anything.
pub enum EditTarget { Component { entity: Entity, component: TypeId }, Entity { entity: Entity } }
pub type EditGuard = fn(&World, &EditTarget) -> Result<(), String>;
pub fn register_edit_guard(world: &mut World, guard: EditGuard);   // several guards are allowed; any `Err` refuses
```

`SetField`, `InsertComponent` and `RemoveComponent` (CB4) call the guards with `EditTarget::Component`, and `DespawnEntity` and `Reparent` (CB5) with `EditTarget::Entity`, **before** they mutate, so a refusal leaves the world unchanged (the bus's validate-first rule). A refusal is `CommandError` with code **`validation_failed`** and the guard's string, so no new error code and no change to `ErrorCode::ALL`. The net client plugin registers a guard that refuses a `Component` target when the entity has `Replicated` and the component type is in the `ReplicationPlan` (and any target `Entity` that has `Replicated`) with the message "replicated state is owned by the server". Components that are not replicated (a local-only visual, a UI marker on the entity) stay editable. Undo and redo of an edit made before the entity became replicated are not guarded (the guard sits on `apply`). CG1 also needs a short amendment to editor-mcp-mvp.md ("The bus"), which the architect files as a docs issue that CG1 is `Blocked by` (Downstream adjustment 8).

### Interpolation

Remote entities (and the local one when `prediction = Off`) are shown **100 ms in the past** (`interpolation_delay_ms`), blending between the two snapshots that surround that moment.

- A `SnapshotBuffer` per interpolated component of an entity holds up to 8 `(tick, value)` entries as a ring of the **interpolated leaves only** (the fields with `net_interp`), `f32` or `f64` each. Fields of the same component that are not interpolated (`snap` or untagged) are written directly on apply, as the newest value.
- **Render time.** The client keeps `server_time = newest_snapshot_tick + elapsed_since_that_arrival`, smoothed (a one-pole filter on the offset, time constant 1 s, so a jittery arrival does not make the picture stutter). `render_tick = server_time - interpolation_delay`.
- **System.** `NET_INTERPOLATE` runs in `PostUpdate` (the rendered rate, not the fixed one) before the render extraction. For each entity it finds the buffer entries `a <= render_tick < b` and writes `lerp(a, b, f)` into the live component's leaves (`Lerp`), or the shortest-arc blend (`Angle`), or the older value (`Snap`).
- **Unchanged components and the hold entry.** A delta carries only what changed, so an idle entity has no entry for the ticks in which it did not move. Two rules keep it correct. The client tracks `newest_complete_tick` (the newest snapshot tick whose parts have **all** arrived) and `prev_complete_tick` (the one before it). (1) **A buffer's value is its last entry's value for every tick up to `newest_complete_tick`**, not only up to that entry: an entity that stopped is shown where it stopped, with no extrapolation. (2) **When a real entry `(tb, b)` is pushed to a buffer whose last entry is `(ta, a)`, and `prev_complete_tick` as of the snapshot that carried `tb` is greater than `ta`, the client first pushes the hold entry `(prev_complete_tick, a)`.** The blend into `b` then spans one snapshot interval, so an entity that was idle for a second and then moves stays still, then moves, and does not glide across the idle gap. The cost is one extra entry per move start, only for entities that actually changed, so it is O(changed) per snapshot and not O(entities).
- **Extrapolation, and `stalled`, are properties of the stream, not of an entity.** If `render_tick` is past `newest_complete_tick` (the stream ran dry: loss, a long stall), a buffer whose last entry is at `newest_complete_tick` (it was moving up to now) continues linearly from its last two entries for at most `max_extrapolation_ms` (100, `Lerp` only), then holds; every other buffer holds its value. `NetStatus.stalled` is set when `render_tick` is more than `max_extrapolation_ms` past `newest_complete_tick`, and cleared by the next complete snapshot. A healthy link with entities at rest never sets it, because `newest_complete_tick` advances on every snapshot tick whether or not the entity moved (the server sends a snapshot every `snapshot_divisor` ticks even when the delta is empty: a part with zero records and a header, which is what makes the stream's own clock).
- **A new entity** appears at its first snapshot value (no blend from nothing). A component added mid-life starts a new buffer.
- **Teleports.** A field flagged `snap` for one tick pair, or a position change larger than `net_teleport` (a per-component custom key, default off) skips the blend. The server game code requests it by changing `Transform2d` and also setting the marker `NetTeleport` for that tick (a reflected component, removed after collect).

The interpolation delay must cover the snapshot interval plus jitter. At 20 Hz snapshots (50 ms apart), 100 ms means two snapshots are always available and one can be lost without a visible hitch. The delay is a setting because a LAN game wants less.

### Input commands

The client sends **inputs, never state**. The game declares one reflected input struct `T` with `app.net_input::<T>()` (for example `PlayerInput { move_x: i8, move_y: i8, buttons: u8 }`). The struct is small and plain (the plan rules above apply to it, with no `Entity` fields), and it must be `PartialEq` so the sender can delta-encode.

**Client.**

- The game's input mapping writes the current input into the resource `NetInput<T>` (`current: T`) any time before `FixedFirst`.
- `NET_INPUT_COMMIT` (`FixedFirst`, after `NET_RECV`) runs once per fixed tick: it stamps `input_tick = server_tick_estimate + lead` where `lead` is the half RTT in ticks plus `input_delay_ticks`, copies `current` into the local history ring (128 entries), and inserts `NetInputOf<T>(current)` on the local player entity so that predicted systems read it.
- `NET_SEND` sends `ClientTick { ack_snapshot: u32, ack_epoch: u8, first_input_tick: u32, count: u8, inputs }` on the unreliable channel **every fixed tick**. `inputs` holds the newest input and the previous `input_redundancy` (default 3): one `u8` "same as the one before" flag per input after the first, then the encoded struct otherwise. A lost `ClientTick` is covered by the next 3. For a 3-byte input struct with the input unchanged, a `ClientTick` payload is 1 (kind) + 4 (`ack_snapshot`) + 1 (`ack_epoch`) + 4 (`first_input_tick`) + 1 (`count`) + 3 (the newest input) + 3 (one "same" flag for each of 3 redundant inputs) = **17 bytes**, plus about 50 bytes of netcode and renet overhead.
- **Lead steering.** From `input_margin` in the snapshot header: below 1, the client raises `lead` by 1 tick; above 4, it lowers it by 1, at most once per second.

**Server.**

- A per-client `InputQueue<T>` ring (32 entries) stores `(tick, T)`. A `ClientTick` older than the newest applied tick, or more than 16 ticks ahead of the server tick, is dropped and counted.
- `NET_INPUT_COMMIT` on the server runs in `FixedFirst` and, for each client with an owned entity, takes the entry for the current tick, inserts `NetInputOf<T>` on the entity whose `NetOwner` is that client, and records `ack_input = tick`.
- **A missing input** repeats the last one (`NetStats.missed_inputs`); after 10 consecutive misses the input falls back to `T::default()` (the character stops), so a stalled client cannot run forever.
- Because the queue holds inputs ahead of time, it acts as a **jitter buffer**: network jitter below `input_delay_ticks` is invisible to the simulation.
- The server never trusts the struct: it is decoded under the plan rules (bounds, finite floats), and a game's system clamps what it reads (the engine cannot know that `move_x` must be in -1 to 1). A game test for that is part of `examples/netplay`.

The input type is **replicated nowhere**. It exists only on the way from a client to its own entity.

### Prediction

Prediction hides latency for **one entity per client**, the `NetLocalPlayer`. It is **reconciliation by resimulation**, not lockstep and not peer rollback.

**What is predicted.** The components of the local player entity whose type is marked `predict()` (typically `Transform2d` and a velocity). All other state of that entity, and of every other entity, is applied from snapshots as in "Client apply" and interpolated.

**The shared movement code.** A game registers the systems that move a player once, with `app.add_predicted_systems((move_player, apply_gravity))`. The net plugin adds them to **`FixedUpdate` on the server** and **`NetPredict` on a client** (a schedule the net client plugin creates, `SingleThreaded`, run by an exclusive system in `FixedUpdate`, `NET_PREDICT`). When the role is `Off` (single-player), they go into `FixedUpdate`. The contract for a predicted system:

- It reads and writes only the predicted components of the entity that has `NetInputOf<T>`, plus read-only data that is the same on both sides (a tile map, a config resource).
- It is a function of its inputs and the fixed `dt` alone: no wall clock, no OS entropy, no `Update`-rate state, and its RNG is a `Pcg32` held in a replicated, predicted component (`NetRng`, two `u64`).
- It does not spawn or despawn.

**Each fixed tick on the client.** After `NET_INPUT_COMMIT` wrote the input, `NET_PREDICT` runs `NetPredict` once for the local player, then stores the predicted components, encoded with the wire codec, into `PredictHistory` (128 entries keyed by `input_tick`, a few dozen bytes each).

**On a snapshot with a predicted component.** The snapshot's `ack_input = k` says "this state includes the server's tick of your input `k`". Reconciliation:

1. Look up the history entry for `k`. If it is older than the ring, snap to the server value and clear the history.
2. Compare the server's value with the entry, per leaf, with an **epsilon**: for a quantised leaf, **one full quantisation step** (the two integer codes differ by at most 1), `1e-3` for an unquantised float, exact for the rest (`net_epsilon`, a per-field custom key, overrides, and is never allowed below one step for a quantised leaf: the plan rejects it). Half a step would be too tight: the history holds the **quantised** value, so two almost identical floats on either side of a rounding boundary land one whole step apart, and the server's own quantisation of its value adds up to half a step to the same comparison. With a half-step epsilon those honest rounding differences would trigger resimulations, and after each correction the live value is the quantised server value, so the quantisation error would feed spurious corrections for as long as the player moves. The history stores the integer codes and the comparison is done on the codes, so no float rounding enters it. Within epsilon: do nothing (this is the normal case).
3. Outside it: write the server value into the live components, then **resimulate**: for every input tick after `k` up to the current one, in order, re-insert that tick's `NetInputOf<T>` from the history and run `NetPredict` once. The history entries from `k` on are replaced by the new results. The cost is (ticks between `k` and now) runs of `NetPredict`, normally RTT / 16.7 ms, so about 4 at 60 ms.
4. The visual jump is the difference between the position before and after. In `Tolerant` mode it is **smoothed**: the plugin adds an offset component `NetCorrection { offset: Vec2 }` that decays to zero over 100 ms and is added to the rendered `Transform2d` in `PostUpdate`, so a correction under `net_snap_distance` (default 2.0 world units) is a slide. A larger error is a snap (the offset is not applied). In `Strict` mode there is no smoothing, and a mismatch beyond epsilon is counted as an error (`NetStats.mispredictions`), which the netplay example's test asserts to be zero over a loss-free conditioned link.
5. `NetStats` counts mispredictions and the resimulation tick total, so a bad predicted system shows up as a number.

**What can go wrong, and the answer.**

- *Another entity pushes the player* (a collision the client does not simulate): the server's value differs, reconciliation corrects it. That is a visible correction and expected; the game may choose to predict that interaction later.
- *The client and server disagree for floats* (different platforms, `f32` order of operations): a drift smaller than epsilon never triggers a resimulation. A larger one is corrected within a snapshot interval. This is why we do not need determinism (INTERVIEW decision 10).
- *Physics.* The predicted systems are the character's own logic. Running a full physics world on the client for the player is not supported in v1 (a client has no body for a mirrored entity, see "Executors and repeatable runs", and a resimulation that rewinds a rigid-body solver is not designed). A game that wants physics-driven players keeps `prediction = Off` for them, and pays the latency.

### Executors and repeatable runs

This answers "which executor, and where is the pool pinned" for both roles. The schedule kinds are the ones of ecs-scheduler.md and app-platform.md, and `exitium_net` changes none of them.

| Schedule | Executor | Client | Server | Notes |
|---|---|---|---|---|
| `FixedFirst`, `FixedUpdate`, `FixedLast` | `SingleThreaded` | yes | yes | Net systems live in `FixedFirst` only: server order `NET_COLLECT`, `NET_SEND`, `NET_RECV`, `NET_INPUT_COMMIT`; client order `NET_RECV`, `NET_INPUT_COMMIT`, `NET_SEND`. `NET_PREDICT` (client) is in `FixedUpdate`. Nothing of net runs in `FixedLast`, so physics writes are always complete before collect. The simulation is the same order on every run. |
| `NetPredict` (created by `NetClientPlugin`) | `SingleThreaded`, set explicitly | yes | no (the server runs the same systems in `FixedUpdate`) | Nested inside `FixedUpdate` by the exclusive `NET_PREDICT` system, through `run_schedule`, which allows a nested run of another label. |
| `Update`, `PostUpdate` | `Parallel` | yes | yes | Game logic and rendering. `NET_INTERPOLATE` is here. It writes disjoint entities, so its result does not depend on the order. |
| Boundary hooks | not a schedule | yes | yes | Frame-start hooks run outside schedules. The plan build and the command drain use them. |

`NET_RECV`, `NET_SEND`, `NET_COLLECT`, `NET_INPUT_COMMIT` and `NET_PREDICT` are **exclusive systems**: they own `NonSend` or large resources and are barrier nodes, so nothing runs beside them.

**`set_task_pool` is pinned wherever a repeatable result is required.** A `Schedule::set_task_pool` call pins only the segments of the **parallel** executor. It does **not** pin a nested `par_iter_mut` or `par_for_each` inside a system body of a `SingleThreaded` schedule, because that call goes to the app's default pool (ecs-scheduler.md, "Executors"; app-platform.md, "Executors and the thread pool"). So pinning has two parts and the plugin does both:

1. **Schedules.** When `NetConfig.repeatable` is true, or `prediction` is `Strict`, `NetServerPlugin` and `NetClientPlugin` call `set_task_pool` with a one-thread pool on `NetPredict`, every `Fixed*` schedule, `Update` and `PostUpdate`, so the `Parallel` ones run as `SingleThreaded`.
2. **The default pool.** The facade glue (FN1) installs `ThreadingPlugin { budget: Some(ThreadBudget::single()) }` in the same case (the same effect as `EXITIUM_THREADS=1`), so a nested parallel call runs inline in a fixed order.

Repeatable mode is **required** for: the prediction conformance tests (client and server in one process over `LoopbackIo`, compared tick by tick), the replay tests of the seeded link conditioner, `Strict` prediction, and the benchmarks that name a baseline. It is **not** required in production `Tolerant` mode: the contract for a predicted system (one entity, no shared writes, a function of its inputs) makes the result independent of thread order, and a drift smaller than the epsilon is corrected anyway. A game that breaks the contract sees the `mispredictions` counter rise.

A repeatable run still depends on `f32` hardware behaviour, so it is repeatable **on one machine and one build**, which is what a test needs. Cross-platform float equality is not promised and not required.

**Physics and the net roles.** `exitium_net` has no edge to `exitium_physics` (C1), so the rules below are enforced by the facade, which depends on both (FN1 and FN2), through names and reflection, not through physics types in net. They use only what physics-2d.md defines: `interpolate` is a **per-body** field, `RigidBody.interpolate` (default `true`), and `write_back` writes `Transform2d` only for a body whose `interpolate` is `false`. `SimulationMode` is one global app mode, so it is **not** used to freeze part of the world.

- **Server.** A body with `interpolate = true` gets its `Transform2d` from the `PostUpdate` interpolation, a blend of two poses that the server neither wants nor needs, so a replicated `Transform2d` would be a render-style blend, one tick behind. The facade adds a system on the server role (FN2), `server_exact_poses`, in `FixedFirst`: for every `RigidBody` that was added or changed (`Added` or `Changed` in the ECS sense, so O(changed), not O(bodies)) with `interpolate = true`, it sets the field to `false`, and counts it in `ServerPoseStats.bodies_fixed` (a small reflected resource owned by the facade). A body spawned in `FixedUpdate` may take one tick through the interpolation path before the system sees it, which is harmless: its `Transform2d` was just spawned with the right pose. A game that wants `interpolate = true` on the server has no use for it, and the system's doc says why.
- **Client.** A mirrored entity never has a live `RigidBody` on a client, because apply creates an entity with the replicated components only. So physics has nothing to write back over mirrored values. The plan keeps it that way: `AppNetExt::deny_replicate(type_name, reason)` makes the plan refuse a type with `PlanError::Denied { type, reason }`, and FN1 registers the physics body types (`RigidBody`, `Collider`, and the other types that make a body) with the reason "bodies are simulated by the server only; replicate `Transform2d` and `Velocity` instead". `Velocity` is plain data on a client and may be replicated and predicted.
- **The server must not use a render, window or audio plugin.** FN2 checks this at startup (the facade knows which plugins are in the app) and fails with a message that names the plugin.

### Threading model

| Thread | Exists on | Owns | Talks to the main thread by |
|---|---|---|---|
| Main thread | every build | the `World`, every schedule, the UDP socket (non-blocking, read in `NET_RECV`), the `RenetServer` and `RenetClient` and netcode states, the `NonSend` connection resource | n/a |
| `exitium-net-ws` I/O thread | native server, and a native client or test that uses `WsClientIo` | the `TcpListener` and the WebSocket streams | two `std::sync::mpsc::sync_channel(4096)` of `(Peer, Vec<u8>)`: inbound and outbound. A full inbound channel drops the datagram and counts it (`NetStats.dropped_io`) |
| `ctrlc` signal thread (created by the `ctrlc` crate) | the server process | an `AtomicU32` signal counter | the handler increments the counter and the main loop reads it between ticks. **On the second signal the handler thread calls `std::process::exit(130)` itself**, so a main loop stuck in a stalled tick cannot block the exit |
| `exitium-stdin` reader thread | the server process with `--adapter stdio` only | `std::io::stdin().lock()`; reads one line at a time (blocking, which is why it is a thread: `std` has no non-blocking stdin) | one `std::sync::mpsc::sync_channel(64)` of parsed `HostRequest` values. `StdioAdapter::poll` drains it with `try_recv`, so `poll` never blocks. The read is **bounded**: the thread uses `BufRead::take(257).read_until(b'\n')` into a reused buffer, and when a line exceeds 256 bytes it discards the rest of that line with `fill_buf` and `consume` up to the newline, never holding more than 257 bytes of it (a plain `read_line` would buffer a whole hostile line first). On EOF the thread sends nothing, exits, and `poll` keeps returning empty (a closed stdin is not a shutdown request). **Shutdown:** the thread is detached and is never joined, because a thread blocked in `read` cannot be woken portably; it ends with the process, which is why the server always ends by returning from `main`, not by waiting for it |
| Worker pool | the app | nothing of net | the pool of `exitium_tasks`. The net plugin does **not** use it: encoding and decoding run on the main thread, inside the budget below |
| Browser main thread | wasm client | everything, single-threaded | `web_sys::WebSocket` callbacks push into a `Rc<RefCell<VecDeque<Vec<u8>>>>` |

Rules that make this safe:

- **All `RenetServer`, `NetcodeServer` and `World` access is on the main thread.** The I/O thread sees only whole datagrams as bytes. It never holds a reference to the world, and it holds no lock across a send.
- `Connection` is `!Send` on every target (`NonSend`). A test that needs a client and a server in one process drives both from one thread through `LoopbackIo`.
- The collect and encode work could be parallel per client in a later version (the arena is read-only while parts are assembled). v1 keeps it on the main thread, because the budget below fits and a parallel encoder would have to be bit-for-bit repeatable to be testable. Open question 6.
- There is **no async runtime** in `exitium_net` or `exitium_server`.

### The headless runtime (`exitium_server`)

`exitium_server` is the process shape of a game server. A game's server `main` is three lines: build the `App` with the game's plugins and `ServerPlugin`, then `run_server(app)`. It owns no game logic.

**One process, one world, no durable state.** The match lives in memory. The process reads its configuration at start (arguments and environment, below), writes no file, opens no database and keeps no session between runs. A crash loses the match, and clients reconnect to a new one through the matchmaker. Because nothing is shared between processes, the fleet scales by starting more of them. The matchmaker (SP17) is the only place that knows which server has room.

**`ServerConfig`** (reflected, shown by `server_status`; no secret fields):

| Field | Default | Meaning |
|---|---|---|
| `tick_hz` | 60 | Fixed rate. Must equal the app's fixed-step rate; the plugin sets `TimeConfig` from it |
| `max_clients` | 16 | At most 64 in v1 (the WebSocket limit) |
| `udp_bind` | `0.0.0.0:7777` | `none` disables UDP |
| `ws_bind` | `none` | `0.0.0.0:7778` enables WebSocket and `/healthz` |
| `public_addr_udp`, `public_addr_ws` | bind addresses | What goes into tokens (the matchmaker's side) and is checked against the token's address list |
| `allowed_origins` | empty (any) | WebSocket `Origin` allow list |
| `allow_unsecure` | `false` | See "Connection and handshake" |
| `drain_grace_s` | 10 | After `Drain`, how long clients get before `Kick { ServerShutdown }` |
| `idle_exit_s` | 0 | Exit when no client has been connected for this long (0 never). For one-match-per-process hosting |
| `max_lifetime_s` | 0 | Start a drain after this long (0 never) |
| `metrics_interval_s` | 10 | How often the adapter's `on_metrics` is called |
| `max_catch_up_ticks` | 5 | See the loop below |

Sources, in increasing priority: defaults, environment (`EXITIUM_TICK_HZ`, `EXITIUM_MAX_CLIENTS`, `EXITIUM_UDP_BIND`, `EXITIUM_WS_BIND`, and so on, one per field), then command-line flags with the same names. The 32-byte netcode private key is **not** a `ServerConfig` field. It is read from `EXITIUM_NET_KEY_FILE` (a path to a file holding 64 hex digits) or, for hosts that only offer environment variables, `EXITIUM_NET_KEY` (64 hex digits), into `NetSecrets`. A missing key with `allow_unsecure = false` is a startup error that never prints the value it found.

**The loop** (`run_server`, installed with `App::set_runner`):

```text
state = Starting; bind sockets; adapter.on_ready(); state = Running
next = now
loop:
    for request in adapter.poll():    // Drain | Shutdown, between ticks only
        apply it
    if signal flag set or max_lifetime_s passed: begin drain
    if state == Draining and (no clients or drain_grace_s passed): break
    now = Instant::now()
    behind = (now - next) / tick_dt
    if behind > max_catch_up_ticks: skip ahead, count `tick_overruns`, next = now
    while next <= now and ran < max_catch_up_ticks:
        app.run_frame(tick_dt)        // one fixed tick per call: the clock advances by exactly tick_dt
        next += tick_dt
    sleep until (next - 1 ms), then yield-spin to `next`
state = Stopped; adapter.on_state(); return AppExit (code 0 on a drain, the requested code on Shutdown)
```

- **One tick per frame, a manual clock.** `run_frame(frame_seconds)` takes the time step as an argument (app-platform.md), so the server owns the clock and a slow tick is **not** compensated by a bigger step. It is repaid by running up to `max_catch_up_ticks` ticks back to back, then dropped, so a stalled host cannot trigger a spiral of death.
- **Sleep, then yield.** `std::thread::sleep` has a coarse granularity (about 15 ms on Windows). The loop sleeps until 1 ms before the deadline and yields in a short loop for the rest, which keeps the tick jitter under the budget at a low CPU cost. A target with a finer timer can lower the 1 ms.
- **Updates also run at the tick rate.** `run_frame` runs `Update` and `PostUpdate` once per tick, so server game logic in `Update` sees a 60 Hz frame. There is no render.

**Lifecycle.** `ServerState` is `Starting`, `Running`, `Draining`, `Stopped` (reflected, shown by `server_status`). `Drain` (from a signal, `server_drain`, or a `HostAdapter` request) sets the state, makes new connection attempts get `Reject { Draining }`, sends each client a `Kick { ServerShutdown }` on the reliable channel at the end of `drain_grace_s` (or at once when `server_drain { now = true }`), and exits when no client is left. The `ctrlc` crate installs the handler for SIGINT, SIGTERM (its `termination` feature) and Windows Ctrl-C. The handler **counts** signals in an `AtomicU32`. The first count starts a drain, which the main loop reads between ticks. **On the second signal the handler thread itself calls `std::process::exit(130)`**, without waiting for the main loop, so a loop stuck in a stalled tick still exits (`ctrlc` runs the handler on its own thread, and `process::exit` is safe Rust; it runs no destructors, which is acceptable because the server keeps no durable state).

**`/healthz`.** When `ws_bind` is set, the acceptor answers `GET /healthz` itself, before the WebSocket handshake: `200` with a one-line body `{"state":"running","clients":3,"tick":12345}` while `Running`, and `503` with `{"state":"draining",...}` while `Draining`. A load balancer therefore stops sending new matches to a draining server. With no WebSocket, a host uses the `StdioAdapter` events instead.

### Host adapters

The runtime talks to its host through one narrow trait (`HostAdapter`, in the API sketch). It exists so a game server can run on a hosting product without that product's SDK being linked in.

- **`StandaloneAdapter`** (default): `poll` returns nothing, the rest are no-ops, and the process is stopped by a signal. It is for a systemd service, a container without an agent, local development and the editor's "Run server" button.
- **`StdioAdapter`** (`--adapter stdio`): writes **one JSON object per line to stdout** and reads **one request per line from stdin**. Output events: `{"event":"ready","udp":"…","ws":"…","tick_hz":60}`, `{"event":"state","state":"draining"}`, `{"event":"metrics","clients":3,"tick_ms_p99":2.1,"bytes_out_s":18000}`. Input lines: `drain`, `drain now`, `shutdown <code>`. A sidecar (an Agones SDK wrapper, a Multiplay or GameLift agent) translates between this and the product's API. The writer is a fixed-shape formatter with a small string escape (about 20 lines), and the reader matches exactly the three words above, so there is **no JSON dependency**. A line longer than 256 bytes on stdin is ignored. The stdin side is read by a dedicated **reader thread** (`exitium-stdin`, see "Threading model"), because `std` has no non-blocking stdin; `poll` only drains the channel it feeds. stdout carries only these events, and logging goes to stderr.

Other adapters are **later issues** and live behind the same trait in their own optional crates or features (open question 7). The trait is deliberately synchronous and non-blocking: `poll` is called once per loop iteration and must return at once.

### Hosting notes

The server binary is a normal static-ish Rust executable, with these requirements for a host: a **public UDP port** for native clients; a **TCP port behind a TLS-terminating proxy** (Caddy, nginx or a cloud load balancer) for browser clients, because a page served over `https` can open only `wss://`; the proxy must forward WebSocket upgrades and `/healthz`, and should not buffer. Memory: the 100-ticks-of-history rings and arenas at 16 clients and 2,000 replicated entities stay under 64 MiB (budget). The SDK is not needed to run in a container: a `FROM scratch`-style image with the binary and a CA bundle is enough, since the server makes no outbound TLS call. The docs issue (SV6) writes these notes as `docs/hosting-net-server.md`, and the matchmaker spec (SP17) owns minting tokens.

### Secrets

The net private key and every connect token are **secrets**. The rules:

1. **Held in one place.** `NetSecrets { private_key: Option<[u8; 32]>, connect_token: Option<Vec<u8>> }` is a plain resource. It does **not** derive `Reflect` or `Debug` (a manual `Debug` prints `NetSecrets { .. }`), so the type registry, the inspector, the scene and save serialization, the Lua bindings and the MCP schemas cannot see a field of it.
2. **No reflected type carries a secret.** `ConnectRequest`, `NetConfig`, `ServerConfig`, `NetStatus`, the commands and every event hold no key or token bytes. A command that connects carries `use_stored_token: bool` (the token comes from `NetSecrets`), or, with the `unsecure` feature, a plain `client_id`.
3. **Tools never return a secret or log one.** `net_status` and `server_status` report whether a key or token is present (`has_key`, `has_token`), never the value, and error texts never include the bytes a parse failed on. The log macros of the net crates are used with the lengths, never the bytes.
4. **The token reaches the client by game code.** The backend plugin (SP17) fills `NetSecrets.connect_token` after login. An agent can trigger the connect command, but it cannot read the token and it cannot supply one through a tool.
5. **A canary test enforces all of this.** It sets the key to the pattern `CANARY-<32 distinct bytes>` and the token to another, then runs every `net_*` and `server_*` command and query, dumps every reflected resource, serialises the world to a scene and a save, captures logs, and fails if either pattern (as raw bytes, as hex, as base64) appears in any result, error or log line. The test lives in the SV issue that registers the commands, and a new tool added later is covered because the test walks the registry.
6. **Environment variables hold the key in a server process.** Rust 2024 makes `remove_var` unsafe, and `unsafe` is denied here, so the process cannot clear it. The hosting notes recommend the file form and warn that a child process inherits the environment. The game server spawns none.

## Reflected surface (C4)

Every type below derives `Reflect`, has an explicit `type_name`, and is registered by its plugin's `build`. Inspector, serialization, Lua bindings and MCP schemas come from that, and nothing is hand-written beside it.

| Type | Kind | Crate | Notes |
|---|---|---|---|
| `Replicated`, `NetLocalPlayer`, `NetTeleport` | marker components | net | `Default`; `NetTeleport` is removed after collect |
| `NetId(u32)`, `NetOwner(u64)` | components | net | `NetId` and `NetOwner` are themselves replicated (registered with `replicate`) |
| `NetCorrection { offset: Vec2 }` | component | net | Client only, not replicated |
| `NetRng { state: u64, inc: u64 }` | component | net | The convertible form of `exitium_core::rng::Pcg32` (ADR-0011). Games mark it `replicate` and `predict` |
| `NetConfig`, `NetRole`, `PredictionMode`, `TransportKind` | resource and enums | net | `NetConfig` edits are refused while connected |
| `NetStatus` | resource | net | State (`Off`, `Connecting`, `Connected`, `Synced`, `Failed`, `Disconnected`), `reason: Option<RejectReason>`, rtt, loss, `server_tick_estimate`, `stalled`, `has_token`, `has_key` |
| `NetStats` | resource | net | The counters named in this spec (`dropped_parts`, `dropped_io`, `missed_inputs`, `mispredictions`, `resim_ticks`, `nan_quantised`, `bytes_in`, `bytes_out`) |
| `NetConditions` | resource | net | `LinkConditions` fields, so an agent can degrade a link through `ecs_set_field` |
| `ReplicationPlan` | read-only resource | net | Shown by `net_plan`; the types and leaves, never a value |
| `ClientInfo` | struct (query output) | net | `client`, `name`, `rtt_ms`, `loss_pct`, `bytes_out_s`, `acked_tick`, `owned_entities` |
| `ClientConnected`, `ClientDisconnected`, `NetWarning` | events | net | `DisconnectKind`, `RejectReason`, `NetWarning` are reflected enums |
| `ServerConfig`, `ServerState`, `ServerStats` | resources | server | No secret field. `ServerStats`: tick time p50 and p99, overruns, clients, bytes per second |
| Input and output structs of the nine tools below | command and query types | net, server | Derived by `exitium_command`'s own rules |

**Deliberately not reflected:** `NetSecrets` (a secret), `Connection`, `DatagramIo` implementations and the `renet` and `renetcode` state (not data), `NetInput<T>` and `NetInputOf<T>` (generic over the game's type; the game's `T` is reflected, the wrapper is plumbing), `SnapshotBuffer`, `PredictHistory`, `NetIdTable`, the tick log and the arena (caches that a reader could not edit meaningfully).

**Well-known `custom` keys** (no new attribute, no schema-hash change; reflect-model.md "Attributes"): `replicate`, `net_skip`, `net_bits`, `net_min`, `net_max`, `net_interp`, `net_owner_only`, `net_predict`, `net_epsilon`, `net_teleport`. The plan reads them from `TypeInfo`, rejects an unknown `net_*` key (a typo is an error, not a silent no-op) and rejects a key used on the wrong kind of field.

## MCP / editor surface

Rule 1 (agent parity) and rule 3 (the command bus): every runtime control is a typed `Command` or `Query` of `exitium_command`, registered with `register_command` and `register_query` in each crate's plugin `build` (editor-mcp-mvp.md D13). Tool names are `<domain>_<verb>`. All commands are `NotUndoable`: a connection is not an edit of the project, and the journal records it. The net plugins tick in the fixed schedules, so a connect while the simulation is `Frozen` (the editor's Edit state) answers **`validation_failed`** with the message "the simulation is frozen; press play first" (the same code physics-2d.md uses for its Frozen case; the error-code list of editor-mcp-mvp.md is closed and this spec adds none).

| Tool | Kind | In | Out | Notes |
|---|---|---|---|---|
| `net_status` | query | none | `NetStatus` and `NetStats` | Read-only. Never returns the key or token |
| `net_plan` | query | `{ type_filter? }` | the plan: per type name, index, flags and per-leaf kind, bits, interpolation, plus bytes per entity (min, max) | Lets an agent see what a marking costs before it runs |
| `net_connect` | command | `{ address, transport, use_stored_token } or { address, transport, unsecure_client_id }` | `NetStatus` | A `Wait` step: done on `Synced` or a `Failed` state with the reject reason, deadline 10 s. Destructive: no |
| `net_disconnect` | command | `{ reason? }` | `NetStatus` | Stops a client or the server role in this process |
| `net_listen` | command | `{ udp_bind?, ws_bind?, max_clients? }` | `NetStatus` | Starts the server role in this process (an editor "host a game" session and the tests). Refuses `Unsecure` unless the build has the feature and the config allows it |
| `net_list_clients` | query | none | `Vec<ClientInfo>` | Server only |
| `net_kick` | command | `{ client, reason }` | `()` | Server only. Destructive |
| `server_status` | query | none | `ServerConfig`, `ServerState`, `ServerStats`, `has_key` | Never returns the key |
| `server_drain` | command | `{ now?: bool }` | `ServerState` | The same as the signal |

**Edits that need no tool.** `NetConfig`, `NetConditions` and `ServerConfig` are reflected resources, so `ecs_set_field` edits them. No validation hook exists for a resource edit, so the net plugin does not refuse an edit; it **reverts** one it cannot honour. A system `net_config_lock` in `FixedFirst` keeps a private copy of `NetConfig` taken when the role started, and while `role != Off` it restores the **locked** fields (`role`, `game_id`, `snapshot_divisor`, `prediction`, `repeatable`) to the copy and raises `NetWarning::ConfigLocked { field }` and a log line; the other fields (`interpolation_delay_ms`, `max_extrapolation_ms`, `input_redundancy`, `input_delay_ticks`, `despawn_on_disconnect`, `timeout_s`) take effect live. `ServerConfig` is locked entirely once the state leaves `Starting`, by the sibling system `server_config_lock` in `exitium_server` (issue SV1), and `NetConfig`'s by `net_config_lock` (issue NE11). `NetConditions` is always live. An editor undo stack may hold the reverted edit, and undoing it writes the same value back, which the lock reverts again: harmless. The replicated entities are ordinary entities, so `ecs_query_entities`, `ecs_get_component` and the like see them. The edit guard in "Client apply" makes writing a replicated component on a client a `validation_failed` error.

**Parity test.** The editor-side test of `editor-mcp-mvp.md` walks the registry and fails when a tool has no row in its list, so the nine tools above are part of that list (issue NE14 and SV6 add them).

**Editor panel.** A "Net" panel (state, RTT, loss, clients, the plan and its byte costs) is a **view over the tools above**, owned by the editor lane after the UI MVP. It is not in this spec's issue list, and it adds no capability that a tool lacks. Running a server and several clients inside one editor session is **not** supported (one world per process): a game's `examples/netplay` test runs separate processes.

## Performance

Min-spec: 4 cores, 8 GB RAM. **Scenario S** is the reference: 16 clients, 1,000 replicated entities, two components each (`Transform2d` quantised to 6 bytes and a `u16` health), 100 entities changed per snapshot window, 60 Hz ticks, snapshot divisor 3 (20 Hz). The figures are targets that the first benches confirm. A bench that cannot meet its number needs a spec amendment, not a looser number.

| Item | Budget | Bench (in `exitium_net/benches/`) |
|---|---|---|
| Collect: scan 1,000 entities x 4 types for presence, `changed` query for 2 types, 100 changed | at most 0.5 ms per tick | `net_collect_1k` |
| Encode once: 100 changed components into the arena | at most 50 us per snapshot tick | `wire_encode_transform_100` |
| Assemble parts for 16 clients (about 1 part each) | at most 0.3 ms per snapshot tick | `snapshot_assemble_16c` |
| Client decode and apply of a 100-record part | at most 100 us | `client_apply_100` |
| Interpolate 1,000 entities (2 leaves each) | at most 0.3 ms per frame | `interp_1k` |
| Reconcile: resimulate 4 ticks of an empty `NetPredict` | at most 50 us beyond the game's systems | `predict_resim_4` |
| Net share of one server tick at scenario S | at most 2 ms of 16.7 ms | `net_server_tick_s` |
| Send rate per client at scenario S. Down: 100 records x 9 bytes = 900, + 19 bytes of part header and counts, + about 50 bytes of netcode and renet overhead = about 970 bytes, x 20 Hz = about 19.4 KB/s. Up: (17-byte `ClientTick` + about 50 overhead) x 60 Hz = about 4.0 KB/s | at most 24 KB/s down and 5 KB/s up (about 25% over the derived figures, for acks, keepalives and the occasional second part) | measured by the conformance test, which also prints the derived figure so a format change shows |
| Runner tick jitter, p99 deviation from the deadline | at most 1 ms on Linux, 2 ms on Windows | `server_tick_jitter` (an ignored-by-default test that CI runs on Linux) |
| Server memory at 16 clients, 2,000 entities | under 64 MiB | a test that reports `ServerStats.rss_estimate` from the sizes of the rings and arena |
| WebSocket I/O thread at idle | under 1% of one core | measured in the SV runner issue |
| Plan build, 32 types | at most 5 ms | `plan_build_32` |
| Connect to `Synced` over `LoopbackIo` | at most 20 ticks | a test |

**Allocation rules.** A steady-state tick allocates nothing on the server (the ring, arena and queues are reused) and nothing on the client for fixed-size components. The test uses the counting allocator that the tasks and ECS specs use for the same purpose. A decode that has to allocate (`Vec`, `String` leaves) stays under the limits of "Wire codec".

## Test plan

- **Codec.** Round trip for every leaf kind and a random plan built from a seeded generator. Quantisation bounds (min, max, the step, NaN, infinities). Golden bytes for one component of each shape (the format is a contract), and **a two-part snapshot golden**: records for ids 3, 130, 131 in part 0 and 900, 901 in part 1, plus a despawn list in each. Part 1 is decoded **on its own** with part 0 withheld and yields ids 900 and 901 (its first gap is 900, not 769), and a first gap of 0 is a decode error. **Truncation and corruption**: every prefix of every message kind, every single-byte flip of a sample of messages, and seeded random bytes: no panic, no allocation beyond the limits, and the error names the field.
- **Plan.** Every `PlanError` row. The digest is stable across runs and changes when a field, a quantisation or an interpolation choice changes, and does **not** change when only a doc string does.
- **Replication convergence** (over `LoopbackIo` with `LinkConditions`, seeded): with 0%, 5% and 20% loss, 30 ms jitter, 5% duplication and 5% reordering, the client world equals the server world for every replicated component (within the quantisation step) after the server goes quiet for 1 s. Spawns, despawns, component removal and owner changes are each in the scenario. A stall longer than the ring (acks withheld for 3 s, then a link with a 100 ms round trip) triggers **exactly one** full snapshot and **one** epoch bump, however many snapshot ticks pass before the ack returns, with the deltas in between sent against `full_tick`; a delta of an old epoch is dropped (asserted by counters). If the ack never returns, the client is kicked with `ReliableStall` exactly 96 ticks after `full_tick` and no second full snapshot is sent (a second test withholds the ack for 100 ticks and asserts the kick, one full snapshot, one epoch bump, and that the ring rule never ran for that client).
- **Interpolation.** Golden values for `Lerp`, `Angle` across the wrap, `Snap`, the extrapolation hold, a new entity and a teleport. Plus the idle cases: an entity that stops is **not** extrapolated past its stop point and does not raise `stalled` on a healthy link; an entity idle for 20 snapshots and then moving holds still until the snapshot before its move and does not glide across the gap; with the stream cut, a moving entity extrapolates for 100 ms and `stalled` rises, while an idle one stays put.
- **Input.** Redundancy recovers one and two lost `ClientTick` messages. A missing input repeats, then falls to default after 10. Out-of-window ticks are dropped. The jitter buffer absorbs a seeded jitter below `input_delay_ticks` with zero `missed_inputs`.
- **Prediction** (repeatable mode on, one-thread pools): on a clean link there are zero mispredictions over 10,000 ticks, **including a run where the player's position sits on a quantisation rounding boundary** (a value within 1e-6 of a half step, moved back and forth) with the server value computed at slightly different float precision. A forced server-side nudge produces exactly one reconciliation and a resimulation of the expected length. `Tolerant` smoothing decays to zero in 100 ms and `Strict` does not smooth. A history older than the ring snaps. The test asserts that `NetPredict` runs on a `SingleThreaded` executor and that `set_task_pool` was applied (a pool probe), and that a nested `par_iter_mut` in a predicted system runs on the calling thread only in repeatable mode.
- **Handshake and security.** A wrong protocol id, an expired token, a token for another address, a replayed token and a replayed packet are all refused. `ServerFull`, `Draining`, `SchemaMismatch` (with the differing type names) and `ProtocolVersion` give the right `Reject`. A client that sends no `Hello` is kicked in 5 s. `Unsecure` is refused when `allow_unsecure` is false, and `ServerPlugin` refuses `allow_unsecure` on a public address.
- **Transports.** A real UDP loopback socket pair and a real WebSocket pair (`tungstenite` client against the server acceptor, over `127.0.0.1`) run the same convergence scenario. A WebSocket message over 1400 bytes closes the connection. An `Origin` outside the allow list is refused at the handshake. A `/healthz` request gets 200, then 503 after a drain begins. The browser transport has a **compile-only** check (`cargo build -p exitium_net --target wasm32-unknown-unknown`), because CI has no browser; its logic is the plain queue and is covered by a unit test of the queue.
- **Server.** The runner with a fake `TickClock`: tick pacing, catch-up limit, overrun count, drain with and without clients, `idle_exit_s`, `max_lifetime_s`, a second signal, the exit codes. Both adapters: the stdio event lines are byte-exact, and malformed input lines are ignored.
- **Secrets canary.** As described in "Secrets".
- **Executors.** A test reads the `ScheduleReport` to assert the collect-after-simulation order and the executor kinds in the table above.
- **Wasm.** `exitium_net` without `ws` native modules builds for `wasm32-unknown-unknown` in CI (the `getrandom` `js` feature is part of the manifest). `exitium_server` is `NATIVE_ONLY`.
- **Benchmarks.** The ones in the table. CI fails on a regression over 5%.

## Dependencies

All are new at intake 3 (C2). Versions were checked on crates.io on 2026-11-29 (ADR-0010 has the evidence).

| Crate | Version | Licence | wasm | Why not std or an existing dependency |
|---|---|---|---|---|
| `renet` | 2.0.1 | MIT OR Apache-2.0 | builds (probed) | A reliability layer (acks, ordered and unordered channels, slicing, congestion limits) is the part of netcode that homegrown code gets wrong. Transitive: `bytes`, `log`, `octets` (BSD-2-Clause, already allowed in `deny.toml`) |
| `renetcode` | 2.0.0 | MIT OR Apache-2.0 | builds with the `getrandom` `js` feature (probed) | The connect token, per-packet ChaCha20-Poly1305 encryption and replay protection. Writing a handshake and cipher framing ourselves is the largest security risk the alternative has. Pulls `chacha20poly1305` 0.10 |
| `tungstenite` | 0.30.0, `default-features = false`, `features = ["handshake"]` | MIT OR Apache-2.0 | no (native only, behind `ws` and `cfg(not(target_arch = "wasm32"))`) | The WebSocket protocol and framing, synchronous, no runtime. The standard library has neither |
| `getrandom` | 0.2, `features = ["js"]`, **target-specific to `wasm32-unknown-unknown`** | MIT OR Apache-2.0 | yes | Makes the `chacha20poly1305` tree compile for the web. A target-specific line in `exitium_net/Cargo.toml` only |
| `web-sys` (features `WebSocket`, `BinaryType`, `MessageEvent`, `CloseEvent`, `ErrorEvent`) and `wasm-bindgen` | the workspace versions | MIT OR Apache-2.0 | yes (it is the wasm API) | The browser WebSocket. Target-specific to wasm. app-platform.md already plans both for the web runner (intake 2), so net adds only its feature names, and no new version enters the lock |
| `ctrlc` | 3.5.3, `features = ["termination"]` | MIT OR Apache-2.0 | no (the server is native only) | SIGINT, SIGTERM and Windows Ctrl-C without `unsafe`. The standard library has no signal handling, and our `unsafe` is denied |

**No new dependency** for the RNG (ADR-0011), the codec (`exitium_serial`'s `varint` plus our own leaf code), the JSON events (a small formatter), the clock (`std::time::Instant`) or hex parsing (nine lines).

`cargo deny`: no new licence and no exception. `multiple-versions` is `warn`, and a second `getrandom` or `chacha20poly1305` generation in the lock gives a warning, not a failure (ADR-0010, consequences).

## Wiring for the intake PRs (C5)

**Intake 3 (#158)** adds, in one PR, with `Cargo.toml`, `Cargo.lock`, `deny.toml` and `xtask/`:

- `[workspace.dependencies]`: `renet`, `renetcode`, `tungstenite`, `getrandom` (0.2, for wasm), `ctrlc`. Versions declared once (the table above).
- Crate edges, normal unless noted:
  - `exitium_net -> exitium_core, exitium_ecs, exitium_reflect, exitium_serial, exitium_app`; optional `exitium_command` behind `plugin`. This is the roadmap's graph line for `net`, unchanged.
  - `exitium_server -> exitium_core, exitium_ecs, exitium_app, exitium_command, exitium_net` (E4), **plus `exitium_reflect`**. The roadmap line for `server` omits `reflect`, but the server's config, state and stats types derive `Reflect` and its commands are `Reflect`. It is an edge to a foundation crate, not to a leaf, so C1 holds. If a reviewer prefers it out, `ServerConfig` and the others move into `exitium_net` (a neutral relocation), and nothing else changes.
  - The facade: `exitium -> exitium_net` behind its `net` feature, `exitium -> exitium_server` behind its `server` feature (native only).
- Crate lists: `exitium_server` added to `NATIVE_ONLY`; `exitium_net` is **not** (the client half builds for wasm32). `FEATURE_CHECKS` entries for `exitium_net` (`plugin`, `ws`, `unsecure`, and a wasm32 build with `plugin` and without `ws`) and for `exitium_server`.
- `deny.toml`: nothing to add. A check that `octets` (BSD-2-Clause) stays in the allow list.
- The `exitium_net` manifest has the target-specific `getrandom` line and the wasm-only `web-sys` and `wasm-bindgen` lines.

**The facade** (`crates/exitium/`, a hotspot, one holder at a time) gets issues FN1 and FN2 below, not this spec. **`exitium_core`** gets CR1 (the RNG), which runs alone.

## Open questions

1. **A removal log in the ECS.** The collector detects removal by scanning (O(entities x types) per tick). An ECS-level `RemovedComponents` log (a ring of `(Entity, ComponentId)` per tick) would make it O(removals). The scan fits the budget at scenario S, so v1 ships without it. Ask the ECS lane once Stage 6 has real numbers.
2. **Client id source.** `client_id` is a `u64` chosen by the matchmaker and carried in the token. Whether it is the account id or a per-session id is the backend spec's call (SP17). The net layer only needs it to be unique on one server.
3. **Large worlds, priority and interest.** Every client sees every non-owner-only entity, and a snapshot over 64 parts is truncated by `NetId` and marked incomplete, which can starve the highest ids. Phase 9 (interest management, per-client priority accumulators) fixes it. For the six games the numbers fit; the `SnapshotTooLarge` warning is how a game finds out.
4. **Replication writes without the bus.** "Client apply" writes the client world directly. The alternative (one `Command` per record) would put thousands of journal entries per second into the bus and make every snapshot undoable. The recommendation stands, and the reviewer should confirm that a mirrored-state write is outside rule 3's intent.
5. **Web head-of-line blocking.** WebSocket is TCP, so a lost segment delays later snapshots. The test plan measures it under 5% loss. If the result is bad for a fast game, WebTransport becomes the next transport issue (ADR-0010, decision 5). `examples/netplay` is the judge.
6. **Parallel encoding.** Encoding and assembly could use the worker pool per client. It stays on the main thread until a bench says otherwise, and a parallel version has to produce the same bytes (a test would compare the two).
7. **Hosting-product adapters.** Agones, Multiplay and GameLift each need an SDK. The `StdioAdapter` plus a sidecar covers them without linking an SDK. A native adapter is a later optional crate if the sidecar proves awkward.
8. **Events and RPC.** v1 has no reliable game-message channel. One-shot facts ("a door opened") are modelled as a component that changes or appears. A reflected `NetEvent` with a reliable channel is a small addition on the existing `Channel` model if a game needs it.
9. **The `custom` attribute parser and floats.** `net_min = -4096.0` needs the attribute parser to accept a negative float literal. If it does not, the keys take a string (`net_min = "-4096.0"`), and the plan parses it. NE6 settles it in a test, and the builder form always works.
10. **Predicted physics.** Resimulating a rigid-body solver is not designed. A game with a physics-driven player runs `prediction = Off` for it. A later spec could add a "kinematic character controller" that predicts well and pushes bodies on the server only.
11. **`content_digest`.** The handshake field is reserved and zero. #208 (the data-asset hash) fills it. Until then a client and a server with different prefab data can agree on the schema and disagree on content. The failure is a visible mismatch, not a crash.
12. **More than 64 replicated types.** The presence and changed masks are `u64`. A game with more widens them to `u128` through a `NET_PROTOCOL_VERSION` bump. Six rehearsal games need fewer than 20.
13. **A poller for the WebSocket thread.** The I/O thread sleeps 1 ms when idle. `mio` would remove the sleep and allow thousands of connections, at the cost of a dependency, and the MVP limit is 64.
14. **TLS inside the server.** A proxy is assumed. `rustls` in the server is possible later, and it needs the certificate story (ADR-0010 decision 2).

## Implementation issues

Each issue is PR-sized (about 600 changed lines or fewer; one that passes about 700 splits), edits one crate (the facade issues edit none and hold `crates/exitium/`), has a labelled Footprint, acceptance criteria and `Blocked by` lines, and goes into the MVP milestone. The architect files them with `file-issue` after this spec merges, labels `area:core`, `area:command`, `area:net`, `area:server` and `area:facade`. `<intake-3>` is the intake issue's number (#158), filled in at filing. Every issue is `Blocked by <intake-3>` (C6). One crate has at most one issue in flight, so each lane runs in the order shown. The server lane starts after the net lane ends, because `exitium_server -> exitium_net` (E4) forbids two such issues in flight together (R3, R4). Each issue updates its crate's `CLAUDE.md` (NE1 and SV1 create them), adds the benchmarks it names, and states the high-risk areas it touches in the PR Risk section. **24 issues in all: 1 core, 1 command, 14 net, 6 server, 2 facade.** The roadmap estimated about 10 net and about 6 server PRs. The net lane is longer because transport, the plan, the codec, snapshots, apply, input and prediction are each their own reviewable PR, and the extra four keep every PR under about 600 lines.

### Core (`exitium_core`, runs alone)

**CR1. `feat(core): Pcg32 and SplitMix64 (ADR-0011)`** (about 220 lines). Blocked by `<intake-3>`.
- Footprint: Edits `crates/exitium_core/`; Governs none; Hotspots none; New crate edges none. **Runs alone**: `exitium_core` is depended on by every crate, so the orchestrator starts it only at a lane boundary with nothing else in flight (R3).
- Adds `rng.rs` (module docs, `Pcg32`, `SplitMix64`, the API of ADR-0011 decision 2), the `lib.rs` re-export, and a line in `CLAUDE.md` ("seeded generators take their seed from the caller; core reads no entropy").
- Acceptance criteria:
  - [ ] `Pcg32::new(42, 54)` gives `a15c02b7 7b47f409 ba1d3330 83d2f293 bfa4784b cbed606e` as its first six `next_u32` values (the golden test), and a second golden for `SplitMix64` with a stated seed.
  - [ ] `gen_range_u32` has no modulo bias (a test over a bound that does not divide 2^32 compares the counts to a tolerance), `next_f32` and `next_f64` stay in `[0, 1)` at the extremes, `state()` and `from_parts` round-trip and the restored generator continues the same sequence.
  - [ ] Module docs say "not for security", and name the net and sim wrappers. No dependency added, no `unsafe`, wasm32 build passes, and a bench `pcg32_next_u32` records the baseline.

### Command (`exitium_command`, runs at a lane boundary)

**CG1. `feat(command): edit guards for the built-in edit commands`** (about 300 lines). Blocked by `<intake-3>`, CB5 (editor-mcp-mvp.md: `SetField`, `InsertComponent`, `RemoveComponent`, `DespawnEntity`, `Reparent`), and the docs amendment of Downstream adjustment 8.
- Footprint: Edits `crates/exitium_command/`; Governs none; Hotspots none; New crate edges none. `exitium_command` is depended on by physics, ui, script, net, server, sim, save and the editor, so, like CR1, the orchestrator starts it only when no crate that depends on it is in flight (R3). **NE1 is `Blocked by` CG1** so that the net lane never overlaps it.
- Adds `guard.rs` (`EditTarget`, `EditGuard`, `register_edit_guard`, a `Guards` resource created on first use like the registry), and the calls in the five commands above, before any mutation.
- Acceptance criteria:
  - [ ] With no guard registered nothing changes (every existing command test still passes).
  - [ ] A registered guard that returns `Err` makes each of the five commands fail with code `validation_failed` and the guard's text, **leaves the world unchanged** (the bus's change-stamp check passes), and records nothing on the undo stack; a guard that returns `Ok` changes nothing; two guards are consulted in registration order and the first `Err` wins.
  - [ ] No new `ErrorCode`: `ErrorCode::ALL` and the golden file are unchanged. Undo and redo are not guarded. Docs and the tool descriptions of the five commands mention guards.

### Net lane (`exitium_net`, Footprint for each: Edits `crates/exitium_net/`; Governs none; Hotspots none; New crate edges none)

NE1 starts after CG1 (the net crate's `plugin` feature depends on `exitium_command`, so R3 forbids overlapping it). It runs beside the sim and save lanes, because the net crate has no edge to either. NE2 also needs CR1.

**NE1. `feat(net): crate skeleton, constants, errors, NetSecrets and the DatagramIo trait with LoopbackIo`** (about 450 lines). Blocked by `<intake-3>`, CG1.
- Footprint: Edits `crates/exitium_net/`; Governs none; Hotspots none; New crate edges none.
- Adds `lib.rs`, `consts.rs` (`NET_PROTOCOL_VERSION`, `NETCODE_MAX_PACKET_BYTES`, `PART_BYTES`, `MAX_PARTS`, channel ids), `error.rs` (`NetError`, `PlanError`, `WireError`, `RejectReason`), `secrets.rs` (`NetSecrets` with a redacted `Debug`, not `Reflect`), `conn/io.rs` (`DatagramIo`, `Peer`, `IoError`, the synthetic-address rule `fd00:e71::<n>`), `conn/loopback.rs`; creates `CLAUDE.md`.
- Acceptance criteria:
  - [ ] `LoopbackIo` carries datagrams both ways in order, `recv` never blocks, a datagram over 1400 bytes is refused, and a closed peer is reported.
  - [ ] `format!("{:?}", NetSecrets)` and every error `Display` contain no key or token bytes (a unit test with a canary pattern).
  - [ ] The crate builds with no feature, with `plugin`, and for `wasm32-unknown-unknown`; no `unsafe`; no `renet` or `renetcode` type in any `pub` signature (the crate docs state the rule, and the reviewer checks it against the diff).

**NE2. `feat(net): the connection driver (renet and renetcode over DatagramIo) and the link conditioner`** (about 600 lines; high-risk review: new dependencies, security). Blocked by `<intake-3>`, NE1, CR1.
- Footprint: Edits `crates/exitium_net/`; Governs none; Hotspots none; New crate edges none.
- Adds `conn/mod.rs` (`Connection`, server and client roles, `update`, packet pump, channel config, `ClientId`, `ConnectionState`), `conn/conditions.rs` (`LinkConditions` over any `DatagramIo` with a seeded `Pcg32`), the connect-token creation helper used by tests and by SP17 (`ConnectTokenBuilder`, behind `token`), the `unsecure` feature.
- Acceptance criteria:
  - [ ] A client connects to a server over `LoopbackIo` with a valid token, exchanges a reliable and an unreliable message in each direction, and disconnects cleanly; both sides report `ConnectionState` correctly.
  - [ ] A wrong protocol id, an expired token, a token for another server address, a tampered packet and a replayed packet are all refused (the "Handshake and security" rows that belong to the driver).
  - [ ] `LinkConditions` with a fixed seed gives the same drop and delay sequence twice; at 20% loss the reliable channel still delivers every message in order.
  - [ ] `Unsecure` compiles only with the feature; the default build has no way to connect without a token. Benches `conn_pump_16c`. wasm32 builds with `getrandom` `js`. The PR body justifies each new dependency (name, version, licence, wasm, why not std).

**NE3. `feat(net): UDP transport`** (about 350 lines). Blocked by `<intake-3>`, NE2.
- Footprint: Edits `crates/exitium_net/`; Governs none; Hotspots none; New crate edges none.
- Adds `conn/udp.rs` (`UdpIo` over a non-blocking `std::net::UdpSocket`, a cap of 4096 datagrams per `recv` sweep, an oversized datagram dropped and counted).
- Acceptance criteria:
  - [ ] The NE2 scenario runs over real sockets on `127.0.0.1` (client and server in one test, two ports).
  - [ ] A datagram from an unknown peer before a connection request is ignored with no allocation, and a flood test (10,000 junk datagrams) leaves the server responsive.
  - [ ] Not built for wasm32 (the module is `cfg(not(target_arch = "wasm32"))`).

**NE4. `feat(net): WebSocket transport, native server and client`** (about 600 lines; high-risk review: new dependency, network input). Blocked by `<intake-3>`, NE3.
- Footprint: Edits `crates/exitium_net/`; Governs none; Hotspots none; New crate edges none.
- Adds `conn/ws_native.rs` (`WsServerIo` with the `exitium-net-ws` I/O thread, the limits and deadlines of "Transport", `Origin` check, the `HttpHandler` trait for non-upgrade requests, `WsClientIo`), feature `ws`.
- Acceptance criteria:
  - [ ] The NE2 scenario runs over a real WebSocket on `127.0.0.1` for a native client; a UDP client and a WebSocket client are connected to one server at once and replicate state the same way.
  - [ ] A message over 1400 bytes closes the connection; a client that handshakes but sends no netcode packet in 5 s is dropped; the 65th connection is refused; a disallowed `Origin` is refused.
  - [ ] `GET /healthz` reaches the `HttpHandler` and gets its response. An HTTP request head larger than 8 KiB is refused before it is buffered further.
  - [ ] Dropping the server joins the thread with no panic. A full inbound channel drops and counts.
  - [ ] The synthetic peer index is monotonic and never reused: closing and reopening 1,000 connections never yields the same address twice.

**NE5. `feat(net): WebSocket transport for the browser`** (about 300 lines). Blocked by `<intake-3>`, NE4.
- Footprint: Edits `crates/exitium_net/`; Governs none; Hotspots none; New crate edges none.
- Adds `conn/ws_web.rs` (`WsWebIo` over `web_sys::WebSocket`, the closures and the queue), the wasm-only manifest lines.
- Acceptance criteria:
  - [ ] `cargo build -p exitium_net --target wasm32-unknown-unknown` passes with the module compiled in; the queue logic is covered by a host-side unit test through a small trait the module's inner type implements.
  - [ ] `close`, `error` and a message of the wrong type (text) end the connection and report it; a send before the socket is open is queued, up to 64 messages, then dropped.
  - [ ] The wiring is documented in the module docs, including that the client must dial `wss://`.

**NE6. `feat(net): the replication plan (marking, attributes, validation, digest)`** (about 600 lines). Blocked by `<intake-3>`, NE1.
- Footprint: Edits `crates/exitium_net/`; Governs none; Hotspots none; New crate edges none.
- Adds `plan/` (`ReplicationPlan`, `FieldPlan`, the `custom` keys of "Replication marking", `AppNetExt::replicate` and `ReplicateBuilder`, `Interp`, the `PlanError` rules, `AppNetExt::deny_replicate` and `PlanError::Denied`, the `schema_digest`), and the `Replicated`, `NetId`, `NetOwner`, `NetRng` components with their registration. The negative-literal question (open question 9) is settled here.
- Acceptance criteria:
  - [ ] Every row of the plan validation table has a test (`NotAComponent`, `NoDefault`, `Untracked`, `UnsupportedKind` with a hint, `BareEntity`, `BadQuantisation`, `TooManyTypes`, `Denied` for a type named in `deny_replicate`, `BadEpsilon`), and an unknown or misplaced `net_*` key is an error.
  - [ ] The builder wins over the attribute for the same field; a path to a struct applies to every leaf below it.
  - [ ] The digest is stable across runs, changes with a field, a quantisation or an interpolation change, and ignores doc strings. `Parent` and `Children` are rejected by name.
  - [ ] Bench `plan_build_32` meets the budget; no `unsafe`; wasm32 build passes.

**NE7. `feat(net): the wire codec (leaves, quantisation, encode, decode)`** (about 600 lines; high-risk review: network input). Blocked by `<intake-3>`, NE6.
- Footprint: Edits `crates/exitium_net/`; Governs none; Hotspots none; New crate edges none.
- Adds `wire/` (the leaf encodings of "Wire codec", quantisation, `encode_component`, `decode_component` writing into a live component, a read-only validating pass) and the use of `exitium_serial`'s `varint`.
- Acceptance criteria:
  - [ ] Round trip for every leaf kind and a seeded random plan; golden bytes for `Transform2d` under the reference marking.
  - [ ] **Every prefix of every message and a seeded flip and random-byte corpus decode with an error and no panic**; no allocation beyond the limits (counting allocator); non-canonical varints, non-finite floats, a bad `bool` and an out-of-range enum index are errors.
  - [ ] Decoding a fixed-size component allocates nothing. Benches `wire_encode_transform_100` and `wire_decode_transform_100` meet the budget.

**NE8. `feat(net): server collect (NetId table, change and removal detection, tick log)`** (about 550 lines). Blocked by `<intake-3>`, NE7.
- Footprint: Edits `crates/exitium_net/`; Governs none; Hotspots none; New crate edges none.
- Adds `server/ids.rs`, `server/collect.rs` (the exclusive `net_collect` system, `TickLog` ring, presence masks, `ChangeCursor` per type via `query_dynamic`), `NetServerPlugin` skeleton with the `FixedFirst` ordering (`NET_COLLECT` before `NET_RECV` and `NET_INPUT_COMMIT`).
- Acceptance criteria:
  - [ ] Spawn, change, component removal, despawn, and spawn-then-despawn in one tick are each logged exactly once; an unchanged tick logs nothing and allocates nothing.
  - [ ] `ScheduleReport` shows `net_collect` in `FixedFirst`, before `NET_RECV` and `NET_INPUT_COMMIT`. **A test with a stand-in writer in `FixedLast` (and one in `FixedUpdate`) that changes `Transform2d` every tick finds each tick's value in that tick's log, not the next one's**: a design that collects before the `FixedLast` writers fails it.
  - [ ] A `NetId` is never reused after a despawn. Bench `net_collect_1k` meets the budget.

**NE9. `feat(net): snapshots (parts, baselines, full snapshots, epochs, owner-only) and the client table`** (about 600 lines). Blocked by `<intake-3>`, NE8.
- Footprint: Edits `crates/exitium_net/`; Governs none; Hotspots none; New crate edges none.
- Adds `server/snapshot.rs` (arena, parts, the baseline window, full snapshot, epoch), `server/clients.rs` (`ClientInfo`, acked ticks, bandwidth counters), `proto.rs` (the part header and `ClientTick` ack fields).
- Acceptance criteria:
  - [ ] A delta restates every change since the acked tick (a test that withholds acks and sees the union grow); a client with a baseline older than the ring gets a full snapshot with a new epoch, and **during the RTT before its ack returns the server sends deltas against `full_tick` and no second full snapshot** (stall, resync, assert exactly one full snapshot and one epoch bump; a missing ack ends in `Kick { ReliableStall }` after `RESYNC_ACK_TICKS` = 96 ticks, always before the ring rule could fire).
  - [ ] The NetId gap chain restarts at 0 in every part, separately for the despawn and record lists, NetId 0 is never assigned, and **a snapshot of two parts decodes its second part alone when the first is lost** (the two-part golden of the test plan).
  - [ ] Every part is at most `PART_BYTES`; records never span parts; a snapshot over 64 parts is truncated, marked incomplete and raises `SnapshotTooLarge`.
  - [ ] An owner-only component reaches only its owner, including after the owner changes. The arena is shared between clients (a test counts encode calls).
  - [ ] Benches `wire_encode_transform_100` (arena path) and `snapshot_assemble_16c` meet the budgets.

**NE10. `feat(net): client apply, entity map and interpolation`** (about 600 lines). Blocked by `<intake-3>`, NE9, CG1.
- Footprint: Edits `crates/exitium_net/`; Governs none; Hotspots none; New crate edges none.
- Adds `client/apply.rs`, `client/entity_map.rs`, `client/interp.rs` (`SnapshotBuffer` with hold entries, `NET_INTERPOLATE` in `PostUpdate`, `NetTeleport`), and the net client's edit guard registered through CG1's `register_edit_guard` (the net crate only registers a function, so its footprint stays `exitium_net`).
- Acceptance criteria:
  - [ ] A corrupt, stale, wrong-epoch or truncated part changes nothing and is counted; a full snapshot replaces the replicated set.
  - [ ] Interpolation golden values for `Lerp`, `Angle` across the wrap, `Snap`, extrapolation hold at 100 ms, a new entity and a teleport; the idle cases of the test plan (no extrapolation past a stop, no `stalled` on a healthy link, no glide across an idle gap).
  - [ ] On a client, `ecs_set_field`, `ecs_remove_component` and `ecs_despawn` on a replicated component or entity fail with `validation_failed` ("replicated state is owned by the server") and change nothing; the same commands on a non-replicated component of that entity, and on a server world, succeed. Benches `client_apply_100` and `interp_1k` meet the budgets.

**NE11. `feat(net): plugins, NetConfig, NetStatus, handshake and the connect lifecycle`** (about 600 lines; high-risk review: security). Blocked by `<intake-3>`, NE10, NE4.
- Footprint: Edits `crates/exitium_net/`; Governs none; Hotspots none; New crate edges none.
- Adds `NetClientPlugin` and `NetServerPlugin` (sets and ordering, `NET_RECV`, `NET_SEND`), `NetConfig`, `NetStatus`, `NetStats`, `NetConditions`, the `Hello`, `Welcome`, `Reject` and `Kick` messages, `ClientConnected`, `ClientDisconnected`, `NetServer` and its `kick` and `assign_owner`, despawn on disconnect, the `net_config_lock` system and `NetWarning::ConfigLocked`.
- Acceptance criteria:
  - [ ] The "Connection and handshake" steps run end to end over `LoopbackIo`: connect, `Hello`, `Welcome`, the first full snapshot, `Synced` within 20 ticks.
  - [ ] Each `RejectReason` is produced by its cause and shown in `NetStatus`; a client with no `Hello` is kicked in 5 s; `SchemaMismatch` lists the differing type names; `Unsecure` rules hold.
  - [ ] The convergence scenario of the test plan passes at 0%, 5% and 20% loss with the seeded conditioner. Executors: the table in "Executors and repeatable runs" is asserted for the schedules this issue creates. The reflected types of C4 are registered.

**NE12. `feat(net): input commands (net_input, ClientTick, server queues, lead steering)`** (about 500 lines). Blocked by `<intake-3>`, NE11.
- Footprint: Edits `crates/exitium_net/`; Governs none; Hotspots none; New crate edges none.
- Adds `input.rs`, `NetInput<T>`, `NetInputOf<T>`, `AppNetExt::net_input`, the `ClientTick` message and its redundancy and delta coding, the server `InputQueue`, `NET_INPUT_COMMIT`, lead steering from `input_margin`.
- Acceptance criteria:
  - [ ] Redundancy recovers one and two lost `ClientTick` messages in the conditioned test; a missing input repeats and falls to `T::default()` after 10 ticks; out-of-window ticks are dropped and counted.
  - [ ] Seeded jitter below `input_delay_ticks` gives zero `missed_inputs`; the lead settles within 3 s.
  - [ ] An input struct with an `Entity` field or a non-finite float is refused by plan validation and by decode.

**NE13. `feat(net): prediction and reconciliation (NetPredict, history, resimulation, correction)`** (about 600 lines). Blocked by `<intake-3>`, NE12.
- Footprint: Edits `crates/exitium_net/`; Governs none; Hotspots none; New crate edges none.
- Adds `client/predict.rs` (`PredictHistory`, `NetPredict` schedule and `NET_PREDICT`, `add_predicted_systems`, reconciliation by resimulation, `NetCorrection`, the epsilon rules: one full step on the integer codes for quantised leaves, the history stores codes), the `repeatable` handling (one-thread pools on the schedules).
- Acceptance criteria:
  - [ ] On a clean conditioned link there are zero mispredictions over 10,000 ticks in repeatable mode; a forced nudge yields one reconciliation and the expected number of resimulated ticks.
  - [ ] `NetPredict` is `SingleThreaded`, `set_task_pool` is applied in repeatable mode (a pool probe), and a nested `par_iter_mut` runs on the calling thread there.
  - [ ] `Tolerant` smoothing decays in 100 ms; `Strict` does not smooth; a history older than the ring snaps; a predicted system registered with `NetRole::Off` runs in `FixedUpdate`. Bench `predict_resim_4` meets the budget.

**NE14. `feat(net): the net tools, parity entries and the secrets canary`** (about 450 lines; high-risk review: secrets). Blocked by `<intake-3>`, NE13.
- Footprint: Edits `crates/exitium_net/`; Governs none; Hotspots none; New crate edges none.
- Adds `command.rs` (`net_status`, `net_plan`, `net_connect`, `net_disconnect`, `net_listen`, `net_list_clients`, `net_kick`, registered with `register_command` and `register_query`), the canary test, the tool-parity rows.
- Acceptance criteria:
  - [ ] Each tool has a test through the bus, including the `Wait` of `net_connect` (done on `Synced`, failed with the reject reason, deadline 10 s) and `validation_failed` while `Frozen`; `net_config_lock` reverts a locked-field edit and raises `ConfigLocked`, and leaves a live field alone.
  - [ ] The canary test of "Secrets" passes and is written to walk the registry, so it covers later tools; no tool takes or returns key or token bytes.
  - [ ] Every command declares `NotUndoable`; the registry parity test lists the seven tools; the crate `CLAUDE.md` and the tool docs are updated.

### Server lane (`exitium_server`, Footprint for each: Edits `crates/exitium_server/`; Governs none; Hotspots none; New crate edges none)

SV1 starts after NE14, because of E4.

**SV1. `feat(server): crate skeleton, ServerConfig (environment and arguments), ServerState and ServerStats`** (about 450 lines). Blocked by `<intake-3>`, NE14.
- Footprint: Edits `crates/exitium_server/`; Governs none; Hotspots none; New crate edges none.
- Adds `lib.rs`, `config.rs` (the fields, the environment and flag sources and their priority, the key file and `EXITIUM_NET_KEY` reading into `NetSecrets`), `state.rs`, `stats.rs`, and the `server_config_lock` system (a `FixedFirst` system that keeps a private copy of `ServerConfig` taken at the end of `Starting` and, in any other state, restores every field that differs and raises `NetWarning::ConfigLocked { field }`); creates `CLAUDE.md`.
- Acceptance criteria:
  - [ ] Defaults, environment and flags merge in the stated priority; a bad value names the variable and never prints a key; a missing key with `allow_unsecure = false` is an error that prints no value.
  - [ ] `ServerPlugin` refuses `allow_unsecure = true` on a non-private bind address without the escape flag.
  - [ ] **The config lock has a test**: an `ecs_set_field` on a `ServerConfig` field while the state is `Starting` sticks; the same edit in `Running` or `Draining` is reverted by the next `FixedFirst`, a `ConfigLocked` warning names the field, and a no-op edit raises nothing.
  - [ ] The reflected types are registered; the crate builds natively, and is in `NATIVE_ONLY`.

**SV2. `feat(server): ServerPlugin and the real-time runner (pacing, catch-up, TickClock)`** (about 500 lines). Blocked by `<intake-3>`, SV1.
- Footprint: Edits `crates/exitium_server/`; Governs none; Hotspots none; New crate edges none.
- Adds `runner.rs` (`run_server`, `TickClock` with a real and a fake clock, the loop of "The loop"), `ServerPlugin` wiring (installs `NetServerPlugin`, sets `TimeConfig` from `tick_hz`, `App::set_runner`).
- Acceptance criteria:
  - [ ] With the fake clock: exact tick counts for a given elapsed time, catch-up capped at `max_catch_up_ticks`, overruns counted, no spiral of death.
  - [ ] The real-clock jitter test `server_tick_jitter` meets the budget on Linux in CI.
  - [ ] The server runs a whole connect, play and disconnect session with a `LoopbackIo` client in the test.

**SV3. `feat(server): drain, signals and lifecycle exits`** (about 400 lines). Blocked by `<intake-3>`, SV2.
- Footprint: Edits `crates/exitium_server/`; Governs none; Hotspots none; New crate edges none.
- Adds `state.rs` transitions, the `ctrlc` handler (an `AtomicU32` signal counter; the second signal calls `process::exit(130)` from the handler thread), `drain_grace_s`, `idle_exit_s`, `max_lifetime_s`, `Reject { Draining }`, `Kick { ServerShutdown }`, exit codes.
- Acceptance criteria:
  - [ ] A drain with clients sends the kick at the end of the grace and exits 0; a drain with no clients exits at once; `drain now` skips the grace; **a second signal exits 130 at once even while the main loop is blocked** (a test whose main loop sleeps for seconds, with the handler's exit function injected so the test can observe the call).
  - [ ] `idle_exit_s` and `max_lifetime_s` fire with the fake clock; a connect during a drain gets `Reject { Draining }`.
  - [ ] The handler is installed once and a test that raises the flag does not need a real signal.

**SV4. `feat(server): HostAdapter, StandaloneAdapter and StdioAdapter`** (about 450 lines). Blocked by `<intake-3>`, SV3.
- Footprint: Edits `crates/exitium_server/`; Governs none; Hotspots none; New crate edges none.
- Adds `adapter.rs` (the trait, the two adapters, the fixed JSON formatter and the three-word request reader), `--adapter` selection.
- Acceptance criteria:
  - [ ] The stdio event lines are byte-exact (golden), including string escaping; `drain`, `drain now` and `shutdown <code>` act between ticks; malformed and over-long lines are ignored; stdout carries nothing else.
  - [ ] `poll` never blocks the loop: the `exitium-stdin` reader thread of "Threading model" feeds a bounded channel and `poll` only calls `try_recv` (a test with a stdin that stays open and silent, and one that reaches EOF, which is not a shutdown request); a 10 MiB line without a newline is discarded with the reader never holding more than 257 bytes of it, and the next valid line is still read.
  - [ ] No JSON dependency is added.

**SV5. `feat(server): /healthz on the WebSocket acceptor`** (about 250 lines). Blocked by `<intake-3>`, SV4.
- Footprint: Edits `crates/exitium_server/`; Governs none; Hotspots none; New crate edges none.
- Adds `health.rs` (an `HttpHandler` implementation fed a snapshot of `ServerState`, client count and tick through an `Arc<AtomicU64>` triple), and the wiring into `ws_bind`.
- Acceptance criteria:
  - [ ] `GET /healthz` returns 200 with the exact body while `Running` and 503 while `Draining`, over a real socket in the test; any other path is 404; the handler reads no `World`.
  - [ ] With `ws_bind = none` there is no listener and no thread.

**SV6. `feat(server): server_status and server_drain tools, canary extension and hosting notes`** (about 400 lines). Blocked by `<intake-3>`, SV5.
- Footprint: Edits `crates/exitium_server/`, `docs/hosting-net-server.md`; Governs none; Hotspots none; New crate edges none.
- Adds `command.rs` (the two tools), the canary extension, `docs/hosting-net-server.md` ("Hosting notes" expanded: ports, the proxy, the key file, the stdio sidecar, a container example).
- Acceptance criteria:
  - [ ] Both tools have bus tests; `server_drain` equals the signal; the canary covers `server_status`; the parity list grows by two.
  - [ ] The hosting document states every environment variable and flag, and a test checks the document lists each `ServerConfig` field (so it cannot drift).

### Facade (holds `crates/exitium/`, a hotspot)

**FN1. `feat(exitium): net feature, physics denials and the repeatable pool`** (about 350 lines; high-risk review: the facade API). Blocked by `<intake-3>`, SV6. It waits for the server lane because the facade depends on both `exitium_net` and `exitium_server`, and R3 forbids a crate and its dependency in flight together.
- Footprint: Edits `crates/exitium/`; Governs none; Hotspots `crates/exitium/`; New crate edges none (the `exitium -> exitium_net` edge comes from intake 3).
- Adds the `net` feature, the re-exports of the net API (`AppNetExt`, the components, `NetConfig`, `Interp`, `Replicated`), `NetPlugin` in `DefaultPlugins` behind the feature, `deny_replicate` registrations for the physics body types (`RigidBody`, `Collider` and the others that make a body) so a client never gets a live body for a mirrored entity, and the `ThreadingPlugin` single-thread budget when `NetConfig.repeatable` or `Strict` is set.
- Acceptance criteria:
  - [ ] A game that depends only on `exitium` names every re-exported net type and replicates `Transform2d` with the reference marking.
  - [ ] With `repeatable = true` the default pool is single-thread (a probe) and the facade-level test of NE13 passes through the facade.
  - [ ] Replicating `RigidBody` or `Collider` through the facade fails the plan with `Denied` and the stated reason; `Transform2d` and `Velocity` replicate. A client that receives a replicated entity has no `RigidBody` on it, and the physics world stays empty for it.
  - [ ] The facade builds for wasm32 with `net` on; the high-risk Risk section names the facade API.

**FN2. `feat(exitium): server feature, exact poses and the server world checks`** (about 300 lines; high-risk review: the facade API). Blocked by `<intake-3>`, SV6, FN1.
- Footprint: Edits `crates/exitium/`; Governs none; Hotspots `crates/exitium/`; New crate edges none.
- Adds the `server` feature (native only), the re-export of `ServerPlugin` and `run_server`, the `server_exact_poses` system (a `FixedFirst` system on role `Server` that sets `RigidBody.interpolate = false` on every added or changed body, counted in `ServerPoseStats.bodies_fixed` (a small reflected resource owned by the facade)), and the startup check for role `Server`: no window, render or audio plugin.
- Acceptance criteria:
  - [ ] A body spawned with the default `interpolate = true` on a server has `interpolate = false` after at most one tick, and `ServerPoseStats.bodies_fixed` (a small reflected resource owned by the facade) counts it; an unchanged body is not visited (the system is O(changed)).
  - [ ] **A physics-driven `Transform2d` replicates with no lag**: a body falling under gravity on a server has its `Transform2d` of tick `t` (the pose after `write_back`) in the snapshot of tick `t`, not of tick `t - 1` (an end-to-end test through the facade, with real physics, a loopback client and `repeatable = true`).
  - [ ] A server app that includes a window, render or audio plugin fails at startup with a message naming the plugin; a correct one starts.
  - [ ] A game crate that depends only on `exitium` builds a server `main` of three lines (the template in the docs), natively; the crate does not build for wasm32 with `server` on, by design.

Order of work: CR1 and CG1 (each at a lane boundary, never beside a crate that depends on them), then the net lane NE1 to NE14 in order (NE3 to NE5 may be reordered among themselves), then the server lane SV1 to SV6, then FN1 and FN2 in that order (the facade depends on both crates, so it never runs beside either lane). The examples lane's `examples/netplay` issue is `Blocked by` FN2 and is filed by the rehearsal-game spec, not here.

## Downstream adjustments

These are edits to issues and documents outside this PR's footprint. The architect makes them after this spec merges.

1. **Intake 3 (#158)**: add to its Wiring section the dependencies, edges, crate lists and the `exitium_server -> exitium_reflect` edge of "Wiring for the intake PRs (C5)". Its `deny.toml` item gains "no new exception; check that `octets` stays allowed".
2. **SP13 (#151, `exitium_sim`)**: cite ADR-0011 for the seeded RNG, state that it uses `exitium_core::rng`, and add `Blocked by` CR1 to its first sim issue. Its "seeded RNG" dependency candidate in the roadmap is closed by that.
3. **`mvp-roadmap.md`**: the net lane count (about 10) becomes 14, the server lane (about 6) stays 6, `exitium_core` gains a narrow Stage 5 issue (CR1) running alone, `exitium_command` gains a narrow guard issue (CG1) that the net lane waits for, and the `server` line of the crate graph gains `reflect` (`server -> core, ecs, reflect, app, command, net`, the edge of "Wiring for the intake PRs (C5)"). The "Dependency candidates" line for the net and RNG rows points at ADR-0010 and ADR-0011.
4. **Data assets (#208)**: when it lands the content hash, an issue fills `Hello.content_digest` (open question 11). Until then the field is zero.
5. **`examples/netplay`**: its issue is filed with the rehearsal games and is `Blocked by` FN2. Its acceptance includes a prediction run with zero mispredictions on a clean link and a measured convergence over a 5% loss link for both a native and a web client.
6. **Backend spec (SP17, #154)**: it owns token minting, the client id (open question 2), and fills `NetSecrets.connect_token` in its client half. It must not give a tool access to the token.
7. **Physics**: no spec change. FN1 and FN2 depend only on what physics-2d.md defines: the per-body `RigidBody.interpolate` field (a `Changed` scan sets it to `false` on a server) and the body component type names (`deny_replicate` on a client). They do not use `SimulationMode`. A future physics PR that renames those updates FN1 and FN2.
8. **The CG1 docs amendment** (`editor-mcp-mvp.md`, "The bus"): a docs issue (`docs(spec): edit guards in the command bus`, Footprint: Edits `docs/specs/editor-mcp-mvp.md`) that adds `register_edit_guard`, `EditTarget`, the five guarded commands and the rule that a refusal is `validation_failed`, with no new error code. The architect files it after this spec merges. CG1 is `Blocked by` it.
9. **After merge**: lift `needs-spec` from any issue that waits on this spec. At the time of writing, a search of open issues found none, so this is a check to repeat when the merge happens.
