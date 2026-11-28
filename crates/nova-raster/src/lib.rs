// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Text, icons and the orb as pixels on the CPU, for any renderer of the
//! NovaOS shell: nova-render (GLES, in the compositor and NovaOS's apps)
//! and nova-render-wgpu (the Remote Navision client) draw the same pixels
//! from the same code. Nothing here knows a GPU or Wayland.
//!
//! * [`text`]: system fonts, shaping, widths, cuts and caret places
//!   (cached), strings rasterized as white glyphs or in a colour.
//! * [`icons`]: the line icons and art of `nova_paint::Icon`, any SVG on
//!   their grid, app icons read from files.
//! * [`orb`]: the voice orb of an `OrbView`.
//! * [`pointers`]: NovaOS's own pointers (the arrow, the crosshair, the
//!   resize arrows) and which one a cursor's CSS name is drawn as.
//! * [`cover`]: whether the Mac's bundle sets a string in NovaOS's own face.

pub mod cover;
pub mod icons;
pub mod orb;
pub mod pointers;
pub mod text;

/// The pixmaps [`icons`] and [`orb`] hand back.
pub use resvg::tiny_skia;
