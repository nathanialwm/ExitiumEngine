# Spec: 2D breadth (pixel-art pipeline, palette swap, Aseprite import, normal-mapped lighting, camera modes and depth sorting)

- Issue: #148 (SP12 of `mvp-roadmap.md`)
- Crates: `exitium_render` (Stage 4 additions to its `plugin` module and to `camera.rs`, `batch.rs`, `light.rs`, `material.rs`, `present.rs`), `exitium_assets` (Stage 4 decoders). No new crate edge: everything that connects the two goes through the `exitium` facade (C1).
- Status: draft
- Builds on: `render-v1.md` (the five v2 hooks H1 to H5, the frame plan and the Stage 2 stores, SP5 #141) and `assets-scene-export.md` (the two reload rules of "Hot reload", `take_loaded_guid`, SP4 #140).

## Goal

Stage 4 of the roadmap restores 2D breadth: the pixel-art pipeline (virtual resolution, integer scaling, sub-pixel camera, palette swap and indexed colour, pixel-perfect rotation, Aseprite import), normal-mapped 2D lighting, and top-down, sidescroller and isometric camera modes with depth sorting and height levels. `render-v1.md` ships none of it and fixes only the seams (H1 to H5). This spec fills the seams, inside `exitium_render` and `exitium_assets`, without changing a signature that v1 defined.

The contract is the roadmap's decision 4: **"not optimized" means correct, tested and benchmarked to a baseline (design rule 4), with no tuning work beyond the stated budgets.** Every figure under "Performance" is a floor to reach, not a target to beat. The design therefore prefers the simplest algorithm that can meet its budget and keeps one clear line between CPU plans (pure functions, unit-tested and benchmarked on CI without a GPU) and the thin GPU layer that executes them, as v1 does.

What the five features need, in one sentence each:

- **Camera modes.** A camera has a mode (`Sidescroller`, `TopDown`, `Isometric`) that picks how world positions are projected to the screen and how sprites sort, so game code keeps logic coordinates on the ground plane.
- **Pixel art.** A camera may render at a low virtual resolution into a pooled `Nearest` render texture, and a `Pass::Fullscreen` blit presents it with integer scaling, letterbox bars and a sub-pixel shift, so the window shows crisp pixels while the camera scrolls smoothly.
- **Indexed colour and palette swap.** Indexed art (an indexed PNG, an indexed Aseprite file) keeps its palette indices in the texture, and a built-in material looks the colour up in a palette texture row, so one sprite sheet can wear many palettes.
- **Lighting.** Point, spot and directional lights, per-sprite normal maps and a per-camera ambient colour, done as one forward pass with a CPU-built tile table (no extra render targets, no G-buffer).
- **Aseprite.** `.aseprite` and `.ase` files are assets: the decoder packs a grid atlas and delivers frames, tags and slices; a `SpriteAnimator` plays them.

## Non-goals

- Shadows, light occluders and light cookies. Lights are unshadowed (open question 5).
- 3D, bloom, HDR output, post-processing chains and CRT filters. `Pass::Fullscreen` is a present blit, not a general post-process hook.
- User material textures and uniforms authored in assets. The renderer API (`MaterialDesc`) has them because H5 fixed it, but the asset form in this spec is a `.wgsl` fragment function with no bindings (open question 12).
- Vertex shaders, compute shaders and any user-visible entry point.
- Aseprite export or write-back, tilemap layers inside `.aseprite` files (the tilemap is SP11), linked cels from external files, trimmed frames and a gutter for linear filtering (open question 6).
- A rotation algorithm that redraws art (RotSprite and the like). Pixel-perfect rotation here means nearest sampling at the virtual grid, exact multiples of 90 degrees and optional angle steps (open question 7).
- Sub-pixel movement of sprites inside the virtual grid. The camera is smooth; sprites move in whole virtual pixels by design.
- GPU timestamp queries. v1 requests no optional wgpu feature (portable WebGPU subset), so GPU budgets are measured by frame-time deltas in an example (see "Performance").
- Editor panels and MCP tool code. Per the cross-spec ruling this spec files nothing in `exitium_editor` or `exitium_mcp` ("MCP / editor surface").
- Tilemap rendering. Tiles reach render as ordinary `SpriteDraw` items through facade glue (SP11). What this spec requires of that glue is in "Recorded for other specs".
- Premultiplied alpha (render-v1.md open question 5 stays closed by the importer's edge bleed).

## Design

### Decisions at a glance

| Id | Decision | Why |
|---|---|---|
| D1 | The camera applies a **projection to an item's translation only**, never to its linear part. `Isometric` and `TopDown` cameras project the ground position (plus a height offset); sprite art is never sheared. This spec is the **authority on the isometric projection**: one formula, in cell units, `+x` right and down, a larger `x + y` nearer and lower on screen ("Camera modes and depth sorting"). | Iso art is drawn already projected. Physics, tilemaps and game logic keep ground-plane coordinates (cells in isometric), so a rapier circle stays a circle. One authority means the tilemap tool, the camera and a click agree on every cell. |
| D2 | `CameraMode { Sidescroller, TopDown, Isometric }` picks `(projection, DepthMode)`. `Sidescroller` is v1's behaviour (`DepthMode::Z`, no projection) and the default. **In `Isometric`, world positions are in cell units, and the diamond size (`tile`) and `level_height` are fields of the mode**, with one default each. | Old scenes and every v1 test are unchanged. The mode name is the contract the editor, MCP and samples use. `tile` and `level_height` have one home (the camera), so a map cannot disagree with it: the tilemap owns only `cell_size`, which is `(1, 1)` for an isometric map. |
| D3 | Depth formulas live in `DepthMode::{Z, YSort, Iso}` and produce an `f32` that goes into the unchanged H1 key (layer 16 \| depth 32 \| hint 16). Height is a `Sprite.height` in levels. | H1 promised "no new key bits". `layer` stays the coarse plane, so a sidescroller's parallax planes and an iso game's ground and prop layers keep working. |
| D4 | Virtual resolution is a pooled **`Nearest` render texture** of `resolution + 2` pixels per side, drawn by an ordinary `Pass::Camera` and shown by a new `Pass::Fullscreen` blit. `plan_passes` emits the pair. | H4 settled the target and the pass slot. The pair needs no new frame-plan rule: `plan_frame` is already generic over a pass's target. |
| D5 | **Sub-pixel camera:** the scene is rendered with its view translation snapped to a whole virtual pixel; the leftover (at most half a virtual pixel) is applied at the blit as a whole-physical-pixel shift. The one-pixel margin of the target supplies the edge texels. | The standard way to scroll pixel art smoothly while every virtual pixel stays one solid colour. |
| D6 | **Indexed colour** keeps indices in a `ColorSpace::Linear`, `Nearest` texture (`R` = index, `A` = 255 or 0). A **built-in palette material** (an ordinary H5 material) reads the colour with `textureLoad` from a 256 x rows palette texture; the row comes from the instance `user` word. | Exact indices need no sampling. It reuses H5 (group 3, the `user` word), so palette swap is one material, one batch key and no new vertex data. |
| D7 | **Lighting is tiled forward in the sprite fragment shader.** The CPU culls lights per pass, ranks and caps them, and bins them into 64-pixel tiles; the shader loops over the tile's lights. There is no `Pass::Lights`, no G-buffer and no HDR target. | Cost scales with the lights that cover a pixel, not with all lights. Alpha-blended sprites light correctly. Text, debug lines and the UI stay unlit with no extra attachments. glyphon cannot write a second attachment, which rules out a G-buffer. |
| D8 | **`aseprite-loader` 0.4.2 supplies only the container parser** (`binary::file::parse_file`) and `loader::decompress`. Our decoder **sanitizes** the file first (it blanks every chunk it does not use, user data included, and bounds-checks layer indices) and does its own compositing. It never calls the crate's `AsepriteFile::load`, `render_frame` or `load_image`. `asefile` is rejected. | Last release Feb 2026 against Mar 2024; no `image` dependency; MIT OR Apache-2.0; compiles for `wasm32` (checked, "Dependencies and wiring"). The crate's high-level API panics on bad input, allocates from declared cel sizes and mis-indexes layers when a tilemap layer exists ("Aseprite import and the asset pipeline"), so a corrupt file would kill a worker or the web page. |
| D9 | A decoded Aseprite file is one `Payload::Aseprite` (grid atlas, frames, tags, slices, optional palette). The glue inserts the atlas **together with its metadata** through the texture upload queue, so the metadata and the pixels change in the same step. | Rule 1 of the reload rules: no system sees half of a swap. A sheet whose atlas upload is deferred by the per-frame cap must not show new frame rectangles on the old image. |
| D10 | User shaders are **`.wgsl` files of kind `Text`** (SP4 said so), taken by the shader glue with `take_loaded_guid`. A user module may hold only functions, structs and constants, with no loops, no global access and a bounded call expansion. The engine **appends** its template to the user source and validates the whole module with naga before any GPU call, applying the sandbox rules to the items that lie in the user's byte range. | `Text` is shared with `.ui` and `.txt`, which is exactly the case `take_loaded_guid` exists for. The rules stop an author shader from looping forever or reading a buffer or texture. They **bound** compile cost but cannot make a hostile shader free: a slow driver compile is possible and is capped at one per frame (see "Materials"). |
| D11 | Palettes are **`.palette` text assets** (kind `Text`, the text format of `exitium_serial`), or the embedded palette of an indexed image. | An agent can write and diff a palette. Embedded palettes make indexed art render correctly with no setup. |
| D12 | No new crate edge, no new crates.io crate except `aseprite-loader` (assets) and a direct `naga` entry (render), and **no new command registered by render or assets**. Everything reachable by an agent is a reflected component or resource, a plain service, or an asset tool. | CLAUDE.md rules 1 and 2. The generic ECS tools already cover every field. |
| D13 | Reference GPU: **an integrated Intel UHD 630 class GPU at 1920 x 1080, DX12**, with budgets stated as *added* GPU time against the same scene unlit. | Min-spec is "integrated GPU" (render-v1.md). It **proposes** an answer to roadmap open question 2, which the owner confirms (open question 1 here). Added time is portable between machines far better than frames per second. |

### Module layout

Only files that Stage 4 touches are listed. **No new top-level module is added to either crate**, so intake-1 (which declares render's module files once) needs no change from this spec: `material.rs`, `light.rs` and `present.rs` already exist from v1 and are empty until Stage 4.

```
crates/exitium_render/src/
  camera.rs      CameraMode, PixelArt, PresentScaling; Camera gains mode, pixel, ambient; CameraView gains
                 mode, subpixel, rotation_steps, ambient; the projection and inverse; DepthMode::{YSort, Iso}
  batch.rs       step 1 applies parallax, projection and rotation steps; step 2 computes the depth with the
                 item's ground point and height; SpriteDraw gains normal, material, user, lit, height,
                 sort_offset, parallax; BatchKey gains normal, material, lit
  present.rs     FullscreenPass, PresentPlacement, present_transform (pure), present.wgsl (the blit)
  light.rs       LightDraw, LightKind, LightPlan (pure: cull, rank, tile bin), LightGpu, the Rust mirror of the shader's math
  material.rs    Material, MaterialDesc, naga validation and the sandbox rules (sandbox.rs inside it as a
                 submodule file), the pipeline cache, the built-in (trusted) palette material
  sprite.wgsl    THE engine template (there is no second template file): `engine_vs`, `engine_fs`, the one light
                 loop `engine_lights`, `MaterialIn`, the group 3 bindings. Appended after a `material_color`
                 source (the engine's default one, a user's, or the built-in palette's). The lit path is the
                 `LIT` pipeline `override` constant; the palette is a built-in material, not a branch here
  plugin/        passes.rs (modes, virtual target pairs), follow.rs (CameraFollow), lights.rs (LightingPlugin),
                 sheets.rs (SheetStore, SpriteAnimator), palettes.rs (PaletteStore), materials.rs (MaterialStore);
                 the stores' `flush` stays in stores.rs (attachments)
  examples/render_2d_budget.rs   the GPU budget and golden-regeneration example (no ECS)
  benches/       depth.rs, light.rs, pixel.rs (each with its [[bench]] entry, added by the issue that fills it)

crates/exitium_assets/src/
  aseprite.rs    decode_aseprite, DecodedAseprite, the pre-scan, the compositor, the grid packer, tags, slices
  palette.rs     PaletteFile (reflected, feature `manifest`), DecodedPalette, parse and write of `.palette`
  image.rs       indexed PNG decode (ImageRole::Indexed)
  path.rs        AssetKind::Aseprite and the extension rows (aseprite, ase, palette, wgsl)
  registry.rs    ImageSettings gains `role` (defaults for the Aseprite kind)
  manifest.rs    the manifest text of `ImageSettings.role` (an absent field reads as `Color`)
  server.rs      Payload::Aseprite, the kind dispatch to the decoder on native
  web.rs         the same dispatch on the web (budgeted main-thread decode)
  edit.rs        create_palette (feature `manifest`)
```

The assets crate's issues declare `aseprite` and `palette` in `lib.rs` themselves (inside their footprint); intake 3 only adds the dependency line. `Payload` and `ImageSettings` must be `#[non_exhaustive]` before the issues that add to them (see "Recorded for other specs").

### How SP12 uses the five hooks

| Hook | Used how |
|---|---|
| **H1 depth key** | The key is unchanged. `DepthMode` gains `YSort { level_depth }` (`level_depth = level_height`) and a field-less `Iso` (its height weight is the fixed constant `ISO_LEVEL_DEPTH = 1/64`), and `depth_mode` is now computed from the item's ground point and height, not only from `depth` ("Camera modes and depth sorting"). No new key bits. |
| **H2 normal-map slot** | `SpriteDraw.normal: Option<Handle<Texture>>`, bind group 2, a `ColorSpace::Linear` texture. A sprite with no normal map in a lit pass binds the built-in 1 x 1 flat normal `(0, 0, 1)`. `BatchKey` gains `normal`, so runs split correctly. |
| **H3 ordered extra passes** | **Not used for lighting** (D7). The per-pass resources keyed by `slot` are used: each pass's light range, tile table and uniform live at its slot, so toggling `draw_cameras_to_surface` never re-keys a lit texture pass. The order space is used by the virtual-resolution pair (a camera pass followed by its blit). `Pass` stays `#[non_exhaustive]`, so a later `Lights` pass costs nothing to add. |
| **H4 virtual-resolution target** | `Pass::Fullscreen(FullscreenPass)` and the pooled target, as "Pixel-art pipeline" says. `CameraView.screen_from_target` carries the placement, so `screen_to_world` is exact under letterbox, integer scale and the sub-pixel shift. |
| **H5 user material slot** | `SpriteDraw.material`, `create_material` and `replace_material`, group 3, the `user` word, and a pipeline cache keyed by `(shader, lit, target format)`. `RenderError::Shader(String)` is added. The palette swap is the first user of it, as a built-in material. |

### Camera modes and depth sorting

```rust
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum CameraMode {
    Sidescroller,                                      // default. v1 behaviour: DepthMode::Z, no projection
    TopDown { level_height: f32 },                     // default 16.0 screen units up per height level
    Isometric { tile: Vec2, level_height: f32 },
    // tile:  screen units of one cell's diamond (width, height), default (32.0, 16.0)
    // level_height: screen units up per height level, default 16.0
}
```

**World positions are in cell units in `Isometric` mode.** There is no cell-size field: one world unit is one logical cell, so an isometric map uses `cell_size = (1, 1)` (the tilemap spec's rule, `tilemap.md`) and a tile, a character and a collider share one coordinate. `tile` and `level_height` live **only** on the camera mode; the tilemap reads them through its plain `IsoView { tile, level_height }` copy and owns no copy of either (the map owns only `cell_size`). A game that wants larger world units for physics scales with physics' `units_per_meter`, not with the cell. `TopDown` and `Sidescroller` positions stay in ordinary world units.

Game logic keeps **ground-plane coordinates** (x, y, y up; cells in `Isometric`). An item has a ground point `g = translation + sort_offset` and a `height` in levels. Rendering never reads a z from `GlobalTransform2d` (v1 rule); height is `SpriteDraw.height`, written from `Sprite.height` (or a tile's level by the tilemap glue).

**Parallax, defined once.** `SpriteDraw.parallax: Vec2` is the factor `f` (default `(1, 1)`: the item moves with the world; `(0, 0)`: fixed on screen; between: a slower plane). It is a field of `Sprite` and of tilemap layers, and the glue copies it to `SpriteDraw`. There is no separate `Parallax` component. It applies in ground space, before the projection, as below.

**The exact projection.** In `Isometric` mode `g` is already in cell units, and the screen position, in screen units (y up, the same units `Scaling` turns into pixels, so `tile = (32, 16)` at `ppu = 1` is a 32 x 16 pixel diamond), is:

```
S(g)     = ( (g.x - g.y) * tile.x / 2 ,  -(g.x + g.y) * tile.y / 2 )
S^-1(P)  = ( P.x / tile.x - P.y / tile.y ,  -P.y / tile.y - P.x / tile.x )
```

So `+x` runs right and down, `+y` runs left and down, and a larger `x + y` is **lower on screen and nearer the viewer**. `S` is linear (no translation), which the camera uses below. Ordering of equal `g.x + g.y` is broken by the item's own depth `d`.

**The cell and its pivot.** Cell `(i, j)` spans `[i, i + 1) x [j, j + 1)` in cell units. Its min corner `(i, j)` is the **far (top) vertex** of its diamond, `S(i, j)`; its other vertices are `S(i + 1, j)` (right), `S(i, j + 1)` (left) and `S(i + 1, j + 1)` (near, bottom), and the diamond's centre is `S(i + 0.5, j + 0.5)`. **The ground pivot of a tile, and the standing point of a character on the cell, is the centre `(i + 0.5, j + 0.5)`** (the tilemap's isometric draw pivot is the same point). A body placed at the integer corner `(i, j)` would stand half a diamond too high. The test plan pins the five points.

**Step 1 of `BatchPlan::build`** (where the camera is composed with the item, v1) becomes, for an item with linear part `L`, translation `t`, height `h` and parallax factor `f`:

```
t1 = t + (1 - f) * camera.center              // ground space; skipped when f == (1, 1)
P0(g) = g       for Sidescroller and TopDown (y up: a larger y is farther)
P0(g) = S(g)    for Isometric
p  = P0(t1) + (0, h * level_height)           // the offset is dropped for Sidescroller
instance affine = view_from_world * (L, p)    // L is never touched by the projection
```

**The camera builds its view from the projected centre.** `Camera::center` is a **ground point**. `resolve` computes `c = P0(center)` and builds `view_from_world` as the v1 view (scale by `ppu`, rotation, target centring, pixel snap) with the translation taken from `c`, not from `center`. Because `S` is linear, `P0(t1) - c = P0(t - f * center)`, so an item with `f = (1, 1)` sits at `P0(t - center)` from the view centre and an item with `f = (0, 0)` sits at `P0(t)` (fixed on screen). The camera's own rotation (`Transform2d` rotation) and zoom act **after** the projection, on the projected image, so an iso game's view can be rotated or zoomed without changing the cell grid. The pixel-perfect and sub-pixel snaps ("Pixel-art pipeline") are applied to `c` in target pixels.

`CameraView::screen_to_world` returns the **ground point at height 0**: it undoes `screen_from_target`, the view and then `P0^-1` (so `S^-1` for `Isometric`), and adds nothing for `center`'s projection because the view already holds `c`. `world_to_screen(g)` goes the other way at height 0, and `world_to_screen_at(g, height)` adds `(0, height * level_height)`. `visible_rect()` is the axis-aligned **ground-plane** bound of the four screen corners mapped through `screen_to_world`, **in the mode's world units** (cells for `Isometric`, an enlarged rectangle that bounds the rotated diamond region, not the exact shape), or the v1 rectangle. The tilemap reads it as cells, which is what its isometric `collect` view expects. The cull box of v1's step 1 is taken **after** the projection, in physical pixels, so culling needs no change.

**Depth (step 2).** `DepthMode` is derived from the mode and applied to the item's ground point, using `g1 = t1 + sort_offset`:

| DepthMode | Depth (`d` is the item's own `depth`) | Why |
|---|---|---|
| `Z` | `d` | v1. Sidescroller. |
| `YSort { level_depth }` | `-g1.y + h * level_depth + d`, `level_depth = level_height` | A lower ground y is nearer the viewer and draws later. A raised object wins ties and near ties. |
| `Iso` (no fields) | `(g1.x + g1.y) + min(h, 63) * ISO_LEVEL_DEPTH + d`, **`ISO_LEVEL_DEPTH = 1 / 64`** (a `const`, not a field) | Nearer cells have a larger `x + y` (lower on screen). `g1` is in cells, so the height term is below one cell step for up to 63 levels, and a high block never jumps in front of the next cell. The weight is a constant because it is fixed by the cell unit, not by the art: unlike `YSort`, whose `level_depth` follows the camera's `level_height`, nothing in an isometric game can change it, and the cell-unit rule above keeps it correct for any `tile`. |

`sort_offset` (default zero, in the mode's world units: cells in `Isometric`) moves the sort point for objects wider than a cell, for example a wall spanning two cells sorts by its front corner. `layer` still wins over depth, so ground tiles on layer 0 and props on layer 1 never trade places. The final `d` is added so an author's `z` is still a bias. Text sorts by its own `depth` and ignores the mode. Depth stays an `f32` image, exact to below a texel over a 100,000-unit world (H1). A tilemap's `nearness` is the same quantity as `g1.x + g1.y`; render reads no tile-specific sort value, and the glue gives a tile its cell-centre ground pivot and its level as `height`, so a tile and a sprite share this one rule. **The glue leaves a tile's `sort_offset` at zero** (`tilemap.md`): a tile covers one cell and sorts by its pivot. An object wider than a cell is built from several tiles, or is a `Sprite` entity that carries its own `sort_offset` (the wall example above).

**Sidescroller helper.** `CameraFollow` (below, "Stage 2: the plugin additions") completes the mode. The renderer needs `SpriteDraw.parallax` only.

**Height levels.** `SpriteDraw.height` is in levels (fractional allowed, default 0). It offsets the item on screen by `height * level_height` in the `TopDown` and `Isometric` modes and feeds the depth formulas above. In `Sidescroller` it is ignored.

### Pixel-art pipeline

```rust
#[derive(Clone, Debug)]
#[non_exhaustive]                                      // with Default
pub struct PixelArt {
    pub resolution: UVec2,                             // the visible virtual size, each side 8..=1024, default (320, 180)
    pub present: PresentScaling,                       // default IntegerScale
    pub subpixel: bool,                                // default true
    pub rotation_steps: u16,                           // 0 = exact angles; n >= 2 quantizes sprite rotation to multiples of 2 pi / n
    pub bars: Color,                                   // letterbox colour, default opaque black
}
#[non_exhaustive] pub enum PresentScaling { IntegerScale, Fit, Stretch }
impl PixelArt { pub fn target_size(&self) -> UVec2 { self.resolution + UVec2::splat(2) } }
```

`Camera` gains `pixel: Option<PixelArt>`. With `pixel: Some`, `pixel_perfect` snapping is implied, `viewport` is ignored (the blit fills the window per `present`), and `Camera::resolve` must be called with `target_size == PixelArt::target_size()` and `scale_factor == 1.0` (`plan_passes` does; `resolve` has a `debug_assert`).

**Virtual resolution.** The camera renders into a render texture of `resolution + 2` pixels per side (a one-pixel margin on each side, used only for the sub-pixel shift), format `F`, `Filter::Nearest`, created through `create_render_texture_with` and **pooled by size** in the plugin's `PixelTargets` resource (the screenshot service pools the same way). `Scaling` resolves against the visible `resolution`, and with `pixel` set `ppu` is rounded to an integer of at least 1 (v1's pixel-perfect rule), so `PixelsPerUnit(1.0)` gives one world unit per virtual pixel and `FixedHeight(180)` on a 320 x 180 target gives `ppu = 1`.

**Sub-pixel camera.** `resolve` computes the exact view translation `t_exact` in target pixels, then `t = round(t_exact)` and `subpixel = t_exact - t`, each component in `[-0.5, 0.5]` (this works for an odd resolution too, where the target centre is a half pixel). The view uses `t`, so every virtual pixel is one solid colour. With `PixelArt::subpixel == false`, `subpixel` is zero. The exact image is the snapped image shifted by `subpixel`, which the blit applies.

**The blit (`Pass::Fullscreen`).**

```rust
#[non_exhaustive]
pub struct FullscreenPass {
    pub source: Handle<Texture>,        // the virtual target
    pub target: RenderTarget,           // Surface, or a capture texture (screenshots)
    pub placement: PresentPlacement,
    pub bars: Color,                    // clears the target when this is its first pass (rule "Clear semantics")
    pub order: i32,                     // equal to its camera's order; appended right after it, so the stable sort keeps them adjacent
}
#[non_exhaustive]
pub struct PresentPlacement {
    pub dest: Rect,                     // physical pixels on the target
    pub scale: f32,                     // target pixels per virtual pixel (an integer when `integer`)
    pub integer: bool,
    pub shift: Vec2,                    // physical pixels, whole numbers when `integer`
}
/// Pure (no wgpu): where the visible virtual image lands in a window, and the transform for CameraView::screen_from_target.
pub fn present_transform(visible: UVec2, window_px: UVec2, scaling: PresentScaling, subpixel: Vec2) -> PresentPlacement;
impl PresentPlacement { pub fn screen_from_target(&self, scale_factor: f32) -> Affine2; }   // virtual target px -> logical window px
```

`present_transform` rules:

- **`IntegerScale`:** `k = floor(min(window.x / visible.x, window.y / visible.y))`. When `k >= 1`, the image is `visible * k` pixels, centred at `floor((window - visible * k) / 2)`, and `shift = round(subpixel * k)` per axis. The counts are **physical** pixels: on a 1.5x display with a 320 x 180 image in a 1920 x 1080 window `k = 6`, so one virtual pixel is a 6 x 6 block of device pixels (never fractional). When `k < 1` (the window is smaller than the image) the pass falls back to `Fit`.
- **`Fit`:** `s = min(window.x / visible.x, window.y / visible.y)`, the image is `round(visible * s)` and centred, `shift = subpixel * s` (unrounded). Pixel widths vary by one device pixel: nearest sampling shows it. It is meant for windows smaller than the image and for tools.
- **`Stretch`:** the image fills the window, each axis scaled alone.

The blit shader (`present.wgsl`, one fullscreen triangle, group 1 = the source's bind group, so its `Nearest` sampler) maps a destination pixel centre `X` to source texel coordinates `u = (X - dest.min - shift) / scale + (1, 1)`. Because `|shift / scale| <= 0.5`, `u` stays inside `[0.5, visible + 1.5]`, which the one-pixel margin covers. A pass that is the first on its target clears it to `bars`; a later pass uses `LoadOp::Load` and draws only the image.

`screen_from_target` is `scale(scale / scale_factor)` followed by `translate((dest.min + shift - scale * (1, 1)) / scale_factor)`. `plan_passes` stores it in the camera's `CameraView`, so `screen_to_world` for a click in the window lands on the right world point, including bars, integer scale and the shift (tested by a round trip property test).

**Pairing and the frame plan.** For each `Camera2d` with `pixel` set, `plan_passes` appends a `Pass::Camera` (target: the pooled virtual texture, `order = camera.order`) and then a `Pass::Fullscreen` (target: `Surface`, same `order`). `plan_frame` needs no change: its input is `(order, RenderTarget)`, and the blit's target is `Surface`, so `draw_cameras_to_surface == false` drops the blit and keeps texture passes, and the slot rule (rule 1) holds. **Known waste:** with that flag off (the editor), the virtual camera pass still renders into its texture and nothing shows it (open question 8). A screenshot of such a camera gets the same pair with the capture texture as the blit's target, so **a screenshot shows what the window shows** (integer scale, bars, shift), at the requested size.

**Screen-space items and text** drawn by a virtual camera are in virtual pixels (scale factor 1). A game keeps its UI on a second, ordinary camera with its own `layers` mask, which is sharp at window resolution.

**Pixel-perfect rotation** has three parts, all in the batch step and the sampler:

1. **Nearest sampling at the virtual grid.** A rotated sprite is rasterized at the virtual resolution with `Nearest`, so each virtual pixel shows exactly one texel and no colour is invented. This is why a pixel-art game rotates sprites inside the virtual target, never in the window.
2. **Exact quarter turns.** A rotation that is a multiple of 90 degrees is built from exact `0, 1, -1` entries (never `sin` and `cos` of a float near `pi / 2`), and v1's corner rounding applies, so the image is a texel-for-texel transposition. The golden for a 90 degree rotation equals the transposed image bit for bit.
3. **Angle steps.** With `rotation_steps = n`, a sprite's rotation (read from the linear part when it is a rotation times a uniform scale, with or without a flip) is rounded to the nearest multiple of `2 pi / n` before the instance is built. Sheared affines are left alone. The steps make a spinning sprite change in whole poses, like hand-drawn art, and stop the sub-pixel wobble of the rounded corner.

### Indexed colour and palette swap

**Indexed sources.** `ImageSettings` (assets) gains `role: ImageRole { Color, Normal, Indexed }` (default `Color`, an additive manifest field):

- `Color`: today's behaviour (sRGB, expanded to RGBA8).
- `Normal`: a normal map. The glue creates the texture with `ColorSpace::Linear` and `edge_bleed` is ignored. **It applies to an Aseprite file too** (below): a character's normal map is a second `.aseprite` file, drawn on the same canvas with the same frames, imported with `role = Normal`.
- `Indexed`: valid only for an indexed PNG (colour type 3, bit depth 1, 2, 4 or 8). The decoder keeps the indices: RGBA8 with `R = index`, `G = B = 0`, `A = 0` where the index has a `tRNS` alpha of 0 and `A = 255` elsewhere; 1, 2 and 4 bit samples are unpacked by the decoder itself. It also returns the file's `PLTE` and `tRNS` as a `DecodedPalette` (one row, colours as sRGB bytes). The glue forces `Nearest`, no mips, `ColorSpace::Linear`. A non-indexed PNG with `Indexed` is `AssetError::Decode` with the hint "this PNG is not indexed; use role Color".
- **Aseprite files and `role`.** `Color` (the default) lets the file decide: an indexed-mode file yields indices and its palette, an RGB or greyscale file yields a colour atlas (`Rgba8UnormSrgb`). `Normal` requires an RGB or greyscale file and creates the atlas `Linear`; a normal role on an indexed-mode file is `AssetError::Decode` with the hint "a normal map must be an RGB file". `Indexed` requires an indexed-mode file (any other mode is a decode error with the same style of hint). The `image` settings of the kind default to `Nearest`, no mips, no bleed.

**The palette asset.** A `.palette` file is text (kind `Text`, parsed by `exitium_assets::palette::parse_palette`):

```
%exitium-text 1 root exitium_assets::PaletteFile
(
  rows: [
    (name: "base", colors: ["#1a1c2c", "#5d275d", "#b13e53", "#ef7d57"]),
    (name: "night", colors: ["#0b0c14", "#2d1230", "#5a1f2b", "#8a4a35"]),
  ],
)
```

A row has at most 256 colours (`#rrggbb` or `#rrggbbaa`, sRGB), a file at most 256 rows and at least one. Shorter rows pad with transparent black. A bad colour or limit is `AssetError::Decode` that names the row and index. `PaletteFile` is reflected (design rule 2), so the text, the schema and the MCP view come from reflection. `edit::create_palette(root, path, &PaletteFile)` writes it atomically and registers it (the function behind the tool `asset_create_palette`, "MCP / editor surface").

**Render side.** `PaletteData { rows: Vec<Vec<[u8; 4]>> }` becomes a **256 x rows `Rgba8UnormSrgb` `Nearest` texture** (the palette texture), so a palette colour is decoded to linear exactly like any sprite colour. `Renderer::palette_material(lookup: Handle<Texture>) -> Result<Handle<Material>, RenderError>` builds the built-in palette material from it. Its `material_color` is **engine source**, compiled through the same path as a user material but marked trusted (the sandbox rules skip it, because it must read the palette texture bound at group 3). It does:

```
idx   = u32(round(texel.r * 255.0))           // texel: the raw sample of the index texture (Linear, Nearest)
c     = textureLoad(palette, vec2<u32>(idx, row), 0)      // row = the instance `user` word, clamped on the CPU
out   = vec4(c.rgb * tint.rgb, c.a * texel.a * tint.a)   // the tint multiplies the palette colour, not the index
```

A sprite shows an indexed image through its palette like this:

- `Sprite.palette: Option<Guid>` names a `.palette` asset; `Sprite.palette_row: u8` picks the row (clamped to the last row and counted in `RenderStats::bad_palette_rows`).
- With `palette: None` on an indexed image, the sprite uses the image's **embedded palette**, row 0 (`palette_row` still applies). So indexed art always renders correctly with no setup.
- **Precedence with `Sprite.material` and `Sprite.user`.** The built-in palette material and a user material share one material slot and one `user` word, so they cannot both apply. An explicit `Sprite.material` **wins**: the sprite draws with it and its `user` word is `Sprite.user`; `palette` and `palette_row` are then ignored and the sprite counts `RenderStats::palette_ignored`. Without a `material`, a palette (or an embedded palette) selects the built-in palette material and the `user` word is the row, and `Sprite.user` is ignored (documented in the field's tooltip).
- The palette swap is therefore a `material` plus a `user` word per instance: one batch key per palette, one `Handle<Material>` per palette texture (created lazily by the plugin), and a **hot-reloaded palette keeps its handles**: `replace_texture` bumps the texture revision, and the group-3 bind group is rebuilt by the revision rule of render-v1.md "Bind groups".
- Palette cycling (animating `palette_row` or rewriting colours each frame) is a game's own system; the data path supports it (open question 11).

### Materials (user shaders)

```rust
pub struct Material;                                    // marker for Handle<Material>
#[non_exhaustive]
pub struct MaterialDesc {
    pub wgsl: String,                                   // the user fragment function, see the contract
    pub textures: Vec<Handle<Texture>>,                 // at most 4, bound in group 3 after the uniform (H5)
    pub uniform_bytes: Vec<u8>,                         // at most 256, a multiple of 16
    pub label: Option<String>,
}
impl Renderer {
    pub fn create_material(&mut self, desc: &MaterialDesc) -> Result<Handle<Material>, RenderError>;
    /// Same handle, all or nothing: on `Err` the old material and its pipeline keep drawing.
    pub fn replace_material(&mut self, material: Handle<Material>, desc: &MaterialDesc) -> Result<(), RenderError>;
    pub fn destroy_material(&mut self, material: Handle<Material>);        // a stale handle is a no-op
    pub fn palette_material(&mut self, lookup: Handle<Texture>) -> Result<Handle<Material>, RenderError>;
    pub fn set_shader_time(&mut self, seconds: f32);                       // the plugin passes Time each frame
}
```

**One template, one light loop.** `sprite.wgsl` **is** the engine template. Every sprite pipeline is the template appended to a `material_color` source: the **default pipeline** uses the engine's default source (`return m.texel * m.tint;`), a **user material** uses its validated source, and the **palette material** uses the built-in palette source. All three therefore share the same `engine_vs`, `engine_fs` and the single `engine_lights` loop, and a lit palette sprite or a lit user material is lit by the same code as a plain sprite, with no second copy to drift. **Who builds it:** R6 turns `sprite.wgsl` into the template (v1 goldens unchanged), R7 adds the group 3 bindings and the `user` word, and R10 fills `engine_lights` and the `LIT` path (a no-op returning full brightness until then).

**The user contract.** A user module defines one function. The template is **appended after the user source with a separating newline**, so user line numbers are unchanged in every error message. WGSL module-scope declarations may be used before they are declared, so the user's `material_color` can name `MaterialIn`, which only the template declares. The template defines `MaterialIn`, the pass uniform, the group 3 bindings and the entry points (`engine_vs`, `engine_fs`), and the lit light loop in a template function `engine_lights`:

```wgsl
// engine template (appended; the user module can name its types, nothing else):
struct MaterialIn { texel: vec4<f32>, tint: vec4<f32>, uv: vec2<f32>, user: u32, frag_px: vec2<f32>, time: f32 }
override LIT: bool = false;                         // set per pipeline through `constants`, never by text
// the user module must define:
fn material_color(m: MaterialIn) -> vec4<f32>      // final straight-alpha linear colour, including the tint
// the default material is `return m.texel * m.tint;`
```

**Sandbox rules.** The checks run on the **assembled module** (user source, then template) after naga parses it, and are applied only to items whose **byte span lies inside the user source**. An item whose span crosses the boundary (an unbalanced brace that swallows the template) is a violation, as is any template item missing afterwards. Naga then validates the whole module with `Capabilities::empty()`, so it uses only what WebGPU's core allows.

1. In the user range: only `fn`, `struct`, `const` and `alias`. No `var`, no `@group` or `@binding`, no `override`, no entry point (`@vertex`, `@fragment`, `@compute`).
2. **No access to engine state.** No expression in a user function refers to a global variable or an `override` (naga `Expression::GlobalVariable` and `Expression::Override`), so the shader cannot read a buffer or a texture, though the template declares them in the same module. A user function may not call a template function either (the call must target a function whose span is in the user range). The built-in palette material is trusted and skips this rule.
3. No loop statement of any kind (`loop`, `for`, `while` all lower to naga `Statement::Loop`). A user shader cannot fail to terminate.
4. `material_color` exists with exactly the signature above. Names starting with `engine_` and the names of the template are reserved.
5. **Bounded call expansion.** WGSL forbids recursion, but a chain of functions that each call the previous one twice expands to 2^n calls when a driver inlines it. The check computes, over the user call graph, the call depth and the expanded call count of `material_color` (the sum over callees, saturating): at most **8 levels and 256 expanded calls**.
6. The source is at most 64 KiB.

A violation is `RenderError::Shader(String)` with the line, column and a one-sentence fix. The check lives in `material.rs` (the sandbox in its own file) and is the only gate: an asset reaches the GPU only after it passes. The messages come from naga's own diagnostics, which an agent can act on. **What this does and does not promise.** Rules 1 to 3 mean a shader cannot loop forever or read engine memory. Rule 5 and rule 6 bound the size of what a driver must compile, but a pathological shader inside those limits can still make one compile slow; this is why compiles are capped at one per frame on the main thread (below) and why an agent-authored shader is validated before it reaches the GPU. It is not a promise that no shader can stall a driver.

**Pipelines.** The cache key is `(shader hash, lit, target format)`, and `lit` is supplied as the `LIT` override constant of the pipeline (`constants` in the pipeline compilation options, part of WebGPU's core). The source text is never rewritten per variant, so a lit and an unlit pipeline of the same material share one source hash. Materials with the same source share one pipeline and each owns only its bind group 3. A pipeline is created when the first run needs it. Compilation can cost tens of milliseconds on some drivers, so `MaterialStore` compiles **at most `RenderSettings.max_material_compiles_per_frame` (default 1) per frame**; until a new material is compiled its sprites draw with the default material and `RenderStats::materials_pending` counts them, and a **replaced** material keeps drawing with its old pipeline until the new one is ready.

### Normal-mapped lighting

```rust
#[derive(Clone, Debug)]
#[non_exhaustive]                                     // with `point(position, radius)` and Default
pub struct LightDraw {
    pub kind: LightKind,                              // Point (default), Spot { inner, outer } in radians, Directional
    pub position: Vec2,                               // ground-plane world point (the same space as sprites)
    pub direction: Vec2,                              // unit; the spot axis, or the way a directional light travels
    pub color: Color,                                 // linear, default white
    pub intensity: f32,                               // default 1.0
    pub radius: f32,                                  // projected (screen) units, see "Units" below; ignored by Directional; default 96.0
    pub falloff: f32,                                 // exponent of the window, default 1.0
    pub height: f32,                                  // projected (screen) units above the sprite plane; default 24.0
    pub mask: u32,                                    // matched against Camera::layers, default 1
}
#[non_exhaustive] pub enum LightKind { Point, Spot { inner: f32, outer: f32 }, Directional }
impl DrawList { pub fn light(&mut self, l: LightDraw); }          // `DrawList` gains `lights: Vec<LightDraw>`; `clear` keeps capacity
```

A camera is **lit** when `Camera::ambient` is `Some(color)` (and `RenderSettings.lighting` is true). `SpriteDraw.lit` (default true) lets one sprite opt out (an emissive sprite, a light halo). `SpriteDraw.normal` is an optional normal map that **must have the same pixel size as the colour texture** and is sampled with the sprite's `rect` (so the two share one layout; an animated sprite's normal map is a second sheet with the same grid). A lit sprite without a normal map is lit as a flat surface facing the viewer, `N = (0, 0, 1)`. **Mismatch rule:** when the normal map's size differs from the colour texture's, the sprite is drawn with the flat normal and counted in `RenderStats::normal_size_mismatch` (like `bad_normal_maps` for a wrong colour space, never a wrong read). The check is two integer compares in the batch step.

**The CPU plan** (`light.rs`, pure, no wgpu, `LightPlan::build(&[LightDraw], &CameraView, &mut LightPlan)` into reused buffers):

1. **Filter** by `mask & view.layers` and drop non-finite values (counted). Only the first `Directional` light is kept (counted when more).
2. **Transform to target pixels** exactly as sprites are: the position through parallax-free projection `P0` at height 0 and `view_from_world`; `radius_px = radius * scale` and `height_px = height * scale` where `scale` is the length of the view's x axis; the direction through the linear part, normalized. So lights work under every camera mode and under a virtual-resolution target, whose pixels are the lit pixels. **Units:** `position` is in the mode's world units (cells in `Isometric`), but `radius` and `height` are in **projected (screen) units**, the unit of `tile`, in every mode, because they are multiplied by `scale` after the projection (a radius of 96 is 96 pixels at `ppu = 1`, never 96 cells).
3. **Cull** a point or spot light whose circle misses the pass viewport.
4. **Rank** by `intensity * radius_px^2`, keep at most `MAX_LIGHTS_PER_PASS = 64` (`select_nth_unstable_by`, then a deterministic sort by `(rank desc, index asc)`); the rest are counted in `lights_dropped`.
5. **Bin** the kept lights, strongest first, into tiles of `LIGHT_TILE_PX = 64` target pixels, up to `MAX_LIGHTS_PER_TILE = 16` per tile (overflow counted in `light_tile_overflow`).

The output is `Vec<LightGpu>` (64 bytes each: position, direction, colour times intensity, `radius_px`, `falloff`, `height_px`, the kind, the cosines of the cone angles) and a `Vec<u32>` tile table of `1 + 16` words per tile (a count, then indices). At 1080p that is 30 x 17 tiles, 34 KB.

**The GPU side.** Both go into one per-frame buffer pair with a contiguous, 256-byte-aligned range per pass **keyed by `slot`** (H3), bound at group 0 binding 1 (lights) and 2 (tiles) as read-only storage with a dynamic offset. **An unlit pass binds a 256-byte zeroed dummy** to both bindings: the shader's runtime-array element types are `LightGpu` (64 bytes) and a tile record (`1 + 16` words, 68 bytes), and wgpu validates that a bound range holds at least one element, so a dummy smaller than that fails. The dummy's `light_count` is zero, so no loop runs. The pass uniform (the 256-byte slot of v1) gains `ambient`, `light_count`, `tiles_x`, the index of the directional light and `time`. Read-only storage in the fragment stage is part of WebGPU's core. The **lit path** is the template's `engine_lights` (one loop, shared by the default, user and palette pipelines), enabled by the `LIT` override constant of the pipeline (no source rewriting), and does, per fragment:

```
albedo = material_color(MaterialIn{..})                      // default, palette or user source: the pipeline's material_color
n      = normal map sample * 2 - 1, (x, y) rotated by the sprite's linear part (columns normalized, mirrored when uv_rect says flip)
N      = normalize(vec3(n_px, n.z))                           // pixel space, y down, like the light positions
light  = ambient
for each light i in this fragment's tile (and the directional light):
    d    = pos_px(i) - frag_px ;  L = normalize(vec3(d, height_px(i)))
    att  = pow(saturate(1 - dot(d, d) / radius_px(i)^2), 2 * falloff)              // Point and Spot
    cone = smoothstep(cos_outer, cos_inner, dot(normalize(d), dir(i)))              // Spot only; 1 otherwise
    light += color_intensity(i) * max(dot(N, L), 0) * att * cone
out = vec4(albedo.rgb * light, albedo.a)
```

A `Directional` light has no `d`: `L = normalize(vec3(-dir, 1))` (a fixed 45 degree elevation, open question 13) and `att = cone = 1`. The normal map convention is **green = up** (+y of the sprite) and the stored `Rgba8Unorm` is read raw (`ColorSpace::Linear`, render-v1.md H2); a mip chain of a normal map is renormalized in the shader. A sprite whose `normal` texture is not `Linear` (an sRGB texture named as a normal map) is drawn with the flat normal and counted in `RenderStats::bad_normal_maps`, never lit wrongly. Lights shape the **rgb only**; alpha is the sprite's. Text and debug lines are never lit. A light under an `Isometric` camera is a **circle on the screen** with its radius in projected world units (open question 4).

`light.rs` also holds a plain Rust function with the same arithmetic as the shader's per-light term (`light_term`), so a test compares the GPU golden at sampled pixels with the Rust value (within 2/255), and a change to one without the other fails a test.

### Aseprite import and the asset pipeline

**Parser choice (D8), and why not the whole crate.** Three options were weighed: (a) validate the file ourselves and use only the crate's parse API, (b) a different crate, (c) an in-house parser of the subset. `asefile` (b) is rejected because its last release is March 2024, it takes `image` 0.24 as a normal dependency (a second image stack next to `png`, which assets chose on purpose) and its API hands out `image::RgbaImage`; it also decodes cels with its own allocation from declared sizes. An in-house parser (c) would be about 700 lines of chunk, zlib and palette code for no gain over a parser that is already tested. **The choice is (a):** `aseprite-loader`'s low-level `binary::file::parse_file` (it returns `Result`, it is `pub`, and it borrows cel bytes from the input without copying) and `loader::decompress` (it returns `Result` and writes into a caller-sized slice). We do **not** call `AsepriteFile::load`, `render_frame` or `load_image`, because in 0.4.2:

- `render_frame` calls `load_image(..).unwrap()`, and `load_image` runs `copy_from_slice` on an uncompressed cel, so a truncated zlib stream or a cel whose byte length does not equal `w * h * 4` panics (`panic = abort` on the web kills the page; on native it kills an asset worker instead of giving `AssetError::Decode`).
- `render_frame` allocates `vec![0; cel.w * cel.h * 4]` from the file-declared cel size, up to about 16 GiB, before any limit can run.
- `AsepriteFile::load` drops tilemap layers from `layers` but keeps each cel's original `layer_index`, so a file with a tilemap layer misattributes visibility, opacity and blend mode to every later layer; it also indexes a map and a palette (`palette.colors[index]`) without a bounds check.

`parse_file` itself is **not** panic-free on hostile input either (read from the 0.4.2 source): it checks a cel's layer index with `>` against the layer count and then indexes with it, so an index equal to the count (or any cel in a file with no layer chunk) panics; `user_data.rs` computes `size_maps - 8`, which underflows (a `FIXME` in the source) and panics in a build with overflow checks; and the user-data property parsers (`parse_value`, `parse_properties_map`, `parse_vector`) recurse with no depth limit, so a crafted chunk can overflow the stack, which aborts the process. So the pre-scan below is a **sanitizer**, not a plain validator: it makes sure `parse_file` is only ever handed chunks that cannot reach those paths.

**Guarantee.** `decode_aseprite` never panics, never allocates from a declared size before checking it, and every failure is `AssetError::Decode` or `AssetError::TooLarge` (the server then keeps `Ready`, rule 2 below). `catch_unwind` is not used (it does not exist on `panic = abort` wasm). The mechanism is a **sanitizing pre-scan** of ours before any parsing, then a compositor of ours.

1. **Pre-scan and sanitizer.** It reads the 128-byte header and walks every frame and chunk header on a **private copy** of the bytes. The walk is mostly lengths, but it also reads each chunk's type word (step 2), each layer chunk's layer-type word and each cel chunk's layer-index word (step 3). It follows `parse_rawframe`'s chunk-count rule exactly: a frame holds its 16-bit chunk count, or its 32-bit count when that is non-zero, so the sanitizer and the parser see the same chunks. It checks: magic numbers; the declared file size equals the buffer length; the frame count equals the header's; every frame and chunk length is at least its header size and fits inside the remaining bytes; the canvas is at most 2048 x 2048 and `frames * canvas_w * canvas_h` is at most the 2048 x 2048 atlas texel count (`AssetError::TooLarge` otherwise); the colour depth is 8, 16 or 32 bits.
2. **It keeps only the chunk types the decoder uses:** layer (`0x2004`), cel (`0x2005`), tags (`0x2018`), palette (`0x2019`, and the old `0x0004` and `0x0011` for indexed files) and slice (`0x2022`). **It overwrites the type word of every other chunk** (user data `0x2020`, cel extra `0x2006`, colour profile `0x2007`, external files `0x2008`, mask `0x2016`, path `0x2017`, tileset `0x2023`, and any unknown type) with the unassigned value `0xFFFF`, which `parse_file` maps to `Chunk::Unsupported` and skips by its already-checked length, so **user data is never parsed**. The tags' colours and names are not read from user data. (AS1 verifies the `0xFFFF` mapping against the crate source and its test.)
3. **Layer indices.** The pre-scan counts layer chunks across the whole file and requires every cel chunk's layer index to be **below that file-wide count** (an equal index is the reported panic). A layer chunk of type tilemap (`2`) is rejected here, before `parse_file`. **The same count is capped.** `parse_file` allocates one `Option<CelChunk>` slot (several dozen bytes) per layer for **every** frame, and the frame count can reach 65,535 on a 1 x 1 canvas while the layer count is bounded only by the file size, so a file of a few MB could ask for gigabytes before any check of ours runs. The pre-scan therefore returns `AssetError::TooLarge` when the layer count exceeds **256**, or when `frames * layers` exceeds **262,144** (about 16 MiB of slots), whichever it sees first (the layer count is checked as each layer chunk is met; the product after the walk, before `parse_file`).
4. `parse_file` then runs on the sanitized copy. After it, the decoder checks every cel before it decodes it: `w * h` is at most the pixel limit of `AssetLimits`, an uncompressed cel's length is exactly `w * h * bytes_per_pixel`, a compressed cel is decompressed into a buffer of exactly that size, a linked cel names an earlier frame that holds a cel on the same layer, an indexed pixel is below the palette length, and the total decompressed cel bytes of the file are at most 128 MiB (a zip-bomb bound). **A tilemap layer (or a tilemap cel) is rejected** with `AssetError::Decode` and the hint "tilemap layers are not supported; flatten or remove the layer" (open question 6); the layer list is read from the raw `file.layers`, so indices are never shifted.
5. **A short but complete zlib stream is accepted, and this is said on purpose.** `loader::decompress` (`loader/mod.rs:450-456`) calls flate2 with `Finish` and returns `Ok` **only** on `Status::StreamEnd`; `Status::Ok` and `Status::BufError` become `DecompressError`. So `Ok` means the stream was complete (its checksum trailer was reached). If that complete stream inflates to **fewer** bytes than the cel needs, the rest of the zero-filled target stays untouched, and `decompress` does not report the length, so the decoder cannot tell it from a full cel. What the zero tail means depends on the colour depth:
   - **RGBA and greyscale:** a zero pixel has alpha 0, so the tail is transparent. Harmless.
   - **Indexed:** a zero byte is palette index 0. It is transparent only when the header's `transparent_index` is 0. Otherwise the tail draws palette entry 0 (opaque if that entry's alpha is 255), a visible stripe over the missing rows. This is accepted on purpose: the file is corrupt, the result is bounded by the cel rectangle, there is no panic and no over-read, and rejecting it would need a length that the allowed API does not give.

   A stream that is **cut off** (the input ends before `StreamEnd`) is a `DecompressError`, and so is one that is **too long** for the target (the target fills first and the status is `Ok` or `BufError`). Both are `AssetError::Decode`. The tests pin all three: the test writer builds a **short but complete** stream (a full zlib encoding of fewer bytes than `w * h * bytes_per_pixel`) and expects `Ok` with the tail described above for RGBA, greyscale and indexed (with `transparent_index` 0 and non-zero); a cut-off stream (a valid stream with its last bytes removed) and a long stream both expect `AssetError::Decode`.

**What the guarantee rests on.** The sanitizer removes the three known panic sites. For everything else `parse_file` reads (layer, cel, tags, palette and slice bodies), the evidence is the whole-file fuzz of the test plan, whose writer **emits user-data chunks with property maps** (including `size_maps < 8` and deep nesting), cel-extra and colour-profile chunks, so a regression in step 2 is caught. If the fuzz finds a panic that cannot be sanitized away, the fallback is option (c), an in-house parser of the subset, behind the same `decode_aseprite` signature (open question 6).

**The pipeline, end to end:**

1. **Import.** `asset_import` of a `.aseprite` or `.ase` file registers an `AssetKind::Aseprite` asset (by extension, `#[non_exhaustive]`), with `ImageSettings { Nearest, no mips, no bleed, role Color }` stored in the manifest.
2. **Decode** (a worker thread on native; the budgeted main-thread decode on the web). `decode_aseprite(bytes, &AssetLimits) -> Result<DecodedAseprite, AssetError>` is a pure function: pre-scan, parse, composite every frame with the file's visible layers (a layer is visible only if it and every parent group are; the group nesting comes from the raw layers' `child_level`), and pack a **grid atlas** (`cols = ceil(sqrt(n))`, one cell per frame of the canvas size, row-major, no gutter). The atlas is at most 2048 x 2048; a file over it is `AssetError::TooLarge` with the hint "split the animation into several files or shrink the canvas".
3. **Deliver.** `Payload::Aseprite(Box<DecodedAseprite>)`, a `Loaded` item like any other (`generation 1` first, `>= 2` a reload).
4. **Glue** (facade, `First`, after `ASSETS`): takes the payload with `take_loaded_guid` ("Reload rules"), converts it to render's plain types and calls `TextureStore::insert_with(guid, atlas, desc, attachment)`, with `ColorSpace::Linear` when the settings' `role` is `Normal` or the atlas holds indices, and sRGB otherwise. The **atlas texture is keyed by the Aseprite asset's own `Guid`**, so `Sprite.image = Some(sheet_guid)` is how a sprite names its sheet.
5. **Use.** `SpriteAnimator` ("Sprite animation") picks a frame; extraction turns it into `rect`, `size` and `anchor`.

```rust
// exitium_assets
pub struct DecodedAseprite {
    pub frame_size: UVec2,                         // the canvas
    pub atlas: DecodedImage,                       // RGBA8 colours, or indices when `palette` is Some
    pub frames: Vec<SheetFrame>,                   // rect in atlas texels (top-left origin), duration_ms (0 becomes 100)
    pub tags: Vec<SheetTag>,                       // name, from, to, direction, repeat (0 = forever)
    pub slices: Vec<SheetSlice>,                   // name, keys: { frame, bounds, pivot, nine-patch center }
    pub palette: Option<DecodedPalette>,           // Some for an indexed file: the atlas holds indices
}
```

**Compositing (ours).** For an RGB or greyscale file, each visible cel is converted to RGBA8 (greyscale `v, a` becomes `v, v, v, a`) and blended onto the frame in layer order with the **Normal** blend and the product of the layer opacity and the cel opacity (straight alpha, the formula Aseprite uses). A layer with another blend mode is drawn as Normal and counted in `AssetStats.aseprite_blend_fallbacks` (open question 6 lists the modes as additive work).

**Indexed files.** An indexed file must keep its indices, so the visible layers' cels are composited **in index space** (the cel with the higher layer wins where its index is not the header's `transparent_index`; blend modes and opacity do not apply to indexed sprites in Aseprite either), from the cel bytes `parse_file` borrows and `decompress` fills. The output texel is `R = index`, `A = 255` (or `0` for the transparent index), and `palette` is the file's palette as one row.

**Reload.** An edit saved from Aseprite goes through the same path (D13 of the assets spec): the server re-reads, the glue calls `insert_with` with the same `Guid`. The next section's rules say what happens on a bad file.

### Sprite animation

```rust
#[derive(Component, Reflect, Clone)]
pub struct SpriteAnimator {
    pub sheet: Option<Guid>,          // an Aseprite asset
    pub tag: String,                  // "" = every frame, forward, looping
    pub playing: bool,                // default true
    pub speed: f32,                   // default 1.0, range 0..=16
    pub once: bool,                   // default false: play a looping tag once and stop
    pub pivot_slice: Option<String>,  // a slice whose pivot becomes the sprite's anchor
}
#[derive(Component, Reflect, Clone)]
#[reflect(Component, custom(derived = true))]       // never saved in a scene
pub struct AnimationState { pub frame: u16, pub elapsed_ms: f32, pub forward: bool, pub plays: u16, pub finished: bool }
pub struct AnimationFinished { pub entity: Entity, pub tag: String }      // an event
```

`animate_sprites` (`Update`, so Edit mode does not run it) adds `AnimationState` to an animator that lacks it, advances `elapsed_ms += dt * 1000 * speed`, and moves frames while `elapsed_ms >= duration_ms` (at most one lap per call, so a zero duration cannot spin). Directions follow Aseprite: `Forward`, `Reverse`, `PingPong` (0, 1, 2, 1, 0, 1 ...) and `PingPongReverse`. A tag's `repeat` counts passes (a ping-pong pass is the forward and the back leg); `repeat == 0` is forever. When a non-looping play ends the state is `finished` and `AnimationFinished` is sent once.

**Extraction does not write `Sprite`.** `extract_draws` reads `(&Sprite, Option<&SpriteAnimator>, Option<&AnimationState>)`: when the animator names a sheet that `SheetStore` knows, it replaces `image` with the sheet's `Guid`, `rect` with the current frame's rect, `size` (when `None`) with `frame_size`, and, with `pivot_slice`, `anchor` with the slice pivot of the current frame (y flipped to the engine's y-up anchor). The scene file therefore holds the author's `Sprite` untouched and the animation is derived state. When the sheet is unknown or the frame index is out of range, the plain `Sprite` is drawn and `RenderStats::missing_sheets` counts it. After a reload that shortens a sheet, `frame` is clamped to the new count and an unknown tag falls back to "every frame".

### Stage 2: the plugin additions

**Components and resources** (the full list is in "Reflected surface"). Every new field has a default (`#[reflect(default)]`), so an old scene or settings file loads unchanged.

- `Sprite` gains `normal: Option<Guid>`, `lit: bool` (true), `palette: Option<Guid>`, `palette_row: u8`, `material: Option<Guid>`, `user: u32`, `height: f32`, `sort_offset: Vec2`, `parallax: Vec2` (`ONE`; the one definition of parallax, "Camera modes and depth sorting"). Palette and material precedence is in "Indexed colour and palette swap". `extract_draws` resolves each `Guid` through the stores and maps them one-to-one to the `SpriteDraw` fields; a name the stores do not know draws as if unset and counts `missing_textures`, `missing_palettes` or `missing_materials`.
- `Camera2d` gains `mode: CameraMode`, `pixel: Option<PixelArt>`, `ambient: Option<Color>`. `SceneView` gains `mode: CameraMode` and `lit: bool` (default true: the scene view takes the main camera's ambient, and none when there is no camera), but never `pixel`: a human edits at any zoom, not at the game's virtual resolution.
- `Light2d` (below), `CameraFollow`, `SpriteAnimator`, `AnimationState`.
- `RenderSettings` gains `lighting: bool` (default true) and `max_material_compiles_per_frame: u32` (default 1).
- `RenderStats` gains the counters named in this spec (`lights_submitted`, `lights_drawn`, `lights_dropped`, `light_tile_overflow`, `bad_normal_maps`, `normal_size_mismatch`, `bad_palette_rows`, `palette_ignored`, `missing_palettes`, `missing_materials`, `missing_sheets`, `materials_pending`, `fullscreen_passes`), per-frame counters by the lifetime rule of render-v1.md. `palette_count`, `sheet_count` and `material_count` are gauges. Compile and decode failures count in the existing cumulative `errors`.

```rust
#[derive(Component, Reflect, Clone)]
pub struct Light2d {
    pub kind: LightKind,          // Point
    pub color: Color,             // white
    pub intensity: f32,           // 1.0, range 0..=16
    pub radius: f32,              // 96.0, range 1..=4096
    pub falloff: f32,             // 1.0, range 0.1..=8
    pub height: f32,              // 24.0
    pub mask: u32,                // 1
    pub enabled: bool,            // true
}                                  // position and the spot axis come from GlobalTransform2d (translation and rotation)

#[derive(Component, Reflect, Clone)]
pub struct CameraFollow {
    pub target: Option<Entity>,   // a root entity
    pub offset: Vec2,             // world units
    pub deadzone: Vec2,           // half extents; the target can move inside it without moving the camera
    pub damping: f32,             // seconds to close 63% of the gap, 0 = snap
    pub bounds: Option<Rect>,     // the visible rectangle stays inside it when it fits, centred when it does not
}
```

**Systems and where they run** (authoring-time systems stay out of `Update`, as SP3 and the assets spec require):

| Where | System |
|---|---|
| `First`, set `RENDER_WINDOW` | the stores' `flush` (existing; now applies attachments), `MaterialStore::flush` (the compile queue), and the glue's payload takes in `ASSETS` order |
| `Update` | `animate_sprites` |
| `PostUpdate`, before `PROPAGATE` | `camera_follow`. It reads the target's `Transform2d` and writes the camera's `Transform2d` (a root camera). The facade orders it after physics' interpolation write; render has no edge to physics |
| `Extract`, set `EXTRACT` | `extract_cameras` (modes, virtual pairs through `plan_passes`, `CameraViews`, lights' passes), `extract_draws` (new sprite fields, animation), `extract_lights` (`LightingPlugin`) |
| `Extract`, set `RENDER` | `render_frame` (also `set_shader_time`) |

`camera_follow` reads `CameraViews` of the previous frame for the visible size when it applies `bounds`, so a change of zoom takes effect one frame late. `LightingPlugin` registers `Light2d` and `extract_lights`; without it a lit camera is lit by its ambient alone, and the facade re-exports it as `exitium::LightingPlugin` (the roadmap's public sketch).

**Stores and attachments.** `TextureStore::insert_with(guid, image, desc, attachment)` is `insert` plus a `TextureAttachment { sheet: Option<SheetData>, palette: Option<PaletteData> }` that travels with the queue entry (a plain `insert` has none). `flush` applies the attachment **in the same step that completes the upload**, and drops it with the entry when the upload fails or is superseded by a newer image for the `Guid`, so frames and pixels (or indices and their palette) are never half swapped, with the per-frame upload cap in force. The attachment's palette texture is created before the image is replaced; if that fails the upload counts as failed. `SheetStore`, `PaletteStore` and `MaterialStore` expose `get`, `contains` and a summary for their reflected status resources.

### Reload rules (SP4 #140) applied to the three new consumers

SP4's "Hot reload" ends with two rules for every consumer. This spec follows both for shaders, palettes and Aseprite files, and a test names each.

1. **One swap point, through the same path as a first load.** Each glue system takes payloads in `First` after `ASSETS` and applies one asset in one step.
   - A **shader** goes through `MaterialStore::insert(guid, wgsl)`, which calls `create_material` for an unknown `Guid` and `replace_material` for a known one; both call the same internal `compile_material`, so the first load and a reload cannot diverge. The old pipeline is dropped only after the new one exists.
   - An **Aseprite** file goes through `TextureStore::insert_with` for the first load and the reload alike (insert replaces in place), with the sheet metadata and the embedded palette as the attachment, as above. The old atlas keeps showing until the new one is uploaded.
   - A **palette** goes through `PaletteStore::insert(guid, data)`, which creates the palette texture the first time and `replace_texture`s it after, keeping the `Handle<Texture>`; the group-3 bind group follows through the revision rule.
2. **A bad reload keeps the good value.** A WGSL file that fails the sandbox or naga leaves the old pipeline, `MaterialStore` keeps the error in `MaterialStatus`, and the glue sends `AssetFailed { reload: true }`. A corrupt `.aseprite` is `AssetError::Decode` at the **decoder**, so the server keeps the `Ready` state and the consumer is never called. A `.palette` with a bad colour fails in `parse_palette` in the glue, which leaves the old texture. A failed palette texture or atlas upload leaves the old texture and the attachment is dropped with it. No code reports success for a value it did not apply.

**`take_loaded_guid`.** `.wgsl` and `.palette` are `Text` kind, shared with `.ui` and `.txt`; the Aseprite kind has one consumer, but follows the same pattern on purpose. Each glue keeps a `wanted` set of the `Guid`s that components, other assets or the editor have named (the same shape as the UI glue's F2), calls `AssetServer::request` for a wanted `Guid` once, and takes with `take_loaded_guid(guid)` only the `Guid`s it owns. A payload for a `Guid` nobody wanted stays queued and shows in `AssetStats.undelivered_bytes`, and **a reload for an asset that is no longer wanted is not applied to a store nobody reads**. The glue picks `Text` payloads by the path's extension (`.wgsl`, `.palette`), as F2 does for `.ui`. A test checks that a `.ui` payload is never taken by these glues and the reverse.

### Threading

Everything in `exitium_render` runs on the main thread as in v1, and every new plan (`LightPlan`, `present_transform`, depth, `CameraFollow`) is a pure function of its inputs. The Aseprite and palette decoders are pure functions on `&[u8]`, run by the asset workers on native (the same two workers as every other kind) and by the budgeted main-thread decode on the web; they hold no lock of their own. Shader validation runs on the main thread inside `MaterialStore::flush` (naga is fast, about a millisecond for a small file), the pipeline creation inside the same call is the only potentially slow step and is capped at one per frame. No new thread, lock or channel. `LightPlan`'s buffers, `FramePlan`'s buffers and the per-pass light ranges are reused, so a steady-state frame allocates nothing in our code (checked by the v1 capacity test, extended).

## Reflected surface (C4)

Everything below derives `Reflect`, so the inspector, the text format, Luau and the MCP schemas come from reflection (design rule 2).

| Crate | Kind | Items |
|---|---|---|
| `exitium_render` | components | `Sprite` (new fields), `Camera2d` (new fields), `Light2d`, `SpriteAnimator`, `AnimationState` (`derived`), `CameraFollow` |
| `exitium_render` | value types | `CameraMode`, `PixelArt`, `PresentScaling`, `LightKind` |
| `exitium_render` | resources | `RenderSettings` (new fields), `SceneView` (new fields), `RenderStats` (new fields), `SheetStatus`, `PaletteStatus`, `MaterialStatus` (read-only: per `Guid`, the summary and the last error, `custom(readonly = true)`) |
| `exitium_render` | events | `AnimationFinished`; `RenderAssetKind` gains `Sheet`, `Palette`, `Material` for `RenderAssetReplaced` |
| `exitium_assets` | asset data | `ImageRole`, `ImageSettings.role`, `AssetKind::Aseprite`, `PaletteFile`, `PaletteRow` |
| both | commands | **None registered.** The generic ECS commands edit every field above with undo. The one new capability that is not a field, `asset_create_palette`, is a plain function (`exitium_assets::edit::create_palette`) that SP8 wraps like `asset_import` |

Inspector fields: asset pickers on `Sprite.normal` (`custom(widget = "asset", kind = "image")`), `Sprite.palette` (`kind = "text"` filtered to `.palette` by the picker's extension filter), `Sprite.material` (`kind = "text"`, `.wgsl`) and `SpriteAnimator.sheet` (`kind = "aseprite"`). Ranges are on the fields above; every field has a `tooltip`. The pinned schema-hash tests of v1 are updated in the issue that changes each type.

## MCP / editor surface

Agent parity (design rule 1) is met without a new command: this spec adds capabilities that are reflected data or an asset tool, and the generic tools of `editor-mcp-mvp.md` reach them. It files **no issue in `exitium_mcp` or `exitium_editor`** (the cross-spec ruling); SP8 (#149) wraps the services below and the editor lane draws the panels.

| Capability | How an agent does it | Undo and kind |
|---|---|---|
| Switch a camera to top-down, sidescroller or isometric, set tile size and level height | `ecs_set_field` on `Camera2d.mode` | generic, undoable |
| Turn a camera into a pixel-art camera (virtual resolution, scaling, steps, bars) | set `Camera2d.pixel` (`None` turns it off) | generic, undoable |
| Add lights, set ambient, toggle lighting | spawn an entity with `Light2d`; set `Camera2d.ambient`; set `RenderSettings.lighting` | generic, undoable |
| Give a sprite a normal map, a palette, a palette row, a material, a height, a parallax | set the `Sprite` fields (the pickers list `asset_list` for the kind) | generic, undoable |
| Import an Aseprite file, a palette or a shader | `asset_import` (the kind comes from the extension) | existing command, undo removes the registration |
| Mark an image as indexed or as a normal map | `asset_set_settings` with `ImageSettings.role` | existing command, undo restores |
| **Create a palette from colours** | **`asset_create_palette { path, rows: [{ name, colors: ["#rrggbb", ...] }] }`**, the function `exitium_assets::edit::create_palette` | a command, undo removes the registration and deletes the file it wrote (like `asset_import`). Allowed in Play, as `asset_import` is for a non-`Data` kind (a `.palette` is `Text`; assets D16). Named here for SP8 to build |
| Inspect a sheet (frames, tags, slices, indexed or not, palette size) | `ecs_get_resource` on `SheetStatus` | read |
| See why a shader or palette did not apply | `ecs_get_resource` on `MaterialStatus` and `PaletteStatus` (the last error per `Guid`, its generation) | read |
| Play an animation, change tag or speed | set `SpriteAnimator` fields (`tag`, `playing`, `speed`) | generic, undoable (the edit is the author's intent; the runtime state is `AnimationState`, never saved) |
| Take a screenshot of any of the above | `Screenshots::request` (v1). A pixel-art camera is captured with the same blit, so the PNG matches the window | read |

**Tool tally** (the rule of `editor-mcp-mvp.md` "Tool list": a spec that adds a tool adds its count). This spec adds exactly **one** tool, `asset_create_palette`: **+1 live and +1 client-visible**. That takes the tally from 112 live and 120 client-visible to **113 live and 121 client-visible**. With the tilemap spec's four tools (#286) merged as well, the totals are 117 live and 125 client-visible. Both are under the 135 client-visible ceiling, and the 150 KB `tools/list` payload holds at the 1.1 KB average (121 tools are about 133 KB). The tool is a command with an undo (a registry entry in `tools/assets.rs`, built by SP8); everything else in the table above is an existing generic tool.

**Editor.** The viewport (the `SceneView` pass) uses the scene's mode, so an isometric project is edited in its projection, and with `SceneView.lit` shows the main camera's lighting. Gizmos (a light's radius circle and cone, a camera's visible rectangle, a follow deadzone) are `DebugDraw` items the editor lane adds; none needs an edge to a new crate. The Aseprite preview panel reads `SheetStore` and plays its own `AnimationState` in the editor lane. Both tools use `Light2d` and `SpriteAnimator` through the generic component commands, so each editor action has the same MCP form.

**Recorded for other specs** (this PR may edit none of them; the architect files the amendments after merge):

| Spec | What it must adopt |
|---|---|
| `editor-mcp-mvp.md` (SP8, #149) | The tool `asset_create_palette`, its row above and its count in the tally (+1: 113 live, 121 client-visible; Play-allowed); `ImageRole` in `asset_set_settings`; the asset kinds `aseprite` (and the `.palette` and `.wgsl` extension filters) in the picker; `SheetStatus`, `PaletteStatus` and `MaterialStatus` as readable resources; the parity test's list of new reflected types. |
| `assets-scene-export.md` (SP4) | Its "Shaders" row of "Hot reload" is answered here (`.wgsl` is `Text`, taken with `take_loaded_guid`); `AssetKind` gains `Aseprite`; `ImageSettings` gains `role`; the manifest's rule "`image` is `Some` only for `Image`" becomes "for `Image` and `Aseprite`". **`Payload` and `ImageSettings` must become `#[non_exhaustive]` (with `Default` for `ImageSettings`) in the issue that defines them** (no code exists yet, so this costs nothing now). Without it, `Payload::Aseprite` (AS2) and `ImageSettings.role` (AS3) are source-breaking for any facade or editor code that matches `Payload` or builds `ImageSettings { .. }`, and neither issue could merge inside its footprint. **AS2 and AS3 are Blocked by that amendment issue, AM-SP4** ("Implementation issues"); the facade glue matches `Payload` with a `_` arm. |
| `render-v1.md` (SP5) | Open questions 6 and 13 are answered here (the `YSort` and `Iso` formulas, `IntegerScale` with a non-integer window, the lighting algorithm). H3's example `Pass::Lights` is not built (D7). **H5 and its wiring section say naga is "already a wgpu dependency" and that no crates.io dependency is added. That holds on native only: on wasm, wgpu's `webgpu` backend does not link naga, so a direct `naga` entry is a new dependency of the web build (about 317 KB gzipped).** |
| tilemap (SP11, #147, PR #286) | **This spec is the authority, and it adopts the tilemap's merged model.** Already agreed (nothing to change): the formula `S` and `S^-1` (`project` and `unproject` of `tilemap.md`, in cell units, y up), the handedness (`+x` right and down, a larger `x + y` nearer and lower), **world positions in cells in `Isometric`** (an isometric map has `cell_size = (1, 1)`), the cell pivot (cell `(i, j)` spans `[i, i+1) x [j, j+1)`, its min corner is the diamond's far vertex, the tile pivot and a character's standing point are the centre `(i + 0.5, j + 0.5)`), `tile` and `level_height` living only on `CameraMode::Isometric` and reaching the tilemap through `IsoView { tile, level_height }` (the map owns only `cell_size`), the camera projecting (the glue never calls `Projection::project` for drawing) and no tile-specific sort or lift in render (`nearness` is `g.x + g.y`, `lift` is `height * level_height`), and the glue leaving a tile's `sort_offset` at zero (a tile covers one cell and sorts by its pivot; a multi-cell object is several tiles or a `Sprite` entity with its own `sort_offset`). **What remains for a follow-up amendment to `tilemap.md`, where the camera's value is authoritative:** (1) `IsoView`'s documented default is `tile = (64, 32)`, but the camera's `Isometric` default is **`tile = (32, 16)`** (and `level_height = 16.0` in both): tilemap should say "copied from the camera mode" and drop its own default, or the camera default is changed here by the owner (open question 2); (2) **`height` and `parallax` apply in more modes than the tilemap uses them**: render applies `SpriteDraw.height` in `TopDown` as well as `Isometric` (the screen offset `height * level_height` and the `YSort` term) and `SpriteDraw.parallax` in **every** mode, while the tilemap sets height only in isometric and parallax only for a sidescroller layer; the tilemap glue may set them in other modes without change to render; (3) the tilemap's `visible_rect`-based `CollectView.rect` must be read in the camera's world units, which is cells in `Isometric` (this spec's `visible_rect()` returns them); (4) `IsoCellSize` stays valid as written (an isometric map whose `cell_size` is not `(1, 1)`). |

## Dependencies and wiring

### crates.io dependencies

Versions checked on 2026-11-29. Both entries go in at **intake 3 (#158)**, which the roadmap already reserves for "an Aseprite parser" (Stage 4 uses nothing in Stage 1 to 3). No other crate is added.

| Crate | Where | Version | Licence | wasm32 | Why not std |
|---|---|---|---|---|---|
| `aseprite-loader` | `exitium_assets`, normal | **0.4.2** (2026-02-19), MSRV 1.70. Default features. Pulls `nom` 8, `flate2` 1 (pure-Rust `miniz_oxide` backend), `itertools` 0.14, `strum` 0.27, `thiserror` 2, `bitflags` 2: 19 packages in the wasm tree, all permissive (MIT, Apache-2.0, `OR` combinations, Zlib, 0BSD). | MIT OR Apache-2.0 | Yes. `cargo check --target wasm32-unknown-unknown` of a crate that calls `AsepriteFile::load`, `render_frame`, `tags`, `frames` and `slices` passes, and so does the native check (scratch crate outside the repo). The whole crate builds, so the two functions this spec actually uses, `binary::file::parse_file` and `loader::decompress`, are in what was checked. | The `.aseprite` format is a compressed chunk container with layers, blend modes and indexed colour; a parser is about 1,500 lines of tested code. std has no zlib. |
| `naga` | `exitium_render`, normal, `default-features = false`, features `wgsl-in` | **30.0.2** (2026-11-12), the version `wgpu` 30.0.2 requires (`^30.0.0`) | MIT OR Apache-2.0 | Yes. A scratch cdylib that parses and validates a WGSL string builds for `wasm32-unknown-unknown`: **965 KB raw, 317 KB gzipped** (`opt-level = "s"`, `lto`). 30 packages, all permissive (Apache-2.0 for `codespan-reporting`, Zlib for `foldhash`, MIT for `libm`). **Native:** after intake 1 puts wgpu in `Cargo.lock`, `wgpu-core` already pulls the same `naga` package, so the direct entry adds nothing there. **Web:** wgpu's `webgpu` backend links no naga, so this is a net addition to the web build. | H5 chose "validate with naga". The browser can also validate (`createShaderModule` and its error scope), but only **asynchronously**, which would make `create_material` and `replace_material` async on the web and break the all-or-nothing rule at one swap point. A synchronous parse also yields the module the sandbox rules inspect. `wgpu` re-exports naga only behind `naga-ir`, which pulls more. |

**Cost and fallback.** naga adds about 317 KB gzipped to the web build (about 3% of the 10 MB budget; the roadmap's sizes assume wgpu and glyphon only). The intake PR measures the real figure on the facade's wasm build and records it. If it exceeds 400 KB gzipped, the follow-up is an ADR to validate shaders with the browser on the web (open question 9). Nothing else changes.

**Lockstep guard (naga and wgpu).** The direct `naga` must be the same package as wgpu's, or the native build carries two nagas with no failing check (`deny.toml` has `multiple-versions = "warn"`, so a wgpu bump with a stale `naga = "30"` ships both silently). Two rules: (1) intake 3 writes the `[workspace.dependencies]` entry with the comment `# bump together with wgpu: one naga in Cargo.lock`; (2) R6 adds a native-only integration test in `crates/exitium_render/tests/naga_single.rs` that reads the workspace `Cargo.lock` (found from `CARGO_MANIFEST_DIR`) and **fails unless it holds exactly one `[[package]]` named `naga`**. The test's failure message names the two versions it found and says "bump naga with wgpu". It needs no new crate and stays inside render's footprint.

`cargo deny`: no new licence expression, no `deny.toml` entry. `multiple-versions` already warns for `syn` and others; the intake runs `cargo deny check` and reports it.

### Crate edges and manifest wiring

None of this is a new edge.

| Edge or entry | Added by | Reason |
|---|---|---|
| `exitium_render -> exitium_assets` and the reverse | **none** (C1) | The glue is in the facade: Aseprite, palette and shader payloads reach render's stores there. |
| `exitium_render -> exitium_command` | **none** | Render registers no command (D12). |
| `[workspace.dependencies] aseprite-loader`, `naga` (with the comment: licence, wasm, why not std; for naga also "bump together with wgpu") | intake 3 | One manifest edit up front. |
| `crates/exitium_assets/Cargo.toml`: `aseprite-loader` (normal, both targets) | intake 3 | Decoders are `no feature` code like `png`. |
| `crates/exitium_render/Cargo.toml`: `naga` (normal, both targets) | intake 3 | `material.rs`. |
| `[[bench]]` entries `depth`, `light`, `pixel` in `crates/exitium_render/Cargo.toml` | the issue that adds each file (inside its footprint, like v1's `camera` and `debug`) | Not a dependency, so not an intake matter. |
| `xtask`, `NATIVE_ONLY`, `ENGINE_CRATES` | unchanged | Both crates already build for `wasm32`. |
| `lib.rs` of both crates | the Stage 4 issues (inside their footprints) | No new top-level module in render; assets adds `aseprite` and `palette`. |

Intake 3's footprint already lists `crates/exitium_render/` and `crates/exitium_assets/` under `Edits`, so this adds nothing to its list. The facade glue (FG1 to FG3 below) adds no edge: `exitium -> exitium_render` and `exitium -> exitium_assets` exist from intake 2.

## Performance

Min-spec is 4 cores, 8 GB and an integrated GPU at 1080p. The roadmap's budgets (`mvp-roadmap.md` "Performance", accepted by the owner) are the ceilings; this spec adds the CPU micro-budgets that make them testable on CI. **Every v1 benchmark must stay within 5% of its baseline** (design rule 4): the new `SpriteDraw` fields are skipped by flag tests (`parallax == ONE`, `height == 0`, no material), and `batch/build` and `extract/sprites` are re-run by the issue that grows `SpriteDraw` (open question 10).

**Gated on CI (CPU, criterion, release, medians; IDs `exitium_render/<area>/<case>` per `docs/benchmarks.md`):**

| Benchmark | Budget |
|---|---|
| `batch/depth_key_sort` 10,000 sprites, `YSort` and `Iso`, random positions and heights: key and sort | <= 0.5 ms (50 ns per sprite; the roadmap's "depth sorting" row) |
| `batch/build` with `Isometric` projection, parallax on half the sprites, 100k, all visible | <= 1.15 x the `batch/build` ceiling of v1 (<= 10.5 ms) |
| `batch/rotation_steps` 100k rotated sprites with `rotation_steps = 16` | <= 4 ms extra over the same build without steps (40 ns per sprite) |
| `camera/resolve` plain camera | unchanged, <= 50 ns |
| `camera/resolve` with `pixel` or `Isometric` | <= 100 ns |
| `pixel/present_transform` (all three scalings) | <= 50 ns |
| `light/plan` 64 lights, all visible, 1080p, into reused buffers | <= 20 us |
| `light/plan` 1,000 lights submitted, 32 visible | <= 100 us (cull, rank, bin) |
| `extract/lights` (Stage 2) 1,000 `Light2d` entities | <= 50 us |
| `extract/sprites` 100k entities with all new `Sprite` fields at their defaults | within 5% of the v1 figure (<= 4.2 ms) |
| `animate/tick` 10,000 animators | <= 0.3 ms (30 ns each) |
| `aseprite/decode` 64 frames of 64 x 64, 2 layers, RGBA, plus pack (in `exitium_assets`) | <= 8 ms native; the web number (<= 20 ms) is checked by hand in Chrome |
| `aseprite/decode_indexed` the same sprite indexed | <= 8 ms native |
| `palette/parse` 16 rows x 256 colours | <= 0.3 ms |
| `material/validate` a 60-line user shader (parse, sandbox, validate; no GPU) | <= 2 ms |

**Measured by hand on the reference GPU (D13) and reported in the PR, not gated** (no GPU on runners; render-v1.md). `examples/render_2d_budget.rs` runs the scene with vsync off for 600 frames, waits on `Queue::on_submitted_work_done`, and prints the mean frame time with the feature off and on; the budget is the difference. The scene for each row is fixed in the example's source.

| Feature | Budget (added GPU time, 1080p) | Scene |
|---|---|---|
| Integer-scale present | <= 0.3 ms (roadmap) | a 320 x 180 camera at `k = 6`, the full blit |
| Palette swap | <= 5% added to the sprite pass (roadmap) | 2,000 indexed sprites with one palette against the same sprites unpalettized |
| Lighting | <= 4 ms for 32 visible lights (roadmap) | a 3,000-tile lit ground (the tilemap row's scene) plus 500 normal-mapped sprites, 32 point lights of radius 200 px spread over the screen, 16 or fewer overlapping any pixel |
| Material compile | <= 50 ms for one 60-line shader on native, reported on Chrome | one material per frame |

The lighting row assumes lights of ordinary size. **The cost is proportional to the lights that cover each lit fragment**, bounded by `MAX_LIGHTS_PER_TILE = 16`; 64 lights each covering the whole screen is not a promise of this spec and the example prints that case for reference. A tile that overflows loses its weakest lights, counted in `light_tile_overflow`.

**Memory.** A palette texture is at most 256 KiB (256 x 256 x 4), an Aseprite atlas at most 16 MiB (2048 x 2048 x 4, plus mips never), a virtual target `(res + 2)^2 x 4 B` (about 0.25 MiB at 320 x 180), light buffers about 4 KiB and 34 KiB per lit pass. Steady-state frames allocate nothing in our code; the v1 capacity test is extended to a lit and a pixel-art frame.

**Complexity.** Depth keys O(n), sort O(k log k) as v1; `LightPlan` O(L + L log L + tiles touched); animation O(animators); decode O(pixels), once per load.

## Test plan

**Pure CPU** (no adapter; they run in the wasm build check too):

- *Modes.* The projection and its inverse (round trip for `Isometric` with a non-default `tile`, `TopDown`, `Sidescroller` at scale factors 1.0 and 1.5); the **five points of cell `(0, 0)`**: far vertex `(0, 0)`, right `(tile.x / 2, -tile.y / 2)`, left `(-tile.x / 2, -tile.y / 2)`, near `(0, -tile.y)` and centre `(0, -tile.y / 2)` (the pivot), and the rule "a larger `x + y` is lower on screen"; `visible_rect()` and the cull box in cell units (a sprite at cell `(100, 100)` is visible only when the camera is near it, and a sprite one cell past the screen edge is culled); `resolve` builds the view from `P0(center)` (an iso camera centred on a cell puts that cell's centre at the view centre, with and without pixel snap, and an `f = (0, 0)` item stays fixed while the camera moves); `world_to_screen_at` heights; `visible_rect` under a rotated iso camera; the cull box after projection; parallax at factors `(1, 1)`, `(0.5, 1)`, `(0, 0)`; `DepthMode` formulas against hand values (a high block next to a low block on the next cell, a wall with `sort_offset`, equal depth ties, negative `-0.0`); the key stays `layer | depth | hint` (v1's key tests unchanged).
- *Pixel art.* `present_transform` for `IntegerScale` (exact, odd window, window smaller than the image falls back to `Fit`), `Fit` and `Stretch`; the 1.5x display case (`k` counts physical pixels); `resolve` with `pixel` (translation snapped, `subpixel` in `[-0.5, 0.5]`, odd resolution); `screen_to_world` through `screen_from_target` round trip with bars and shift (property test); rotation steps (`n = 4` equals quarter turns exactly, `n = 16`, a sheared affine untouched); exact quarter turns from `0 / 1 / -1`.
- *Lighting.* `LightPlan` filter, transform, cull, rank order, the 64 cap, the tile bin and the 16 per tile overflow with counts, determinism under shuffled input, one directional light only, non-finite values; `LightGpu` size and offsets (64 bytes); `light_term` against hand values for point, spot and directional with flat and tilted normals.
- *Materials.* The sandbox, on the assembled module: a module with a `var`, an entry point, an `override`, a `loop`, a `for`, a `while`, a read of a template global, a call into a template function, a missing or wrong `material_color`, an `engine_` name, an oversized source, a brace imbalance that swallows the template, a call chain of depth 9 and one that expands past 256 calls, each rejected with a message naming the line (and the error line numbers equal the user file's, because the template is appended); a legal shader that names `MaterialIn` accepted; the lit and unlit pipelines differ only by the `LIT` constant (the source hash is equal); the trusted palette material compiles while the same text as a user shader is rejected; `crates/exitium_render/tests/naga_single.rs` finds exactly one `naga` in `Cargo.lock`; `replace_material` with a bad shader keeps the old pipeline (`compile_count` spy) and the same handle; first load and replace call the same `compile_material` (the spy).
- *Assets.* `decode_aseprite` over files built in the test (a writer of about 200 lines: header, layer, cel, tags, palette and slice chunks, **user-data chunks with property maps, cel-extra and colour-profile chunks**, uncompressed and zlib cels; no binary fixture is committed, and one real file from the parser's own test set may be added with its licence for a compatibility test): frame order and durations, tags with each direction and repeat, slices with pivot and nine-patch, hidden layers and layers under a hidden group excluded, the grid packer (1, 5 and 64 frames, the 2048 limit), an indexed file keeps indices, the transparent index, layer order in index space, a non-Normal blend mode drawn as Normal and counted, `role = Normal` on an RGB file gives a `Linear` atlas and on an indexed file is a decode error, **a tilemap layer is rejected** with its hint and a later layer is never misattributed. **Corrupt input never panics and never allocates from a declared size.** A **whole-file fuzz** (the `aseprite/fuzz` test, seeded, 20,000 cases, run by `cargo test`): take a valid built file, then mutate (a) every byte position in turn to 0x00, 0xFF and a random value, (b) every declared length field (file size, frame size, chunk size, cel width and height, zlib stream length, the user-data flags and `size_maps`, property counts) to 0, 1, 7, 8, `len - 1`, `len + 1` and `u32::MAX`, (c) truncate at every offset, (d) flip bits inside the zlib streams, (e) point linked cels out of range and set each cel's layer index to `count - 1`, `count`, `count + 1` and `u16::MAX`, and remove the layer chunks entirely, (e2) repeat the layer chunk to 255, 256 and 257 layers, and set the frame count so that `frames * layers` is 262,143, 262,144 and 262,145, (f) rewrite chunk type words to every value in the table of "Guarantee", (g) nest user-data property maps 1,000 levels deep; each case must return `Ok` or `Err(Decode | TooLarge)`. Specific cases: a header that declares a 65535 x 65535 cel in a 200-byte file returns `TooLarge` or `Decode` in under 10 ms without allocating the cel (a counting allocator in the test asserts peak bytes below 1 MiB), a zip-bomb cel (a tiny stream that expands past its declared size) is an error, a file with 65,535 frames of 1 x 1 pixels and 256 layers in frame 0 (about 1,055,000 bytes: 65,535 frame headers of 16 bytes plus the layer chunks, yet 16.7 million cel slots, about 1 GiB, in `parse_file`) returns `TooLarge` before `parse_file` under the same counting allocator, with peak bytes at most **twice the file size plus 64 KiB** (about 2.2 MiB; the bound comes from step 1's private copy of the file, which is one file size, plus the walk's counters and the error value, and the factor of two leaves room for one more buffer of that size; the file the test built is allocated before the counter starts, so the bound is a multiple of the file size and never of the declared layer or frame counts). The 1 MiB bound of the 65535 x 65535 cel case above is unaffected, because that file is 200 bytes, the layer and `frames * layers` caps are exact (256 layers and 262,144 slots are `Ok`, one more of either is `TooLarge`), and the three zlib cases of "Guarantee" step 5: a **short but complete** stream is `Ok` with the tail that step describes (transparent for RGBA and greyscale; for indexed, transparent only when `transparent_index` is 0, otherwise palette entry 0), and a **cut-off** stream and a **long** stream are `Decode`. Indexed PNG at 1, 2, 4 and 8 bits with `tRNS`, and a non-indexed PNG with `Indexed` is an error. `parse_palette` and `write_palette` round trip, limits and bad colours name the row. `ImageSettings` text loads without `role`.
- *Animation.* Frame sequences for each direction and `repeat`, ping-pong endpoints, `once`, speed, a zero duration, a frame clamp after a reload, `AnimationFinished` sent once, `AnimationState` never in a saved scene, extraction does not write `Sprite`.
- *Follow.* Deadzone, damping and bounds (fits and does not fit), a unit test with a manual `dt`.
- *Reload rules.* For each consumer, "first load equals reload" and "bad reload keeps the good value" (shader: pipeline kept, `AssetFailed { reload: true }`; Aseprite: the server keeps `Ready` and the glue is not called; palette: texture kept), the swap-atomicity test below, and `take_loaded_guid`: a `.ui` payload is never taken by the shader or palette glue and the reverse, an unwanted `Guid` stays queued and shows in `undelivered_bytes`.

**Headless GPU** (software adapter, v1's helper, STRICT_WEBGPU_COMPLIANCE, uncaptured errors fail the test). **The render goldens**, `tests/golden/*.rgba8`, 64 x 64 unless noted, regenerated with `EXITIUM_UPDATE_GOLDENS=1`, compared with tolerance 2 (3 for text) and at most 0.5% pixels over it; the Linux lavapipe run is authoritative:

| Golden | What it pins |
|---|---|
| `pixel_integer_2x`, `pixel_integer_3x_letterbox` | a 32 x 18 virtual image at `k = 2`, and in a window that leaves bars (offset rounding, bars colour) |
| `pixel_fit_small_window` | the `k < 1` fallback |
| `pixel_subpixel_shift` | the same scene with the camera 0.0, 0.25 and 0.5 virtual pixels apart: at `k = 4` three images that differ by whole device pixels, each pixel one colour, the margin used |
| `pixel_rotation_90_exact`, `pixel_rotation_steps` | a quarter turn equals the transposed image bit for bit; 8 steps |
| `palette_row_0`, `palette_row_1`, `palette_embedded`, `palette_reload` | an indexed sprite through two rows, through its embedded palette with no `Sprite.palette`, and after `replace_texture` of the palette (new colours next frame) |
| `light_point_flat`, `light_point_normal`, `light_spot`, `light_directional`, `light_ambient_only`, `light_unlit_sprite` | a flat sprite, a normal-mapped sprite (a sphere normal map) lit from the side, a cone, a sun, no lights, and a sprite with `lit = false` at full brightness beside a lit one |
| `light_tile_overflow` | 20 lights on one tile: the 16 strongest shine, the rest are counted |
| `light_virtual_target` | lights under a virtual-resolution camera light the virtual pixels |
| `mode_topdown_ysort`, `mode_iso_levels`, `mode_iso_projection`, `mode_side_parallax` | overlapping sprites in y order with a raised one; a staircase of blocks and a tall wall with `sort_offset`; the iso grid projection; three parallax planes while the camera moves |
| `material_tint_flash`, `material_reload`, `material_bad_reload` | a user shader, the same sprite after a good reload, and after a bad one (identical to the previous golden) |
| `animation_frames` | a sprite sheet on frames 0, 1, 2 |
| `animation_normal_lit` | an animated sheet on frames 0 and 1, lit from the side, with a normal map from a second `.aseprite` file imported with `role = Normal` (the atlas is `Linear`, `bad_normal_maps` is 0) |
| `light_normal_size_mismatch` | a normal map of a different size draws flat and counts `normal_size_mismatch` |
| `palette_material_precedence` | a sprite with both a `palette` and a `material` draws with the material and counts `palette_ignored` |

Also headless: the **swap-atomicity test** (a sheet reload while `max_upload_mpx_per_frame` is small, so the upload takes several frames: every frame between must equal either the old golden or the new one, never new rectangles on the old atlas); the screenshot of a pixel-art camera equals the window frame (the same blit); the frame plan truth table of v1 re-run with `Pass::Fullscreen` in the input; `draw_cameras_to_surface = false` drops the blit and keeps the screenshot; lit and unlit passes with different slots keep their light ranges when the flag toggles.

**Windows and Chrome.** From R3 on, every render PR that changes the GPU path states in its description that `examples/render_2d_budget.rs` ran in Chrome (storage buffers read in the fragment stage, the blit, a material) with no uncaptured wgpu error, as v1's rule says.

**Benchmarks** under the 5% gate: the tables above.

## Open questions

1. **Reference GPU.** D13 proposes an integrated Intel UHD 630 class GPU at 1080p on DX12, with budgets as added time. The owner may not have that GPU: the first measuring PR records the machine used and its unlit baseline, and the owner confirms or names another. Budgets stay relative to the same machine's unlit run.
2. **Isometric `tile` default.** The convention, the formula, the unit (cells), the pivot and who projects are settled and shared with `tilemap.md`; `tile` and `level_height` have one home, the camera mode. What remains is one number: this spec's default `tile` is `(32, 16)`, and the tilemap's `IsoView` documents `(64, 32)`. The camera's value is authoritative, so the tilemap amendment drops its own default ("Recorded for other specs"). The owner may prefer `(64, 32)` as the camera default, since a 64 x 32 diamond is the common isometric tile size; the change is one constant and one test value, but it changes the lighting and budget scenes, so decide before R1 is filed.
3. **Normal-map convention.** Green is up (OpenGL style). Many tools export green down (DirectX style). A `ImageRole::Normal` flip option is additive.
4. **Light shape under an isometric camera.** A circle on the screen is simple and matches a top-down feel. A ground-plane circle (an ellipse on the screen, `tile.x : tile.y`) matches the world better. Additive: a flag on `Light2d`.
5. **Shadows and occluders.** Out of the MVP. The tile table and the per-light loop leave room for a shadow-map or ray-march term per light.
6. **Aseprite extras.** Tilemap layers (rejected today), blend modes other than Normal (drawn as Normal and counted), trimmed frames (saves atlas memory), a gutter for `Linear` filtering, and deduplicating identical cels. None is needed for `Nearest` pixel art. If whole-file fuzzing finds a panic inside `parse_file` that our pre-scan cannot prevent, the fallback is option (c), an in-house parser of the subset (about 700 lines), behind the same `decode_aseprite` signature.
7. **Redrawn rotation (RotSprite).** A pixel-art-aware rotation of the source texture would look better than nearest sampling at arbitrary angles. It is an importer or material feature, additive.
8. **Wasted virtual pass.** With `draw_cameras_to_surface == false` the virtual camera pass still renders into its texture. A `feeds_surface` flag on `CameraPass` that `plan_frame` drops with the blit removes it. Recorded, not done ("not optimized"); only the editor pays.
9. **naga on the web.** 317 KB gzipped is acceptable (the "Cost and fallback" note). If the size budget tightens, validate with the browser (async) on the web and keep naga native-only, which makes shader creation asynchronous there.
10. **`SpriteDraw` size.** The seven new fields grow it by about 48 bytes. R1 measures `batch/build` and `extract/sprites` before and after; if either moves over 5%, the fallback is a parallel `Vec<SpriteExtra>` written only for sprites that use an extra.
11. **Palette cycling.** Animated palettes work by editing `palette_row` or palette colours from a game system. A built-in `PaletteCycle` component is additive.
12. **User material inputs.** A `.material` file that declares uniforms and textures, so a shader can take parameters and sample, is additive on `MaterialDesc`. It needs a deliberate widening of the sandbox rules (bounded loops, texture binding limits).
13. **Directional light elevation.** Fixed at 45 degrees; a field on `Light2d` (reusing `height` for directional lights) is additive.
14. **`CameraFollow` lookahead.** Not in the MVP (it needs a velocity source). Additive.
15. **Lit `Space::Screen` items.** Screen-space sprites (the UI) are drawn by cameras without ambient. If a lit camera also draws screen-space items they are lit by tile as world items; games put UI on its own camera.

## Implementation issues

The architect files these with the `file-issue` skill in the MVP milestone after this spec merges, each with the literal `## Footprint` block shown, acceptance criteria, an `area:*` label and `Blocked by` lines. **Every issue is about 600 changed lines or fewer, and each estimate counts test code and bench code** (golden files are binary and are not counted; the PR lists them). **Every issue is `Blocked by` intake 3 (#158)** (C6: Stage 4 lanes); `Blocked by` among the lane's own issues are named by slice here and rewritten to `#N` when filed. `exitium_render` and `exitium_assets` are separate crates with no edge, so the two lanes run side by side; within the render lane only one issue is in flight (R1: they share a crate). The facade issues hold `crates/exitium/` and run one at a time.

**25 issues:** 18 render, 4 assets, 3 facade, plus one amendment issue (AM-SP4) that is not part of the 25. Four issues of the first draft (materials, the lit pipeline, the stores, Aseprite decode) were split at the points below so none sits at the ceiling. The roadmap's Stage 4 lane sizes ("about 14" for render v2, "about 3" for Aseprite) are now 18 and 4; the architect corrects them in the roadmap when the roadmap is next amended, and files these as written.

**AM-SP4. `docs(spec): assets-scene-export Payload and ImageSettings become non_exhaustive`** (about 40 lines)
```
## Footprint
- Edits: docs/specs/assets-scene-export.md
- Governs: crates/exitium_assets/
- Hotspots: none
- New crate edges: none
```
- Scope: the amendment recorded in "Recorded for other specs": `#[non_exhaustive]` on `Payload` and on `ImageSettings` (with `Default`) in the spec's definitions and in the issue that creates them, plus the shaders and `Aseprite` rows of that spec.
- Acceptance: both types carry the attribute in the spec; the issue that implements them lists an external-crate doc-test that builds `ImageSettings` with `..Default::default()`.
- Blocked by: #158.

Render lane (`area:render`, in this order):

**R1. `feat(render): camera modes, projection, height and depth modes`** (about 580 lines with tests)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `camera.rs` (`CameraMode` with `tile` and `level_height` and world positions in cells for `Isometric`, `CameraView.mode`, `P0` and its inverse, `resolve` building the view from `P0(center)`, `world_to_screen_at`, `visible_rect`), `batch.rs` (`SpriteDraw.height`, `sort_offset`, `parallax`; steps 1 and 2; `DepthMode::{YSort, Iso}`), `benches/depth.rs` and its `[[bench]]` entry.
- Acceptance: the exact formulas of "Camera modes and depth sorting" with the unit tests of the test plan (the five points of cell `(0, 0)` and its centre pivot, cull in cell units, a larger `x + y` lower on screen, the view from the projected centre, parallax factors); `Sidescroller` is bit-identical to v1 (all v1 tests and goldens unchanged); `batch/depth_key_sort` <= 0.5 ms; `batch/build` and `extract`-side benches within 5% of v1, with the numbers before and after in the PR (open question 10, with the fallback if needed); new public types are `#[non_exhaustive]` with `Default`; an external-crate doc-test builds them.
- Blocked by: #158.

**R2. `feat(render): pixel-art camera math and the present transform`** (about 520 lines with tests)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `camera.rs` (`PixelArt`, `PresentScaling`, `resolve` with `pixel`, snapped translation and `subpixel`, rotation steps and exact quarter turns in the batch step), `present.rs` (`PresentPlacement`, `present_transform`, `screen_from_target`), `benches/pixel.rs` and its entry.
- Acceptance: every pure test of "Pixel art" in the test plan; `screen_to_world` round trip property test including bars and shift; `camera/resolve` budgets; `pixel/present_transform` <= 50 ns.
- Blocked by: #158, R1.

**R3. `feat(render): Pass::Fullscreen blit and integer-scale present`** (about 560 lines with tests)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `present.rs` and `present.wgsl` (`FullscreenPass`, the pass, clear semantics), the `Pass::Fullscreen` variant in `frame.rs`, the frame-plan truth table extended, `RenderStats::fullscreen_passes`.
- Acceptance: goldens `pixel_integer_2x`, `pixel_integer_3x_letterbox`, `pixel_fit_small_window`, `pixel_subpixel_shift`, `pixel_rotation_90_exact` (a virtual target made by hand, no ECS); the frame plan tests with `Pass::Fullscreen`; the capacity test; the example ran in Chrome (v1's rule).
- Blocked by: #158, R2.

**R4. `feat(render): plugin: pixel-art cameras, mode fields and the virtual target pairs`** (about 580 lines with tests)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `Camera2d` and `SceneView` fields (with `#[reflect(default)]`), `plugin/passes.rs` (`PixelTargets` pool, the camera and blit pair, `screen_from_target` into `CameraViews`), screenshots of a pixel-art camera, `CameraMode` reflection.
- Acceptance: a headless app with a pixel-art `Camera2d` renders the golden through the window path and through `Screenshots` and the two match; `draw_cameras_to_surface = false` drops the blit; an old scene without the new fields loads; the text round trip and the schema hash pins are updated; the inspector attributes (ranges, tooltips).
- Blocked by: #158, R3.

**R5. `feat(render): plugin: Sprite height, sort offset and parallax, CameraFollow`** (about 520 lines with tests)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: the `Sprite` fields `height`, `sort_offset` and `parallax` (the one definition of parallax; there is no `Parallax` component), `CameraFollow` and `camera_follow` (`PostUpdate`, before `PROPAGATE`), extraction.
- Acceptance: goldens `mode_topdown_ysort`, `mode_iso_levels`, `mode_iso_projection`, `mode_side_parallax` through a headless app; the follow unit tests (deadzone, damping, bounds); the system does nothing without a target; `extract/sprites` within 5%.
- Blocked by: #158, R4.

**R6. `feat(render): the engine template and material validation (sandbox)`** (about 560 lines with tests)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: **`sprite.wgsl` becomes the engine template** ("One template, one light loop": `MaterialIn`, `engine_vs`, `engine_fs`, an `engine_lights` that returns full brightness, the `LIT` override, appended after a `material_color` source, with the engine's default `material_color` as the default pipeline's source), `material.rs` (`Material`, `MaterialDesc`), the sandbox in its own file, `RenderError::Shader`, `validate_material` (assemble, parse with naga, apply the rules to the user byte range, validate with `Capabilities::empty()`), `tests/naga_single.rs`, `benches/material.rs`. The only GPU-side change is that the default sprite pipeline is built from the template plus the default source.
- Acceptance: **every v1 golden is unchanged** (the template with the default source renders what v1's `sprite.wgsl` rendered); every sandbox case of the test plan with line numbers equal to the user file's (globals, template calls, loops, call depth and expansion, boundary-crossing items, reserved names, size); `material/validate` <= 2 ms; the `naga` use compiles for `wasm32`; `tests/naga_single.rs` fails unless `Cargo.lock` holds exactly one `naga`.
- Blocked by: #158, R5.

**R7. `feat(render): materials: pipeline cache, bind group 3 and replace_material`** (about 560 lines with tests)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `create_material`, `replace_material` (all or nothing), `destroy_material`, `set_shader_time`, the pipeline cache keyed by `(shader hash, lit, format)` with the `LIT` override constant, bind group 3 and the instance `user` word declared in the engine template (`sprite.wgsl`), `SpriteDraw.material` and `user` with the run key. Pipelines are template plus `material_color` source, so R10 later lights them with no change here.
- Acceptance: `replace_material` with a bad shader keeps the old pipeline and the same handle (the compile spy), first load and replace call the same `compile_material`; goldens `material_tint_flash`, `material_reload`, `material_bad_reload`; the example ran in Chrome with a material and no uncaptured error.
- Blocked by: #158, R6.

**R8. `feat(render): the palette material and indexed sprites`** (about 480 lines with tests)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `Renderer::palette_material` (trusted source, skips the sandbox), `PaletteData` to the 256 x rows texture, row clamping, run keys per material.
- Acceptance: goldens `palette_row_0`, `palette_row_1`, `palette_reload` (renderer-level); a palette hot swap keeps the handle and shows next frame; the palette overhead measured by the example is within the roadmap row (5%).
- Blocked by: #158, R7.

**R9. `feat(render): light planning (CPU) and the normal-map slot`** (about 540 lines with tests)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `light.rs` (`LightDraw`, `LightKind`, `LightPlan`, `LightGpu`, `light_term`), `DrawList::light`, `SpriteDraw.normal` and `lit` with the run key, `benches/light.rs` and its entry.
- Acceptance: every lighting unit test of the test plan; `light/plan` budgets; `LightGpu` is 64 bytes with pinned offsets; no GPU code yet beyond the run key.
- Blocked by: #158, R8.

**R10. `feat(render): the lit sprite shader and its bindings`** (about 520 lines with tests)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: **`engine_lights` in the template `sprite.wgsl`** (the one light loop, replacing R6's full-brightness stub, selected by the `LIT` override and shared by the default, user and palette pipelines), group 0 bindings 1 and 2 with dynamic offsets and the per-slot ranges, the 256-byte zeroed dummy for unlit passes, the pass uniform fields, group 2 and the flat normal texture, `Camera::ambient` on the renderer side.
- Acceptance: golden `light_point_flat` and the GPU-versus-`light_term` comparison at sampled pixels; an unlit pass binds the dummy with no uncaptured wgpu error (a test that fails on any validation error); lit and unlit passes with different slots keep their ranges when `draw_cameras_to_surface` toggles; the example ran in Chrome (storage buffers read in the fragment stage).
- Blocked by: #158, R9.

**R11. `test(render): lighting goldens, normal-map rules and light counters`** (about 400 lines, mostly tests)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: the `RenderStats` light counters (`lights_submitted`, `lights_drawn`, `lights_dropped`, `light_tile_overflow`), `bad_normal_maps` and `normal_size_mismatch` rules, and the remaining lighting goldens, including the two that prove the one shared light loop.
- Acceptance: goldens `light_point_normal`, `light_spot`, `light_directional`, `light_ambient_only`, `light_unlit_sprite`, `light_tile_overflow`, `light_virtual_target`, `light_normal_size_mismatch`, **`light_palette_lit`** (an indexed sprite drawn through the palette material, normal-mapped and lit, equal to the same colours drawn as a plain lit sprite) and **`light_material_lit`** (a user material, lit); a non-`Linear` normal map draws flat and counts; counters follow the lifetime rule of render-v1.md.
- Blocked by: #158, R10.

**R12. `feat(render): plugin: Light2d, LightingPlugin and the lit Sprite fields`** (about 500 lines with tests)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `Light2d`, `LightingPlugin` and `extract_lights`, `Camera2d.ambient`, `Sprite.normal` and `lit` with their extraction, `RenderSettings.lighting`. (Everything that needs a store that does not exist yet, `Sprite.palette`, `palette_row`, `material`, `user` and `max_material_compiles_per_frame`, waits for R15.)
- Acceptance: a headless app golden with lights and a normal-mapped sprite; `extract/lights` budget; text round trip, schema pins and inspector attributes; an old scene loads.
- Blocked by: #158, R11.

**R13. `feat(render): plugin: texture attachments and atomic sheet swaps`** (about 420 lines with tests)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `TextureStore::insert_with` and `TextureAttachment { sheet: Option<SheetData>, palette: Option<PaletteData> }`, the **definition of `SheetData`** (frames, tags, slices, frame size; `PaletteData` is already defined by R8), `flush` applying the attachment in the step that completes the upload, dropping it with a failed or superseded entry, the `RenderAssetKind` additions.
- Acceptance: the swap-atomicity test (a reload with a small `max_upload_mpx_per_frame`: every frame between equals the old golden or the new one); an attachment is dropped with a failed upload; a plain `insert` is unchanged (v1 tests pass).
- Blocked by: #158, R12.

**R14. `feat(render): plugin: SheetStore, PaletteStore and MaterialStore`** (about 560 lines with tests)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: the three stores of "Stage 2: the plugin additions", the `wanted` bookkeeping helpers the glue uses, the compile queue and its cap (`RenderSettings.max_material_compiles_per_frame`), `SheetStatus`, `PaletteStatus`, `MaterialStatus`.
- Acceptance: first load equals reload and a bad reload keeps the good value for each store (the test plan names them); `materials_pending` and the one-compile-per-frame cap; a replaced material keeps its old pipeline until the new one compiles; the stores' summaries are reflected and read-only.
- Blocked by: #158, R13.

**R15. `feat(render): plugin: palette and material fields of Sprite and their extraction`** (about 450 lines with tests)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `Sprite.palette`, `palette_row`, `material` and `user`, their extraction through `PaletteStore` and `MaterialStore` (the embedded-palette fallback for an indexed image, the lazily created `Handle<Material>` per palette texture, row clamping), the precedence rule (`material` wins, `palette_ignored`), the counters `missing_palettes`, `missing_materials` and `bad_palette_rows`.
- Acceptance: golden `palette_material_precedence`; a sprite naming an unknown palette or material draws as if unset and counts; a palette hot swap through the store shows the new colours next frame with the same handles; text round trip and schema pins; an old scene loads.
- Blocked by: #158, R14.

**R16. `feat(render): plugin: SpriteAnimator and sheet playback`** (about 520 lines with tests)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `SpriteAnimator`, `AnimationState`, `AnimationFinished`, `animate_sprites`, extraction from the sheet, the `pivot_slice` anchor.
- Acceptance: the animation unit tests of the test plan; goldens `animation_frames` and `animation_normal_lit`; `animate/tick` <= 0.3 ms; `AnimationState` is never in a saved scene; extraction leaves `Sprite` untouched.
- Blocked by: #158, R15.

**R17. `test(render): 2D breadth budget example, remaining goldens and wasm check`** (about 450 lines with tests)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `examples/render_2d_budget.rs` (the scenes of "Performance", the frame-time delta method, the golden regeneration switch), any golden of the test plan not yet added, a Chrome run note, `crates/exitium_render/CLAUDE.md` updated for Stage 4.
- Acceptance: the example builds for `wasm32` and runs on Windows; it prints the four budget rows and the overflow case; the PR reports the numbers on the reference machine and names it (open question 1); `cargo xtask ci all` passes.
- Blocked by: #158, R16.

**R18. `feat(render): inspector and schema polish for the Stage 4 types`** (about 300 lines with tests)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `custom(widget = "asset")` and kinds on the new `Guid` fields, ranges and tooltips (including "`user` is ignored with a palette"), `readonly` on the status resources, defaults audit, the external-crate doc-tests for every new `#[non_exhaustive]` type.
- Acceptance: the reflected-surface table of this spec is complete and tested (a test lists the types and compares with the registry); schema hashes pinned.
- Blocked by: #158, R17.

Assets lane (`area:assets`; independent of the render lane, serial within it):

**AS1. `feat(assets): Aseprite sanitizer, compositor and fuzzed decode`** (about 600 lines with tests)
```
## Footprint
- Edits: crates/exitium_assets/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `aseprite.rs`: the **sanitizing pre-scan** ("Guarantee" steps 1 to 3: the `parse_rawframe` chunk-count walk, chunk-type blanking, file-wide layer-count check, the layer and `frames * layers` caps, tilemap rejection), the use of `binary::file::parse_file` and `loader::decompress` only, the cel checks and the short-stream rule (steps 4 and 5), the RGB and greyscale compositor (Normal blend, group visibility) returning one RGBA buffer per frame with durations, the test writer for `.ase` files (including user-data, cel-extra and colour-profile chunks). No packer, kind, payload or server change yet.
- Acceptance: the compositor half of the assets test group in the test plan; **the whole-file fuzz of the test plan passes**, with its writer emitting user-data chunks (every byte, every length field, every truncation, layer index equal to the count, user-data `size_maps < 8` and 1,000-level nesting: no panic, no allocation from a declared size); the 65535 x 65535 cel case fails fast under the counting allocator; the layer-count and `frames * layers` caps are exact at the cap and `TooLarge` one past it, and the 65,535-frame, 256-layer file fails fast under the counting allocator; the `0xFFFF` type mapping of `parse_file` is asserted by a test; a tilemap layer is rejected with its hint; a short but complete zlib stream is `Ok` with the tail "Guarantee" step 5 states (transparent for RGBA and greyscale; for indexed, transparent only when `transparent_index` is 0), and a cut-off stream and a long one are `Decode`; the module compiles for `wasm32`.
- Blocked by: #158.

**AS2. `feat(assets): the Aseprite kind, grid atlas, tags, slices and reload plumbing`** (about 560 lines with tests)
```
## Footprint
- Edits: crates/exitium_assets/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `AssetKind::Aseprite`, `Payload::Aseprite`, the extension rows `aseprite` and `ase`, the default `ImageSettings` of the kind (in `registry.rs` and `manifest.rs`), the grid packer and `DecodedAseprite` (atlas, frames, durations), tags and slices, the dispatch in `server.rs` and `web.rs`, `benches/aseprite.rs`.
- Acceptance: the grid packer cases of the test plan (1, 5 and 64 frames, the 2048 limit); `aseprite/decode` <= 8 ms; tags with each direction and repeat, slices with pivot and nine-patch; the server delivers `generation 2` for a reload and keeps `Ready` on a corrupt file; the web decode path compiles and a web test decodes a built file; `Payload` has an external-crate doc-test that matches it with a `_` arm.
- Blocked by: #158, AS1, AM-SP4.

**AS3. `feat(assets): indexed colour (ImageRole, indexed PNG, indexed Aseprite)`** (about 560 lines with tests)
```
## Footprint
- Edits: crates/exitium_assets/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `ImageSettings.role` and `ImageRole` (additive manifest field), the indexed PNG path in `image.rs`, the index-space compositor in `aseprite.rs`, `role = Normal` and `role = Indexed` rules for the Aseprite kind, `DecodedPalette`, `aseprite/decode_indexed`.
- Acceptance: the indexed half of the test plan (1, 2, 4, 8 bit PNG, `tRNS`, wrong role, transparent index, layer order); `role = Normal` on an RGB file gives a `Linear` atlas flag and on an indexed file a decode error; a manifest without `role` loads; `asset_set_settings` can set it (no new function: `set_image_settings` takes the new field); an external-crate doc-test builds `ImageSettings` with `..Default::default()`.
- Blocked by: #158, AS2, AM-SP4.

**AS4. `feat(assets): .palette and .wgsl assets and create_palette`** (about 500 lines with tests)
```
## Footprint
- Edits: crates/exitium_assets/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `palette.rs` (`PaletteFile`, `parse_palette`, `write_palette`), the extension rows `palette` and `wgsl` (both `Text`), `edit::create_palette` (feature `manifest`, atomic write and register), `palette/parse`.
- Acceptance: round trip and limits tests; `create_palette` undo removes the registration and the file; `PaletteFile` is reflected and its schema is pinned; `asset_list` shows the new kinds' files as `Text`.
- Blocked by: #158, AS3.

Facade glue (`area:facade`; each `Edits: none`, `Hotspots: crates/exitium/`, so one at a time. The facade depends on `exitium_render` and `exitium_assets`, so the orchestrator's conflict check holds each of these until the render and assets issues it reads have finished; the `Blocked by` lines below say the same in writing):

**FG1. `feat(exitium): Aseprite, indexed image and palette glue`** (about 420 lines with tests)
```
## Footprint
- Edits: none
- Governs: none
- Hotspots: crates/exitium/
- New crate edges: none
```
- Scope: the glue systems of "Reload rules" for `Aseprite`, indexed images and `.palette` files: the `wanted` sets, `request`, `take_loaded_guid`, the conversion to render's `SheetData`, `PaletteData` and `TextureAttachment` (a `Linear` atlas for `role = Normal`), `asset_failed` events with `reload`. Matches on `Payload` use a `_` arm.
- Acceptance: a headless facade test imports a built `.aseprite`, plays a tag and compares a golden; the reload tests of the plan end to end (a changed file shows new frames atomically, a corrupt file keeps the old sheet); indexed PNG with its embedded palette renders with no `Sprite.palette` (golden `palette_embedded`).
- Blocked by: #158, R18, AS4, AM-SP4.

**FG2. `feat(exitium): WGSL material glue`** (about 300 lines with tests)
```
## Footprint
- Edits: none
- Governs: none
- Hotspots: crates/exitium/
- New crate edges: none
```
- Scope: the shader glue (`.wgsl` among the `Text` payloads by extension, `take_loaded_guid`, `MaterialStore::insert`, `AssetFailed { reload: true }` with the naga message), `Sprite.material` resolution.
- Acceptance: a headless facade test loads a shader, hot reloads it (golden changes), then a bad reload (golden unchanged, the error in `MaterialStatus`); a `.ui` payload is not taken.
- Blocked by: #158, R18, AS4, FG1.

**FG3. `feat(exitium): LightingPlugin, the follow ordering and the re-exports`** (about 300 lines with tests)
```
## Footprint
- Edits: none
- Governs: none
- Hotspots: crates/exitium/
- New crate edges: none
```
- Scope: `exitium::LightingPlugin`, `camera_follow` ordered after physics' interpolation write, the re-exports of the new render and assets types (`exitium::render::{CameraMode, PixelArt, ...}`), `DefaultPlugins` unchanged (lighting is opt in), the facade parity test's list of new reflected types.
- Acceptance: the facade parity test passes with the new surface; a facade test builds a lit, pixel-art, isometric scene through generic component commands and screenshots it; `cargo xtask ci all` passes.
- Blocked by: #158, R18, FG2.

After this spec merges, the architect lifts `needs-spec` from the dependent issues (the Stage 4 render and assets lane issues once filed, and #158's dependency list), files the amendments listed under "Recorded for other specs" (AM-SP4 first, because AS2 and AS3 wait for it), and files the issues above.
