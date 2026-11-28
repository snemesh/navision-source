// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's prims drawn with wgpu (Metal on a Mac, Vulkan, DX12): the
//! renderer of Remote Navision's client, which draws the shell the server
//! lays out on its own GPU, looking as NovaOS draws it with `nova-render`.
//!
//! * Shapes (glass plates, shadows, wallpapers) are the same pixel shaders
//!   as nova-render's, line for line in WGSL (`src/wgsl/`).
//! * Text, icons and the voice orb are rasterized on the CPU by a
//!   [`Raster`] ([`SystemRaster`]: by `nova-raster`, as NovaOS does) and
//!   kept as textures within bounds of bytes and age.
//! * The frame is drawn into a canvas kept between frames, only where it
//!   changed: what changed is found by comparing the frame's prims with
//!   the last ones ([`Renderer::render`]); a frame where nothing changed
//!   costs no GPU work.
//! * Frosted glass blurs what the canvas holds under it ([`Prim::Backdrop`]).
//! * Other programs' pixels come from the caller ([`Surfaces`]).
//!
//! No Smithay and no Wayland: it builds wherever wgpu does.

mod backdrop;
mod damage;
mod encode;
pub mod geom;
mod gpu;
mod items;
mod mask;
pub mod offscreen;
mod plate;
mod prepare;
mod renderer;
mod scene;
mod shadow;
mod stars;
mod system;
mod text;
mod text_fog;
mod textures;
mod wallpaper;

pub use nova_paint::Prim;
pub use gpu::Uncover;
pub use mask::TabMask;
pub use renderer::{Stats, Target as Renderer};
pub use scene::{Desktop, NoSurfaces, Pixels, Raster, Scene, Surface, Surfaces, TextPixels, Wall};
pub use system::SystemRaster;
