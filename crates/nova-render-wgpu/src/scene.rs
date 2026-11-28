// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the caller hands the renderer each frame ([`Scene`]), and the two
//! ports through which it reaches what the renderer cannot make itself:
//! other programs' pixels ([`Surfaces`]) and text, icons and the voice orb
//! rasterized on the CPU ([`Raster`]).

use nova_anim::RectF;
use nova_core::WindowId;
use nova_paint::{Icon, LayerSlot, OrbView, Prim, TextStyle, WallpaperLook};
use nova_theme::Color;
use std::sync::Arc;

/// One frame of one screen.
pub struct Scene<'a> {
    /// The screen in logical px.
    pub size: (f32, f32),
    /// Physical px per logical px.
    pub scale: f64,
    /// The desktop's wallpaper under everything; `None`: none (transparent).
    pub wall: Option<Desktop>,
    /// What to draw, back to front: the shell's scene (`nova_shell_ui::build`).
    pub prims: &'a [Prim],
    /// Other programs' windows and panels.
    pub surfaces: &'a dyn Surfaces,
}

impl Scene<'_> {
    /// The canvas this frame is drawn on, physical px.
    pub fn px(&self) -> (u32, u32) {
        let px = |v: f32| (f64::from(v) * self.scale).round().max(1.0) as u32;
        (px(self.size.0), px(self.size.1))
    }
}

/// The desktop's wallpaper: its look, where the satin's slow drift is, and
/// its star dust when it is on, twinkling at ambient `time`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wall {
    pub look: WallpaperLook,
    pub phase: f32,
    pub dust: bool,
    pub time: f32,
}

/// The desktop under everything: its wallpaper, and while a new one
/// dissolves in, the look before it under it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Desktop {
    pub wall: Wall,
    /// The look before a new one, and the new one's opacity over it.
    pub under: Option<(WallpaperLook, f32)>,
    /// A change in the middle of the one before it: the look under that
    /// one, and that one's opacity over it, held still.
    pub beneath: Option<(WallpaperLook, f32)>,
}

impl From<Wall> for Desktop {
    /// A wallpaper at rest: nothing under it.
    fn from(wall: Wall) -> Self {
        Self { wall, under: None, beneath: None }
    }
}

/// Pixels of another program on the GPU, and where they go.
pub struct Surface<'a> {
    /// The pixels (premultiplied RGBA), sampled linearly.
    pub view: &'a wgpu::TextureView,
    /// Where they are drawn, logical px of the screen.
    pub rect: RectF,
    /// Their corners cut round to this radius (logical px), as the frame's.
    pub radius: f32,
    pub alpha: f32,
    /// Their alpha means nothing (an XRGB buffer): drawn opaque.
    pub opaque: bool,
    /// Changes with every change of the pixels: the frame draws them again
    /// only when it did.
    pub serial: u64,
    /// A circle cuts them: only its inside or its outside shows.
    pub mask: Option<crate::TabMask>,
}

/// Other programs' pixels, which come from the server.
pub trait Surfaces {
    /// The window's pixels for its [`Prim::Content`], bottom first: its
    /// own surface, then its subsurfaces and popups, each where it goes.
    /// Empty: not there yet, its place stays as the frame drew it.
    fn window(&self, window: WindowId) -> Vec<Surface<'_>>;
    /// Other programs' panels of a [`Prim::Layers`] slot, bottom first.
    fn layers(&self, slot: LayerSlot) -> Vec<Surface<'_>> {
        let _ = slot;
        Vec::new()
    }
}

/// No other programs: a scene of the shell alone.
pub struct NoSurfaces;

impl Surfaces for NoSurfaces {
    fn window(&self, _: WindowId) -> Vec<Surface<'_>> {
        Vec::new()
    }
}

/// Pixels made on the CPU: premultiplied RGBA rows, packed.
#[derive(Debug, Clone, PartialEq)]
pub struct Pixels {
    pub rgba: Vec<u8>,
    pub size: (u32, u32),
}

/// A string's pixels, and whether some glyph brought colours of its own
/// (an emoji): such a string is rasterized in the colour it is drawn in.
#[derive(Debug, Clone, PartialEq)]
pub struct TextPixels {
    pub pixels: Pixels,
    pub own_colours: bool,
}

/// Text, icons and the orb made on the CPU, as NovaOS makes them: the
/// renderer uploads them and keeps the textures.
pub trait Raster {
    /// `text` in `style` for `scale`: white glyphs (`paint: None`) the
    /// renderer colours as it draws, or glyphs in `paint` (RGBA8). No wider
    /// or taller than `max_px`: the rest is cut off.
    fn text(&mut self, text: &str, style: &TextStyle, scale: f64, paint: Option<[u8; 4]>, max_px: u32) -> TextPixels;
    /// The side, in physical px, an icon of `size` logical px is rasterized at.
    fn icon_px(&self, size: f32, scale: f64) -> u32;
    /// `icon` at `px` a side in `color`; `None`: it cannot be drawn.
    fn icon(&mut self, icon: Icon, px: u32, color: Color) -> Option<Pixels>;
    /// The voice orb's latest picture `px` a side; `None`: none yet (made
    /// on a thread of its own), the frame goes on without it. The same
    /// picture comes back as the same `Arc`: it is uploaded once.
    fn orb(&mut self, view: OrbView, px: u32) -> Option<Arc<Pixels>> {
        let _ = (view, px);
        None
    }
    /// The side, in physical px, of the orb's picture over `output_px` pixels.
    fn orb_px(&self, output_px: u32) -> u32 {
        output_px
    }
    /// Called once per rendered frame: caches nobody used lately let go.
    fn end_frame(&mut self) {}
}
