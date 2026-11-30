//! wgpu 2D renderer: sprites, camera, text, debug shapes and screenshots, with
//! WebGPU on the web.
//!
//! Spec: `docs/specs/render-v1.md` ("Module layout"), with the Stage 4 hooks of
//! `docs/specs/render-2d-breadth.md`. Intake 1 (#156) declares every module of
//! that layout here, each an empty file with a `//!` doc, so no later render
//! issue edits this file. The modules are filled by the issues the spec names.
//!
//! `wgpu` is re-exported so a game can name `wgpu::PowerPreference` and
//! `wgpu::TextureFormat` (in `RendererConfig`) without a `wgpu` dependency of
//! its own.

pub use wgpu;

pub mod batch;
pub mod camera;
pub mod capture;
pub mod config;
pub mod debug;
pub mod error;
pub mod frame;
pub mod gpu;
pub mod light;
pub mod material;
pub mod plugin;
pub mod present;
pub mod renderer;
pub mod stats;
pub mod text;
pub mod texture;
