// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! GPU materials, text and icons for the NovaOS shell.
//!
//! * Shapes (glass plates, shadows, wallpaper) are pixel shaders computed from
//!   signed distance fields — no textures, crisp at any scale.
//! * Text and icons are rasterized once on the CPU and cached as textures
//!   (text as white glyphs, coloured as it is drawn), within bounds of
//!   age and bytes (`cache.rs`).
//! * Elements keep stable ids between frames, so the damage tracker redraws
//!   only what actually changed.
//! * Frosted glass inside an app's window blurs what the window drew under
//!   it ([`Backdrop`]).
//!
//! What to draw (prims, styles, icons, the orb's look) is plain data from
//! `nova-paint`, re-exported here; [`Canvas`] draws prims, for the
//! compositor's chrome and for the windows of NovaOS's apps alike.

mod ahead;
mod backdrop;
mod cache;
pub mod halo;
mod canvas;
mod clip;
mod flat;
pub mod gpu;
mod hollow;
mod icons;
mod painter;
mod occluded;
mod orb_svg;
#[cfg(test)]
mod parity;
// NovaOS's pointers live in nova-raster: the Remote Navision client draws
// the agent's with the same pictures.
use nova_raster::pointers;
mod scissor;
pub use nova_paint::{OrbChannels, OrbPhase, OrbView};
pub use orb_svg::OrbRasterizer;
pub mod shaders;
mod sharp;
mod text;
mod texture_chain;

pub use ahead::Ahead;
pub use backdrop::{Backdrop, BackdropElement, Hold, Underlay};
pub use flat::{Flat, FlatElement};
pub use canvas::{full_src, Canvas};
pub use clip::Clipped;
pub use hollow::Hollow;
pub use icons::{cursor_pixels, file_bitmap, IconRasterizer, POINTER_FORMAT};
pub use pointers::{Pointer, CURSOR_HOTSPOT, CURSOR_SIZE};
pub use scissor::Scissor;
pub use nova_paint::{ellipsize_with, BackdropStyle, Bitmap, Icon, LayerSlot, Measure, PlateStyle, Prim, ShadowStyle, TextStyle, WallpaperLook};
pub use painter::{CircleSide, Painter, TextureElement};
pub use occluded::{opaque_over, Occluded};
pub use sharp::{snap_point, snap_rect, texel_rect, Sharp};
pub use text::{preload::preload as preload_fonts, TextRasterizer};
