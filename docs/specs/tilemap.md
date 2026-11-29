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
- **Animated tiles, per-cell custom data and tile objects.** Additive later (open question 5); nothing here blocks them.
- **Tiled (`.tmx`) or LDtk import.** An importer is a command plus a parser, filed later (open question 8).
- **A dedicated tileset editor.** The tileset is edited with the generic inspector and the generic commands (open question 2).
- **Procedural generation, infinite streaming and map-wide pathfinding.** A game builds them on `Tilemap::get_tile` and `set_tile`.
- **Concave or per-tile-art-shaped colliders.** Collision shapes are the tile's `Box` or one convex polygon (D8).
- **Depth-sort formulas, lights, camera modes and pixel presentation.** SP12 (#148) owns them in `exitium_render`. This spec only produces the ingredients (`sort`, `level`, `lift`, `layer`).
- **Changing physics or render APIs.** This spec adds nothing to either crate.

## Design

### Decisions

| ID | Decision | Why |
|---|---|---|
| D1 | A layer stores **sparse chunks**, 32 by 32 cells, in a `Vec<Chunk>` kept sorted by `(y, x)`. Lookup is a binary search with a last-hit hint. A tile is a `u32`: a 16-bit id (0 is empty) and 3 orientation flags. | Sparse maps cost memory only where tiles are. A sorted `Vec` is already the canonical text order and needs no index to keep in step. 32 is physics' recommended chunk size (64 at most). |
| D2 | **The logical grid is orthogonal, in ground-plane units, for every mode** (`cell * cell_size`). Isometric is a *projection* of that grid (`Projection::project`), never a different grid. | physics-2d.md constraint 1: collider cells are never projected. Painting, flood fill and every command work on logical cells in all modes. |
| D3 | **Autotiling is resolved when a chunk's draw cache is built, not stored.** A cell holds the tile the author painted (the group's `base` tile). | An edit changes one cell, never its neighbours. Undo is exact, the text diff shows the author's intent, and a tileset edit re-resolves the whole map. |
| D4 | **Change detection is a content stamp** per chunk (a 64-bit XOR hash updated in O(1) by every write), compared by each consumer against the stamp it last saw. | One mechanism covers `set_tile`, commands, scene load, undo and a generic `ecs_set_field`. No dirty list can go stale, and `set_tile` sends nothing (it only updates two integers). |
| D5 | `Chunk` is a **hand-written `Value` kind with a `String` representation** (reflect-model.md "Value kinds with an invariant"): one line of run-length text per chunk. | The invariant (exactly 32 by 32 cells, valid ids and flags) is enforced at every write, including a reflective one, and the text map is compact and diffable. |
| D6 | The **tileset is inline** in the `Tilemap` component. | A map is then one self-contained, undoable, prefab-able component, and `exitium_tilemap` needs no edge to `exitium_data` (C1). Sharing is open question 2. |
| D7 | **A collision kind is a `u16` row in a table**: 0 is none, 1 to 6 are built-in (solid box, four 45 degree slopes, sensor box), 16 and above are the game's. The kind comes from the tile (`TileDef.kind`), and a cell's kind is the first non-zero one from the top `collides` layer down. | The values the physics spec asks for (constraint 3). One painted tile gives both its look and its collider. |
| D8 | The tilemap computes the **kind grid** and the **collider plan** (slopes masked to 0, listed as `SpecialCell`s). The facade glue merges, diffs and spawns. `exitium_tilemap` and `exitium_physics` never see each other (C1). | physics-2d.md constraints 2 to 5. |
| D9 | **Draw output carries a ground-plane pivot and an anchor**, not a projected position. For isometric the glue chooses whether the camera or `Projection::project` projects it (open question 1). | Keeps tiles identical to any other sprite in the world, whichever way SP12 (#148) settles the isometric camera. |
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

Everything is safe code and wasm-capable. Features: `reflect` (derives `Reflect` on the data types through `cfg_attr`, and compiles `reflect.rs`) and `plugin` (implies `reflect`; adds `exitium_ecs`, `exitium_app` and `exitium_command`). `default = ["plugin"]`; the standalone layer (everything outside `plugin/`) needs `exitium_core` only, and runs in a benchmark or a test with no ECS.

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
    pub level: i16,              // isometric height level, 0. Ignored in the other modes (an issue is recorded for a non-zero level there)
    pub render_layer: i16,       // SpriteDraw.layer, default 0
    pub z: f32,                  // depth base inside the render layer, 0.0
    pub sort: LayerSort,         // Flat (default): one depth for the whole layer. Sorted: each tile gets its own (see "Draw output")
    pub tint: Color,             // multiplies each tile; alpha is the layer's opacity. White
    pub parallax: Vec2,          // (1, 1). Below 1 the layer moves slower than the camera (sidescroller backgrounds)
    pub collides: bool,          // false. Only a collides layer feeds the kind grid
    pub mask: u32,               // camera layer mask, 1
    #[cfg_attr(feature = "reflect", reflect(hidden))] pub chunks: Vec<Chunk>,   // sorted by (pos.y, pos.x), unique
}
pub enum LayerSort { Flat, Sorted }

#[derive(Clone, Debug)] #[cfg_attr(feature = "reflect", derive(Reflect, Component))]
pub struct Tilemap {
    pub mode: MapMode,                 // TopDown (default), Sidescroller, Isometric
    pub cell_size: Vec2,               // ground units per cell, (16, 16)
    pub iso_size: Vec2,                // screen footprint of one cell in isometric, (32, 16). Ignored in the other modes
    pub level_height: f32,             // screen units one height level lifts a tile in isometric, 16.0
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
- **Per-tile quad size** in world units is `tile_size * scale`, where the scale per axis is `target_footprint / footprint`: `target_footprint` is `cell_size` in the orthogonal modes and `iso_size` in isometric. So a 16-texel tile in a 16-unit cell is 1:1, and the same art in a 32-unit cell is 2:1, with no change to `Transform2d::scale` (which physics ignores).

**Validation** is a pure function, `Tilemap::validate() -> Vec<TilemapIssue>`, run by `tilemap_sync` when the component changes and by every command before it succeeds. An invalid part is **skipped and reported, never drawn or collided**, so a bad tile cannot make physics reject thousands of colliders:

| Issue | Rule | Effect |
|---|---|---|
| `NoLayers`, `TooManyLayers` | 1 to 32 layers | none: the map draws nothing. `tilemap_sync` inserts the default layer "ground" for `NoLayers` |
| `DuplicateLayerName` | names unique | the later layer is renamed `name_2` |
| `UnsortedChunks`, `DuplicateChunk` | chunks sorted and unique | sorted on the next sync (chunks are moved, not re-parsed); on a duplicate position the later chunk is dropped |
| `TileOutOfRange { layer, id }` | a cell id above `count` | the cell draws nothing and has kind 0 |
| `BadTileDef` | unsorted or duplicate `TileDef.id`, a name that is empty-after-trim or invalid, a duplicate name | the offending def is ignored |
| `BadAutotile { name }` | see "Autotile" | the group is ignored: its base tile draws as itself |
| `BadKind { kind }` | non-finite or negative friction or restitution, a polygon that is not 3 to 8 points, convex, counter-clockwise and inside the unit square, a duplicate kind row | the kind is treated as absent: cells of it have no collider |
| `UnknownKind { kind }` | a `TileDef.kind` that is non-zero and in no row (built-in or user) | the cells have kind 0 |
| `IsoTransform` | an isometric map whose entity has rotation or scale other than identity | recorded by the plugin; the map is drawn as if it had none |
| `TransposeNotSquare` | a transposed tile whose quad is not square | drawn without the transpose |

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
- **The visual cache also depends on the neighbours** (autotile looks at the 8 surrounding cells, which for a border cell lie in another chunk). Its key is the pair `(own stamp, neighbour key)`, where the neighbour key is the XOR of the `ring` hashes of the 8 neighbouring chunks (each rotated by its direction so two neighbours cannot cancel). It is computed only for a map whose tileset has an autotile group, and only for visible chunks.
- The kind grid depends on every layer with `collides` at the chunk position and on the tileset's tile-to-kind table. Its key is the XOR of those layers' chunk stamps with the table's **fingerprint** (a std `DefaultHasher::new()` hash over the `TileSet`, computed once per `Changed` component, a few microseconds). A tileset edit therefore invalidates every cache and re-syncs every collider, with no special case.

### Chunk text spelling and the text round trip

`Chunk` reflects as a `Value` of repr `String`, with the stable name `exitium_tilemap::Chunk` (so the schema hash sees a string, like `Guid` sees a `u128`). Its text is **one line per chunk**:

```
"<cx>,<cy>;<row0>/<row1>/.../<row31>"          row 0 is the LOWEST y (the same order as the cell array)
row    = token { " " token }                    tokens cover exactly 32 cells
token  = <id> [ <flags> ] [ "*" <run> ]         id: decimal 0..=65535; flags: any of x y t, in that order; run: decimal 2..=32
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
        "0,0;1*32/1*32/.../2 2 2 2 0*28",
      ],
    ),
  ],
)
```

`Chunk::parse` is the validating constructor (`set_value`, `apply`, `FromReflect` and both decoders end in it). It rejects, with the column of the bad token in the message: not 32 rows, a row that is not 32 cells, a run of 0 or 1 spelled with `*` (`7*1` is non-canonical but **accepted** and rewritten; `*0` is an error), an id above 65,535, flags in the wrong order or repeated, a non-zero flag on id 0, a text longer than 8,192 bytes, a chunk coordinate beyond 32,768. The text format's usual line layout applies (a list of strings longer than 8 items is broken, one chunk per line, trailing commas).

The **binary** format (`exitium_save`, `serial-binary-format.md`) writes the string. That is larger than the raw cells but compresses well and the format needs no tilemap code. A run-length spelling of a 1,000 by 1,000 map with an average run of 4 is about 1 MB of text.

### Projections and the three modes

```rust
pub struct Projection { pub mode: MapMode, pub cell_size: Vec2, pub iso_size: Vec2 }
impl Projection {
    pub fn cell_to_ground(&self, cell: IVec2) -> Vec2;      // the cell's lower-left corner: cell * cell_size
    pub fn ground_to_cell(&self, ground: Vec2) -> IVec2;    // floor(ground / cell_size)
    pub fn project(&self, ground: Vec2) -> Vec2;            // orthogonal modes: identity. Isometric: below
    pub fn unproject(&self, screen: Vec2) -> Vec2;          // the exact inverse of project
    pub fn screen_to_cell(&self, screen: Vec2) -> IVec2;    // unproject, then ground_to_cell
}
```

**Isometric.** With `u = ground / cell_size` (the position in cell units):

```
project:   screen = ((u.x - u.y) * iso_size.x / 2,  (u.x + u.y) * iso_size.y / 2)
unproject: u.x = s.x / iso_size.x + s.y / iso_size.y ,  u.y = s.y / iso_size.y - s.x / iso_size.x ;  ground = u * cell_size
```

Logical +x runs up and to the right on screen, logical +y up and to the left, and a larger `x + y` is **farther** (higher on screen, drawn first). The cell `(0, 0)` is the diamond centred on `project((0.5, 0.5) * cell_size)`. `project` is linear, so a map entity's own translation projects the same way (a map moved by `t` in the ground plane appears at `project(t)`); an isometric map entity must have rotation 0 and scale 1 (`IsoTransform`).

What each mode means for the crate:

| | TopDown | Sidescroller | Isometric |
|---|---|---|---|
| Grid | orthogonal, `cell_size` | orthogonal, `cell_size` | orthogonal in the ground plane; drawn through `project` |
| Draw pivot and anchor | cell lower-left, anchor `(0, 0)` | same | the footprint centre, anchor `(0.5, footprint_centre_fraction)` (art bottom on the footprint's bottom corner, taller art grows up) |
| `sort` (farness, larger is drawn first) | the pivot's ground y: a y-sorted layer interleaves with characters | the pivot's ground y (rarely used; layers order by `render_layer`) | `u.x + u.y` of the cell centre |
| Height | ignored | ignored | `lift = level * level_height` (screen units, up), and `level` itself |
| Parallax | ignored | `TileLayer.parallax` | ignored |
| Typical layers | floor (Flat), walls and trees (Sorted), roofs (Flat, above) | background (parallax 0.5, Flat), ground (collides), foreground | one layer per height level, each Sorted |
| Collision | merged boxes of the kind grid | boxes and 45 degree slopes | merged boxes of the **ground** grid; heights are the game's rule (use kinds with `memberships` per height, open question 9) |

The formula for `sort` is what this crate guarantees. How render turns it into a depth (and how an isometric *camera* projects entities) is SP12's (#148); the glue calls whatever function SP12 defines for sprites with the tile's `sort`, so tiles and sprites share one rule (open question 1).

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

- **Neighbour test** for a cell holding a group's `base` (or any id in the group's `variants` range): a neighbouring cell counts if its id is the group's `base` or in `joins` (flags ignored). An empty cell and a cell in a chunk that does not exist do **not** count. The test uses the cell's own layer only.
- **Edge16** looks at N, E, S, W (N is +y): `mask = N*1 + E*2 + S*4 + W*8`, index 0 to 15, 16 variants.
- **Blob47** looks at 8 neighbours: `mask = N*1 + NE*2 + E*4 + SE*8 + S*16 + SW*32 + W*64 + NW*128`. A corner bit counts only if **both** adjacent edge bits are set (`NE` needs `N` and `E`), which leaves 47 distinct masks. The variant index is the mask's rank in the ascending list of those 47 values (`BLOB47_MASKS: [u8; 47]`, a `const` built by the same rule, with `blob47_index(mask) -> u8` through a 256-entry table). A test pins the count at 47, that all 256 raw masks reduce to a listed one, and that the rank-0 variant is the isolated tile.
- **Validation** (`BadAutotile`): `base` in `1..=count`; the id range `first..first + n` or every explicit variant inside `1..=count`; `base` is not another group's `base`; `joins` ids in range; a name that is valid and unique. The author lays the atlas out in mask-rank order (the common export order of tileset tools); an agent states `first` and the group is complete.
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

`friction`, `restitution`, `memberships` and `filter` are plain numbers because **this crate cannot name physics' `Material` or `CollisionLayers`** (C1); the glue builds `Material { friction, restitution, ..Default }` and `CollisionLayers { memberships, filter }` from them. A row in `TileSet.collision` with `kind` 1 to 6 overrides that built-in (a bouncy floor); `CollisionTable::get(kind)` is the one lookup. A one-way platform is a user kind whose `memberships` is the bit the game gives its character controller's `one_way_layers`. A **tile's kind ignores its orientation flags** (a mirrored slope is a different tile id with the mirrored kind; open question 7).

**The kind grid.** For each chunk position, the cell's kind is the kind of the first non-empty tile found from the **last** `collides` layer to the first, with a non-zero `TileDef.kind` (a decoration tile of kind 0 on a top layer lets the layer below show through for collision). `MapCache::sync` rebuilds a chunk's grid only when its key changed (see "Change detection"), in O(1024 * collides layers). The grid is `[u16; 1024]`, 0 meaning no collision, row 0 the lowest y.

**What an edit sends.** Nothing is queued and no cell list exists. A write updates the chunk's stamp. When `tilemap_sync` runs (once per frame in `PostUpdate`, for a changed map), it rebuilds the kind grid of each chunk whose key changed; if the new grid differs from the old one it records a `ChunkChange { pos, kinds_stamp }` (with `kinds_stamp` 0 when the chunk has no collision cell left, and an entry for a chunk that vanished). The glue drains these with `MapCache::take_collision_changes`. **However many edits touched a chunk in a frame, the glue sees at most one change for it**, always against the final state, and a visual-only edit (a flower tile of kind 0) produces none. So the work the facade does per edit is exactly physics-2d.md's per-edit budget: re-merge, diff, `Commands`.

**The collider plan.** `plan_colliders(&ChunkKinds, &CollisionTable, &mut ColliderPlan)` is the masking of physics-2d.md constraint 4, done where the kinds live:

```rust
pub struct ChunkKinds<'a> { pub pos: IVec2, pub cells: &'a [u16; CHUNK_CELLS], pub stamp: u64 }
pub struct ColliderPlan { pub merge_cells: Vec<u16>   /* 1024: kinds whose shape is Box, others 0 */, pub specials: Vec<SpecialCell> }
pub struct SpecialCell { pub cell: UVec2, pub kind: u16 }     // one per non-Box cell, in row-major order
```

The glue then (per changed chunk, TG3): calls `CellMerger::merge(&CellGrid { width: 32, height: 32, cells: &plan.merge_cells }, &mut rects)`, builds each `CellRect` into a child collider of the chunk's host entity (below), and builds each special into its own child with a `ConvexPolygon` from `TileShape::points`. It diffs against the host's existing children by `(x, y, width, height, kind)` for boxes and `(x, y, kind)` for specials, keeps the unchanged ones and spawns or despawns the rest. Merging stays inside one chunk, so boxes of neighbouring chunks meet edge to edge (open question 4).

**The chunk host.** One entity per chunk that has any collider, a **child of the map entity**, with `Transform2d` at the chunk's lower-left ground corner and a reflected component `TileChunkHost { map: Entity, chunk: IVec2 }` (`custom(derived = true)`). Its children are the colliders (`Collider`, no `RigidBody`: static colliders, physics-2d.md). Hosts and colliders are spawned by the glue at run time and carry no `SceneMember`, so a scene save never writes them; they are rebuilt from the map after a load. A map whose subtree is respawned by an undo gets its hosts back from the snapshot, and the glue **adopts** them (one host per `(map, chunk)`; an extra one is despawned and counted).

### Draw output

```rust
pub struct TileDraw {
    pub pivot: Vec2,        // map-local GROUND position of the quad's pivot
    pub anchor: Vec2,       // the pivot inside the quad, (0,0) lower-left to (1,1) upper-right
    pub size: Vec2,         // quad size in world units (see "Per-tile quad size")
    pub rect: Rect,         // the atlas sub-rectangle in texels, top-left origin
    pub flags: TileFlags,   // orientation, to be folded into the transform and Flip by the glue
    pub layer: u16,         // index into Tilemap::layers: the glue reads render_layer, z, tint, mask, sort and parallax from it
    pub sort: f32,          // farness: larger is farther and drawn first (see "Projections and the three modes")
    pub level: i16,         // the layer's height level (isometric), else 0
    pub lift: f32,          // level * level_height, screen units up (isometric), else 0
}
```

`MapCache::collect(&mut self, map: &Tilemap, view: Rect, out: &mut Vec<TileDraw>) -> CollectStats` appends the tiles of every visible chunk of every visible layer, in layer order, then chunk `(y, x)` order, then row-major cell order (deterministic). `view` is in map-local **ground** space; the glue builds it from the camera rectangle (an isometric camera rectangle is unprojected and its bounding box taken), and `collect` grows it by the tileset's largest overhang (art taller or wider than its footprint) so a tall tile whose base is just outside the view still draws. A stale visible chunk is rebuilt lazily inside `collect`, so a map nobody looks at costs nothing after the first frame. Layers with `visible == false`, an `a == 0` tint, or no overlap with the view contribute nothing.

The per-chunk cache holds `VisualTile { cell: u16, tile: u16, flags: u8 }` (the autotile-resolved id and the cell's flags) for the chunk's non-empty cells; `collect` turns each into a `TileDraw` with a few multiplications.

**How the glue builds a `SpriteDraw`** (TG2; render-v1.md `SpriteDraw::new` then field assignment, because the type is `non_exhaustive`):

- `texture` is `TextureStore`'s handle for `tileset.image`; `rect` is `Some(draw.rect)`; `size`, `anchor`, `layer` (`TileLayer.render_layer`), `mask` and `tint` (the layer's tint) come from the draw item and its layer.
- `transform` places the pivot: the map's `GlobalTransform2d` applied to `draw.pivot` (orthogonal modes), or, in isometric, the map's ground translation plus `draw.pivot` in the ground plane, with the screen shift `lift` added upward. If the camera does not project entity positions (open question 1), the glue applies `Projection::project` itself.
- **Depth:** a `Flat` layer sets `depth = z`. A `Sorted` layer calls the same depth rule SP12 defines for a sprite at `z` with `draw.sort`; until #148 merges, TG2 is blocked on it.
- **Parallax** (sidescroller): the pivot is shifted by `(1 - parallax) * main_camera_center`, where the main camera is the lowest-`order` active `Camera2d` (render-v1.md). The scene view in the editor shows the same offsets (open question 10).
- **Orientation:** `Orientation` becomes `Flip` and, for `transpose`, a quarter turn about the quad centre (the quad is then square: `TransposeNotSquare`).
- The view passed to `collect` is the union of `visible_rect()` of every active pass, as physics' debug draw bounds are (physics-2d.md G1).

### Public API sketch

```rust
impl Tilemap {
    pub fn new(mode: MapMode) -> Tilemap;                          // one layer "ground"; cell_size and iso_size per mode
    pub fn projection(&self) -> Projection;
    pub fn get_tile(&self, layer: usize, cell: IVec2) -> Tile;     // EMPTY for a missing chunk, layer or cell
    /// Checked write: layer exists, |cell| <= MAX_CELL_COORD, inside `bounds`, id <= tileset.count (or 0).
    /// Creates the chunk if needed. Returns the previous tile. Never touches the cache (D4).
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
    pub fn fingerprint(&self) -> u64;
}

#[derive(Default)] pub struct MapCache { /* per layer: Vec<ChunkCache> sorted like the chunks; tileset tables; fingerprint */ }
impl MapCache {
    pub fn sync(&mut self, map: &Tilemap) -> SyncReport;                                  // kind grids, drops dead chunks
    pub fn collect(&mut self, map: &Tilemap, view: Rect, out: &mut Vec<TileDraw>) -> CollectStats;
    pub fn take_collision_changes(&mut self, out: &mut Vec<ChunkChange>);
    pub fn chunk_kinds(&self, pos: IVec2) -> Option<ChunkKinds<'_>>;
}
pub struct SyncReport { pub kind_rebuilds: u32, pub chunks_dropped: u32, pub tileset_changed: bool }
pub struct CollectStats { pub chunks_visible: u32, pub chunks_rebuilt: u32, pub tiles: u32, pub skipped: u32 }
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
- **Atomic.** `apply_paint` validates every cell first and writes only if all pass, so a failed paint leaves the map unchanged (the bus contract). A paint that changes a cell to the tile it already has is not counted and is not in the patch.
- A patch stores 12 bytes per changed cell (cell and previous tile). A 262,144-cell paint is 3 MiB of undo state, inside the bus's 16 MiB history cap.

### Plugin: components, systems, schedules

`TilemapPlugin` (feature `plugin`) does this in `build`:

- Registers the reflected types (the list under "Reflected surface") and the resources `TilemapSettings` and `TilemapStats`.
- Declares the system set `TILEMAP` (in `PostUpdate`, `before_set(PROPAGATE)`) and adds `tilemap_sync` to it.
- Registers `tilemap_paint`, `tilemap_layer` (commands) and `tilemap_get_tiles`, `tilemap_get_info` (queries) with `register_command` and `register_query`.

**`tilemap_sync`** (`PostUpdate`, set `TILEMAP`). For each `(Entity, &Tilemap, Option<&mut TilemapCache>)` with `Changed<Tilemap>` (an `Added` row counts as changed): validate, repair what the issue table says is repaired (`prune_empty`, the default layer, chunk order, duplicate names; a repair is a write, so it happens once and the next frame sees no change), insert `TilemapCache` if absent, call `MapCache::sync`, and update `TilemapStats`. `TilemapCache` is a **separate, non-reflected component** that holds the `MapCache`, so cache writes never mark `Tilemap` changed. A frame where no `Tilemap` changed does no work.

**Schedules (SP3).** Both the sync and the glue systems run in `PostUpdate` or `Extract`, never `Update`, so an editor in Edit mode (`SimulationMode::Frozen`) sees a painted tile the same frame and every system has a Frozen-mode test. `tilemap_sync` is `before_set(PROPAGATE)` so a host entity the facade spawns after it gets its `GlobalTransform2d` in that frame's propagation; physics then builds the static colliders under its two-frame rule (physics-2d.md), so colliders appear **one frame later than the paint**, and `TilemapStats.collider_pending` counts the chunks still waiting (the number an agent polls, reported by `tilemap_get_info`).

**Play in the editor.** A map edited in Play is restored by `play_stop` (the scene is instantiated again); `TilemapCache` and the hosts are derived and rebuild. `TilemapSettings` is an engine resource and carries no `play_snapshot`.

### Threading

`Tilemap`, `MapCache` and every type above are `Send + Sync` plain data. The MVP is single-threaded per map: `tilemap_sync` and `collect` run inside their schedules, which may run on a worker but never concurrently for the same map (an exclusive `&mut` through the ECS). Different maps may sync in parallel under the `PostUpdate` parallel executor (`app-platform.md`); no lock is taken and no global state exists (`mix` has no random seed). The per-chunk rebuilds are independent, so a later `parallel_for` over visible chunks is additive (it needs a `tasks` edge, which this spec does not add). On wasm32 everything runs on the one thread.

### Game types

The roadmap's sample scenes use the crate like this (design rule 5: nothing here blocks any of them).

| Game | Mode | What it uses |
|---|---|---|
| Top-down | `TopDown` | A Flat floor layer, a Sorted layer for walls and trees (the character walks behind them), `collides` on the walls layer, merged boxes |
| Sidescroller | `Sidescroller` | Parallax background layers (Flat, `parallax` 0.3 to 0.8), a `collides` ground layer with slope kinds 2 to 5, a one-way kind, the character controller of physics (P17) |
| Isometric | `Isometric` | One Sorted layer per height level (`level` 0, 1, 2, `level_height`), autotiled terrain, collision in the ground grid with per-height `memberships` |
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
| Not reflected | `TilemapCache` | derived caches |
| Value kind | `Chunk` | repr `String`, the spelling above |
| Types in the component | `TileLayer`, `TileSet`, `TileDef`, `AutotileGroup`, `AutotileKind`, `KindDef`, `TileCollision`, `TileShape`, `MapMode`, `LayerSort`, `CellBounds` | `#[reflect(Default)]` where a default exists; `Tilemap::default()` is `Tilemap::new(MapMode::TopDown)` |
| Resource | `TilemapSettings` | `collider_chunks_per_frame: u32` (8, range 1 to 256: how many chunks the glue re-merges per frame), `max_paint_cells: u32` (262,144, range 1 to 1,048,576). Editable with `ecs_set_resource_field` |
| Resource | `TilemapStats` | read-only (`custom(readonly = true)`): `maps`, `chunks`, `cells`, `chunks_rebuilt` (last frame), `kind_rebuilds`, `collider_pending`, `missing_textures`, `skipped_cells`, `issues` |
| Commands | `tilemap_paint`, `tilemap_layer` | below |
| Queries | `tilemap_get_tiles`, `tilemap_get_info` | below |
| Types of the above | `PaintShape`, `TileSpec`, `LegendEntry`, `LayerOp`, `LayerInfo`, `TileSetInfo`, `TilemapTiles`, `TilemapInfo`, `PaintOutput` | reflected, so the schemas come from `TypeInfo` |

Not reflected: `MapCache`, `Projection`, `ColliderPlan`, `TileDraw` (plain Rust data for the glue and the editor).

### Commands and queries

Names are `<domain>_<verb>`. Entities travel as `"{index}v{generation}"`, cells as `{x, y}`. Every output carries the world `tick`.

| Name | Kind | Undo | What |
|---|---|---|---|
| `tilemap_paint { map, layer, shape, tile }` | command | the `CellPatch`, in reverse; **merges** within a gesture when both are `Cells` for the same map, layer and tile | Paints cells. `layer` is a layer **name**. `shape` is the `PaintShape` above (cells, rect, line, flood, stamp); `tile` is a `TileSpec` (ignored by `Stamp`, which uses its legend). Output `PaintOutput { changed, chunks_created }`. Errors: `unknown_entity` (not a map), `invalid_params` (unknown layer, with the valid names), `validation_failed` (unknown tile name, a cell out of range, outside `bounds`, `TooManyCells`, `RegionUnbounded`, a stamp character outside the legend) |
| `tilemap_layer { map, op }` | command | the inverse op; a `Remove` of a layer with more than 4 MiB of cells is `NotUndoable` (`undo_kind` reads the layer) and says so in `warnings` | `LayerOp` is `Add { name, index?, from?: String /* copy the settings of this layer */ }`, `Remove { name }`, `Move { name, to }`, `Clear { name }`. The other layer fields (`visible`, `level`, `tint`, `parallax`, `collides`) are edited with `ecs_set_field` on `layers[i].<field>`, undoable and generic. Errors: `validation_failed` (`LayerNameTaken`, `TooManyLayers`, removing the last layer) |
| `tilemap_get_tiles { map, layer, min, max }` | query | | The cells of the rectangle (at most 65,536) as `rows: [String]`, **top row first**, in the spelling of a chunk row (`"0*5 12x 3"`), with `min`, `max` and `nonempty`. The agent reads a map like a picture and can feed the rows back as a `Stamp` |
| `tilemap_get_info { map }` | query | | `mode`, `cell_size`, `iso_size`, `bounds`, per layer `LayerInfo { name, index, visible, level, collides, chunks, nonempty, used_bounds }`, `TileSetInfo { image, count, names (at most 256), autotile_groups, kinds }`, `collider_pending` (chunks whose colliders are not built yet), and the first 32 issues. Small even for a large map, so an agent never has to `ecs_get_entity` a `Tilemap` |

Rules shared with the other plugin crates (editor-mcp-mvp.md "The command model"): validate first and mutate last (`apply_paint` is atomic); a query changes no stamp (they only read, and `MapCache` is not touched: `tilemap_get_info` reads `TilemapStats` and the component); a command output is reflected so it has a schema.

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
| Stamp a copied selection | `tilemap_paint` `Stamp` (the selection is a `tilemap_get_tiles` result) |
| Layer panel: add, remove, reorder, clear | `tilemap_layer` |
| Layer panel: visibility, level, tint, parallax, collides | `ecs_set_field` on `layers[i].<field>` |
| Tile palette | read-only view of `TileSet::atlas_rect` over the texture (the editor has the render edge) |
| Tileset, autotile groups, collision kinds | the inspector on `Tilemap.tileset` (generic widgets, list rows) |
| Grid overlay, collision overlay, hover cell | pure functions of `Projection` and `MapCache::chunk_kinds` (`screen_to_cell` for the hover); drawn through render's debug lines, no command |
| Map mode, cell size, bounds | the inspector (`ecs_set_field`) |

What the editor needs from the crate is therefore public and plain: `Tilemap`, `Projection`, `TileSet::atlas_rect`, `MapCache::chunk_kinds`, `apply_paint` only through the commands (the editor never calls it directly: design rule 3), and the reflected types. The tool is Windows-only like the editor.

### Recorded for other specs

This PR may not edit these files (parallel PRs and the "one spec file" rule). Each needs the change below; the architect files it, or the owning spec absorbs it.

| Spec | What it must record |
|---|---|
| `editor-mcp-mvp.md` (SP8, #149) | The `tilemap` row in its tool table: `tilemap_paint`, `tilemap_layer` (C, U) and `tilemap_get_tiles`, `tilemap_get_info` (Q), registered by `exitium_tilemap`; the tally (+4 live, +4 client-visible); the tilemap tool's actions in the table above as the editor lane's issues; `Tilemap` and `TileChunkHost` in its exposure rows; the `hidden` chunks and the generic-read note |
| `render-2d-breadth.md` (SP12, #148) | The depth rule for a sprite at `z` with a `sort` farness (`TileDraw.sort`), `lift` and `level` for isometric; whether the isometric camera projects entity positions (the glue then uses ground-plane pivots) or the glue projects with `Projection::project` (open question 1); that the iso projection formula is the one in "Projections and the three modes" |
| `physics-2d.md` (SP7, #143) | Nothing to change. This spec follows constraints 1 to 5: 32-cell chunks, a `u16` grid per chunk with 0 for none, the per-kind table with `Box` and four 45 degree slopes and `sensor`, slopes masked before `merge`, and the 0.5 ms and 2 ms edit budgets (met below) |
| `mvp-roadmap.md` (#170) | The tilemap lane is 10 issues (TM1 to TM10) and the facade tail 4 (TG1 to TG4); the tilemap performance row is met by the budgets below; SP11's index row names `tilemap.md` |

## Performance

CPU only; min-spec (4 cores, 8 GB). "Not optimized" (roadmap contract 4) means each row is a budget to pass, not a target to beat. Rows marked (roadmap) are the roadmap's numbers.

| Item | Budget |
|---|---|
| `Tilemap::set_tile` (checked, random cell in a 1,000 by 1,000 map, hot chunk hint) | <= 200 ns (roadmap) |
| `Tilemap::get_tile` | <= 40 ns |
| `Chunk::set` alone (stamp update) | <= 10 ns |
| `Chunk::parse`, a chunk of average run length 4 / of no runs (1,024 tokens) | <= 8 us / <= 25 us |
| `Chunk::to_text`, the same two | <= 8 us / <= 25 us |
| Load a 1,000 by 1,000 map from text (977 chunks, one layer, average run 4), including validation | <= 300 ms (roadmap). The no-run worst case is measured and reported, not gated |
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
- **Tileset and map (TM2).** Atlas rectangles for margin and spacing (golden numbers), names and the validation table row by row, `Tilemap::new` per mode, `set_tile` errors (`CellOutOfRange`, `OutsideBounds`, `TileOutOfRange`).
- **Projection (TM3).** For each mode `ground_to_cell(cell_to_ground(c)) == c` over a grid including negatives; isometric `unproject(project(p)) == p` within 1e-4 for random points; the four diamond corners of cell (0, 0); the `screen_to_cell` of every pixel of a cell's diamond is that cell; `sort` increases with `x + y` in isometric and with `y` in the other modes; `TileDraw` pivot and anchor for a taller-than-footprint tile in each mode (golden numbers); quad size scaling.
- **Autotile (TM4).** Blob47: 47 distinct masks, all 256 raw masks reduce to a listed one, the corner rule, rank 0 is the isolated tile; Edge16 for all 16 masks; neighbours across a chunk border; `joins`; a group with a bad range is `BadAutotile` and draws its base; an unknown variant `0` falls back to base; a map without groups never reads a neighbour (a counter).
- **Visual cache (TM5).** A chunk is rebuilt exactly when its stamp or neighbour key changes (a rebuild counter), not otherwise; an edit on a border cell of an autotile layer rebuilds the neighbour chunk and an edit in the middle does not; draw order is deterministic across runs; `view` culling and the overhang; invisible layers, `a == 0` tint and a missing atlas rectangle draw nothing and are counted.
- **Collision (TM6).** The six built-in kinds' points are convex, counter-clockwise and inside the unit square; a user row overrides a built-in; kind priority across layers (a decoration of kind 0 shows the layer below); the grid is rebuilt only for changed keys, a visual-only edit produces no `ChunkChange`, a collision edit produces exactly one however many edits, a vanished chunk produces `kinds_stamp` 0; `plan_colliders` masks every non-`Box` kind and lists it as a `SpecialCell`, and sensors stay mergeable; a tileset edit changes the fingerprint and re-syncs all chunks.
- **Text and reflection (TM7).** `Chunk::parse` accepts and rejects every case in "Chunk text spelling" with the right column, and `write(parse(write(x))) == write(x)` over 10,000 seeded random chunks (checked against `Chunk::set` by cell); a `Tilemap` round trip through `exitium_serial` text and binary for each mode, against checked-in golden files that the writer produced and a reviewer read; `ecs_set_field` on a chunk path goes through `parse` (a bad value is an error and the map is unchanged); the schema hash sees `Chunk` as a string; the 1,000 by 1,000 load bench.
- **Plugin (TM8).** A paint is seen by `tilemap_sync` the same frame; a reflective chunk replacement is seen (the stamp differs); an unchanged map does no work (a counter); every repair of the validation table; `TilemapCache` is not `Changed` by a sync (so `Changed<Tilemap>` is quiet the next frame); every system also passes with `SimulationMode::Frozen`; despawning a map drops its cache.
- **Paint (TM9).** Each shape on a small map against a hand-written expected grid; stamp orientation (top row first, origin lower-left) and legend errors; a flood fill that is bounded by tiles, by `bounds`, and one that exceeds `max_cells` (nothing changes); atomicity (a bad cell in the middle leaves the map unchanged); `revert(apply)` restores every stamp; `merge` of two `Cells` patches equals one paint.
- **Commands (TM10).** Every command: apply, undo, redo gives equal maps (stamps); a failed command leaves the world unchanged (the bus's debug check); gesture merge (two `Cells` strokes are one undo step, a `Rect` is not); layer ops and their undo (a 5 MiB layer is `NotUndoable` with a warning); each error code; the two queries' output limits and top-first row order; the output types have schemas; **the command and query names appear in the registry** (the parity test grows in TG4).
- **Facade (TG1 to TG4).** Draw list: for each mode a 8 by 8 map produces the expected `SpriteDraw` values (positions, anchors, sizes, flips, layers, depths) and the same list from a map built by `tilemap_paint`; colliders: a known map gives the expected number of boxes and specials, an edit changes only the affected children, an undo restores them, the edit-path bench numbers; a respawned map adopts its hosts; the asset request for the tileset image; **a tilemap built through the MCP tools equals one built by replaying the editor tool's command sequence** (Stage 4 exit); parity: every tool above is reachable through the generic registry.

## Dependencies and wiring

**No crates.io dependency** (D12). Nothing needs a "why not std" row: `splitmix64` is five lines, run-length text is a loop, and the geometry is glam through `exitium_core`. `criterion` (a dev-dependency) is already in `[workspace.dependencies]`.

**Intake 3 (C5, for #158; this spec adds nothing to intake 1 or 2):**

- Crate edges: `exitium_tilemap -> exitium_core`; under the `reflect` feature `exitium_reflect`; under the `plugin` feature (which implies `reflect`) `exitium_ecs`, `exitium_app`, `exitium_command`. Dev-dependencies: `criterion` (with `[[bench]]` entries `tiles`, `chunk`, `collect`, `text`, `paint`, `harness = false`) and `exitium_serial` (the text round-trip tests; a foundation crate, so no C1 issue; R3 counts it).
- `exitium_editor -> exitium_tilemap` with the `plugin` feature (C3, already in the roadmap's intake 3 list).
- Facade: `exitium -> exitium_tilemap` (the facade depends on every runtime crate; the edge is in intake 3 because this crate gets its dependencies there).
- `exitium_reflect_derive`: `exitium_tilemap` joins `ENGINE_CRATES` (C8; the `crate_paths.rs` drift test fails otherwise), since the crate uses `derive(Reflect)`.
- **No edge** to `exitium_render`, `exitium_physics`, `exitium_assets`, `exitium_data`, `exitium_scene`, `exitium_ui`, `exitium_mcp`, `exitium_tasks` or `exitium_profiler`, in either direction, normal or dev (C1). In particular the collider glue test that needs `CellMerger` is a **facade test** (TG3), not a tilemap test.
- `exitium_tilemap` stays out of `NATIVE_ONLY` (it builds for wasm32) and needs no `FEATURE_CHECKS` entry beyond the default.
- `CLAUDE.md` for the crate: TM1 writes it (the crate directory is in its Footprint).

## Open questions

Each has a recommendation; none blocks TM1 to TM10 except 1, which blocks only TG2.

1. **Who projects an isometric world?** If SP12's isometric camera mode projects entity positions (ground-plane `Transform2d`, as physics assumes), tiles are drawn at `pivot` in ground space like any sprite. If it does not, the glue calls `Projection::project`. The iso formula, the `sort` farness and `lift` are fixed here; only the call site is open. *Recommended:* the camera projects positions (one rule for tiles, characters and debug lines), with `iso_size` a camera setting equal to the map's. Decided when #148 merges; TG2 waits for it.
2. **Share a tileset between maps.** Inline duplicates the tileset text per map. *Recommended:* inline now (D6). Later and additive: `Tilemap.tileset_ref: Option<Guid>` to a `TileSet` registered as a data asset by the facade (`register_type_data::<TileSet, ReflectDataAsset>()`, data-assets-prefabs.md), resolved by glue into the inline field. Prefabs already share a whole map.
3. **Large generic reads.** `ecs_get_component` of a big `Tilemap` is megabytes. *Recommended:* leave it; the dedicated queries are the documented way. If agents trip on it, SP8 can add a per-type "summarize" hint (a `custom` key) that the generic read honours.
4. **Seams between chunk colliders.** Boxes merge inside a chunk only, so the floor has an edge every 32 cells. The character controller shape-casts with a skin, which should ignore flat seams, but ghost-collision snags on slope-to-box joins are possible. *Recommended:* accept; if the sidescroller sample snags, add a map-wide merge to TG3 (the facade can merge across chunk rows) and re-measure the edit budget.
5. **Animated tiles.** Additive: `TileDef.animation: Option<{ frames, frame_ms }>` and a time input to `collect` (animated cells are listed apart from the chunk cache so a frame does not rebuild it). *Recommended:* after Aseprite import (SP12) lands, as a follow-up issue.
6. **Throttle visual rebuilds.** A camera teleport rebuilds up to 40 chunks in one frame (8 ms). Throttling shows holes. *Recommended:* no throttle; revisit if a sample scene drops a frame on a teleport.
7. **Orientation and collision kinds.** A flipped slope tile keeps its unflipped kind. *Recommended:* the tileset defines the mirrored tile and its kind; flags are for art. Mirroring kinds by flags is additive (a flag on `KindDef`).
8. **Tiled (`.tmx`) and LDtk import**, and **hex grids.** *Recommended:* not in the MVP; an importer is a command and a parser, filed when a game needs it.
9. **Collision by height in isometric.** *Recommended:* the game maps heights to `memberships` bits on kinds and sets the character's `filter` per level (no engine concept). Revisit with the isometric sample.
10. **Parallax with several cameras.** One draw list serves every pass, so parallax uses the main camera, and the editor's scene view shows the game camera's offsets. *Recommended:* accept; the editor may force `parallax` to 1 in its view later.
11. **Stamp collision.** The 64-bit stamp collides with probability about 2^-64 per pair of contents and only delays a rebuild. *Recommended:* accept.
12. **Chunk size.** Fixed at 32 (physics allows up to 64). *Recommended:* a constant, because it is part of the text format; a different size would be a different `Value` kind.

## Implementation issues

Filed by the architect after this spec merges, with the `file-issue` skill (an existing issue that carries `needs-spec` for this work has the label lifted once this spec merges, instead of a duplicate being filed). Each fits one PR (about 600 changed lines or fewer), has acceptance criteria, `Blocked by` lines and the footprint shown, and is `Blocked by` intake 3 (#158, C6). Labels: `area:tilemap` and `role:impl-tilemap` for TM1 to TM10; `area:facade` for TG1 to TG4. Every criterion list also includes `cargo xtask ci all`, the wasm build, and the benchmarks named for the issue. Because every TM issue edits `crates/exitium_tilemap/`, they are a chain (R1); the lane is Stage 4, beside render v2, assets and physics tooling (no shared crate, C1). The TG issues hold the facade (R2) and run alone, after the lanes they touch have finished (R3).

The shared TM footprint is:

```
## Footprint
- Edits: crates/exitium_tilemap/
- Governs: none
- Hotspots: none
- New crate edges: none
```

- **TM1 `feat(tilemap): tiles, chunks, layers and change stamps`** (about 450 lines). Footprint as above; also writes `crates/exitium_tilemap/CLAUDE.md`. Acceptance: `Tile`, `TileFlags`, `Orientation`, `Chunk` (cells, `count`, `stamp`, `ring`, `get`, `set`), `TileLayer` with the sorted chunk `Vec`, binary search with a last-hit hint, `get`, `set`, `prune_empty`; the constants; `error.rs` with `TilemapError`; benches `tiles/{set,get}` and `chunk/set` against the budgets; the storage tests of the Test plan (model check, stamp equals recomputation, order invariant). Standalone, `exitium_core` only. Blocked by: #158.
- **TM2 `feat(tilemap): TileSet, Tilemap and validation`** (about 450 lines). Footprint as above. Acceptance: `TileSet`, `TileDef`, `CellBounds`, `MapMode`, `Tilemap` with `new`, `get_tile`, `set_tile` (checked), `layer_index`, `used_bounds`, `resolve_tile`; `atlas_rect`, `find`, `kind_of`, the quad scale; `validate` with every row of the validation table that does not need autotile or collision (those rows are completed by TM4 and TM6); atlas and validation tests. Blocked by: #158, TM1.
- **TM3 `feat(tilemap): projections for the three modes`** (about 400 lines). Footprint as above. Acceptance: `Projection` with `cell_to_ground`, `ground_to_cell`, `project`, `unproject`, `screen_to_cell` for the three modes as specified; `draw.rs` with `TileDraw`, the pivot, anchor, size, `sort`, `lift` computation for one tile in each mode and the `Orientation` helpers; the projection tests (round trips, corners, ordering). Blocked by: #158, TM2.
- **TM4 `feat(tilemap): autotile groups`** (about 450 lines). Footprint as above. Acceptance: `AutotileGroup`, `AutotileKind`, the Edge16 and Blob47 masks, `BLOB47_MASKS` and `blob47_index`, the neighbour test across chunks, resolution of a painted cell to a tile id, the `BadAutotile` validation rows; the autotile tests. Blocked by: #158, TM3.
- **TM5 `feat(tilemap): visual cache and draw collection`** (about 550 lines). Footprint as above. Acceptance: `MapCache` visual half (`ChunkCache`, the stamp and neighbour key, lazy rebuild), `VisualTile`, `collect` with the view, overhang, layer filters and deterministic order, `CollectStats`; benches `chunk/rebuild_visual{,_blob47}` and `collect/visible_3000` against the budgets; the visual cache tests. Blocked by: #158, TM4.
- **TM6 `feat(tilemap): collision kinds, kind grids and the collider plan`** (about 550 lines). Footprint as above. Acceptance: `TileCollision`, `TileShape` (with `points`), `KindDef`, the built-in kinds and their consts, `CollisionTable`, the `BadKind` and `UnknownKind` validation rows, the kind grid in `MapCache::sync` with the key from the stamps and the fingerprint, `ChunkChange` and `take_collision_changes`, `chunk_kinds`, `plan_colliders`; benches `chunk/{rebuild_kinds,plan_colliders,sync_1000}`; the collision tests. Blocked by: #158, TM5.
- **TM7 `feat(tilemap): reflection, the Chunk value kind and the text round trip`** (about 580 lines; high-risk review: save and serialization format). Footprint as above. Acceptance: `Chunk::parse` and `to_text` exactly as in "Chunk text spelling" and the hand-written `Reflect` and `ReflectFromReflect` for `Chunk` as a `Value` of repr `String` with the stable name `exitium_tilemap::Chunk` (reflect-model.md "Value kinds with an invariant": every write ends in `parse`), `cfg_attr` derives on every type of the reflected-surface table with `hidden` on `chunks` and the pinned `type_name`s, golden text files for a map in each mode (written by the writer and read by a reviewer), the text and binary round trips, the property test of 10,000 chunks, benches `text/*`; the 1,000 by 1,000 load meets its budget. Blocked by: #158, TM6, the reflect lane (Value kinds, `#31` to `#37`), the serial text lane (S1 to S12).
- **TM8 `feat(tilemap): TilemapPlugin, components and the sync system`** (about 500 lines). Footprint as above. Acceptance: the `plugin` module as in "Plugin: components, systems, schedules": `Tilemap` as a `Component`, `TilemapCache`, `TileChunkHost` (`derived`), `TilemapSettings`, `TilemapStats`, the `TILEMAP` set and `tilemap_sync` with every repair of the validation table, type registration; the plugin tests of the Test plan, each also under `SimulationMode::Frozen`. Blocked by: #158, TM7, app A1 and A2 (`Plugin`, schedules and the set constants).
- **TM9 `feat(tilemap): paint operations and cell patches`** (about 550 lines). Footprint as above. Acceptance: `paint.rs` as in "Paint operations" (all five shapes, `TileSpec` name resolution with suggestions, the legend, the limits, atomicity, `CellPatch::{revert, merge, changed}`); benches `paint/*`; the paint tests. No ECS and no command code. Blocked by: #158, TM8 (the chain), TM2.
- **TM10 `feat(tilemap): tilemap commands and queries`** (about 600 lines). Footprint as above. Acceptance: `TilemapPaint`, `TilemapLayer`, `TilemapGetTiles`, `TilemapGetInfo` and their reflected types, registered from `TilemapPlugin::build` under exactly the four `NAME`s of "Commands and queries" (`register_command`, `register_query`), `merge` for `Cells` strokes within a gesture, `undo_kind` for a large layer removal, the error mapping to bus codes, the output limits; the command tests of the Test plan (apply, undo, redo equality; failure leaves the world unchanged); the schemas appear in the registry. Blocked by: #158, TM9, editor-mcp-mvp.md CB1 to CB6 (the registry and the bus).
- **TG1 `feat(exitium): tilemap plugin, re-exports and tileset asset requests`** (about 300 lines; high-risk: facade API). Footprint: Edits: none; Governs: none; Hotspots: `crates/exitium/`; New crate edges: none (`exitium -> exitium_tilemap` is in intake 3). Acceptance: `exitium::tilemap` re-exports every public type in a public signature (`Tilemap`, `TileLayer`, `TileSet`, `TileDef`, `AutotileGroup`, `AutotileKind`, `KindDef`, `TileCollision`, `TileShape`, `MapMode`, `LayerSort`, `CellBounds`, `Tile`, `TileFlags`, `Chunk`, `Projection`, `TileDraw`, `MapCache`, `PaintShape`, `TileSpec`, the kind consts, `TilemapPlugin`, `TilemapSettings`, `TilemapStats`, `TileChunkHost`, `TilemapError`, `TilemapIssue`); `TilemapPlugin` added to `DefaultPlugins`; the change-driven request of each map's `tileset.image` through `AssetServer::request` (`Query<&Tilemap, Changed<Tilemap>>` and a `Local<HashSet<Guid>>`, in `PostUpdate` before `Extract`, the same schedule and rule as FA1); a headless test that a map with an image `Guid` requests it once and a `Frozen` test of the same; the API change gets extra reviewer scrutiny. Blocked by: #158, TM8, assets FA1, and the facade chain (the facade runs alone).
- **TG2 `feat(exitium): tilemap to renderer glue`** (about 550 lines; high-risk: facade API). Footprint as TG1. Acceptance: the `Extract` system of "How the glue builds a `SpriteDraw`" (`collect` with the union of every active pass's `visible_rect()`, then `SpriteDraw::new` and field assignment: texture from `TextureStore`, rect, size, anchor, flip and quarter turn, layer, mask, tint, depth by the SP12 rule, parallax, `lift`), counting `missing_textures` and `skipped`; the draw-list tests of the Test plan for all three modes and a `Frozen` test; bench `exitium/tiles/draw`; the 3,000-tile budget row. Blocked by: #158, TG1, TM5, TM8, render I15 and I21 (extraction and the stores), the SP12 depth-sort issue of `render-2d-breadth.md` (and so open question 1).
- **TG3 `feat(exitium): tilemap colliders into physics`** (about 550 lines; high-risk: facade API). Footprint as TG1. Acceptance: the system of "The chunk host" and "The collider plan" in `PostUpdate`, `after_set(TILEMAP)` and `before_set(PROPAGATE)`: host entities as children of the map with `TileChunkHost`, `plan_colliders` then `CellMerger::merge` per changed chunk, boxes as static `Collider { shape: Shape::Box, report_events: false }` children, slopes and other polygons as `ConvexPolygon` children, the diff keyed by rectangle and by special cell, at most `collider_pending`-reported `collider_chunks_per_frame` chunks per frame, adoption and de-duplication of hosts, removal for a vanished chunk or a deleted map; the collider tests and `exitium/tiles/edit` against the 0.25 ms and 1 ms rows (the numbers and the adds and removes per edit in the PR body, as physics-2d.md asks). Blocked by: #158, TG2, TM6, TM8, physics P9 and P10 (static collider reconcile), P19 (`CellMerger`) and physics G1 (the plugin in `DefaultPlugins`).
- **TG4 `test(exitium): tilemap parity and the MCP-built map`** (about 400 lines). Footprint as TG1. Acceptance: the facade-hosted parity test grows to cover the four tilemap tools, `Tilemap` and `TilemapSettings` through the generic surface (the parity rule of `editor-mcp-mvp.md`); a test that builds a map in each mode through the real `exitium_mcp` subprocess and compares it, by `tilemap_get_tiles` and by stamps, with a map built by replaying the editor tool's command sequence; a scene save and load round trip of a map with colliders (the hosts are not saved, and are rebuilt). Blocked by: #158, TG3, TM10, the facade-hosted parity-test issue of `editor-mcp-mvp.md`, the editor's tilemap tool issue filed by SP8 (#149).

The editor's tilemap tool (about 3 of the 6 editor-breadth issues, `exitium_editor`) and the matching `tilemap` rows in the MCP tool table are filed by SP8 (#149) from the "Editor tool surface" above; they are `Blocked by` TM10 and the editor lane. The four sample scenes (the roadmap's Stage 4 samples) are the facade lane's, `Blocked by` TG4 and the tilemap lane's last issue.
