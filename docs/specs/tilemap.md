# Spec: Tilemaps (`exitium_tilemap`)

- Issue: #147 (roadmap SP11)
- Crates: `exitium_tilemap` (Stage 4). The cross-crate glue to render and physics lives in the facade `crates/exitium/` (C1), and is listed under "Implementation issues". Depends on: `exitium_core`; under the `reflect` and `plugin` features `exitium_reflect`, `exitium_ecs`, `exitium_app` and `exitium_command`. No edge to `exitium_render`, `exitium_physics`, `exitium_assets`, `exitium_data`, `exitium_scene`, `exitium_mcp` or `exitium_editor`.
- Status: draft

## Goal

Give a game tile-based levels in all three modes the roadmap needs (top-down, sidescroller, isometric) from one crate, and make them equally easy for an agent and for a human. A **tilemap** is a component that holds layers of tiles in sparse 32 by 32 chunks, an inline **tileset** (the atlas, per-tile properties, **autotile** rules and **collision kinds**), and the settings of its mode. The crate turns that data into two outputs and nothing else:

1. **Draw items** (`TileDraw`) for the visible chunks, which the facade glue turns into ordinary `SpriteDraw` values (render-v1.md: tilemaps reach the renderer as sprites, so render has no tilemap type).
2. **A `u16` collision-kind grid per chunk**, plus a per-kind table, which the facade glue merges into static box colliders through physics' `CellMerger` (physics-2d.md "Tile colliders", SP7).

Everything an editor tool can do is a typed command with undo (`tilemap_paint`, `tilemap_layer`) or a reflected field, so an agent builds, reads and edits a map through MCP exactly as the editor's tilemap tool does (design rules 1 to 3). The serialized form is the text format: a chunk is one line, a map diffs well, and the whole map round-trips.

## Non-goals

- **Hex and staggered grids, and non-square logical cells in isometric.** The three modes use an orthogonal logical grid; isometric is a projection of it (D2).
- **Animated tiles, per-cell custom data and tile objects.** Additive later (open question 5); nothing here blocks them. A tile is one cell, so an object that covers several cells is several tiles ("Draw output", multi-cell objects).
- **Tiled (`.tmx`) or LDtk import.** An importer is a command plus a parser, filed later (open question 8).
- **A dedicated tileset editor.** The tileset is edited with the generic inspector and the generic commands (open question 2).
- **Procedural generation, infinite streaming and map-wide pathfinding.** A game builds them on `Tilemap::get_tile` and `set_tile`.
- **Concave or per-tile-art-shaped colliders.** Collision shapes are the tile's `Box` or one convex polygon (D8).
- **Depth-sort formulas, lights, camera modes and pixel presentation.** SP12 (#148) owns them in `exitium_render`. This spec only produces the ingredients (the ground point, `height` in levels, `parallax`, `layer`).
- **Changing physics or render APIs.** This spec adds nothing to either crate.

## Design

### Decisions

| ID | Decision | Why |
|---|---|---|
| D1 | A layer stores **sparse chunks**, 32 by 32 cells, in a `Vec<Chunk>` kept sorted by `(y, x)`. Lookup is a binary search with a last-hit hint. A tile is a `u32`: a 16-bit id (0 is empty) and 3 orientation flags. | Sparse maps cost memory only where tiles are. A sorted `Vec` is already the canonical text order and needs no index to keep in step. 32 is physics' recommended chunk size (64 at most). |
| D2 | **The logical grid is orthogonal, in ground-plane units, for every mode** (`cell * cell_size`). Isometric is a *projection* of that grid (`Projection::project`), never a different grid. | physics-2d.md constraint 1: collider cells are never projected. Painting, flood fill and every command work on logical cells in all modes. |
| D3 | **Autotiling is resolved when a chunk's draw cache is built, not stored.** A cell holds the tile the author painted (the group's `base` tile). | An edit changes one cell, never its neighbours. Undo is exact, the text diff shows the author's intent, and a tileset edit re-resolves the whole map. |
| D4 | **Change detection is a content stamp** per chunk (a 64-bit XOR hash updated in O(1) by every write), compared by each consumer against the stamp it last saw. Every cache key also folds in the tileset fingerprint it depends on. | One mechanism covers `set_tile`, commands, scene load, undo, a generic `ecs_set_field` and a tileset edit. No dirty list can go stale, and `set_tile` sends nothing (it only updates two integers). |
| D5 | `Chunk` is a **hand-written `Value` kind with a `String` representation** (reflect-model.md "Value kinds with an invariant"): one line of run-length text per chunk. | The invariant (exactly 32 by 32 cells, valid ids and flags) is enforced at every write, including a reflective one, and the text map is compact and diffable. |
| D6 | The **tileset is inline** in the `Tilemap` component. | A map is then one self-contained, undoable, prefab-able component, and `exitium_tilemap` needs no edge to `exitium_data` (C1). Sharing is open question 2. |
| D7 | **A collision kind is a `u16` row in a table**: 0 is none, 1 to 6 are built-in (solid box, four 45 degree slopes, sensor box), 16 and above are the game's. The kind comes from the tile (`TileDef.kind`), and a cell's kind is the first non-zero one from the top `collides` layer down. | The values the physics spec asks for (constraint 3). One painted tile gives both its look and its collider. |
| D8 | The tilemap computes the **kind grid** and the **collider plan** (slopes masked to 0, listed as `SpecialCell`s). The facade glue merges, diffs and spawns. `exitium_tilemap` and `exitium_physics` never see each other (C1). | physics-2d.md constraints 2 to 5. |
| D9 | **Draw output carries a ground point, an anchor and a height in levels**, not a projected position. The camera projects (`render-2d-breadth.md`, merged as #287, settles it); `Projection::project` exists for the editor's overlays, hit tests and tests. | Keeps tiles identical to any other sprite in the world. |
| D10 | **Two commands and two queries** are the whole MCP surface of the crate: `tilemap_paint`, `tilemap_layer`, `tilemap_get_tiles`, `tilemap_get_info`. Everything else is a reflected field edited by the generic tools. | The tool list has a ceiling (editor-mcp-mvp.md "Tool count"): 4 tools are 4 of the remaining headroom. |
| D11 | **The plugin registers its own commands and queries** from `TilemapPlugin::build` (editor-mcp-mvp.md D13), under the `plugin` feature, through `exitium_command` (C1). | The editor and MCP read the registry at run time and need no edge to this crate for parity (C4). |
| D12 | **No crates.io dependency.** Everything is std, `exitium_core` (glam, `Guid`, `Rect`, `Color`) and workspace crates. | The crate is data, small integer arithmetic and text. See "Dependencies and wiring". |

### Crate layout

```
crates/exitium_tilemap/src/
  lib.rs         module docs, re-exports, constants
  tile.rs        Tile, TileFlags, Orientation
  chunk.rs       Chunk: cells, count, stamps, get and set (no Reflect here)
  text.rs        Chunk text spelling: parse and write (pure functions)
  layer.rs       TileLayer: the sorted chunk Vec, get, set, prune
  tileset.rs     TileSet, TileDef, atlas math, validation
  autotile.rs    AutotileGroup, AutotileKind, the mask tables
  collision.rs   TileCollision, TileShape, KindDef, CollisionTable, kind values, plan_colliders
  map.rs         Tilemap, MapMode, CellBounds, the checked API (set_tile, get_tile, resize rules)
  project.rs     Projection and the three modes
  draw.rs        TileDraw, VisualTile
  cache.rs       MapCache: sync, collect, collision changes
  paint.rs       PaintShape, TileSpec, CellPatch, apply and revert (no ECS, no commands)
  error.rs       TilemapError, TilemapIssue
  reflect.rs     (feature `reflect`) the hand-written Reflect for Chunk; derives are cfg_attr on the types
  plugin/        (feature `plugin`, on by default)
    mod.rs         TilemapPlugin, system set TILEMAP
    components.rs  TilemapCache (component), TileChunkHost (component)
    resources.rs   TilemapSettings, TilemapStats
    sync.rs        the tilemap_sync system
    commands.rs    TilemapPaint, TilemapLayer
    queries.rs     TilemapGetTiles, TilemapGetInfo and their reflected output types
benches/tiles.rs  benches/chunk.rs  benches/collect.rs  benches/text.rs  benches/paint.rs
```

Everything is safe code and wasm-capable. Features: `reflect = ["dep:exitium_reflect"]` (derives `Reflect` on the data types through `cfg_attr`, and compiles `reflect.rs`) and `plugin = ["reflect", "dep:exitium_ecs", "dep:exitium_app", "dep:exitium_command"]`. `default = ["plugin"]`. The `Component` derive is gated on `plugin` (`cfg_attr(feature = "plugin", derive(Component))`), because only that feature depends on `exitium_ecs`. The standalone layer (everything outside `plugin/`) needs `exitium_core` only, and runs in a benchmark or a test with no ECS. Intake 3 adds `exitium_tilemap` to xtask's `FEATURE_CHECKS` with a `--no-default-features` build and a `--no-default-features --features reflect` build (the platform crate's precedent, app-platform.md), so a broken feature level cannot ship.

### Constants and units

```rust
pub const CHUNK_SIZE: i32 = 32;            // cells per chunk side
pub const CHUNK_CELLS: usize = 1024;       // CHUNK_SIZE * CHUNK_SIZE
pub const MAX_CELL_COORD: i32 = 1 << 20;   // |x| and |y| of any cell; a chunk coordinate is then within +-32,768
pub const MAX_TILE_ID: u16 = u16::MAX;     // 0 is empty, so a tileset has at most 65,535 tiles
pub const MAX_LAYERS: usize = 32;
```

- **Cell coordinates** are `IVec2`, +x right and +y up (`app-platform.md`: world space is y up). The cell `(x, y)` covers the ground rectangle `[x * cs.x, (x + 1) * cs.x) x [y * cs.y, (y + 1) * cs.y)` in the map's local space, where `cs` is `Tilemap::cell_size`.
- **Chunk and local coordinates:** `chunk = cell.div_euclid(32)`, `local = cell.rem_euclid(32)`, so negative cells work. A chunk's cell array is row-major with **row 0 the lowest `y`**: index `local.y * 32 + local.x`. This is the same orientation as physics' `CellGrid` (row 0 first), so a kind grid goes to `CellMerger::merge` unchanged and a `CellRect { x, y, width, height }` is in local cell units with no flip.
- **Ground-plane units are world units**; physics' `units_per_meter` is the game's affair and is applied to the colliders by physics.

### Data layout

```rust
/// One cell. Bits 0..16 the tile id (0 = empty), bits 16..19 the orientation flags, the rest zero.
#[derive(Copy, Clone, Default, PartialEq, Eq, Hash, Debug)] pub struct Tile(u32);
#[derive(Copy, Clone, Default, PartialEq, Eq, Debug)] pub struct TileFlags(u8);   // FLIP_X = 1, FLIP_Y = 2, TRANSPOSE = 4
impl Tile {
    pub const EMPTY: Tile;
    pub fn new(id: u16, flags: TileFlags) -> Tile;   // id 0 drops the flags: an empty cell has exactly one spelling
    pub fn id(self) -> u16; pub fn flags(self) -> TileFlags; pub fn is_empty(self) -> bool;
}
impl TileFlags { pub fn orientation(self) -> Orientation; }
/// Image-space operations, in this order: transpose (swap the image's x and y), then flip x, then flip y (the Tiled order).
pub struct Orientation { pub transpose: bool, pub flip_x: bool, pub flip_y: bool }

pub struct Chunk {                      // a Value kind for reflection (D5)
    pos: IVec2,                         // chunk coordinate
    cells: Box<[Tile; CHUNK_CELLS]>,    // 4 KiB
    count: u16,                         // non-empty cells; 0 means the chunk can be pruned
    stamp: u64,                         // XOR over non-empty cells of mix(index, tile): see "Change detection"
    ring: u64,                          // the same hash over the 124 cells on the chunk's border only
}

#[derive(Clone, Debug)] #[cfg_attr(feature = "reflect", derive(Reflect))]
pub struct TileLayer {
    pub name: String,            // unique in the map; "ground" for the default layer
    pub visible: bool,           // true
    pub level: i16,              // isometric height level, 0, becomes SpriteDraw.height. Ignored in the other modes (`IgnoredField` is recorded for a non-zero level there)
    pub render_layer: i16,       // SpriteDraw.layer, default 0
    pub z: f32,                  // depth base inside the render layer, 0.0
    pub sort: LayerSort,         // Flat (default): the layer is one depth plane (depth = z). Sorted: the camera's depth mode orders each tile by its ground point (see "Draw output")
    pub tint: Color,             // multiplies each tile; alpha is the layer's opacity. White
    pub parallax: Vec2,          // (1, 1), becomes SpriteDraw.parallax. Below 1 the layer moves slower than the camera (sidescroller backgrounds); ignored in the other modes
    pub collides: bool,          // false. Only a collides layer feeds the kind grid
    pub mask: u32,               // camera layer mask, 1
    #[cfg_attr(feature = "reflect", reflect(hidden))] pub chunks: Vec<Chunk>,   // sorted by (pos.y, pos.x), unique
}
pub enum LayerSort { Flat, Sorted }

#[derive(Clone, Debug)] #[cfg_attr(feature = "reflect", derive(Reflect))] #[cfg_attr(feature = "plugin", derive(Component))]
pub struct Tilemap {
    pub mode: MapMode,                 // TopDown (default), Sidescroller, Isometric
    pub cell_size: Vec2,               // world (ground) units per cell, for collision, placement and editing: (16, 16) top-down and sidescroller, (1, 1) isometric
                                       // There is NO isometric tile size or level height here: those are the camera mode's (`Isometric { tile, level_height }`)
    pub bounds: Option<CellBounds>,    // None: unbounded. Some: paint and flood fill refuse cells outside it
    pub tileset: TileSet,
    pub layers: Vec<TileLayer>,        // 1 to MAX_LAYERS; the first is drawn first
}
pub enum MapMode { TopDown, Sidescroller, Isometric }
pub struct CellBounds { pub min: IVec2, pub max: IVec2 }   // inclusive on both ends
```

**The tileset** (an inline value, edited by the generic tools):

```rust
pub struct TileSet {
    pub image: Option<Guid>,         // the atlas; resolved to a texture by the facade glue (as `Sprite.image`)
    pub tile_size: UVec2,            // texels per tile, (16, 16)
    pub footprint: UVec2,            // texels the cell's ground footprint covers inside a tile's art. (0, 0) means tile_size.
                                     // A 16 by 32 tree tile in a 16 by 16 cell has footprint (16, 16); an isometric 32 by 48 block has (32, 16)
    pub columns: u32,                // atlas columns, >= 1
    pub count: u32,                  // tiles in the atlas, 0..=65,535. Tile id n (1-based) is atlas index n - 1
    pub margin: u32, pub spacing: u32,   // texels around the atlas and between tiles
    pub tiles: Vec<TileDef>,         // sparse: only tiles that name or change something; sorted by id
    pub autotiles: Vec<AutotileGroup>,
    pub collision: Vec<KindDef>,     // the game's kinds (16 and above) and overrides of built-ins 1 to 6; sorted by kind
}
pub struct TileDef { pub id: u16, pub name: String, pub kind: u16, pub offset: IVec2 }  // name "" = unnamed; offset: texels the art is shifted (x right, y up)
```

- **Atlas math.** Tile id `n` is at column `(n - 1) % columns`, row `(n - 1) / columns` counted from the **top** of the image, and its texel rectangle (top-left origin, as `Sprite.rect`) starts at `margin + col * (tile_size.x + spacing)`, `margin + row * (tile_size.y + spacing)`. `TileSet::atlas_rect(id) -> Option<Rect>` is pure. The glue checks the rectangle fits the image (`TextureStore::size(guid)`); one that does not draws nothing and counts `missing` in the stats.
- **Names** are unique across tiles and autotile groups; an agent paints by name (`"grass"`) or by id. A name is validated as non-empty ASCII `[A-Za-z0-9_-]`, at most 48 bytes.
- **Per-tile quad size** in world units is `tile_size * scale`, where the scale per axis is `target_footprint / footprint`: `target_footprint` is `cell_size` in the orthogonal modes and the camera's isometric `tile` (`IsoView.tile`, passed to `collect`) in isometric. So a 16-texel tile in a 16-unit cell is 1:1, and the same art in a 32-unit cell is 2:1, with no change to `Transform2d::scale` (which physics ignores).

**Validation** is a pure function, `Tilemap::validate() -> Vec<TilemapIssue>`, run by `tilemap_sync` when the component changes and by every command before it succeeds. An invalid part is **skipped and reported, never drawn or collided**, so a bad tile cannot make physics reject thousands of colliders:

| Issue | Rule | Effect |
|---|---|---|
| `NoLayers`, `TooManyLayers` | 1 to 32 layers | none: the map draws nothing. `tilemap_sync` inserts the default layer "ground" for `NoLayers` |
| `DuplicateLayerName` | names unique | the later layer is renamed `name_2` |
| `UnsortedChunks`, `DuplicateChunk` | chunks sorted and unique | sorted on the next sync, **or earlier by `set_tile` and `apply_paint`** (see "Public API sketch"); chunks are moved, not re-parsed; on a duplicate position the later chunk is dropped |
| `TileOutOfRange { layer, id }` | a cell id above `count` | the cell draws nothing and has kind 0 |
| `BadTileDef` | unsorted or duplicate `TileDef.id`, a name that is empty-after-trim or invalid, a duplicate name | the offending def is ignored |
| `BadAutotile { name }` | see "Autotile" | the group is ignored: its base tile draws as itself |
| `BadKind { kind }` | non-finite or negative friction or restitution, a polygon that is not 3 to 8 points, convex, counter-clockwise and inside the unit square, a duplicate kind row | the kind is treated as absent: cells of it have no collider |
| `UnknownKind { kind }` | a `TileDef.kind` that is non-zero and in no row (built-in or user) | the cells have kind 0 |
| `MapTransform` | a map entity with a scale other than 1 in any mode (physics ignores `Transform2d::scale`, physics-2d.md), or a rotation other than 0 in any mode (the draw and the parallax cull use the translation only) | recorded by the plugin; the glue draws the map by its translation only (scale, and the rotation named here, ignored), and colliders follow the entity as physics does |
| `IgnoredField { layer, field }` | a layer with a non-zero `level` in a map that is not isometric, or a `parallax` other than `(1, 1)` in a map that is not a sidescroller (both fields are ignored there) | recorded by `validate`; nothing is repaired and the value is kept |
| `IsoCellSize` | an isometric map whose `cell_size` is not `(1, 1)` (the isometric camera takes ground positions in cells, `render-2d-breadth.md`) | recorded; nothing is repaired |
| `NoIsometricCamera` | an isometric map whose map's camera ("How the glue builds a `SpriteDraw`") is missing or not isometric, so the map has no `IsoView` and `collect` returns early (`CollectStats.iso_missing`) | **recorded by the glue (TG2), not by `validate`**, like `MapTransform` and `IsoCellSize`: once per map (no per-frame repeats) in `TilemapStats.issues`, so also in `tilemap_get_info`, and cleared the first frame an isometric camera supplies `iso`. Nothing is repaired; the map draws nothing meanwhile |
| `TransposeNotSquare` | a transposed tile whose quad is not square. **Decided at draw time by `draw.rs` (TM3), not by `validate`** (in isometric the quad depends on `IsoView.tile`; "Draw output" has the rule) | drawn without the transpose; counted in `CollectStats.transpose_dropped`, not listed in `TilemapStats.issues` |

Issues are counted and the first 32 distinct ones are kept in `TilemapStats.issues` (message and map entity).

### Change detection: stamps

Every consumer (the visual cache, the kind grid, the facade's collider sync) needs to know which chunks changed since it last looked. The chunk keeps a **stamp**, a 64-bit hash of its contents:

```
mix(i, t)   = splitmix64((i as u64) << 32 | t.0 as u64)         // a fixed bijective scramble, no random state
stamp       = XOR over non-empty cells of mix(index, tile)       // an empty cell contributes 0, so an empty chunk has stamp 0
Chunk::set  : stamp ^= mix(i, old) ^ mix(i, new)  (a term is 0 when its cell is empty); if i is a border cell, ring is updated the same way
```

- A write costs two scrambles (about 4 ns) and is the only bookkeeping `set_tile` does. **Equal contents have equal stamps**, so an undo that restores a chunk restores its stamp, and a cache hit follows.
- A consumer stores `(chunk position, stamp it saw)`. `MapCache::sync` walks the layer's chunks and the consumer's list **together** (both sorted, a two-pointer merge, O(chunks) integer compares, no hashing), and acts on a chunk whose stamp differs, is new, or is gone. A map whose component has not changed this frame is not visited.
- **Why it is safe against every write path:** a chunk written by `set` updates its stamp. A chunk replaced through reflection (`ecs_set_field` on `layers[0].chunks[3]`, a scene load, `apply`, undo of a component edit) is a **new `Chunk` built by `Chunk::parse`**, whose stamp is computed from its content. There is no write that changes cells without changing the stamp, because the cell array is private and `Chunk` is a Value kind (D5). The 64-bit stamp collides with probability about 2^-64 per pair of different contents; a collision only delays a rebuild to the chunk's next change.
- **The visual cache also depends on the neighbours and the tileset** (autotile looks at the 8 surrounding cells, which for a border cell lie in another chunk). Its key is `(own stamp, neighbour key)`, where the neighbour key is the XOR of the `ring` hashes of the 8 neighbouring chunks (each rotated by its direction so two neighbours cannot cancel); it is computed only for a map whose tileset has an autotile group, and only for visible chunks. The cache also stores the **tileset fingerprint** it was built under: `MapCache::sync` recomputes `TileSet::fingerprint()` (a std `DefaultHasher::new()` hash over the whole `TileSet`, computed once per `Changed` component, a few microseconds), and when it differs it flushes every visual cache (`SyncReport.tileset_changed`). So an edit to an autotile group, a `TileDef` or the atlas re-resolves the whole map (D3), and nothing else does.
- **The kind grid depends on the collides layers, in order, and on the tile-to-kind table.** Its key folds the chunk stamps of the `collides` layers **in layer order, with each layer's index**: `key = 0; for each collides layer i in ascending index { key = (key ^ stamp_i ^ i).wrapping_mul(0x9E37_79B9_7F4A_7C15) }`, where a layer with no chunk there contributes stamp 0 but still its index. Multiplication between steps makes the key order-sensitive, so a `tilemap_layer Move` (or two paints that swap tiles between collides layers) changes it, and the grid is rebuilt against the new priority. The key also includes `TileSet::kind_fingerprint()` (a hash of the `(id, kind)` pairs of `tiles`), so a `TileDef.kind` edit rebuilds every grid.
- **Per-layer caches follow layers by name.** The visual cache keeps one entry per layer name (names are unique, `DuplicateLayerName`), not per index, so `Move` re-associates them and loses nothing; `Remove` drops the entry on the next sync; a rename is a drop and a rebuild (the cache holds only tile ids and cells, never layer settings, so a `visible`, `tint` or `parallax` edit invalidates nothing).
- **The collision table has its own fingerprint.** `TileSet::rows_fingerprint()` hashes `TileSet.collision` only (shapes, `sensor`, friction, restitution, `memberships`, `filter`). When it changes, `MapCache::sync` records a `ChunkChange` for **every chunk that has any collision cell**, even though no grid changed, so the glue re-checks each collider against its row (see "Collision kinds and collider output").

### Chunk text spelling and the text round trip

`Chunk` reflects as a `Value` of repr `String`, with the stable name `exitium_tilemap::Chunk` (so the schema hash sees a string, like `Guid` sees a `u128`). Its text is **one line per chunk**:

```
"<cx>,<cy>;<row0>/<row1>/.../<row31>"          row 0 is the LOWEST y (the same order as the cell array)
row    = token { " " token }                    tokens cover exactly 32 cells
token  = <id> [ <flags> ] [ "*" <run> ]         id: decimal 0..=65535; flags: any of x y t, in that order; run: decimal 1..=32 (the writer emits only 2..=32)
```

`x` is `FLIP_X`, `y` is `FLIP_Y`, `t` is `TRANSPOSE`. A run never crosses a row. The writer emits **maximal runs**, so the text is canonical (`write(parse(write(x))) == write(x)`), and an empty chunk is `"0,0;0*32/0*32/.../0*32"`. A scene excerpt (illustrative, one chunk of a ground layer with a 4-tile stripe):

```
Tilemap(
  mode: TopDown,
  cell_size: (x: 16.0, y: 16.0),
  layers: [
    (
      name: "ground",
      chunks: [
        "0,0;1*32/1*32/.../2*4 0*28",
      ],
    ),
  ],
)
```

`Chunk::parse` is the validating constructor (`set_value`, `apply`, `FromReflect` and both decoders end in it). It **accepts** non-canonical spellings and rewrites them on the next write (`7*1` for `7`, or `5 5` for `5*2`: a run of 1, and runs that are not maximal). It rejects, with the column of the bad token in the message: not 32 rows, a row that is not 32 cells, a run of 0 or above 32 (`*0` is an error), an id above 65,535, flags in the wrong order or repeated, a non-zero flag on id 0, a chunk coordinate beyond 32,768, and a text longer than **16,384 bytes**. The cap comes from the grammar: the writer's worst case is a chunk with no runs, 5-digit ids and all three flags, `-32768,-32768;` (14 bytes) plus 32 rows of 32 tokens of 8 bytes with 31 spaces (287) plus 31 slashes = **9,229 bytes**, and the longest non-canonical text the parser accepts (every token spelled `<5 digits>xyt*1`) is 11,277 bytes. A test pins both: the 9,229-byte chunk round-trips, and a 16,385-byte text is rejected. The text format's usual line layout applies (a list of strings longer than 8 items is broken, one chunk per line, trailing commas).

The **binary** format (`exitium_serial`, `serial-binary-format.md`; `exitium_save` wraps it) writes the string. That is larger than the raw cells but compresses well and the format needs no tilemap code. A run-length spelling of a 1,000 by 1,000 map with an average run of 4 is about 1 MB of text.

### Projections and the three modes

```rust
pub struct Projection { pub mode: MapMode, pub cell_size: Vec2, iso: Option<IsoView> }   // `iso` is private (read it with `iso()`): only `Tilemap::projection` builds a `Projection`, and it never builds an isometric one without an `IsoView`, so `iso` is `Some` whenever `mode` is `Isometric`
/// A plain copy of the active camera's `CameraMode::Isometric { tile, level_height }` (`render-2d-breadth.md`); this crate
/// cannot name render types (C1), so the facade glue and the editor fill it from the camera. It has NO `Default`: the camera
/// mode owns the one default, so an `IsoView` exists only when an isometric camera is active (`Option<IsoView>` elsewhere).
/// A headless test builds the camera mode explicitly and copies its two fields.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IsoView { pub tile: Vec2, pub level_height: f32 }
impl Projection {
    pub fn iso(&self) -> Option<IsoView>;                   // the view this projection was built with; Some for an isometric map
    pub fn cell_to_ground(&self, cell: IVec2) -> Vec2;      // the cell's lower-left corner in world ground units: cell * cell_size
    pub fn ground_to_cell(&self, ground: Vec2) -> IVec2;    // floor(ground / cell_size)
    pub fn project(&self, cells: Vec2) -> Vec2;             // input in CELL units (not ground units). Orthogonal modes: cells * cell_size. Isometric: below
    pub fn unproject(&self, screen: Vec2) -> Vec2;          // the exact inverse of project, in cell units
    pub fn screen_to_cell(&self, screen: Vec2) -> IVec2;    // floor(unproject(screen))
}
```

**Isometric** (the convention of `render-2d-breadth.md`, merged as #287, which is the authority: if the two ever differ, the camera's is right and this spec is amended; open question 1 records the reconciliation). `tile` and `level_height` are **the camera mode's**, read through `IsoView`; the map defines neither, and neither does this crate's `IsoView`, which has no `Default`, so there is one setting with one default, the camera mode's (`(32, 16)` and `16.0`). The projection takes **cell units** `u` (not ground units):

```
project:   screen = ((u.x - u.y) * tile.x / 2,  -(u.x + u.y) * tile.y / 2)       // screen y is up
unproject: u.x = s.x / tile.x - s.y / tile.y ,  u.y = -s.x / tile.x - s.y / tile.y
lift(h)    = h * level_height                    // screen units up, for a height of h levels; added AFTER project
nearness   = u.x + u.y   (isometric),   -ground.y   (the other modes)      // larger is nearer the viewer and drawn later
```

**How the map's `cell_size` relates to the camera's cell units.** The isometric camera takes entity translations as positions in cells. A map's world position of a cell is `cell * cell_size`, so for a tile, a character and a collider to share one coordinate, an isometric map uses `cell_size = (1, 1)` (the default of `Tilemap::new(Isometric)`; any other value is recorded as `IsoCellSize`, and nothing is rescaled). A game that wants larger world units for physics scales with physics' `units_per_meter`, not with `cell_size`. In the other modes `cell_size` is the world size of a cell, and the camera has no cell unit.

Logical +x runs **right and down** on screen, logical +y **left and down**, and a larger `x + y` is **nearer** (lower on screen, drawn later). The cell `(0, 0)` is the diamond centred on `project((0.5, 0.5))`, with its far corner at the origin and its near corner at `(0, -tile.y)`. `project` is linear, so a map entity's own translation projects the same way; an isometric map entity must have rotation 0 and scale 1 (`MapTransform`).

```rust
impl Projection {
    pub fn lift(&self, height: f32) -> f32;       // height * iso.level_height; isometric only (the camera's top-down `level_height` is the camera's), else 0
    pub fn nearness(&self, ground: Vec2) -> f32;  // the rule above; the renderer's YSort and Iso depth terms use the same one
}
```

**Who supplies the `IsoView`.** Always a camera, never this crate. The glue takes it from the map's camera (the rule in "How the glue builds a `SpriteDraw`"); the editor takes it from its **scene camera**. For an isometric map with no isometric camera there is no `IsoView`, so `Tilemap::projection(None)` is `None`, and the editor shows the `NoIsometricCamera` reason (the validation row) in place of a hover cell, a grid overlay or a brush preview, instead of inventing a default. Because `Projection` can only be built by `projection`, `project`, `unproject`, `screen_to_cell`, `lift` and `nearness` never see an isometric map without its view.

**Height in levels.** `TileLayer.level` is the layer's height in levels. The tilemap passes it as `SpriteDraw.height`; **the camera** (not the tilemap) converts it to a screen offset `lift(height)` after projecting the ground point, which is how a lift in screen units can be applied without touching the ground-plane transform that physics reads. `Projection::lift` exists so the editor's overlays and tests compute the same offset.

**Which modes apply `height` and `parallax`.** Render applies `SpriteDraw.height` in `TopDown` and `Isometric` (a screen offset `height * level_height` and a depth term; `Sidescroller` ignores it) and `SpriteDraw.parallax` in every mode (`render-2d-breadth.md`). The tilemap uses less, by choice: the glue sets `height` from `TileLayer.level` only in an isometric map and `parallax` from `TileLayer.parallax` only in a sidescroller map, and leaves `0` and `ONE` elsewhere, which is what `IgnoredField` records. Setting them in the other modes later needs no change to render. It changes this crate in three places, all additive and not in the MVP: the glue rule, `IgnoredField`, and, for a top-down `level`, an `IsoView`-like copy of `CameraMode::TopDown { level_height }` and the lift growth of the cull ("Draw output").

What each mode means for the crate:

| | TopDown | Sidescroller | Isometric |
|---|---|---|---|
| Grid | orthogonal, `cell_size` | orthogonal, `cell_size` | orthogonal in the ground plane (cells); drawn through the camera's projection |
| Draw pivot and anchor | cell lower-left; anchor `(-offset.x / tile_w, -offset.y / tile_h)` | same | the footprint centre; anchor `((tile_w / 2 - offset.x) / tile_w, (footprint.y / 2 - offset.y) / tile_h)` (the footprint sits at the bottom of the art, centred horizontally; taller art grows up) |
| Depth | the camera's `YSort` by the pivot's ground y (a `Sorted` layer interleaves with characters; a `Flat` layer is one `render_layer` plane) | `Z`; layers order by `render_layer` | the camera's `Iso` by `u.x + u.y` of the pivot |
| `SpriteDraw.height` | 0 | 0 | `TileLayer.level` |
| `SpriteDraw.parallax` | `ONE` | `TileLayer.parallax` | `ONE` |
| Typical layers | floor (Flat), walls and trees (Sorted), roofs (Flat, above) | background (parallax 0.5, Flat), ground (collides), foreground | one layer per height level, each Sorted |
| Collision | merged boxes of the kind grid | boxes and 45 degree slopes | merged boxes of the **ground** grid; heights are the game's rule (use kinds with `memberships` per height, open question 9) |

In the anchor formulas `tile_w` and `tile_h` are `tileset.tile_size`, `footprint` is `TileSet.footprint` (the whole tile size when `(0, 0)`), and `offset` is `TileDef.offset` (the art shifted by `offset` texels, so the pivot moves the opposite way inside the art). The depth rule itself is SP12's (#148) and is applied by the camera to the sprite's ground point; this crate guarantees the pivot is the footprint's ground point (so a tile and a character sort by the same rule) and exposes `Projection::nearness` as that rule for tests and overlays.

### Autotile

An **autotile group** makes one painted tile stand for a family of edge and corner variants.

```rust
pub struct AutotileGroup {
    pub name: String,                // unique with the tile names
    pub kind: AutotileKind,          // Edge16 or Blob47
    pub base: u16,                   // the tile id the author paints; its variants are drawn in its place
    pub first: u16,                  // variant i is tile id first + i, when `variants` is empty
    pub variants: Vec<u16>,          // optional explicit ids; if non-empty its length must equal the kind's count (16 or 47). 0 means "use base"
    pub joins: Vec<u16>,             // other base ids that count as a neighbour of this group (a path that joins a road)
}
pub enum AutotileKind { Edge16, Blob47 }
```

- **Which cells are resolved.** Only a cell holding a group's `base` id is re-resolved. A cell holding any other id, including one of the group's own variant ids, is drawn **as painted** (so an author can hand-place a particular variant and it is kept).
- **Neighbour test** for a re-resolved cell: a neighbouring cell counts if its id is the group's `base`, one of the group's own variant ids, or in `joins` (flags ignored). An empty cell and a cell in a chunk that does not exist do **not** count. The test uses the cell's own layer only.
- **Edge16** looks at N, E, S, W (N is +y): `mask = N*1 + E*2 + S*4 + W*8`, index 0 to 15, 16 variants.
- **Blob47** looks at 8 neighbours: `mask = N*1 + NE*2 + E*4 + SE*8 + S*16 + SW*32 + W*64 + NW*128`. A corner bit counts only if **both** adjacent edge bits are set (`NE` needs `N` and `E`), which leaves 47 distinct masks. The variant index is the mask's rank in the ascending list of those 47 values (`BLOB47_MASKS: [u8; 47]`, a `const` built by the same rule, with `blob47_index(mask) -> u8` through a 256-entry table). A test pins the count at 47, that all 256 raw masks reduce to a listed one, and that the rank-0 variant is the isolated tile.
- **Validation** (`BadAutotile`): `base` in `1..=count`; the id range `first..first + n` or every explicit variant inside `1..=count`; `base` is not another group's `base`; **the variant id sets of two groups (the range `first..first + n` or the explicit list) do not overlap, and no group's variant set contains any group's `base`** (so every id belongs to at most one group, and the ambiguity cannot arise); `joins` ids in range; a name that is valid and unique. The author lays the atlas out in mask-rank order (the common export order of tileset tools); an agent states `first` and the group is complete.
- The resolved tile **keeps the painted cell's flags**. Resolution is O(8) lookups per cell and happens only in the visual rebuild (D3); a tileset with no group never looks at a neighbour.

### Collision kinds and collider output

**Kind values.** A kind is a `u16`:

| Kind | Name (const) | Shape | `sensor` | Notes |
|---|---|---|---|---|
| 0 | `KIND_NONE` | | | no collider |
| 1 | `KIND_SOLID` | `Box` | no | the default wall and floor |
| 2 | `KIND_SLOPE_FLOOR_RISING_RIGHT` | triangle `(0,0) (1,0) (1,1)` | no | solid below the line that rises toward +x |
| 3 | `KIND_SLOPE_FLOOR_RISING_LEFT` | triangle `(0,0) (1,0) (0,1)` | no | rises toward -x |
| 4 | `KIND_SLOPE_CEILING_FALLING_RIGHT` | triangle `(1,0) (1,1) (0,1)` | no | solid above the line that falls toward +x |
| 5 | `KIND_SLOPE_CEILING_FALLING_LEFT` | triangle `(0,0) (1,1) (0,1)` | no | falls toward -x |
| 6 | `KIND_SENSOR` | `Box` | **yes** | a hazard or trigger zone |
| 7 to 15 | | | | reserved for the engine |
| 16 to 65,535 | | the game's, from `TileSet.collision` | | one row per kind |

Points are in tile-local unit space (`[0, 1]` on both axes, y up), **counter-clockwise**, and only 45 degrees, because the character controller promises ramps up to `max_slope_climb` and nothing steeper (physics-2d.md "Slope angles are signed in rapier 2D"). A steeper surface is a `Box` wall. The glue scales points by `cell_size`.

```rust
pub struct TileCollision {
    pub shape: TileShape,            // Box, or a polygon
    pub sensor: bool,                // false
    pub friction: f32,               // 0.5, >= 0
    pub restitution: f32,            // 0.0, >= 0
    pub memberships: u32,            // 1
    pub filter: u32,                 // u32::MAX
}
pub enum TileShape { Box, SlopeFloorRisingRight, SlopeFloorRisingLeft, SlopeCeilingFallingRight, SlopeCeilingFallingLeft, Polygon(Vec<Vec2>) }
pub struct KindDef { pub kind: u16, pub collision: TileCollision }
impl TileShape { pub fn is_box(&self) -> bool; pub fn points(&self, cell_size: Vec2, out: &mut Vec<Vec2>); }   // polygon points relative to the cell CENTRE, ground units
```

`friction`, `restitution`, `memberships` and `filter` are plain numbers because **this crate cannot name physics' `Material` or `CollisionLayers`** (C1); the glue builds `Material { friction, restitution, ..Default }` and `CollisionLayers { memberships, filter }` from them. A row in `TileSet.collision` with `kind` 1 to 6 overrides that built-in (a bouncy floor); `CollisionTable::get(kind)` is the one lookup and `CollisionTable::row_hash(kind) -> u64` the hash of its row (0 for a kind with no row). A one-way platform is a user kind whose `memberships` is the bit the game gives its character controller's `one_way_layers`. A **tile's kind ignores its orientation flags** (a mirrored slope is a different tile id with the mirrored kind; open question 7).

**The kind grid.** For each chunk position, the cell's kind is the kind of the first non-empty tile found from the **last** `collides` layer to the first, with a non-zero `TileDef.kind` (a decoration tile of kind 0 on a top layer lets the layer below show through for collision). `MapCache::sync` rebuilds a chunk's grid only when its key changed (see "Change detection"), in O(1024 * collides layers). The grid is `[u16; 1024]`, 0 meaning no collision, row 0 the lowest y.

**What an edit sends.** Nothing is queued and no cell list exists. A write updates the chunk's stamp. When `tilemap_sync` runs (once per frame in `PostUpdate`, for a changed map), it rebuilds the kind grid of each chunk whose key changed (the ordered layer stamps and the tile-to-kind fingerprint, see "Change detection"). It records a `ChunkChange { pos, kinds_stamp }` in **two cases**: the rebuilt grid differs from the old one (`kinds_stamp` is the grid's own hash, and 0 when the chunk has no collision cell left, with an entry for a chunk that vanished), or `TileSet::rows_fingerprint()` changed since the last sync, in which case every chunk with a collision cell records one even though its grid is equal (a `friction` or `sensor` edit, a built-in override, a new `Polygon`). The glue drains these with `MapCache::take_collision_changes`. **However many edits touched a chunk in a frame, the glue sees at most one change for it**, always against the final state, and a visual-only edit (a flower tile of kind 0, whose grid stays equal) produces none. So the work the facade does per edit is exactly physics-2d.md's per-edit budget: re-merge, diff, `Commands`.

**The collider plan.** `plan_colliders(&ChunkKinds, &CollisionTable, &mut ColliderPlan)` is the masking of physics-2d.md constraint 4, done where the kinds live:

```rust
pub struct ChunkKinds<'a> { pub pos: IVec2, pub cells: &'a [u16; CHUNK_CELLS], pub stamp: u64 }
pub struct ColliderPlan { pub merge_cells: Vec<u16>   /* 1024: kinds whose shape is Box, others 0 */, pub specials: Vec<SpecialCell> }
pub struct SpecialCell { pub cell: UVec2, pub kind: u16 }     // one per non-Box cell, in row-major order
```

The glue then (per changed chunk, TG3): calls `CellMerger::merge(&CellGrid { width: 32, height: 32, cells: &plan.merge_cells }, &mut rects)`, builds each `CellRect` into a child collider of the chunk's host entity (below), and builds each special into its own child with a `ConvexPolygon` from `TileShape::points`. It diffs against the host's existing children by `(x, y, width, height, kind, row_hash)` for boxes and `(x, y, kind, row_hash)` for specials, where `row_hash = CollisionTable::row_hash(kind)` is a hash of the kind's whole `TileCollision` row (shape, `sensor`, friction, restitution, `memberships`, `filter`) and each child stores the hash it was built from. It keeps the children whose key is unchanged and spawns or despawns the rest, so a row edit replaces exactly the colliders of the kinds it touched, while a merge that did not change is kept. Merging stays inside one chunk, so boxes of neighbouring chunks meet edge to edge (open question 4).

**The chunk host.** One entity per chunk that has any collider, a **child of the map entity**, with `Transform2d` at the chunk's lower-left ground corner and a reflected component `TileChunkHost { map: Entity, chunk: IVec2 }` (`custom(derived = true)`). Its children are the colliders (`Collider`, no `RigidBody`: static colliders, physics-2d.md). Hosts and colliders are spawned by the glue at run time and carry no `SceneMember`, so a scene save never writes them; they are rebuilt from the map after a load. A map whose subtree is respawned by an undo gets its hosts back from the snapshot, and the glue **adopts** them (one host per `(map, chunk)`; an extra one is despawned and counted).

### Draw output

```rust
pub struct TileDraw {
    pub pivot: Vec2,        // map-local GROUND position of the quad's pivot: the cell lower-left (orthogonal) or the cell centre (isometric)
    pub anchor: Vec2,       // the pivot inside the quad, (0,0) lower-left to (1,1) upper-right (formulas in "Projections and the three modes")
    pub size: Vec2,         // quad size in world units (see "Per-tile quad size")
    pub rect: Rect,         // the atlas sub-rectangle in texels, top-left origin
    pub flags: TileFlags,   // orientation, to be folded into the transform and Flip by the glue
    pub layer: u16,         // index into Tilemap::layers: the glue reads render_layer, z, tint, mask and sort from it
    pub height: f32,        // the layer's level as SpriteDraw.height, in levels (isometric), else 0
}
```

There is no depth, `sort` or `lift` in a `TileDraw`: the camera derives depth from the sprite's ground point (`pivot` after the map transform) and `height`, and converts `height` to the screen lift `height * level_height` (the camera mode's own `level_height`) (see "Projections and the three modes"). The parallax factor is read from the layer by the glue.

`MapCache::collect(&mut self, map: &Tilemap, view: &CollectView, out: &mut Vec<TileDraw>) -> CollectStats` appends the tiles of every visible chunk of every visible layer, in layer order, then chunk `(y, x)` order, then row-major cell order (deterministic). **Every field of `CollectView` is in world ground space except `iso`**: `view.rect` is the camera's visible rectangle in the camera's world units (`visible_rect()`: ordinary ground units, and **cells** in `Isometric`, where it is the bounding box of the screen corners unprojected by the camera, an enlarged rectangle that bounds the rotated diamond region, not its exact shape), `view.focus` is the **map's camera's** world-space centre (the `C` that the camera uses; the camera is chosen by the rule in "How the glue builds a `SpriteDraw`"), `view.origin` is the **map's world translation** (`GlobalTransform2d`; scale and rotation are ignored, see `MapTransform`), and `view.iso` is the camera mode's isometric `tile` and `level_height` (used for the isometric quad size; the cached visuals do not depend on it, so a camera change invalidates nothing). `TileDraw.pivot` stays **map-local**; the glue adds `origin` when it places the sprite.

**Culling is per layer, with the map transform applied explicitly.** A tile of map-local ground position `p` is drawn at the world position `origin + p`; in a sidescroller map a layer with `parallax` `f` is then shifted by the camera to `origin + p + (1 - f) * focus` (the camera adds that offset to every parallax sprite, `render-2d-breadth.md`). The tile is on screen when that position is inside `view.rect`, so the layer's own **map-local** view is

```
local_view(layer) = view.rect - view.origin - (1 - f) * view.focus        // per axis; f = (1, 1) gives view.rect - view.origin
```

Every mode other than sidescroller uses `f = (1, 1)`, whatever `TileLayer.parallax` says (`IgnoredField`). `collect` then grows each layer's local view by the tileset's largest overhang (art taller or wider than its footprint) so a tall tile whose base is just outside the view still draws, and in an isometric map by the layer's lift as well (below). A stale visible chunk is rebuilt lazily inside `collect`, so a map nobody looks at costs nothing after the first frame. Layers with `visible == false`, an `a == 0` tint, or no overlap with their own local view contribute nothing.

**Isometric growth: overhang and lift.** The local view is in cells, but a tile's art and its lift are in screen units, so `collect` converts both, using `iso = view.iso` (`Some` here: with `None`, an isometric map returned early, see "The map's camera"). Let `local` be `local_view(layer)` with `f = (1, 1)`, `q` the quad size of a tile (`tile_size * iso.tile / footprint`) and `a` its anchor.

```
reach  = max over the tileset's tiles of max(q.x * max(a.x, 1 - a.x), q.y * max(a.y, 1 - a.y))   // screen units: the farthest the art extends from its pivot
m      = reach / iso.tile.x + reach / iso.tile.y                                                // the same distance as cells, on each ground axis (a screen vector (sx, sy) spans |sx| / tile.x + |sy| / tile.y cells per axis)
d      = lift(layer.level) / iso.tile.y                                                         // cells along (+1, +1): ground point g - (d, d) projects where g lifted by lift(level) does
view_L = local, its max x and max y edges grown by max(d, 0), its min x and min y edges grown by max(-d, 0), then every edge grown by m
```

A tile at level `L` draws `L * level_height` higher, so one whose ground point lies below the view's bottom edge (a larger `x + y` than anything in `local`) can still be on screen; without `d` it would pop in late at the bottom. A negative level sinks the tile and grows the min edges instead. The cull is per layer, so each layer grows by its own lift; the largest is the highest level's lift, which is the most any layer can need. `reach` is found once per tileset fingerprint and `iso.tile`, not per tile per frame. It is a bound, not the exact quad box, because a cull that keeps a few extra chunks only costs time and one that drops a visible tile is a bug. The orthogonal modes need no `d`: the tilemap sets no `height` there ("Which modes apply `height` and `parallax`").

The per-chunk cache holds `VisualTile { cell: u16, tile: u16, flags: u8 }` (the autotile-resolved id and the cell's flags) for the chunk's non-empty cells; `collect` turns each into a `TileDraw` with a few multiplications.

**How the glue builds a `SpriteDraw`** (TG2; render-v1.md `SpriteDraw::new` then field assignment, because the type is `non_exhaustive`):

- `texture` is `TextureStore`'s handle for `tileset.image`; `rect` is `Some(draw.rect)`; `size`, `anchor`, `layer` (`TileLayer.render_layer`), `mask` and `tint` (the layer's tint) come from the draw item and its layer.
- `transform` places the pivot: the map's `GlobalTransform2d` translation (`view.origin`; scale and rotation are ignored, `MapTransform`) plus `draw.pivot`, in the **ground plane** in every mode. In isometric the camera projects it (`render-2d-breadth.md` D1); the glue never calls `Projection::project`.
- `height` is `draw.height` (the `SpriteDraw.height` field of `render-2d-breadth.md`); `parallax` is `TileLayer.parallax` in a sidescroller map and `ONE` in the other modes.
- **Depth:** a `Flat` layer sets `depth = z` and sits on its own `render_layer` plane; a `Sorted` layer sets `depth = z` too and lets the camera's depth mode order the tiles by their ground point (`YSort` or `Iso`, SP12). Render has no per-plane opt-out from ground sorting: a `Flat` layer's tiles are ordered by ground point inside their plane too, which is the right order for overlapping art, and `layer` wins over depth, so the plane never interleaves with another. TG2 waits for the SP12 depth-sort issue, not for a decision.
- **`sort_offset` stays zero.** A tile's sort point is its pivot, the footprint centre, which the camera already takes as the ground point `g` (`render-2d-breadth.md` "Depth"). A tile covers one cell, and an object that covers several is several tiles, each sorted by its own cell, which is how isometric art is cut (a two-cell wall is two diamonds of art; a character behind either half is ordered by that half's `x + y`). A single big sprite that needs one sort point is an entity with a `Sprite` and its `sort_offset`, not a tile. If a tileset later needs one tile with art over several cells, the additive field is `TileDef.sort_offset: Vec2`, in the mode's ground units (cells in isometric), default zero, and the glue sets `SpriteDraw.sort_offset = tile.sort_offset`, so the sort point is `pivot + sort_offset`: for a wall whose art spans cells `(0, 0)` and `(1, 0)`, the pivot is the first cell's centre `(0.5, 0.5)` and the offset `(1, 0)` moves the sort point to the nearer cell's centre `(1.5, 0.5)`. Nothing in the MVP sets it, and `TileDraw` has no such field.
- **Orientation:** `Orientation` becomes `Flip` and, for `transpose`, a quarter turn about the quad centre, which needs a square quad. `TransposeNotSquare` is decided at draw time by `draw.rs` (TM3), not by `validate`: in isometric the quad depends on `IsoView.tile`, which the map does not own. The rule: a quad whose `q.x` and `q.y` differ by more than `1e-4 * max(q.x, q.y)` is not square, and a transposed tile of that quad has its `transpose` flag cleared in `TileDraw.flags` and is counted in `CollectStats.transpose_dropped`.
- **The map's camera, and the `CollectView`.** One rule, used wherever this spec says "the main camera": the cameras that draw a map are the active `Camera2d`s whose `layers` share a bit with the `mask` of at least one of the map's visible layers (render-v1.md's item filter), so a HUD or overlay camera that masks the world out never counts. The lowest-`order` of them is **the map's camera**. The `CollectView` has `rect` the union of `visible_rect()` of the map's cameras, as physics' debug draw bounds are (physics-2d.md G1), `focus` the map's camera's world-space centre, `origin` the map's world translation, and `iso` **that same camera's** `CameraMode::Isometric { tile, level_height }`, so `focus` and `iso` never come from different cameras. `iso` is `None` when the camera's mode is not isometric, or when no camera draws the map. An orthogonal map never reads `iso`. **An isometric map given `None` draws nothing:** `collect` returns at once with empty output, touches no cache, and sets `CollectStats.iso_missing`; the glue reads the flag, records `NoIsometricCamera` for the map once, and clears it the first frame `iso` is `Some`. Two cameras of different modes over one map are not supported (their `visible_rect()` units differ), and a second camera with a different centre and a parallax layer may find tiles missing in its pass (open question 10).

### Public API sketch

```rust
impl Tilemap {
    pub fn new(mode: MapMode) -> Tilemap;                          // one layer "ground"; cell_size per mode ((16, 16), or (1, 1) for isometric)
    pub fn projection(&self, iso: Option<IsoView>) -> Option<Projection>;   // None only for an isometric map given no IsoView; an orthogonal map ignores `iso` and is always Some
    pub fn get_tile(&self, layer: usize, cell: IVec2) -> Tile;     // EMPTY for a missing chunk, layer or cell
    /// Checked write: layer exists, |cell| <= MAX_CELL_COORD, inside `bounds`, id <= tileset.count (or 0).
    /// Creates the chunk if needed. Returns the previous tile. Never touches the cache (D4).
    /// Order safety: a hit by binary search is written as is. On a MISS (a chunk is about to be created, which is rare)
    /// it first checks `chunks` is sorted and unique in O(chunks); if not it sorts and de-duplicates (the later chunk
    /// of a duplicate pair is dropped, as sync does) and searches again. So a reflective write that left `chunks`
    /// unsorted can never make a later paint create a duplicate chunk that sync would drop with the painted cells.
    pub fn set_tile(&mut self, layer: usize, cell: IVec2, tile: Tile) -> Result<Tile, TilemapError>;
    pub fn layer_index(&self, name: &str) -> Option<usize>;
    pub fn prune_empty(&mut self) -> usize;                        // drops chunks with count 0; the plugin calls it after a sync
    pub fn used_bounds(&self, layer: usize) -> Option<CellBounds>; // O(chunks)
    pub fn validate(&self) -> Vec<TilemapIssue>;
    pub fn resolve_tile(&self, spec: &TileSpec) -> Result<Tile, TilemapError>;    // name or id, with the flags
}
impl TileSet {
    pub fn atlas_rect(&self, id: u16) -> Option<Rect>;
    pub fn kind_of(&self, id: u16) -> u16;
    pub fn find(&self, name: &str) -> Option<u16>;                 // a tile name, or an autotile group name (its base)
    pub fn collision_table(&self) -> CollisionTable;
    pub fn fingerprint(&self) -> u64;                              // the whole tileset: invalidates visual caches
    pub fn kind_fingerprint(&self) -> u64;                         // the (id, kind) pairs of `tiles`: part of the kind-grid key
    pub fn rows_fingerprint(&self) -> u64;                         // `collision` rows only: forces a ChunkChange for every collider chunk
}

#[derive(Default)] pub struct MapCache { /* per layer: Vec<ChunkCache> sorted like the chunks; tileset tables; fingerprint */ }
impl MapCache {
    pub fn sync(&mut self, map: &Tilemap) -> SyncReport;                                  // fingerprint flush and dead-chunk drop (TM5a); kind grids and rows_changed are filled by TM7
    pub fn collect(&mut self, map: &Tilemap, view: &CollectView, out: &mut Vec<TileDraw>) -> CollectStats;   // per-layer parallax culling
    pub fn take_collision_changes(&mut self, out: &mut Vec<ChunkChange>);
    pub fn chunk_kinds(&self, pos: IVec2) -> Option<ChunkKinds<'_>>;
}
pub struct CollectView { pub rect: Rect, pub focus: Vec2, pub origin: Vec2, pub iso: Option<IsoView> }   // WORLD ground rect, the map's camera's WORLD centre, the map's world translation, that same camera's isometric settings (None unless it is isometric); "The map's camera" defines which camera
pub struct SyncReport { pub kind_rebuilds: u32, pub chunks_dropped: u32, pub tileset_changed: bool, pub rows_changed: bool }
pub struct CollectStats { pub chunks_visible: u32, pub chunks_rebuilt: u32, pub tiles: u32, pub skipped: u32, pub transpose_dropped: u32, pub iso_missing: bool }   // iso_missing: an isometric map was given no IsoView, so collect returned early
```

`TilemapError` is `#[non_exhaustive]`: `NoSuchLayer`, `CellOutOfRange`, `OutsideBounds`, `TileOutOfRange`, `UnknownTile { name, suggestions }`, `TooManyCells { limit }`, `RegionUnbounded { limit }`, `LayerNameTaken`, `TooManyLayers`, `Chunk(ChunkTextError)`. Every one maps to a bus `CommandError` (`validation_failed`, with the path and the limit in `expected` and `found`; an unknown layer name is `invalid_params` with the valid names as the hint).

### Paint operations

`paint.rs` is the standalone core of `tilemap_paint`, so the editor tool, the command and the tests share one implementation:

```rust
pub enum PaintShape {
    Cells { cells: Vec<IVec2> },                       // each cell gets the tile
    Rect { min: IVec2, max: IVec2, hollow: bool },     // inclusive corners in any order; hollow paints the border only
    Line { from: IVec2, to: IVec2 },                   // Bresenham, both ends included
    Flood { origin: IVec2, max_cells: u32 },           // 4-connected cells equal (id and flags) to the origin cell's tile; default max 65,536
    Stamp { origin: IVec2, rows: Vec<String>, legend: Vec<LegendEntry> },
}
pub struct LegendEntry { pub ch: char, pub tile: TileSpec }
pub struct TileSpec { pub id: u16, pub name: Option<String>, pub flip_x: bool, pub flip_y: bool, pub transpose: bool }
pub struct CellPatch { /* (cell, previous tile) pairs, and the chunks it created */ }
pub fn apply_paint(map: &mut Tilemap, layer: usize, shape: &PaintShape, tile: Tile, limit: u32) -> Result<CellPatch, TilemapError>;
impl CellPatch { pub fn revert(&self, map: &mut Tilemap); pub fn changed(&self) -> u32; pub fn merge(&mut self, later: CellPatch); }
```

- `TileSpec.name`, when set, wins over `id` (`"grass"`); an unknown name is `UnknownTile` with up to 3 close names. Tile id 0 erases.
- **A stamp reads like a picture.** `rows` are given **top row first**; `origin` is the cell of the **lowest-left** character, so row `i` of `n` is at `y = origin.y + (n - 1 - i)`. Every character must be in `legend`, except `' '` (a space leaves the cell unchanged); a legend entry's tile 0 erases. A character outside the legend is `validation_failed` naming it and its column. Characters are Unicode scalar values, one cell each.
- **Limits.** One paint changes at most `TilemapSettings.max_paint_cells` (262,144) cells; more is `TooManyCells` and nothing changes. A flood fill that would pass its `max_cells` (65,536 by default, at most the same cap) is `RegionUnbounded` and nothing changes. With `bounds`, cells outside are an error for `Cells`, `Rect`, `Line` and `Stamp`, and a boundary for `Flood`.
- **Atomic.** `apply_paint` first normalizes the layer's chunk order (the same O(chunks) check and repair as `set_tile`'s miss path), then validates every cell and writes only if all pass, so a failed paint leaves the map unchanged (the bus contract). A paint that changes a cell to the tile it already has is not counted and is not in the patch.
- A patch stores 12 bytes per changed cell (cell and previous tile). A 262,144-cell paint is 3 MiB of undo state, inside the bus's 16 MiB history cap.

### Plugin: components, systems, schedules

`TilemapPlugin` (feature `plugin`) does this in `build`:

- Registers the reflected types (the list under "Reflected surface") and the resources `TilemapSettings` and `TilemapStats`.
- Declares the system set `TILEMAP` (in `PostUpdate`, `before_set(PROPAGATE)`) and adds `tilemap_sync` to it.
- Registers `tilemap_paint`, `tilemap_layer` (commands) and `tilemap_get_tiles`, `tilemap_get_info` (queries) with `register_command` and `register_query`.

**`tilemap_sync`** (`PostUpdate`, set `TILEMAP`). For each `(Entity, &Tilemap, Option<&mut TilemapCache>)` with `Changed<Tilemap>` (an `Added` row counts as changed): validate, repair what the issue table says is repaired (`prune_empty`, the default layer, chunk order, duplicate names; a repair is a write, so it happens once and the next frame sees no change), insert `TilemapCache` if absent, call `MapCache::sync`, and update `TilemapStats`. `TilemapCache` is a **separate, non-reflected component** that holds the `MapCache`, so cache writes never mark `Tilemap` changed. A frame where no `Tilemap` changed does no work.

**Schedules (SP3).** Both the sync and the glue systems run in `PostUpdate` or `Extract`, never `Update`, so an editor in Edit mode (`SimulationMode::Frozen`) sees a painted tile the same frame and every system has a Frozen-mode test. `tilemap_sync` is `before_set(PROPAGATE)` so a host entity the facade spawns after it gets its `GlobalTransform2d` in that frame's propagation; physics then builds the static colliders under its two-frame rule (physics-2d.md), so colliders appear **one frame later than the paint**, and `TilemapCache.collider_pending` (a per-map `u32` written by the glue: chunks whose `ChunkChange` it has not yet applied) counts the chunks still waiting. `TilemapStats.collider_pending` is the sum over maps, and `tilemap_get_info { map }` reports the per-map value. It covers only the glue's queue: the colliders exist in physics one `PostUpdate` after the glue spawns them (the two-frame rule), so an agent waits for **both** `collider_pending == 0` and physics' own `pending` count (`physics-2d.md`) before it queries or raycasts.

**Play in the editor.** A map edited in Play is restored by `play_stop` (the scene is instantiated again); `TilemapCache` and the hosts are derived and rebuild. `TilemapSettings` is an engine resource and carries no `play_snapshot`.

### Threading

`Tilemap`, `MapCache` and every type above are `Send + Sync` plain data. The MVP is single-threaded per map: `tilemap_sync` and `collect` run inside their schedules, which may run on a worker but never concurrently for the same map (an exclusive `&mut` through the ECS). Different maps may sync in parallel under the `PostUpdate` parallel executor (`app-platform.md`); no lock is taken and no global state exists (`mix` has no random seed). The per-chunk rebuilds are independent, so a later `parallel_for` over visible chunks is additive (it needs a `tasks` edge, which this spec does not add). On wasm32 everything runs on the one thread.

### Game types

The roadmap's sample scenes use the crate like this (design rule 5: nothing here blocks any of them).

| Game | Mode | What it uses |
|---|---|---|
| Top-down | `TopDown` | A Flat floor layer, a Sorted layer for walls and trees (the character walks behind them), `collides` on the walls layer, merged boxes |
| Sidescroller | `Sidescroller` | Parallax background layers (Flat, `parallax` 0.3 to 0.8), a `collides` ground layer with slope kinds 2 to 5, a one-way kind, the character controller of physics (P17) |
| Isometric | `Isometric` | One Sorted layer per height level (`level` 0, 1, 2; the camera's `level_height`), autotiled terrain, collision in the ground grid with per-height `memberships` |
| Pixel art | any | The integer-scale and palette work is SP12's; a tileset in a `Nearest` texture, `cell_size` equal to `footprint` so one texel is one unit |
| Destruction (later) | any | A destroyed tile is a `set_tile` or a `tilemap_paint`: O(1) per cell, coalesced per chunk, and the glue's re-merge budget below holds per edited chunk |
| Multiplayer (later) | any | Map data is deterministic and has no random state; edits are commands (the net layer may replicate them) and a map that never changes is a read-only value both sides load identically (net-server.md) |

## MCP / editor surface

Agent parity (rule 1), reflection as the source of truth (rule 2), mutation through the command bus (rule 3). `exitium_command` builds the tools, the inspector and the Luau bindings from the types below; the crate hand-writes no panel and no binding (C4).

### Reflected surface (C4)

| Kind | Name (`exitium_tilemap::...`) | Notes |
|---|---|---|
| Component | `Tilemap` | the map; `layers[i].chunks` is `hidden` in the inspector, editable by `tilemap_paint` |
| Component | `TileChunkHost` | `custom(derived = true)`; spawned by the glue, never saved |
| Not reflected | `TilemapCache` | derived caches, and the per-map `collider_pending` the glue writes |
| Value kind | `Chunk` | repr `String`, the spelling above |
| Types in the component | `TileLayer`, `TileSet`, `TileDef`, `AutotileGroup`, `AutotileKind`, `KindDef`, `TileCollision`, `TileShape`, `MapMode`, `LayerSort`, `CellBounds` | `#[reflect(Default)]` where a default exists; `Tilemap::default()` is `Tilemap::new(MapMode::TopDown)` |
| Resource | `TilemapSettings` | `collider_chunks_per_frame: u32` (8, range 1 to 256: how many chunks the glue re-merges per frame), `max_paint_cells: u32` (262,144, range 1 to 1,048,576), `show_grid: bool` (false) and `show_collision: bool` (false): the overlays of the editor's scene view and of the glue's debug draw (physics' `DebugDraw` and render's debug lines), so `render_screenshot { include_debug }` shows them and an agent turns them on like a human. Editable with `ecs_set_resource_field` (undoable) |
| Resource | `TilemapStats` | read-only (`custom(readonly = true)`): `maps`, `chunks`, `cells`, `chunks_rebuilt` (last frame), `kind_rebuilds`, `collider_pending`, `missing_textures`, `skipped_cells`, `transpose_dropped`, `issues` |
| Commands | `tilemap_paint`, `tilemap_layer` | below |
| Queries | `tilemap_get_tiles`, `tilemap_get_info` | below |
| Types of the above | `PaintShape`, `TileSpec`, `LegendEntry`, `LayerOp`, `LayerInfo`, `TileSetInfo`, `TilemapTiles`, `TilemapInfo`, `PaintOutput` | reflected, so the schemas come from `TypeInfo` |

Not reflected: `MapCache`, `Projection`, `IsoView`, `CollectView`, `ColliderPlan`, `TileDraw` (plain Rust data for the glue and the editor).

### Commands and queries

Names are `<domain>_<verb>`. Entities travel as `"{index}v{generation}"`, cells as `{x, y}`. Every output carries the world `tick`.

| Name | Kind | Undo | What |
|---|---|---|---|
| `tilemap_paint { map, layer, shape, tile }` | command | the `CellPatch`, in reverse; **merges** within a gesture when both are `Cells` for the same map, layer and tile | Paints cells. `layer` is a layer **name**. `shape` is the `PaintShape` above (cells, rect, line, flood, stamp); `tile` is a `TileSpec` (ignored by `Stamp`, which uses its legend). Output `PaintOutput { changed, chunks_created }`. Errors: `unknown_entity` (not a map), `invalid_params` (unknown layer, with the valid names), `validation_failed` (unknown tile name, a cell out of range, outside `bounds`, `TooManyCells`, `RegionUnbounded`, a stamp character outside the legend) |
| `tilemap_layer { map, op }` | command | the inverse op; a `Remove` of a layer with more than 4 MiB of cells is `NotUndoable` (`undo_kind` reads the layer) and says so in `warnings` | `LayerOp` is `Add { name, index?, from?: String /* copy the settings of this layer */ }`, `Remove { name }`, `Move { name, to }`, `Clear { name }`. The other layer fields (`visible`, `level`, `tint`, `parallax`, `collides`) are edited with `ecs_set_field` on `layers[i].<field>`, undoable and generic. Errors: `validation_failed` (`LayerNameTaken`, `TooManyLayers`, removing the last layer) |
| `tilemap_get_tiles { map, layer, min, max, format? }` | query | | The cells of the rectangle (at most 65,536), **top row first**, with `min`, `max` and `nonempty`. `format` is `picture` (default) or `tokens`. **`picture`** returns `rows: [String]` of one character per cell plus `legend: [LegendEntry]`: an empty cell is `' '` (a `Stamp` leaves it unchanged, so a copy pastes only the tiles), and each distinct non-empty tile (id and flags) gets one printable ASCII character (`A-Z a-z 0-9`, then punctuation, at most 90, a name in the tileset is preferred as a hint in the legend entry). The result **is** a valid `Stamp` (`rows`, `legend`) with `origin = min`, so an agent or the editor copies a region and pastes it elsewhere unchanged; more than 90 distinct tiles is `validation_failed` with the hint to use `tokens`. **`tokens`** returns the chunk-row spelling (`"0*5 12x 3"`), compact for large reads and for diffs, and **not** accepted by `Stamp` |
| `tilemap_get_info { map }` | query | | `mode`, `cell_size`, `bounds`, per layer `LayerInfo { name, index, visible, level, collides, chunks, nonempty, used_bounds }`, `TileSetInfo { image, count, names (at most 256), autotile_groups, kinds }`, `collider_pending` (the glue's per-map count of chunks whose colliders are not built yet; physics' own `pending` is read with its queries), and the first 32 issues (including `NoIsometricCamera`, so an agent that sees an empty isometric screenshot reads why). Small even for a large map, so an agent never has to `ecs_get_entity` a `Tilemap` |

Rules shared with the other plugin crates (editor-mcp-mvp.md "The command model"): validate first and mutate last (`apply_paint` is atomic); a query changes no stamp (they only read, and `MapCache` is not touched: `tilemap_get_info` reads `TilemapStats`, `TilemapCache` and the component); a command output is reflected so it has a schema.

**Tool count.** Four live tools (2 commands, 2 queries). In editor-mcp-mvp.md's tally they take the live total from 112 to 116 and the client-visible total from 120 to 124, below the 135 ceiling. That spec's rule is that the spec adding tools adds its row in the same PR; this PR may not edit that file (SP8, #149, is in flight), so "Recorded for other specs" asks SP8 to add the `tilemap` row and the four tools to its tally when it merges.

**Why not more tools.** Layer settings, the tileset (`tileset.tiles[3].kind`, an autotile group, a collision kind) and the map settings are reflected fields, so `ecs_set_field`, `ecs_insert_component` (a whole `Tilemap` with its tileset) and `ecs_spawn_entity` cover them, with undo. A cell-coordinate conversion is not a tool: entity positions are ground-plane units (`cell * cell_size`), and `render_screen_to_world` gives the world point.

**Reading a map through the generic tools.** `ecs_get_component` on a large `Tilemap` returns every chunk (about 1 MB of JSON for a 1,000 by 1,000 map, under the 16 MiB frame cap). It works and is exact, but the intended reads are `tilemap_get_tiles` and `tilemap_get_info` (open question 3).

### Editor tool surface (for SP8)

The editor reaches this crate through its `exitium_editor -> exitium_tilemap` edge (C3, intake 3, with the `plugin` feature, because it reads `Tilemap` from the world) and issues **only** the commands above and `ecs_set_field`. SP8 (#149) builds the tool; this is the surface it serves, so each human action has the agent equivalent in the right-hand column.

| Editor action (Stage 4 tilemap tool) | Command it issues |
|---|---|
| Brush, drag over cells (one undo step per stroke) | `tilemap_paint` with `Cells` and one gesture id (merges) |
| Eraser | the same with tile 0 |
| Rectangle, filled or hollow | `tilemap_paint` `Rect` |
| Line | `tilemap_paint` `Line` |
| Bucket fill | `tilemap_paint` `Flood` |
| Pick tile from the map (eyedropper) | `tilemap_get_tiles` over one cell, then the palette selection |
| Copy a selection, then paste (stamp) it | `tilemap_get_tiles` with `format: picture`, then `tilemap_paint` `Stamp` with that result's `rows` and `legend` and a new `origin` |
| Layer panel: add, remove, reorder, clear | `tilemap_layer` |
| Layer panel: visibility, level, tint, parallax, collides | `ecs_set_field` on `layers[i].<field>` |
| Tile palette | read-only view of `TileSet::atlas_rect` over the texture (the editor has the render edge) |
| Tileset, autotile groups, collision kinds | the inspector on `Tilemap.tileset` (generic widgets, list rows) |
| Grid overlay, collision overlay | the toggles `TilemapSettings.show_grid` and `show_collision`, set with `ecs_set_resource_field` (undoable, so an agent turns them on and sees them in `render_screenshot { include_debug }`); drawn by the editor's scene view and by the glue's debug draw from `Projection` and `MapCache::chunk_kinds` |
| Hover cell | `Projection::screen_to_cell`, a pure function in the editor; no command. For an isometric map the `IsoView` is the editor's scene camera's; with none, the tool shows the `NoIsometricCamera` reason instead of a hover cell |
| Map mode, cell size, bounds | the inspector (`ecs_set_field`) |

What the editor needs from the crate is therefore public and plain: `Tilemap`, `Projection`, `TileSet::atlas_rect`, `MapCache::chunk_kinds`, `apply_paint` only through the commands (the editor never calls it directly: design rule 3), and the reflected types. The tool is Windows-only like the editor.

### Recorded for other specs

This PR may not edit these files (parallel PRs and the "one spec file" rule). Each needs the change below; the architect files it, or the owning spec absorbs it.

| Spec | What it must record |
|---|---|
| `editor-mcp-mvp.md` (SP8, #149) | The `tilemap` row in its tool table: `tilemap_paint`, `tilemap_layer` (C, U) and `tilemap_get_tiles`, `tilemap_get_info` (Q), registered by `exitium_tilemap`; the tally (+4 live, +4 client-visible); the tilemap tool's actions in the table above as the editor lane's issues; `Tilemap` and `TileChunkHost` in its exposure rows; the `hidden` chunks and the generic-read note |
| `render-2d-breadth.md` (SP12, #148) | **Reconciled by #288; nothing left to change in the isometric model.** It merged (#287) with the tilemap's conventions, and this spec follows its camera values: `IsoView` has no default of its own (the camera mode owns the one), `height` and `parallax` are applied by render as it says (the tilemap sets fewer: "Height in levels"), `CollectView.rect` is read in the camera's world units. The glue leaving a tile's `sort_offset` at zero is already agreed there ("Depth" says so since #290), so nothing is left to amend for it. **One addition to ask for (#289 or the camera-mode issue R1):** optionally expose the isometric defaults as code, for example `pub const ISO_DEFAULT_TILE: Vec2` and `ISO_DEFAULT_LEVEL_HEIGHT: f32` or a `Default` for `CameraMode::Isometric`, instead of only the comments on the enum. Nothing in this spec needs it (no test compares against the defaults, and `IsoView` has none), so it is a convenience for later camera tests and tools that would otherwise repeat the literals. |
| `physics-2d.md` (SP7, #143) | Nothing to change. This spec follows constraints 1 to 5: 32-cell chunks, a `u16` grid per chunk with 0 for none, the per-kind table with `Box` and four 45 degree slopes and `sensor`, slopes masked before `merge`, and the 0.5 ms and 2 ms edit budgets (met below) |
| `mvp-roadmap.md` (#170) | The tilemap lane is 14 issues (TM1 to TM13, with TM5 split into TM5a and TM5b) and the facade tail 4 (TG1 to TG4); the tilemap performance row is met by the budgets below; SP11's index row names `tilemap.md` |

## Performance

CPU only; min-spec (4 cores, 8 GB). "Not optimized" (roadmap contract 4) means each row is a budget to pass, not a target to beat. Rows marked (roadmap) are the roadmap's numbers.

| Item | Budget |
|---|---|
| `Tilemap::set_tile` (checked, random cell in a 1,000 by 1,000 map, hot chunk hint) | <= 200 ns (roadmap) |
| `Tilemap::get_tile` | <= 40 ns |
| `Chunk::set` alone (stamp update) | <= 10 ns |
| `Chunk::parse`, a chunk of average run length 4 / of no runs (1,024 tokens) | <= 8 us / <= 25 us |
| `Chunk::to_text`, the same two | <= 8 us / <= 25 us |
| Load a 1,000 by 1,000 map from text (1,024 chunks, one layer, average run 4), including validation | <= 300 ms (roadmap). The no-run worst case is measured and reported, not gated |
| Visual rebuild of one 32 by 32 chunk, full, no autotile / every cell Blob47 | <= 0.05 ms / <= 0.2 ms (roadmap: "a 32x32 chunk rebuild at most 0.2 ms") |
| Kind grid rebuild of one chunk, 2 `collides` layers | <= 10 us |
| `plan_colliders` of one chunk | <= 5 us |
| `MapCache::sync` of 1,000 unchanged chunks (stamp walk and fingerprint) | <= 20 us |
| `collect` of 3,000 visible tiles from warm caches (about 3 chunks per layer) | <= 0.15 ms |
| The facade's conversion of 3,000 `TileDraw` to `SpriteDraw` | <= 0.1 ms |
| 3,000 visible tiles at 1080p at 60 FPS with lighting on (roadmap) | the tilemap's share (sync, collect, conversion) <= 0.4 ms CPU per frame; the rest is render's and SP12's budget |
| Camera teleport on a 4K view at 16-unit cells (about 40 chunks all stale) | <= 8 ms in one frame; reported by `chunks_rebuilt`, not throttled (open question 6) |
| `apply_paint`, a 256 by 256 filled `Rect` / a `Flood` of 65,536 cells / its `revert` | <= 15 ms / <= 20 ms / <= 10 ms |
| **Edit path in the facade** (TG3's bench `exitium/tiles/edit`, the number physics-2d.md asks for): one cell edit of a 32 by 32 chunk, from the write to the `Commands` | <= 0.25 ms (physics allows 0.5 ms for a 64 by 64 chunk): kind grid 10 us, plan 5 us, merge <= 40 us (a checkerboard worst case; physics gives 150 us for 64 by 64), diff and `Commands` <= 150 us |
| A whole-chunk replace in the facade | <= 1 ms (physics allows 2 ms) |
| Initial collider build after loading a 1,000 by 1,000 map with collision in 30% of its chunks | spread over frames: `collider_chunks_per_frame` (8) times the 1 ms replace is <= 8 ms per frame; about 40 frames to finish, reported by `collider_pending` |
| Memory | cells 4 KiB per chunk per layer; kind grid 2 KiB per chunk that has collision; visual cache 8 bytes per non-empty cell of a **visible** chunk only. A 1,000 by 1,000 single-layer map: about 4 MiB of cells and under 1 MiB of caches |

**Benchmarks** (criterion, each with the change that adds its hot path, design rule 4): `exitium_tilemap/tiles/{set,get}`, `exitium_tilemap/chunk/{set,rebuild_visual,rebuild_visual_blob47,rebuild_kinds,plan_colliders,sync_1000}`, `exitium_tilemap/collect/visible_3000`, `exitium_tilemap/text/{chunk_parse,chunk_parse_norun,chunk_write,load_1000x1000}`, `exitium_tilemap/paint/{rect_65536,flood_65536,revert_65536}`; in the facade `exitium/tiles/edit` (the physics-owned name, TG3) and `exitium/tiles/draw` (TG2). Each bench file's `//!` states the sizes it uses and why a standard size (100,000 or 1,000,000 cells in one chunk) does not apply (a chunk is 1,024 cells; a map is up to about 1,000,000).

## Test plan

- **Storage (TM1).** Set and get on both sides of every chunk border and at negative cells (`div_euclid`); `Tile::new(0, flags)` is `EMPTY`; the chunk `Vec` stays sorted and unique under 100,000 seeded random edits against a `HashMap` model; `count`, `stamp` and `ring` equal a from-scratch recomputation after every random edit; undoing a sequence restores the stamp; `prune_empty` removes exactly the empty chunks.
- **Tileset and map (TM2).** Atlas rectangles for margin and spacing (golden numbers), names and the validation table row by row, `Tilemap::new` per mode, `set_tile` errors (`CellOutOfRange`, `OutsideBounds`, `TileOutOfRange`), `IgnoredField` for a non-zero `level` outside isometric and a `parallax` outside a sidescroller.
- **Projection (TM3).** For each mode `ground_to_cell(cell_to_ground(c)) == c` over a grid including negatives; isometric `unproject(project(u)) == u` within 1e-4 for random cell-unit points and for `IsoView`s built explicitly by the test (tile 32 by 16 and tile 128 by 64); the four diamond corners of cell (0, 0) with the #287 convention (+x right and down, screen y up: the far corner at the origin, the near corner at `(0, -tile.y)`); the `screen_to_cell` of every pixel of a cell's diamond is that cell; `nearness` increases with `x + y` in isometric and decreases with `y` in the other modes; `lift(h) == h * level_height`; `TileDraw` pivot, anchor (the formulas of "Projections and the three modes", with a non-zero `offset` and a taller-than-footprint tile) in each mode as golden numbers; quad size scaling, including the isometric size taken from `IsoView.tile`; `TransposeNotSquare`: a transposed tile of a square quad keeps its flag, of a quad with `q.x != q.y` (a 16 by 8 footprint in a 16 by 16 cell, and an isometric 32 by 48 art at `tile = (32, 16)`) loses it, and the report says so.
- **Autotile (TM4).** Blob47: 47 distinct masks, all 256 raw masks reduce to a listed one, the corner rule, rank 0 is the isolated tile; Edge16 for all 16 masks; neighbours across a chunk border; `joins`; a group with a bad range is `BadAutotile` and draws its base; an unknown variant `0` falls back to base; a map without groups never reads a neighbour (a counter).
- **Visual cache and sync (TM5a).** A chunk is rebuilt exactly when its stamp or neighbour key changes (a rebuild counter), not otherwise; **any tileset edit that changes `TileSet::fingerprint()` (an autotile group's `first` or `kind`, a `TileDef`, the atlas) flushes every visual cache, sets `SyncReport.tileset_changed`, and the next rebuild re-resolves every chunk**; an edit on a border cell of an autotile layer rebuilds the neighbour chunk and an edit in the middle does not; `tilemap_layer Move` and `Remove` keep the other layers' caches (by name, no rebuild); a vanished chunk or layer is dropped on the next sync (`chunks_dropped`).
- **Draw collection (TM5b).** Draw order is deterministic across runs; a change of `CollectView.iso` rebuilds nothing and changes only the isometric quad size; overhang growth; **isometric lift growth, in whole chunks (`collect` keeps a chunk when it overlaps the layer's grown view, never a single cell), with `IsoView { tile: (32, 16), level_height: 16 }` built by the test and a 32 by 16 tile and footprint (so `reach` is 16 and `m` is 1.5): put the view's max `x` and max `y` edge at 30, so chunk `(1, 1)` (cells `[32, 64)`) starts 2 cells past it. A `level` 0 layer has `d = 0` and a grown max edge of `30 + 1.5 = 31.5`, so chunk `(1, 1)` is not collected; a `level` 3 layer has `d = 48 / 16 = 3` and a grown max edge of `30 + 3 + 1.5 = 34.5`, so it is. For the negative case put the view's min `x` and min `y` edge at 34 and look at chunk `(0, 0)` (cells `[0, 32)`): `level` 0 grows the min edge to `34 - 1.5 = 32.5`, so the chunk is not collected; `level` -2 has `d = -2` and grows it to `34 - 2 - 1.5 = 30.5`, so it is. A second case with `tile = (64, 32)` recomputes the edges from the formulas (its lift terms are `1.5` and `1`) instead of reusing these numbers. A tall tile whose base is just outside the view in isometric is collected through `reach` alone (golden chunk lists)**; a transposed tile of a non-square quad is drawn without the transpose and counted in `transpose_dropped`; **an isometric map with `iso == None` collects nothing, sets `iso_missing`, and rebuilds and caches nothing (the rebuild counter stays 0); a top-down or sidescroller map gives identical output with `iso` `None` and `Some`, and `iso_missing` stays false**; invisible layers, `a == 0` tint and a missing atlas rectangle draw nothing and are counted; **per-layer parallax culling in world space: for a sidescroller layer with `parallax` 0.3, `focus.x = 1000` and `origin = (0, 0)` the chunks collected are those around `rect - 0.7 * focus`; the same map translated to `origin = (500, 0)` collects the chunks around `rect - origin - 0.7 * focus` (a test with a translated map, with golden chunk lists, that fails if `origin` is dropped); a layer with parallax `(1, 1)` uses `rect - origin`, and a map that is not a sidescroller ignores `parallax`**.
- **Collision types and plan (TM6).** The six built-in kinds' points are convex, counter-clockwise and inside the unit square; a user row overrides a built-in; `CollisionTable::row_hash` differs for any change to a row's field and is 0 for a kind with no row; `rows_fingerprint` ignores `tiles` and `kind_fingerprint` ignores `collision`; `plan_colliders` masks every non-`Box` kind and lists it as a `SpecialCell` in row-major order, and sensors stay mergeable; the `BadKind` and `UnknownKind` rows.
- **Kind grid and changes (TM7).** Kind priority across layers (a decoration of kind 0 shows the layer below); the grid is rebuilt only for changed keys; a visual-only edit produces no `ChunkChange`; a collision edit produces exactly one however many edits; a vanished chunk produces `kinds_stamp` 0; **the key is order-sensitive: `tilemap_layer Move` of two collides layers whose tiles differ changes the grid and records a `ChunkChange`, and swapping two tiles between two collides layers in one frame does too**; **a `friction` (or `sensor`, or shape) edit of kind 20 leaves every grid equal and still records one `ChunkChange` per chunk that has a collision cell (`SyncReport.rows_changed`)**; a `TileDef.kind` edit rebuilds the grids.
- **Text (TM8).** `Chunk::parse` accepts and rejects every case in "Chunk text spelling" with the right column (`7*1` and `5 5` accepted and rewritten, `*0` and `*33` rejected); `write(parse(write(x))) == write(x)` over 10,000 seeded random chunks (checked against `Chunk::set` by cell); **the worst-case chunk (no runs, 5-digit ids, all three flags, chunk `-32768,-32768`) writes 9,229 bytes and round-trips, and a 16,385-byte text is rejected**; a coordinate beyond 32,768 is rejected.
- **Reflection (TM9).** A `Tilemap` round trip through `exitium_serial` text and binary for each mode, against checked-in golden files that the writer produced and a reviewer read; `ecs_set_field` on a chunk path goes through `parse` (a bad value is an error and the map is unchanged); the schema hash sees `Chunk` as a string; the 1,000 by 1,000 load bench; the `--no-default-features` and `reflect`-only builds compile.
- **Plugin (TM10).** A paint is seen by `tilemap_sync` the same frame; a reflective chunk replacement is seen (the stamp differs); an unchanged map does no work (a counter); every repair of the validation table, plus `MapTransform` for a scale in every mode and `IsoCellSize`; `TilemapCache` is not `Changed` by a sync (so `Changed<Tilemap>` is quiet the next frame); every system also passes with `SimulationMode::Frozen`; despawning a map drops its cache; **a reflective write that leaves `chunks` unsorted, then `set_tile` or `apply_paint` in the same frame, produces no duplicate chunk and loses no painted cell**.
- **Paint (TM11).** Each shape on a small map against a hand-written expected grid; stamp orientation (top row first, origin lower-left) and legend errors; a flood fill that is bounded by tiles, by `bounds`, and one that exceeds `max_cells` (nothing changes); atomicity (a bad cell in the middle leaves the map unchanged); `revert(apply)` restores every stamp; `merge` of two `Cells` patches equals one paint.
- **Commands (TM12 and TM13).** Every command: apply, undo, redo gives equal maps (stamps); a failed command leaves the world unchanged (the bus's debug check); gesture merge (two `Cells` strokes are one undo step, a `Rect` is not); layer ops and their undo (a 5 MiB layer is `NotUndoable` with a warning); each error code; the two queries' output limits and top-first row order; **`tilemap_get_tiles` in `picture` format, fed back as a `Stamp` at the same origin, reproduces the region (empty cells unchanged), and a region of more than 90 distinct tiles is `validation_failed`**; the output types have schemas; **the command and query names appear in the registry** (the parity test grows in TG4).
- **Facade (TG1 to TG4).** Draw list: for each mode a 8 by 8 map produces the expected `SpriteDraw` values (positions, anchors, sizes, flips, layers, depths) and the same list from a map built by `tilemap_paint`; colliders: a known map gives the expected number of boxes and specials, an edit changes only the affected children, an undo restores them, the edit-path bench numbers; a respawned map adopts its hosts; **editing a kind row's `friction` replaces the affected colliders (the children's `Collider` values change) and a `Move` of collides layers re-syncs them**; the asset request for the tileset image; the isometric draw list against the #287 conventions (ground point in cells, `height`, camera projection, `tile` and `level_height` read from the camera mode) an isometric map under a non-isometric camera draws nothing and reports `NoIsometricCamera` once, and draws after the camera becomes isometric; and a sidescroller map with a 0.3 parallax layer at a far camera position still draws its tiles; **a tilemap built through the MCP tools equals one built by replaying the editor tool's command sequence** (Stage 4 exit); parity: every tool above is reachable through the generic registry.

## Dependencies and wiring

**No crates.io dependency** (D12). Nothing needs a "why not std" row: `splitmix64` is five lines, run-length text is a loop, and the geometry is glam through `exitium_core`. `criterion` (a dev-dependency) is already in `[workspace.dependencies]`.

**Intake 3 (C5, for #158; this spec adds nothing to intake 1 or 2):**

- Crate edges: `exitium_tilemap -> exitium_core`; under the `reflect` feature `exitium_reflect`; under the `plugin` feature (which implies `reflect`) `exitium_ecs`, `exitium_app`, `exitium_command`. Dev-dependencies: `criterion` and `exitium_serial` (the text round-trip tests; a foundation crate, so no C1 issue; R3 counts it). **Intake adds no `[[bench]]` entry**: cargo fails on a bench target whose file is missing, so each TM issue adds its own `[[bench]]` stanza (`harness = false`) **together with the file it creates** (physics-2d.md's convention): TM1 `tiles` and `chunk`, TM5b `collect`, TM8 `text`, TM11 `paint`; the facade's `tiles` benches likewise in TG2 and TG3.
- `exitium_editor -> exitium_tilemap` with the `plugin` feature (C3, already in the roadmap's intake 3 list).
- Facade: `exitium -> exitium_tilemap` (the facade depends on every runtime crate; the edge is in intake 3 because this crate gets its dependencies there).
- `exitium_reflect_derive`: `exitium_tilemap` joins `ENGINE_CRATES` (C8; the `crate_paths.rs` drift test fails otherwise), since the crate uses `derive(Reflect)`.
- **No edge** to `exitium_render`, `exitium_physics`, `exitium_assets`, `exitium_data`, `exitium_scene`, `exitium_ui`, `exitium_mcp`, `exitium_tasks` or `exitium_profiler`, in either direction, normal or dev (C1). In particular the collider glue test that needs `CellMerger` is a **facade test** (TG3), not a tilemap test.
- `exitium_tilemap` stays out of `NATIVE_ONLY` (it builds for wasm32) and gets two `FEATURE_CHECKS` entries: `--no-default-features` and `--no-default-features --features reflect` (the platform crate's precedent), run by `cargo xtask ci all`.
- `CLAUDE.md` for the crate: TM1 writes it (the crate directory is in its Footprint).

## Open questions

Each has a recommendation; none blocks TM1 to TM13. Question 1 is closed, and question 4 is measured by TG3 (its fallback is the follow-up TG5).

1. **Who projects an isometric world, and with which conventions?** *Closed by #288.* `render-2d-breadth.md` (#148, merged as #287) is the authority, and this spec follows it on every point: (a) handedness and depth (+x right and down, a larger `x + y` nearer); (b) the unit (cells, so an isometric `cell_size` is `(1, 1)`, `IsoCellSize` otherwise); (c) the camera projects the translation only and never shears a sprite, so a tile is a sprite at its ground pivot and `Projection::project` is the editor's and the tests' copy of the formula; (d) `tile` and `level_height` live on the camera mode only, with its one default (`(32, 16)` and `16.0`), and `IsoView` has no default of its own; (e) `height` is `SpriteDraw.height` in levels, converted by the camera, and the cull grows by the layer's lift; (f) `parallax` is `SpriteDraw.parallax`, applied in ground space, which is why `collect` takes the camera centre as `focus`; (g) the pivot is the cell centre, with the anchor on the footprint centre. Render has no per-plane opt-out from ground sorting and needs none ("Draw output"). The only difference left is not a question: the tilemap sets `height` and `parallax` in fewer modes than render applies them, by choice ("Height in levels"). If either spec changes an isometric rule later, the camera's value wins and the PR that changes it amends the other spec.
2. **Share a tileset between maps.** Inline duplicates the tileset text per map. *Recommended:* inline now (D6). Later and additive: `Tilemap.tileset_ref: Option<Guid>` to a `TileSet` registered as a data asset by the facade (`register_type_data::<TileSet, ReflectDataAsset>()`, data-assets-prefabs.md), resolved by glue into the inline field. Prefabs already share a whole map.
3. **Large generic reads.** `ecs_get_component` of a big `Tilemap` is megabytes. *Recommended:* leave it; the dedicated queries are the documented way. If agents trip on it, SP8 can add a per-type "summarize" hint (a `custom` key) that the generic read honours.
4. **Seams between chunk colliders.** Boxes merge inside a chunk only, so a flat floor has a joint every 32 cells, and rapier has no internal-edge correction for separate cuboids, so a dynamic body can snag. *Recommended:* accept for the MVP, but **measure it in TG3**, not in a sample scene: a headless test with a P17 character controller and a rolling circle, each crossing a chunk border on a flat floor and on a slope-to-box joint, with the result (distance travelled against the same run on one unbroken box, and any velocity loss) in the PR body. **Fallback if either snags (TG3 measures and reports; the fallback is the follow-up issue TG5, filed only on a failure, not part of TG3):** cross-chunk coalescing in the glue, a second `CellMerger` pass over the rows next to a shared border that joins two equal-height boxes into one collider owned by the lower-left chunk's host. It re-merges the border row of an edited chunk's neighbour, so the edit path in the facade gets about 0.1 ms more (0.25 ms to about 0.35 ms, still under physics' 0.5 ms); TG5 re-measures it.
5. **Animated tiles.** Additive: `TileDef.animation: Option<{ frames, frame_ms }>` and a time input to `collect` (animated cells are listed apart from the chunk cache so a frame does not rebuild it). *Recommended:* after Aseprite import (SP12) lands, as a follow-up issue.
6. **Throttle visual rebuilds.** A camera teleport rebuilds up to 40 chunks in one frame (8 ms). Throttling shows holes. *Recommended:* no throttle; revisit if a sample scene drops a frame on a teleport.
7. **Orientation and collision kinds.** A flipped slope tile keeps its unflipped kind. *Recommended:* the tileset defines the mirrored tile and its kind; flags are for art. Mirroring kinds by flags is additive (a flag on `KindDef`).
8. **Tiled (`.tmx`) and LDtk import**, and **hex grids.** *Recommended:* not in the MVP; an importer is a command and a parser, filed when a game needs it.
9. **Collision by height in isometric.** *Recommended:* the game maps heights to `memberships` bits on kinds and sets the character's `filter` per level (no engine concept). Revisit with the isometric sample.
10. **Parallax with several cameras.** One draw list serves every pass, so parallax uses the map's camera ("How the glue builds a `SpriteDraw`"), and the editor's scene view shows the game camera's offsets. *Recommended:* accept; the editor may force `parallax` to 1 in its view later. A second camera with a different centre sees missing tiles on a parallax layer, because the per-layer cull used the map's camera's focus. The same camera supplies `iso` ("The map's camera"): an isometric map whose camera is not isometric draws nothing and records `NoIsometricCamera`, and a camera that masks the map out cannot make it vanish. Two cameras of different modes over one map are not supported.
11. **Stamp collision.** The 64-bit stamp collides with probability about 2^-64 per pair of contents and only delays a rebuild. *Recommended:* accept.
12. **Chunk size.** Fixed at 32 (physics allows up to 64). *Recommended:* a constant, because it is part of the text format; a different size would be a different `Value` kind.

## Implementation issues

Filed by the architect after this spec merges, with the `file-issue` skill (an existing issue that carries `needs-spec` for this work has the label lifted once this spec merges, instead of a duplicate being filed). Each fits one PR (about 600 changed lines or fewer), has acceptance criteria, `Blocked by` lines and the footprint shown, and is `Blocked by` intake 3 (#158, C6). Labels: `area:tilemap` and `role:impl-tilemap` for TM1 to TM13; `area:facade` for TG1 to TG4. Every criterion list also includes `cargo xtask ci all`, the wasm build, and the benchmarks named for the issue. Because every TM issue edits `crates/exitium_tilemap/`, they are a chain (R1); the lane is Stage 4, beside render v2, assets and physics tooling (no shared crate, C1). The TG issues hold the facade (R2) and run alone, after the lanes they touch have finished, **including the editor lane and the UI full lane** (R3: the editor depends on tilemap, and the facade depends on `exitium_ui`, so facade glue must not overlap either; each TG issue lists them). Each TM issue adds the `[[bench]]` stanza for any bench file it creates (see "Dependencies and wiring"). The earlier plan had 10 TM issues; TM6, TM7 and TM10 are each split in two, and TM5 into TM5a and TM5b, so every issue fits the 600-line bar.

The shared TM footprint is:

```
## Footprint
- Edits: crates/exitium_tilemap/
- Governs: none
- Hotspots: none
- New crate edges: none
```

- **TM1 `feat(tilemap): tiles, chunks, layers and change stamps`** (about 450 lines). Footprint as above; also writes `crates/exitium_tilemap/CLAUDE.md`. Acceptance: `Tile`, `TileFlags`, `Orientation`, `Chunk` (cells, `count`, `stamp`, `ring`, `get`, `set`), `TileLayer` with the sorted chunk `Vec`, binary search with a last-hit hint, `get`, `set` (with the miss-path order check and repair), `prune_empty`; the constants; `error.rs` with `TilemapError`; benches `tiles/{set,get}` and `chunk/set` against the budgets, with `[[bench]]` stanzas `tiles` and `chunk` added here with their files; the storage tests of the Test plan (model check, stamp equals recomputation, order invariant, unsorted input repaired). Standalone, `exitium_core` only. Blocked by: #158.
- **TM2 `feat(tilemap): TileSet, Tilemap and validation`** (about 450 lines). Footprint as above. Acceptance: `TileSet`, `TileDef`, `CellBounds`, `MapMode`, `Tilemap` with `new`, `get_tile`, `set_tile` (checked), `layer_index`, `used_bounds`, `resolve_tile`; `atlas_rect`, `find`, `kind_of`; `TileSet::fingerprint`; `validate` with every row of the validation table that does not need autotile, collision, the ECS or a quad size (including `IgnoredField`; `TransposeNotSquare` is TM3's; autotile rows are TM4, collision rows TM6, `MapTransform` and `IsoCellSize` are plugin checks in TM10); atlas and validation tests. Blocked by: #158, TM1.
- **TM3 `feat(tilemap): projections for the three modes`** (about 400 lines). Footprint as above. Acceptance: `Projection` (its `iso` private, read by `iso()`, built only by `Tilemap::projection(iso)`), `IsoView` (no `Default`) with `cell_to_ground`, `ground_to_cell`, `project`, `unproject`, `screen_to_cell`, `lift` and `nearness` for the three modes as specified (cell units, the #287 convention, `tile` and `level_height` taken from `IsoView`, not from the map); `draw.rs` with `TileDraw` (pivot, anchor, size, rect, flags, layer, height) computed for one tile in each mode, **the quad scale** (`target_footprint / footprint`, with the isometric target taken from `IsoView.tile`, which is why it is here and not in TM2), the `Orientation` helpers, **the `TransposeNotSquare` rule** (a pure function of the quad: a transposed tile of a non-square quad has `transpose` cleared in `TileDraw.flags`, and the function reports that it did, for TM5b to count); the projection tests (round trips, corners, ordering, golden anchors, `projection(None)` of an isometric map is `None` and of an orthogonal map is `Some`, the `TransposeNotSquare` cases). Blocked by: #158, TM2.
- **TM4 `feat(tilemap): autotile groups`** (about 450 lines). Footprint as above. Acceptance: `AutotileGroup`, `AutotileKind`, the Edge16 and Blob47 masks, `BLOB47_MASKS` and `blob47_index`, the neighbour test across chunks (base, own variants and `joins` count; only a `base` cell is re-resolved), resolution of a painted cell to a tile id, the `BadAutotile` validation rows including overlapping variant sets; the autotile tests. Blocked by: #158, TM3.
- **TM5a `feat(tilemap): visual cache and sync`** (about 400 lines). Footprint as above. Acceptance: `MapCache` with `sync` (the stamp walk, dropping dead chunks and layers, the `TileSet::fingerprint` flush) and **`SyncReport` with all its fields** (`kind_rebuilds` stays 0 and `rows_changed` false until TM7 fills them), `ChunkCache` entries by layer name, the stamp and **neighbour key** (autotile border chunks, so no stale borders), lazy rebuild into `VisualTile`; bench `chunk/rebuild_visual{,_blob47}` in the existing `chunk` bench file; the TM5a tests. Blocked by: #158, TM4.
- **TM5b `feat(tilemap): draw collection`** (about 300 lines). Footprint as above. Acceptance: `CollectView`, `MapCache::collect` with the world-space per-layer parallax culling, overhang, layer filters and deterministic order, `CollectStats` (including `transpose_dropped`, from TM3's rule, and `iso_missing`), **the early return for an isometric map with `view.iso == None`** (empty output, no cache touched, the flag), **the isometric view growth for overhang and lift**, filling `TileDraw` through TM3's `draw.rs`; bench `collect/visible_3000` against the budget, with the `[[bench]]` stanza `collect` added here; the TM5b tests including the translated-map parallax test. Blocked by: #158, TM5a.
- **TM6 `feat(tilemap): collision kinds and the collider plan`** (about 400 lines). Footprint as above. Acceptance: `TileCollision`, `TileShape` (with `points`), `KindDef`, the built-in kinds and their consts, `CollisionTable` with `get` and `row_hash`, `TileSet::{collision_table, kind_fingerprint, rows_fingerprint}`, the `BadKind` and `UnknownKind` validation rows, `ChunkKinds`, `ColliderPlan`, `SpecialCell` and `plan_colliders`; bench `chunk/plan_colliders` in the existing `chunk` bench file; the TM6 tests. Blocked by: #158, TM5b.
- **TM7 `feat(tilemap): kind grids and collision changes`** (about 400 lines). Footprint as above. Acceptance: the kind grid in `MapCache::sync` with the order-sensitive key (layer order and index folded, plus `kind_fingerprint`), `ChunkChange` and `take_collision_changes` (a change when the grid differs, or for every collider chunk when `rows_fingerprint` changed), filling `SyncReport.kind_rebuilds` and `rows_changed` (the struct itself is TM5a's), `chunk_kinds`; benches `chunk/{rebuild_kinds,sync_1000}`; the TM7 tests (layer `Move` re-sync, the friction-of-kind-20 case, visual-only edit sends nothing). Blocked by: #158, TM6.
- **TM8 `feat(tilemap): the Chunk text spelling`** (about 350 lines; high-risk review: save and serialization format). Footprint as above. Acceptance: `Chunk::parse` and `to_text` exactly as in "Chunk text spelling" (column errors, the 16,384-byte cap, the 9,229-byte worst case, accepted non-canonical spellings), `ChunkTextError`, no reflection yet; the 10,000-chunk property test; benches `text/{chunk_parse,chunk_parse_norun,chunk_write}`, with the `[[bench]]` stanza `text` added here; the TM8 tests. Blocked by: #158, TM7.
- **TM9 `feat(tilemap): reflection and the text round trip`** (about 450 lines; high-risk review: save and serialization format). Footprint as above. Acceptance: the hand-written `Reflect` and `ReflectFromReflect` for `Chunk` as a `Value` of repr `String` with the stable name `exitium_tilemap::Chunk` (reflect-model.md "Value kinds with an invariant": every write ends in `parse`); `cfg_attr(feature = "reflect", derive(Reflect))` on every type of the reflected-surface table with `hidden` on `chunks` and the pinned `type_name`s; the Cargo features (`reflect`, `plugin`, `default`) with the `Component` derive gated on `plugin`; golden text files for a map in each mode (written by the writer and read by a reviewer); the text and binary round trips; bench `text/load_1000x1000` against its budget. Blocked by: #158, TM8, the reflect lane (Value kinds, `#31` to `#37`), the serial text lane (S1 to S12).
- **TM10 `feat(tilemap): TilemapPlugin, components and the sync system`** (about 500 lines). Footprint as above. Acceptance: the `plugin` module as in "Plugin: components, systems, schedules": `Tilemap` as a `Component`, `TilemapCache` (with the per-map `collider_pending`), `TileChunkHost` (`derived`), `TilemapSettings` (including `show_grid` and `show_collision`), `TilemapStats`, the `TILEMAP` set and `tilemap_sync` with every repair of the validation table and the `MapTransform` and `IsoCellSize` checks, type registration; the plugin tests of the Test plan, each also under `SimulationMode::Frozen`. Blocked by: #158, TM9, app A1 and A2 (`Plugin`, schedules and the set constants).
- **TM11 `feat(tilemap): paint operations and cell patches`** (about 550 lines). Footprint as above. Acceptance: `paint.rs` as in "Paint operations" (all five shapes, `TileSpec` name resolution with suggestions, the legend, the limits, atomicity, the order normalization, `CellPatch::{revert, merge, changed}`); benches `paint/*`, with the `[[bench]]` stanza `paint` added here; the paint tests. No ECS and no command code. Blocked by: #158, TM10.
- **TM12 `feat(tilemap): the tilemap_paint command`** (about 400 lines). Footprint as above. Acceptance: `TilemapPaint` with `PaintOutput`, registered from `TilemapPlugin::build` under the name `tilemap_paint` (`register_command`), `merge` for `Cells` strokes within a gesture, undo through the `CellPatch`, the error mapping to bus codes, the output limits; the command tests of the Test plan for it (apply, undo, redo equality; failure leaves the world unchanged; each error code). Blocked by: #158, TM11, editor-mcp-mvp.md CB1 to CB6 (the registry and the bus).
- **TM13 `feat(tilemap): tilemap_layer and the two queries`** (about 450 lines). Footprint as above. Acceptance: `TilemapLayer` with `LayerOp` (`Add`, `Remove`, `Move`, `Clear`), its inverse op as undo and `undo_kind` for a layer over 4 MiB; `TilemapGetTiles` (both `picture` and `tokens` formats, the legend, the 90-tile limit) and `TilemapGetInfo` with their reflected output types, registered under exactly `tilemap_layer`, `tilemap_get_tiles` and `tilemap_get_info` (`register_command`, `register_query`); the command and query tests of the Test plan for them, including the picture-to-`Stamp` round trip; the schemas appear in the registry. Blocked by: #158, TM12.
- **TG1 `feat(exitium): tilemap plugin, re-exports and tileset asset requests`** (about 300 lines; high-risk: facade API). Footprint: Edits: none; Governs: none; Hotspots: `crates/exitium/`; New crate edges: none (`exitium -> exitium_tilemap` is in intake 3). Acceptance: `exitium::tilemap` is `pub use exitium_tilemap::*`, so every public type reachable from a public signature is re-exported (including `LegendEntry`, `LayerOp`, `PaintOutput`, `TilemapInfo`, `TilemapTiles`, `ChunkChange`, `ColliderPlan`, `SpecialCell`, `ChunkKinds`, `CollisionTable`, `CollectView`, `CollectStats`, `IsoView`, `SyncReport`, `Orientation`, `TilemapCache`, `apply_paint` and the kind consts), with a compile test that names each type and function of the TM1 to TM13 public surface so a new public item without a re-export fails the build; `TilemapPlugin` added to `DefaultPlugins`; the change-driven request of each map's `tileset.image` through `AssetServer::request` (`Query<&Tilemap, Changed<Tilemap>>` and a `Local<HashSet<Guid>>`, in `PostUpdate` before `Extract`, the same schedule and rule as FA1); a headless test that a map with an image `Guid` requests it once and a `Frozen` test of the same; the API change gets extra reviewer scrutiny. Blocked by: #158, TM13, assets FA1, the facade chain (the facade runs alone), the last issue of the editor-breadth lane and of the UI full lane (mvp-roadmap.md R3).
- **TG2 `feat(exitium): tilemap to renderer glue`** (about 550 lines; high-risk: facade API). Footprint as TG1. Acceptance: the `Extract` system of "How the glue builds a `SpriteDraw`" (a `CollectView` for the map's camera as defined in "How the glue builds a `SpriteDraw`": the union of its cameras' `visible_rect()`, and the lowest-`order` of them for `focus` and for `iso`; then `SpriteDraw::new` and field assignment: texture from `TextureStore`, rect, size, anchor, flip and quarter turn, layer, mask, tint, depth, `height`, `parallax`; `sort_offset` stays at its zero default), counting `missing_textures`, `skipped` and `transpose_dropped`; the draw-list tests of the Test plan for all three modes and a `Frozen` test; tests that an isometric camera's `tile` and `level_height` reach `CollectView.iso` unchanged, that a non-isometric camera gives `None`, and that a camera with a lower `order` whose `layers` mask excludes the map changes neither `focus` nor `iso`; **`NoIsometricCamera`**: an isometric map under a top-down camera appears once in `TilemapStats.issues` and in `tilemap_get_info` (not again on later frames) and draws nothing, and the entry clears the first frame the camera becomes isometric, when the map draws; counting `iso_missing` for it; bench `exitium/tiles/draw` (its `[[bench]]` stanza added here); the 3,000-tile budget row. Blocked by: #158, TG1, TM5b, TM10, render I15 and I21 (extraction and the stores), the SP12 depth-sort and camera-mode issues of `render-2d-breadth.md`.
- **TG3 `feat(exitium): tilemap colliders into physics`** (about 550 lines; high-risk: facade API). Footprint as TG1. Acceptance: the system of "The chunk host" and "The collider plan" in `PostUpdate`, `after_set(TILEMAP)` and `before_set(PROPAGATE)`: host entities as children of the map with `TileChunkHost`, `plan_colliders` then `CellMerger::merge` per changed chunk, boxes as static `Collider { shape: Shape::Box, report_events: false }` children, slopes and other polygons as `ConvexPolygon` children, the diff keyed by rectangle, kind **and `row_hash`** (and by special cell), at most `collider_chunks_per_frame` chunks per frame with the per-map `collider_pending` written to `TilemapCache`, adoption and de-duplication of hosts, removal for a vanished chunk or a deleted map; the collider tests (including a `friction` edit of a kind row and a layer `Move`) and `exitium/tiles/edit` against the 0.25 ms and 1 ms rows (the numbers and the adds and removes per edit in the PR body, as physics-2d.md asks); **the seam test of open question 4**: a headless test with a P17 character controller and a rolling circle crossing a chunk border on a flat floor and on a slope-to-box joint, with the numbers in the PR body. **TG3 only measures; it does not implement the fallback.** A snag is a circle that loses more than 5% of its speed crossing the border, or a character whose controller reports a step or a stop there, against the same run on one unbroken box. If either snags, TG3 records it and the architect files the follow-up **TG5 `feat(exitium): cross-chunk collider coalescing`** (`status:needs-approval`, Blocked by TG3; footprint as TG1; the border-row merge of open question 4, re-measuring `exitium/tiles/edit` against the 0.35 ms estimate); the TG3 PR merges either way. Blocked by: #158, TG2, TM7, TM10, physics P9 and P10 (static collider reconcile), P17 and P18 (the character controller), P19 (`CellMerger`) and physics G1 (the plugin in `DefaultPlugins`), the last issue of the editor-breadth lane and of the UI full lane (mvp-roadmap.md R3).
- **TG4 `test(exitium): tilemap parity and the MCP-built map`** (about 400 lines). Footprint as TG1. Acceptance: the facade-hosted parity test grows to cover the four tilemap tools, `Tilemap` and `TilemapSettings` through the generic surface (the parity rule of `editor-mcp-mvp.md`); a test that builds a map in each mode through the real `exitium_mcp` subprocess and compares it, by `tilemap_get_tiles` and by stamps, with a map built by replaying the editor tool's command sequence; a scene save and load round trip of a map with colliders (the hosts are not saved, and are rebuilt); the overlay toggles `show_grid` and `show_collision` appear in a `render_screenshot { include_debug }`. Blocked by: #158, TG3, TM13, the facade-hosted parity-test issue of `editor-mcp-mvp.md`, the editor's tilemap tool issue filed by SP8 (#149).

The editor's tilemap tool (about 3 of the 6 editor-breadth issues, `exitium_editor`) and the matching `tilemap` rows in the MCP tool table are filed by SP8 (#149) from the "Editor tool surface" above; they are `Blocked by` TM13 and the editor lane. The four sample scenes (the roadmap's Stage 4 samples) are the facade lane's, `Blocked by` TG4 and TM13.
