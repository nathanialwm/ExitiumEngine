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
| D1 | The camera applies a **projection to an item's translation only**, never to its linear part. `Isometric` and `TopDown` cameras project the ground position (plus a height offset); sprite art is never sheared. | Iso art is drawn already projected. Physics, tilemaps and game logic keep ground-plane coordinates, so a rapier circle stays a circle. |
| D2 | `CameraMode { Sidescroller, TopDown, Isometric }` picks `(projection, DepthMode)`. `Sidescroller` is v1's behaviour (`DepthMode::Z`, no projection) and the default. | Old scenes and every v1 test are unchanged. The mode name is the contract the editor, MCP and samples use. |
| D3 | Depth formulas live in `DepthMode::{Z, YSort, Iso}` and produce an `f32` that goes into the unchanged H1 key (layer 16 \| depth 32 \| hint 16). Height is a `Sprite.height` in levels. | H1 promised "no new key bits". `layer` stays the coarse plane, so a sidescroller's parallax planes and an iso game's ground and prop layers keep working. |
| D4 | Virtual resolution is a pooled **`Nearest` render texture** of `resolution + 2` pixels per side, drawn by an ordinary `Pass::Camera` and shown by a new `Pass::Fullscreen` blit. `plan_passes` emits the pair. | H4 settled the target and the pass slot. The pair needs no new frame-plan rule: `plan_frame` is already generic over a pass's target. |
| D5 | **Sub-pixel camera:** the scene is rendered with its view translation snapped to a whole virtual pixel; the leftover (at most half a virtual pixel) is applied at the blit as a whole-physical-pixel shift. The one-pixel margin of the target supplies the edge texels. | The standard way to scroll pixel art smoothly while every virtual pixel stays one solid colour. |
| D6 | **Indexed colour** keeps indices in a `ColorSpace::Linear`, `Nearest` texture (`R` = index, `A` = 255 or 0). A **built-in palette material** (an ordinary H5 material) reads the colour with `textureLoad` from a 256 x rows palette texture; the row comes from the instance `user` word. | Exact indices need no sampling. It reuses H5 (group 3, the `user` word), so palette swap is one material, one batch key and no new vertex data. |
| D7 | **Lighting is tiled forward in the sprite fragment shader.** The CPU culls lights per pass, ranks and caps them, and bins them into 64-pixel tiles; the shader loops over the tile's lights. There is no `Pass::Lights`, no G-buffer and no HDR target. | Cost scales with the lights that cover a pixel, not with all lights. Alpha-blended sprites light correctly. Text, debug lines and the UI stay unlit with no extra attachments. glyphon cannot write a second attachment, which rules out a G-buffer. |
| D8 | **`aseprite-loader` 0.4.2** parses Aseprite files. `asefile` is rejected. | Last release Feb 2026 against Mar 2024; no `image` dependency; MIT OR Apache-2.0; compiles for `wasm32` (checked, "Dependencies and wiring"). |
| D9 | A decoded Aseprite file is one `Payload::Aseprite` (grid atlas, frames, tags, slices, optional palette). The glue inserts the atlas **together with its metadata** through the texture upload queue, so the metadata and the pixels change in the same step. | Rule 1 of the reload rules: no system sees half of a swap. A sheet whose atlas upload is deferred by the per-frame cap must not show new frame rectangles on the old image. |
| D10 | User shaders are **`.wgsl` files of kind `Text`** (SP4 said so), taken by the shader glue with `take_loaded_guid`. A user module may hold only functions, structs and constants, and no loops. The engine appends its template and validates with naga before any GPU call. | `Text` is shared with `.ui` and `.txt`, which is exactly the case `take_loaded_guid` exists for. The sandbox rules make an author-supplied shader unable to hang the GPU or read engine memory. |
| D11 | Palettes are **`.palette` text assets** (kind `Text`, the text format of `exitium_serial`), or the embedded palette of an indexed image. | An agent can write and diff a palette. Embedded palettes make indexed art render correctly with no setup. |
| D12 | No new crate edge, no new crates.io crate except `aseprite-loader` (assets) and a direct `naga` entry (render), and **no new command registered by render or assets**. Everything reachable by an agent is a reflected component or resource, a plain service, or an asset tool. | CLAUDE.md rules 1 and 2. The generic ECS tools already cover every field. |
| D13 | Reference GPU: **an integrated Intel UHD 630 class GPU at 1920 x 1080, DX12**, with budgets stated as *added* GPU time against the same scene unlit. | Min-spec is "integrated GPU" (render-v1.md). It settles roadmap open question 2. Added time is portable between machines far better than frames per second. |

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
  material.rs    Material, MaterialDesc, the template, naga validation and the sandbox rules, the pipeline cache,
                 the built-in palette material; material.wgsl is the engine template
  sprite.wgsl    the lit path and the palette path are compiled variants (constants prefixed to the source)
  plugin/        passes.rs (modes, virtual target pairs), follow.rs (CameraFollow, Parallax), lights.rs (LightingPlugin),
                 sheets.rs (SheetStore, SpriteAnimator), palettes.rs (PaletteStore), materials.rs (MaterialStore);
                 the stores' `flush` stays in stores.rs (attachments)
  examples/render_2d_budget.rs   the GPU budget and golden-regeneration example (no ECS)
  benches/       depth.rs, light.rs, pixel.rs (each with its [[bench]] entry, added by the issue that fills it)

crates/exitium_assets/src/
  aseprite.rs    decode_aseprite, DecodedAseprite, the grid packer, tags, slices
  palette.rs     PaletteFile (reflected, feature `manifest`), DecodedPalette, parse and write of `.palette`
  image.rs       indexed PNG decode (ImageRole::Indexed)
  path.rs        AssetKind::Aseprite and the extension rows (aseprite, ase, palette, wgsl)
  edit.rs        create_palette (feature `manifest`)
```

The assets crate's issues declare `aseprite` and `palette` in `lib.rs` themselves (inside their footprint); intake 3 only adds the dependency line.

### How SP12 uses the five hooks

| Hook | Used how |
|---|---|
| **H1 depth key** | The key is unchanged. `DepthMode` gains `YSort { level_depth }` and `Iso { level_depth }`, and `depth_mode` is now computed from the item's ground point and height, not only from `depth` ("Camera modes and depth sorting"). No new key bits. |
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
    TopDown { level_height: f32 },                     // default 16.0 world units on screen per height level
    Isometric { tile: Vec2, level_height: f32 },       // default tile (64.0, 32.0), level_height 16.0
}
```

Game logic keeps **ground-plane coordinates** (x, y). An item has a ground point `g = translation + sort_offset` and a `height` in levels. Rendering never reads a z from `GlobalTransform2d` (v1 rule); height is `Sprite.height`.

**Step 1 of `BatchPlan::build`** (where the camera is composed with the item, v1) becomes, for an item with linear part `L`, translation `t`, height `h` and parallax factor `f`:

```
t1 = t + (1 - f) * camera.center              // skipped when f == (1, 1); this is the sidescroller's parallax
p  = project(t1, h)                           // Sidescroller: t1
                                              // TopDown:      t1 + (0, h * level_height)
                                              // Isometric:    S(t1) + (0, h * level_height)
instance affine = view_from_world * (L, p)    // L is never touched by the projection
S(g) = ((g.x - g.y) * tile.x / 2, -(g.x + g.y) * tile.y / 2)     // +x goes right and down, +y goes left and down
S^-1(X, Y) = (X / tile.x - Y / tile.y, -Y / tile.y - X / tile.x)
```

`CameraView::screen_to_world` returns the ground point at height 0 (`S^-1` through `screen_from_target` and the view); `world_to_screen` goes the other way at height 0, and `world_to_screen_at(p, height)` adds the offset. `visible_rect()` is the axis-aligned bound of the four screen corners mapped through `S^-1` (for `Isometric`) or the v1 rectangle. The cull box of v1's step 1 is taken **after** the projection, in physical pixels, so culling needs no change.

**Depth (step 2).** `DepthMode` is derived from the mode and applied to the item's ground point, using `g1 = t1 + sort_offset`:

| DepthMode | Depth (`d` is the item's own `depth`) | Why |
|---|---|---|
| `Z` | `d` | v1. Sidescroller. |
| `YSort { level_depth }` | `-g1.y + h * level_depth + d`, `level_depth = level_height` | A lower ground y is nearer the viewer and draws later. A raised object wins ties and near ties. |
| `Iso { level_depth }` | `(g1.x + g1.y) + min(h, 63) * (1 / 64) + d` | Nearer cells have a larger `x + y`. The height term is below one cell step for up to 63 levels, so a high block never jumps in front of the next cell. |

`sort_offset` (default zero) moves the sort point for objects wider than a cell, for example a wall spanning two cells sorts by its front corner. `layer` still wins over depth, so ground tiles on layer 0 and props on layer 1 never trade places. The final `d` is added so an author's `z` is still a bias. Text sorts by its own `depth` and ignores the mode. Depth stays an `f32` image, exact to below a texel over a 100,000-unit world (H1).

**Sidescroller helpers.** `CameraFollow` and `Parallax` (below, "Stage 2: the plugin additions") complete the mode. The renderer needs `SpriteDraw.parallax` only.

**Height levels.** `Sprite.height` is in levels (fractional allowed, default 0). It offsets the sprite on screen by `height * level_height` in the `TopDown` and `Isometric` modes and feeds the depth formulas above. In `Sidescroller` it is ignored.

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
- `Normal`: a normal map. The glue creates the texture with `ColorSpace::Linear` and `edge_bleed` is ignored.
- `Indexed`: valid only for an indexed PNG (colour type 3, bit depth 1, 2, 4 or 8). The decoder keeps the indices: RGBA8 with `R = index`, `G = B = 0`, `A = 0` where the index has a `tRNS` alpha of 0 and `A = 255` elsewhere; 1, 2 and 4 bit samples are unpacked by the decoder itself. It also returns the file's `PLTE` and `tRNS` as a `DecodedPalette` (one row, colours as sRGB bytes). The glue forces `Nearest`, no mips, `ColorSpace::Linear`. A non-indexed PNG with `Indexed` is `AssetError::Decode` with the hint "this PNG is not indexed; use role Color".
- **Aseprite files choose by themselves.** An Aseprite file in indexed colour mode yields indices and its palette; an RGB or greyscale file yields a colour atlas. `ImageSettings.role` is ignored for the `Aseprite` kind, whose `image` settings default to `Nearest`, no mips, no bleed.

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

**Render side.** `PaletteData { rows: Vec<Vec<[u8; 4]>> }` becomes a **256 x rows `Rgba8UnormSrgb` `Nearest` texture** (the palette texture), so a palette colour is decoded to linear exactly like any sprite colour. `Renderer::palette_material(lookup: Handle<Texture>) -> Result<Handle<Material>, RenderError>` builds the built-in palette material from it. Its shader (a compiled variant of the template, constants prefixed to the source) does:

```
idx   = u32(round(texel.r * 255.0))           // texel: the raw sample of the index texture (Linear, Nearest)
c     = textureLoad(palette, vec2<u32>(idx, row), 0)      // row = the instance `user` word, clamped on the CPU
out   = vec4(c.rgb * tint.rgb, c.a * texel.a * tint.a)   // the tint multiplies the palette colour, not the index
```

A sprite shows an indexed image through its palette like this:

- `Sprite.palette: Option<Guid>` names a `.palette` asset; `Sprite.palette_row: u8` picks the row (clamped to the last row and counted in `RenderStats::bad_palette_rows`).
- With `palette: None` on an indexed image, the sprite uses the image's **embedded palette**, row 0 (`palette_row` still applies). So indexed art always renders correctly with no setup.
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

**The user contract.** A user module defines one function. The engine template (`material.wgsl`, appended after the user source so user line numbers are unchanged in error messages) defines `MaterialIn`, the pass uniform and the entry points:

```wgsl
// engine template (visible to the user module, declared by the engine):
struct MaterialIn { texel: vec4<f32>, tint: vec4<f32>, uv: vec2<f32>, user: u32, frag_px: vec2<f32>, time: f32 }
// the user module must define:
fn material_color(m: MaterialIn) -> vec4<f32>      // final straight-alpha linear colour, including the tint
// the default material is `return m.texel * m.tint;`
```

**Sandbox rules** (checked on the parsed naga module of the user source alone, before the template is appended, and the whole module is validated again with `Capabilities::empty()` so it uses only what WebGPU's core allows):

1. Only `fn`, `struct`, `const` and `alias` at module scope. No `var`, no `@group` or `@binding`, no `override`, no entry point (`@vertex`, `@fragment`, `@compute`). The shader has no way to read a buffer or a texture.
2. No loop statement of any kind (`loop`, `for`, `while` all lower to naga `Statement::Loop`). A user shader cannot fail to terminate.
3. `material_color` exists with exactly the signature above. Names starting with `engine_` and the names of the template are reserved.
4. The source is at most 64 KiB.

A violation is `RenderError::Shader(String)` with the line, column and a one-sentence fix. The check lives in `material.rs` and is the only gate: an asset reaches the GPU only after it passes. The messages come from naga's own diagnostics, which an agent can act on.

**Pipelines.** The cache key is `(shader hash, lit, target format)`; materials with the same source share one pipeline and each owns only its bind group 3. A pipeline is created when the first run needs it. Compilation can cost tens of milliseconds on some drivers, so `MaterialStore` compiles **at most `RenderSettings.max_material_compiles_per_frame` (default 1) per frame**; until a new material is compiled its sprites draw with the default material and `RenderStats::materials_pending` counts them, and a **replaced** material keeps drawing with its old pipeline until the new one is ready.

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
    pub radius: f32,                                  // world units; ignored by Directional; default 96.0
    pub falloff: f32,                                 // exponent of the window, default 1.0
    pub height: f32,                                  // world units above the sprite plane; default 24.0
    pub mask: u32,                                    // matched against Camera::layers, default 1
}
#[non_exhaustive] pub enum LightKind { Point, Spot { inner: f32, outer: f32 }, Directional }
impl DrawList { pub fn light(&mut self, l: LightDraw); }          // `DrawList` gains `lights: Vec<LightDraw>`; `clear` keeps capacity
```

A camera is **lit** when `Camera::ambient` is `Some(color)` (and `RenderSettings.lighting` is true). `SpriteDraw.lit` (default true) lets one sprite opt out (an emissive sprite, a light halo). `SpriteDraw.normal` is an optional normal map of the **same size and `rect`** as the colour texture. A lit sprite without a normal map is lit as a flat surface facing the viewer, `N = (0, 0, 1)`.

**The CPU plan** (`light.rs`, pure, no wgpu, `LightPlan::build(&[LightDraw], &CameraView, &mut LightPlan)` into reused buffers):

1. **Filter** by `mask & view.layers` and drop non-finite values (counted). Only the first `Directional` light is kept (counted when more).
2. **Transform to target pixels** exactly as sprites are: the position through parallax-free projection at height 0 and `view_from_world`; `radius_px = radius * scale` and `height_px = height * scale` where `scale` is the length of the view's x axis; the direction through the linear part, normalized. So lights work under every camera mode and under a virtual-resolution target, whose pixels are the lit pixels.
3. **Cull** a point or spot light whose circle misses the pass viewport.
4. **Rank** by `intensity * radius_px^2`, keep at most `MAX_LIGHTS_PER_PASS = 64` (`select_nth_unstable_by`, then a deterministic sort by `(rank desc, index asc)`); the rest are counted in `lights_dropped`.
5. **Bin** the kept lights, strongest first, into tiles of `LIGHT_TILE_PX = 64` target pixels, up to `MAX_LIGHTS_PER_TILE = 16` per tile (overflow counted in `light_tile_overflow`).

The output is `Vec<LightGpu>` (64 bytes each: position, direction, colour times intensity, `radius_px`, `falloff`, `height_px`, the kind, the cosines of the cone angles) and a `Vec<u32>` tile table of `1 + 16` words per tile (a count, then indices). At 1080p that is 30 x 17 tiles, 34 KB.

**The GPU side.** Both go into one per-frame buffer pair with a contiguous, 256-byte-aligned range per pass **keyed by `slot`** (H3), bound at group 0 binding 1 (lights) and 2 (tiles) as read-only storage with a dynamic offset; an unlit pass binds a 16-byte dummy. The pass uniform (the 256-byte slot of v1) gains `ambient`, `light_count`, `tiles_x`, the index of the directional light and `time`. Read-only storage in the fragment stage is part of WebGPU's core. The **lit variant** of `sprite.wgsl` (constants prefixed to the source) does, per fragment:

```
albedo = sample(color) * tint                                 // palette or material result when the run has one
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

**Parser (D8).** `aseprite-loader` 0.4.2 (`AsepriteFile::load(&[u8])`, `render_frame` with `LayerSelection::Visible`, `tags()`, `frames()`, `slices()`, and the public `file.palette`, `file.header` and `images` for indexed cels). `asefile` is rejected because its last release is March 2024, it takes `image` 0.24 as a normal dependency (a second image stack next to `png`, which assets chose on purpose) and its API hands out `image::RgbaImage`. Both parsers are pure Rust.

**The pipeline, end to end:**

1. **Import.** `asset_import` of a `.aseprite` or `.ase` file registers an `AssetKind::Aseprite` asset (by extension, `#[non_exhaustive]`), with `ImageSettings { Nearest, no mips, no bleed, role Color }` stored in the manifest.
2. **Decode** (a worker thread on native; the budgeted main-thread decode on the web). `decode_aseprite(bytes, &AssetLimits) -> Result<DecodedAseprite, AssetError>` is a pure function: parse, render every frame with the file's visible layers, and pack a **grid atlas** (`cols = ceil(sqrt(n))`, one cell per frame of the canvas size, row-major, no gutter). The atlas is at most 2048 x 2048; a file over it is `AssetError::TooLarge` with the hint "split the animation into several files or shrink the canvas".
3. **Deliver.** `Payload::Aseprite(Box<DecodedAseprite>)`, a `Loaded` item like any other (`generation 1` first, `>= 2` a reload).
4. **Glue** (facade, `First`, after `ASSETS`): takes the payload with `take_loaded_guid` ("Reload rules"), converts it to render's plain types and calls `TextureStore::insert_with(guid, atlas, desc, attachment)`. The **atlas texture is keyed by the Aseprite asset's own `Guid`**, so `Sprite.image = Some(sheet_guid)` is how a sprite names its sheet.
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

**Indexed files.** `render_frame` converts indices to RGBA, which would lose them, so an indexed file takes a second path: for each frame, the visible layers' cels are composited **in index space** (the cel with the higher layer wins where its index is not the header's `transparent_index`; blend modes and opacity do not apply to indexed sprites in Aseprite either), reading raw cels from `AsepriteFile::images` through the public `decompress`. The output texel is `R = index`, `A = 255` (or `0` for the transparent index), and `palette` is the file's palette as one row. A tilemap layer or a linked cel is skipped with a warning counted in `AssetStats`.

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

- `Sprite` gains `normal: Option<Guid>`, `lit: bool` (true), `palette: Option<Guid>`, `palette_row: u8`, `material: Option<Guid>`, `user: u32`, `height: f32`, `sort_offset: Vec2`, `parallax: Vec2` (`ONE`). `extract_draws` resolves each `Guid` through the stores and maps them one-to-one to the `SpriteDraw` fields; a name the stores do not know draws as if unset and counts `missing_textures`, `missing_palettes` or `missing_materials`.
- `Camera2d` gains `mode: CameraMode`, `pixel: Option<PixelArt>`, `ambient: Option<Color>`. `SceneView` gains `mode: CameraMode` and `lit: bool` (default true: the scene view takes the main camera's ambient, and none when there is no camera), but never `pixel`: a human edits at any zoom, not at the game's virtual resolution.
- `Light2d` (below), `CameraFollow`, `Parallax`, `SpriteAnimator`, `AnimationState`.
- `RenderSettings` gains `lighting: bool` (default true) and `max_material_compiles_per_frame: u32` (default 1).
- `RenderStats` gains the counters named in this spec (`lights_submitted`, `lights_drawn`, `lights_dropped`, `light_tile_overflow`, `bad_normal_maps`, `bad_palette_rows`, `missing_palettes`, `missing_materials`, `missing_sheets`, `materials_pending`, `fullscreen_passes`), per-frame counters by the lifetime rule of render-v1.md. `palette_count`, `sheet_count` and `material_count` are gauges. Compile and decode failures count in the existing cumulative `errors`.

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
#[derive(Component, Reflect, Clone)]
pub struct Parallax { pub factor: Vec2 }     // (1, 1) moves with the world, (0, 0) is fixed on screen; written to SpriteDraw.parallax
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
| `exitium_render` | components | `Sprite` (new fields), `Camera2d` (new fields), `Light2d`, `SpriteAnimator`, `AnimationState` (`derived`), `CameraFollow`, `Parallax` |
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
| Switch a camera to top-down, sidescroller or isometric, set tile size and level height | `ecs_set_component_field` on `Camera2d.mode` | generic, undoable |
| Turn a camera into a pixel-art camera (virtual resolution, scaling, steps, bars) | set `Camera2d.pixel` (`None` turns it off) | generic, undoable |
| Add lights, set ambient, toggle lighting | spawn an entity with `Light2d`; set `Camera2d.ambient`; set `RenderSettings.lighting` | generic, undoable |
| Give a sprite a normal map, a palette, a palette row, a material, a height, a parallax | set the `Sprite` fields (the pickers list `asset_list` for the kind) | generic, undoable |
| Import an Aseprite file, a palette or a shader | `asset_import` (the kind comes from the extension) | existing command, undo removes the registration |
| Mark an image as indexed or as a normal map | `asset_set_settings` with `ImageSettings.role` | existing command, undo restores |
| **Create a palette from colours** | **`asset_create_palette { path, rows: [{ name, colors: ["#rrggbb", ...] }] }`**, the function `exitium_assets::edit::create_palette` | a command, undo removes the registration and deletes the file it wrote (like `asset_import`). Named here for SP8 to build |
| Inspect a sheet (frames, tags, slices, indexed or not, palette size) | `ecs_get_resource` on `SheetStatus` | read |
| See why a shader or palette did not apply | `ecs_get_resource` on `MaterialStatus` and `PaletteStatus` (the last error per `Guid`, its generation) | read |
| Play an animation, change tag or speed | set `SpriteAnimator` fields (`tag`, `playing`, `speed`) | generic, undoable (the edit is the author's intent; the runtime state is `AnimationState`, never saved) |
| Take a screenshot of any of the above | `Screenshots::request` (v1). A pixel-art camera is captured with the same blit, so the PNG matches the window | read |

**Editor.** The viewport (the `SceneView` pass) uses the scene's mode, so an isometric project is edited in its projection, and with `SceneView.lit` shows the main camera's lighting. Gizmos (a light's radius circle and cone, a camera's visible rectangle, a follow deadzone) are `DebugDraw` items the editor lane adds; none needs an edge to a new crate. The Aseprite preview panel reads `SheetStore` and plays its own `AnimationState` in the editor lane. Both tools use `Light2d` and `SpriteAnimator` through the generic component commands, so each editor action has the same MCP form.

**Recorded for other specs** (this PR may edit none of them; the architect files the amendments after merge):

| Spec | What it must adopt |
|---|---|
| `editor-mcp-mvp.md` (SP8, #149) | The tool `asset_create_palette` and its row above; `ImageRole` in `asset_set_settings`; the asset kinds `aseprite` (and the `.palette` and `.wgsl` extension filters) in the picker; `SheetStatus`, `PaletteStatus` and `MaterialStatus` as readable resources; the parity test's list of new reflected types. |
| `assets-scene-export.md` (SP4) | Its "Shaders" row of "Hot reload" is answered here (`.wgsl` is `Text`, taken with `take_loaded_guid`); `AssetKind` gains `Aseprite`; `ImageSettings` gains `role`; the manifest's rule "`image` is `Some` only for `Image`" becomes "for `Image` and `Aseprite`". |
| `render-v1.md` (SP5) | Open questions 6 and 13 are answered here (the `YSort` and `Iso` formulas, `IntegerScale` with a non-integer window, the lighting algorithm). H3's example `Pass::Lights` is not built (D7). |
| tilemap (SP11, #147) | **Isometric tiles are placed on the ground plane** (cell `(i, j)` at `(i, j)` in cells, `tile` supplying the cell size on screen), with the tile's level as `SpriteDraw.height`, and the camera projects. Top-down tiles sit on layer 0 with no depth sort; props sort by y. The tilemap's lit tiles use `SpriteDraw.normal`. If SP11 already pre-projects tile positions, set `Isometric` with an identity projection in a follow-up; this is open question 2. |

## Dependencies and wiring

### crates.io dependencies

Versions checked on 2026-11-29. Both entries go in at **intake 3 (#158)**, which the roadmap already reserves for "an Aseprite parser" (Stage 4 uses nothing in Stage 1 to 3). No other crate is added.

| Crate | Where | Version | Licence | wasm32 | Why not std |
|---|---|---|---|---|---|
| `aseprite-loader` | `exitium_assets`, normal | **0.4.2** (2026-02-19), MSRV 1.70. Default features. Pulls `nom` 8, `flate2` 1 (pure-Rust `miniz_oxide` backend), `itertools` 0.14, `strum` 0.27, `thiserror` 2, `bitflags` 2: 19 packages in the wasm tree, all permissive (MIT, Apache-2.0, `OR` combinations, Zlib, 0BSD). | MIT OR Apache-2.0 | Yes. `cargo check --target wasm32-unknown-unknown` of a crate that calls `AsepriteFile::load`, `render_frame`, `tags`, `frames` and `slices` passes, and so does the native check (scratch crate outside the repo). | The `.aseprite` format is a compressed chunk container with layers, blend modes and indexed colour; a parser is about 1,500 lines of tested code. std has no zlib. |
| `naga` | `exitium_render`, normal, `default-features = false`, features `wgsl-in` | **30.0.2** (2026-11-12), the version `wgpu` 30.0.2 requires (`^30.0.0`) | MIT OR Apache-2.0 | Yes. A scratch cdylib that parses and validates a WGSL string builds for `wasm32-unknown-unknown`: **965 KB raw, 317 KB gzipped** (`opt-level = "s"`, `lto`). 30 packages, all permissive (Apache-2.0 for `codespan-reporting`, Zlib for `foldhash`, MIT for `libm`). On native it is already in the lock through `wgpu-core`. | H5 chose "validate with naga". The browser can also validate (`createShaderModule` and its error scope), but only **asynchronously**, which would make `create_material` and `replace_material` async on the web and break the all-or-nothing rule at one swap point. A synchronous parse also yields the module the sandbox rules inspect. `wgpu` re-exports naga only behind `naga-ir`, which pulls more. |

**Cost and fallback.** naga adds about 317 KB gzipped to the web build (about 3% of the 10 MB budget; the roadmap's sizes assume wgpu and glyphon only). The intake PR measures the real figure on the facade's wasm build and records it. If it exceeds 400 KB gzipped, the follow-up is an ADR to validate shaders with the browser on the web (open question 9). Nothing else changes.

`cargo deny`: no new licence expression, no `deny.toml` entry. `multiple-versions` already warns for `syn` and others; the intake runs `cargo deny check` and reports it.

### Crate edges and manifest wiring

None of this is a new edge.

| Edge or entry | Added by | Reason |
|---|---|---|
| `exitium_render -> exitium_assets` and the reverse | **none** (C1) | The glue is in the facade: Aseprite, palette and shader payloads reach render's stores there. |
| `exitium_render -> exitium_command` | **none** | Render registers no command (D12). |
| `[workspace.dependencies] aseprite-loader`, `naga` (with the comment: licence, wasm, why not std) | intake 3 | One manifest edit up front. |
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

- *Modes.* The projection and its inverse (round trip for `Isometric`, `TopDown`, `Sidescroller` at scale factors 1.0 and 1.5); `world_to_screen_at` heights; `visible_rect` under a rotated iso camera; the cull box after projection; parallax at factors `(1, 1)`, `(0.5, 1)`, `(0, 0)`; `DepthMode` formulas against hand values (a high block next to a low block on the next cell, a wall with `sort_offset`, equal depth ties, negative `-0.0`); the key stays `layer | depth | hint` (v1's key tests unchanged).
- *Pixel art.* `present_transform` for `IntegerScale` (exact, odd window, window smaller than the image falls back to `Fit`), `Fit` and `Stretch`; the 1.5x display case (`k` counts physical pixels); `resolve` with `pixel` (translation snapped, `subpixel` in `[-0.5, 0.5]`, odd resolution); `screen_to_world` through `screen_from_target` round trip with bars and shift (property test); rotation steps (`n = 4` equals quarter turns exactly, `n = 16`, a sheared affine untouched); exact quarter turns from `0 / 1 / -1`.
- *Lighting.* `LightPlan` filter, transform, cull, rank order, the 64 cap, the tile bin and the 16 per tile overflow with counts, determinism under shuffled input, one directional light only, non-finite values; `LightGpu` size and offsets (64 bytes); `light_term` against hand values for point, spot and directional with flat and tilted normals.
- *Materials.* The sandbox: a module with a `var`, an entry point, a `loop`, a `for`, a missing or wrong `material_color`, an `engine_` name, an oversized source, each rejected with a message naming the line; a legal shader accepted; `replace_material` with a bad shader keeps the old pipeline (`compile_count` spy) and the same handle; first load and replace call the same `compile_material` (the spy).
- *Assets.* `decode_aseprite` over files built in the test (a 150-line writer: header, layer, cel, tags, palette and slice chunks, uncompressed and zlib cels; no binary fixture is committed, and one real file from the parser's own test set may be added with its licence for a compatibility test): frame order and durations, tags with each direction and repeat, slices with pivot and nine-patch, hidden layers excluded, the grid packer (1, 5 and 64 frames, the 2048 limit), an indexed file keeps indices, the transparent index, layer order in index space, a tilemap layer is skipped and counted, corrupt and truncated input never panics (a short fuzz loop over the first 64 bytes). Indexed PNG at 1, 2, 4 and 8 bits with `tRNS`, and a non-indexed PNG with `Indexed` is an error. `parse_palette` and `write_palette` round trip, limits and bad colours name the row. `ImageSettings` text loads without `role`.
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

Also headless: the **swap-atomicity test** (a sheet reload while `max_upload_mpx_per_frame` is small, so the upload takes several frames: every frame between must equal either the old golden or the new one, never new rectangles on the old atlas); the screenshot of a pixel-art camera equals the window frame (the same blit); the frame plan truth table of v1 re-run with `Pass::Fullscreen` in the input; `draw_cameras_to_surface = false` drops the blit and keeps the screenshot; lit and unlit passes with different slots keep their light ranges when the flag toggles.

**Windows and Chrome.** From R3 on, every render PR that changes the GPU path states in its description that `examples/render_2d_budget.rs` ran in Chrome (storage buffers read in the fragment stage, the blit, a material) with no uncaptured wgpu error, as v1's rule says.

**Benchmarks** under the 5% gate: the tables above.

## Open questions

1. **Reference GPU.** D13 proposes an integrated Intel UHD 630 class GPU at 1080p on DX12, with budgets as added time. The owner may not have that GPU: the first measuring PR records the machine used and its unlit baseline, and the owner confirms or names another. Budgets stay relative to the same machine's unlit run.
2. **Isometric conventions with the tilemap (SP11, #147).** This spec assumes iso tiles are placed in ground-plane cells and the camera projects. If #147 pre-projects tile positions, `Isometric` needs a `project: false` setting (the depth formula would then use the screen y); the change is one field and one branch. Decide when both specs have merged.
3. **Normal-map convention.** Green is up (OpenGL style). Many tools export green down (DirectX style). A `ImageRole::Normal` flip option is additive.
4. **Light shape under an isometric camera.** A circle on the screen is simple and matches a top-down feel. A ground-plane circle (an ellipse on the screen, `tile.x : tile.y`) matches the world better. Additive: a flag on `Light2d`.
5. **Shadows and occluders.** Out of the MVP. The tile table and the per-light loop leave room for a shadow-map or ray-march term per light.
6. **Aseprite extras.** Tilemap layers, linked cels, trimmed frames (saves atlas memory), a gutter for `Linear` filtering, and deduplicating identical cels. None is needed for `Nearest` pixel art.
7. **Redrawn rotation (RotSprite).** A pixel-art-aware rotation of the source texture would look better than nearest sampling at arbitrary angles. It is an importer or material feature, additive.
8. **Wasted virtual pass.** With `draw_cameras_to_surface == false` the virtual camera pass still renders into its texture. A `feeds_surface` flag on `CameraPass` that `plan_frame` drops with the blit removes it. Recorded, not done ("not optimized"); only the editor pays.
9. **naga on the web.** 317 KB gzipped is acceptable (D13's cost note). If the size budget tightens, validate with the browser (async) on the web and keep naga native-only, which makes shader creation asynchronous there.
10. **`SpriteDraw` size.** The seven new fields grow it by about 48 bytes. R1 measures `batch/build` and `extract/sprites` before and after; if either moves over 5%, the fallback is a parallel `Vec<SpriteExtra>` written only for sprites that use an extra.
11. **Palette cycling.** Animated palettes work by editing `palette_row` or palette colours from a game system. A built-in `PaletteCycle` component is additive.
12. **User material inputs.** A `.material` file that declares uniforms and textures, so a shader can take parameters and sample, is additive on `MaterialDesc`. It needs a deliberate widening of the sandbox rules (bounded loops, texture binding limits).
13. **Directional light elevation.** Fixed at 45 degrees; a field on `Light2d` (reusing `height` for directional lights) is additive.
14. **`CameraFollow` lookahead.** Not in the MVP (it needs a velocity source). Additive.
15. **Lit `Space::Screen` items.** Screen-space sprites (the UI) are drawn by cameras without ambient. If a lit camera also draws screen-space items they are lit by tile as world items; games put UI on its own camera.

## Implementation issues

The architect files these with the `file-issue` skill in the MVP milestone after this spec merges, each with the literal `## Footprint` block shown, acceptance criteria, an `area:*` label and `Blocked by` lines. Every issue is about 600 changed lines or fewer. **Every issue is `Blocked by` intake 3 (#158)** (C6: Stage 4 lanes); `Blocked by` among the lane's own issues are named by slice here and rewritten to `#N` when filed. `exitium_render` and `exitium_assets` are separate crates with no edge, so the two lanes run side by side; within the render lane only one issue is in flight (R1). The facade issues hold `crates/exitium/` and run one at a time.

Render lane (`area:render`, in this order):

**R1. `feat(render): camera modes, projection, height and depth modes`** (about 550 lines)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `camera.rs` (`CameraMode`, `CameraView.mode`, the projection and inverse, `world_to_screen_at`, `visible_rect`), `batch.rs` (`SpriteDraw.height`, `sort_offset`, `parallax`; step 1 and 2; `DepthMode::{YSort, Iso}`), `benches/depth.rs` and its `[[bench]]` entry.
- Acceptance: the formulas of "Camera modes and depth sorting" with the unit tests of the test plan; `Sidescroller` is bit-identical to v1 (all v1 tests and goldens unchanged); `batch/depth_key_sort` <= 0.5 ms; `batch/build` and `extract`-side benches within 5% of v1, with the numbers before and after in the PR (open question 10, with the fallback if needed); new public types are `#[non_exhaustive]` with `Default`; an external-crate doc-test builds them.
- Blocked by: #158.

**R2. `feat(render): pixel-art camera math and the present transform`** (about 450 lines)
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

**R3. `feat(render): Pass::Fullscreen blit and integer-scale present`** (about 500 lines)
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

**R4. `feat(render): plugin: pixel-art cameras, mode fields and the virtual target pairs`** (about 550 lines)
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

**R5. `feat(render): plugin: Sprite height, sort offset and parallax, CameraFollow`** (about 450 lines)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: the three `Sprite` fields, `Parallax`, `CameraFollow` and `camera_follow` (`PostUpdate`, before `PROPAGATE`), extraction.
- Acceptance: goldens `mode_topdown_ysort`, `mode_iso_levels`, `mode_iso_projection`, `mode_side_parallax` through a headless app; the follow unit tests (deadzone, damping, bounds); the system does nothing without a target; `extract/sprites` within 5%.
- Blocked by: #158, R4.

**R6. `feat(render): materials, the sandbox and replace_material`** (about 600 lines)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `material.rs`, `material.wgsl` (the template), the pipeline cache keyed by `(shader hash, lit, format)`, bind group 3 and the instance `user` word read by the sprite shader, `SpriteDraw.material` and `user` with the run key, `RenderError::Shader`, `set_shader_time`.
- Acceptance: the sandbox rules and their messages, `replace_material` all or nothing with the compile spy, goldens `material_tint_flash`, `material_reload`, `material_bad_reload`; `material/validate` <= 2 ms; the `naga` use compiles for `wasm32`; the example ran in Chrome.
- Blocked by: #158, R5.

**R7. `feat(render): the palette material and indexed sprites`** (about 450 lines)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `Renderer::palette_material`, the palette variant of the template, `PaletteData` to the 256 x rows texture, row clamping, run keys per material.
- Acceptance: goldens `palette_row_0`, `palette_row_1`, `palette_reload` (renderer-level); a palette hot swap keeps the handle and shows next frame; the palette overhead measured by the example is within the roadmap row (5%).
- Blocked by: #158, R6.

**R8. `feat(render): light planning (CPU) and the normal-map slot`** (about 500 lines)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `light.rs` (`LightDraw`, `LightKind`, `LightPlan`, `LightGpu`, `light_term`), `DrawList::light`, `SpriteDraw.normal` and `lit` with the run key, `benches/light.rs` and its entry.
- Acceptance: every lighting unit test of the test plan; `light/plan` budgets; `LightGpu` is 64 bytes with pinned offsets; no GPU code yet beyond the run key.
- Blocked by: #158, R7.

**R9. `feat(render): the lit sprite pipeline`** (about 600 lines)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: the lit variant of `sprite.wgsl`, group 0 bindings 1 and 2 with dynamic offsets and the per-slot ranges, group 2 and the flat normal texture, `Camera::ambient`, `RenderSettings.lighting` hook (renderer side), `RenderStats` light counters.
- Acceptance: goldens `light_point_flat`, `light_point_normal`, `light_spot`, `light_directional`, `light_ambient_only`, `light_unlit_sprite`, `light_tile_overflow`, `light_virtual_target`; the GPU result matches `light_term` at the sampled pixels; a non-`Linear` normal map draws flat and counts; the example ran in Chrome.
- Blocked by: #158, R8.

**R10. `feat(render): plugin: Light2d, LightingPlugin and the new Sprite fields`** (about 450 lines)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `Light2d`, `LightingPlugin` and `extract_lights`, `Camera2d.ambient`, `Sprite.normal`, `lit`, `palette`, `palette_row`, `material`, `user` and their extraction, `RenderSettings.lighting` and `max_material_compiles_per_frame`.
- Acceptance: a headless app golden with lights and a normal-mapped sprite; `extract/lights` budget; text round trip, schema pins and inspector attributes; an old scene loads.
- Blocked by: #158, R9.

**R11. `feat(render): plugin: attachments, SheetStore, PaletteStore and MaterialStore`** (about 600 lines)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `TextureStore::insert_with` and `TextureAttachment`, the stores of "Stage 2: the plugin additions", the `wanted` bookkeeping helpers the glue uses, the compile queue and its cap, `SheetStatus`, `PaletteStatus`, `MaterialStatus`, `RenderAssetKind` additions.
- Acceptance: the swap-atomicity test; first load equals reload and a bad reload keeps the good value for each store (the test plan names them); `materials_pending` and the one-compile-per-frame cap; the stores' summaries are reflected and read-only.
- Blocked by: #158, R10.

**R12. `feat(render): plugin: SpriteAnimator and sheet playback`** (about 450 lines)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `SpriteAnimator`, `AnimationState`, `AnimationFinished`, `animate_sprites`, extraction from the sheet, the `pivot_slice` anchor.
- Acceptance: the animation unit tests of the test plan; golden `animation_frames`; `animate/tick` <= 0.3 ms; `AnimationState` is never in a saved scene; extraction leaves `Sprite` untouched.
- Blocked by: #158, R11.

**R13. `test(render): 2D breadth budget example, remaining goldens and wasm check`** (about 450 lines)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `examples/render_2d_budget.rs` (the scenes of "Performance", the frame-time delta method, the golden regeneration switch), any golden of the test plan not yet added, a Chrome run note, `crates/exitium_render/CLAUDE.md` updated for Stage 4.
- Acceptance: the example builds for `wasm32` and runs on Windows; it prints the four budget rows and the overflow case; the PR reports the numbers on the reference machine and names it (open question 1); `cargo xtask ci all` passes.
- Blocked by: #158, R12.

**R14. `feat(render): inspector and schema polish for the Stage 4 types`** (about 300 lines)
```
## Footprint
- Edits: crates/exitium_render/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `custom(widget = "asset")` and kinds on the new `Guid` fields, ranges and tooltips, `readonly` on the status resources, defaults audit, the external-crate doc-tests for every new `#[non_exhaustive]` type.
- Acceptance: the reflected-surface table of this spec is complete and tested (a test lists the types and compares with the registry); schema hashes pinned.
- Blocked by: #158, R13.

Assets lane (`area:assets`; independent of the render lane, serial within it):

**AS1. `feat(assets): Aseprite decode and grid atlas`** (about 600 lines)
```
## Footprint
- Edits: crates/exitium_assets/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `aseprite.rs`, `AssetKind::Aseprite`, `Payload::Aseprite`, the extension rows `aseprite` and `ase`, default `ImageSettings` for the kind, tags, slices, limits, the test writer for `.ase` files, `benches/aseprite.rs`.
- Acceptance: the RGBA half of the assets test group in the test plan; `aseprite/decode` <= 8 ms; the web decode path compiles and a web test decodes a built file; corrupt input never panics; the server delivers `generation 2` for a reload and keeps `Ready` on a corrupt file.
- Blocked by: #158.

**AS2. `feat(assets): indexed colour (ImageRole, indexed PNG, indexed Aseprite)`** (about 500 lines)
```
## Footprint
- Edits: crates/exitium_assets/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `ImageSettings.role` and `ImageRole` (additive manifest field), the indexed PNG path in `image.rs`, the index-space compositor in `aseprite.rs`, `DecodedPalette`, `aseprite/decode_indexed`.
- Acceptance: the indexed half of the test plan (1, 2, 4, 8 bit PNG, `tRNS`, wrong role, transparent index, layer order); a manifest without `role` loads; `asset_set_settings` can set it (no new function: `set_image_settings` takes the new field).
- Blocked by: #158, AS1.

**AS3. `feat(assets): .palette and .wgsl assets and create_palette`** (about 450 lines)
```
## Footprint
- Edits: crates/exitium_assets/
- Governs: none
- Hotspots: none
- New crate edges: none
```
- Scope: `palette.rs` (`PaletteFile`, `parse_palette`, `write_palette`), the extension rows `palette` and `wgsl` (both `Text`), `edit::create_palette` (feature `manifest`, atomic write and register), `palette/parse`.
- Acceptance: round trip and limits tests; `create_palette` undo removes the registration and the file; `PaletteFile` is reflected and its schema is pinned; `asset_list` shows the new kinds' files as `Text`.
- Blocked by: #158, AS2.

Facade glue (`area:facade`; each `Edits: none`, `Hotspots: crates/exitium/`, so one at a time; ordered after the Stage 4 glue of the roadmap's facade lane by R2 of the factory rules):

**FG1. `feat(exitium): Aseprite, indexed image and palette glue`** (about 400 lines)
```
## Footprint
- Edits: none
- Governs: none
- Hotspots: crates/exitium/
- New crate edges: none
```
- Scope: the glue systems of "Reload rules" for `Aseprite`, indexed images and `.palette` files: the `wanted` sets, `request`, `take_loaded_guid`, the conversion to render's `SheetData`, `PaletteData` and `TextureAttachment`, `asset_failed` events with `reload`.
- Acceptance: a headless facade test imports a built `.aseprite`, plays a tag and compares a golden; the reload tests of the plan end to end (a changed file shows new frames atomically, a corrupt file keeps the old sheet); indexed PNG with its embedded palette renders with no `Sprite.palette`.
- Blocked by: #158, R11, R12, AS3.

**FG2. `feat(exitium): WGSL material glue`** (about 300 lines)
```
## Footprint
- Edits: none
- Governs: none
- Hotspots: crates/exitium/
- New crate edges: none
```
- Scope: the shader glue (`.wgsl` among the `Text` payloads by extension, `take_loaded_guid`, `MaterialStore::insert`, `AssetFailed { reload: true }` with the naga message), `Sprite.material` resolution.
- Acceptance: a headless facade test loads a shader, hot reloads it (golden changes), then a bad reload (golden unchanged, the error in `MaterialStatus`); a `.ui` payload is not taken.
- Blocked by: #158, R11, AS3, FG1.

**FG3. `feat(exitium): LightingPlugin, the follow ordering and the re-exports`** (about 300 lines)
```
## Footprint
- Edits: none
- Governs: none
- Hotspots: crates/exitium/
- New crate edges: none
```
- Scope: `exitium::LightingPlugin`, `camera_follow` ordered after physics' interpolation write, the re-exports of the new render and assets types (`exitium::render::{CameraMode, PixelArt, ...}`), `DefaultPlugins` unchanged (lighting is opt in), the facade parity test's list of new reflected types.
- Acceptance: the facade parity test passes with the new surface; a facade test builds a lit, pixel-art, isometric scene through generic component commands and screenshots it; `cargo xtask ci all` passes.
- Blocked by: #158, R14, FG2.

After this spec merges, the architect lifts `needs-spec` from the dependent issues (the Stage 4 render and assets lane issues once filed, and #158's dependency list), files the amendments listed under "Recorded for other specs", and files the issues above.
