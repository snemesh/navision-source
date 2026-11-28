// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Icons and pointers as buffers of the renderer, rasterized once per
//! (icon, size, colour) by `nova-raster` and kept while frames draw them.

use crate::{
    cache::Lru,
    pointers::{Pointer, CURSOR_SIZE},
};
pub use nova_raster::icons::file_bitmap;
pub(crate) use nova_raster::icons::{argb, svg_pixmap};
use nova_paint::Icon;
use nova_theme::Color;
use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    utils::Transform,
};
use std::collections::HashMap;

#[derive(Hash, PartialEq, Eq)]
struct Key {
    icon: Icon,
    px: u32,
    color: [u8; 4],
}

/// Rasterizes icons to textures once per (icon, size, color). An icon fading
/// or recoloured is a new key on every step, so what no frame drew lately
/// lets go of its pixels and texture ([`IconRasterizer::end_frame`]).
pub struct IconRasterizer {
    /// `None`: the GPU would not take it, not tried again while asked for.
    cache: Lru<Key, Option<MemoryRenderBuffer>>,
    /// By (pointer, physical px): a few pointers at the outputs' scales.
    pointers: HashMap<(Pointer, u32), MemoryRenderBuffer>,
    /// Pointers in the agent's halo ([`crate::halo`]), by pointer, side,
    /// strength step and colours: a fade's steps, let go once no frame draws them.
    halos: Lru<HaloKey, MemoryRenderBuffer>,
    /// The GPU's largest texture: an icon is never rasterized bigger.
    max_px: u32,
}

/// An icon no frame drew for this many frames is dropped, as text is.
const EVICT_AFTER_FRAMES: u64 = 600;
/// Icons kept besides what the current frame draws. One at 4K is 32–128 px
/// a side, 8–128 KiB in memory and as much again on the GPU; this keeps a
/// few hundred of them (a fade's last steps, the panels just closed) and
/// bounds a long session's.
const ICON_BYTES: usize = 32 << 20;
/// A pointer in a halo: the pointer, its side in px, the strength step and
/// the two colours ([`crate::halo::HaloLook`]).
type HaloKey = (Pointer, u32, u8, [u8; 4], [u8; 4]);

/// What a failed entry costs: the slot itself.
const ENTRY_BYTES: usize = 64;
/// Halos kept besides the current frame's: a whole fade's 64 steps at 4K×2
/// (120 px a side, 112 KiB in memory and on the GPU each) is 7 MiB; a fade
/// drawn again finds them, an older one goes.
const HALO_BYTES: usize = 8 << 20;

impl Default for IconRasterizer {
    fn default() -> Self {
        Self { cache: Lru::new(ICON_BYTES, EVICT_AFTER_FRAMES), pointers: HashMap::new(), halos: Lru::new(HALO_BYTES, EVICT_AFTER_FRAMES), max_px: u32::MAX }
    }
}

impl IconRasterizer {
    /// Icons no bigger than `max_px` a side (the GPU's largest texture).
    #[cfg(test)]
    fn with_max_px(max_px: u32) -> Self {
        Self { max_px: max_px.max(1), ..Self::default() }
    }

    /// The GPU's largest texture, found out once there is a GPU (icons
    /// made before it were made with none, [`crate::Ahead`]).
    pub(crate) fn set_max_px(&mut self, max_px: u32) {
        self.max_px = max_px.max(1);
    }

    /// Whether `icon` of `px` in `color` is made already.
    #[cfg(test)]
    pub(crate) fn cached(&mut self, icon: Icon, px: u32, color: Color) -> bool {
        self.cache.get(&Key { icon, px, color: color.to_rgba8() }).is_some()
    }

    /// One of NovaOS's pointers at physical resolution, in ARGB8888: the
    /// only format the DRM cursor plane takes it in (Smithay copies a
    /// cursor into the plane's buffer only when the formats match).
    pub fn pointer(&mut self, pointer: Pointer, scale: f64) -> MemoryRenderBuffer {
        let px = (CURSOR_SIZE * scale as f32).round().clamp(1.0, self.max_px as f32) as u32;
        self.pointers
            .entry((pointer, px))
            .or_insert_with(|| MemoryRenderBuffer::from_slice(&pointer_pixels(pointer, px), POINTER_FORMAT, (px as i32, px as i32), 1, Transform::Normal, None))
            .clone()
    }

    /// `pointer` in the agent's halo at `scale` ([`crate::halo`]), ARGB8888
    /// for the cursor plane, and its side in pixels.
    pub fn pointer_in_halo(&mut self, pointer: Pointer, scale: f64, look: &crate::halo::HaloLook) -> (MemoryRenderBuffer, u32) {
        let side = (crate::halo::HALO_SIDE * scale as f32).round().max(1.0) as u32;
        let key = (pointer, side, look.step, look.from.to_rgba8(), look.to.to_rgba8());
        if let Some(buf) = self.halos.get(&key) {
            return (buf.clone(), side);
        }
        let (pixels, side) = crate::halo::halo_pixels(pointer, scale, look);
        let buf = MemoryRenderBuffer::from_slice(&pixels, POINTER_FORMAT, (side as i32, side as i32), 1, Transform::Normal, None);
        let bytes = pixels.len() * 2;
        (self.halos.insert(key, buf, bytes).clone(), side)
    }

    /// The side in pixels of an icon `size` logical px wide at `scale`:
    /// physical resolution, up to the GPU's limit.
    pub fn px(&self, size: f32, scale: f64) -> u32 {
        (size * scale as f32).round().clamp(1.0, self.max_px as f32) as u32
    }

    /// `icon` of `px` ([`Self::px`]) pixels in `color`; `None` when the GPU
    /// would not take it ([`Self::failed`]).
    pub fn image(&mut self, icon: Icon, px: u32, color: Color) -> Option<MemoryRenderBuffer> {
        let key = Key { icon, px, color: color.to_rgba8() };
        if let Some(b) = self.cache.get(&key) {
            return b.clone();
        }
        let buf = rasterize(icon, px, color);
        // Its pixels in memory and their texture.
        let bytes = (px as usize).pow(2) * 4 * 2;
        self.cache.insert(key, Some(buf), bytes).clone()
    }

    /// The GPU would not take this icon: it is not drawn while asked for.
    pub fn failed(&mut self, icon: Icon, px: u32, color: Color) {
        self.cache.insert(Key { icon, px, color: color.to_rgba8() }, None, ENTRY_BYTES);
    }

    /// Call once per rendered frame: icons nobody drew lately go.
    pub fn end_frame(&mut self) {
        self.cache.end_frame();
        self.halos.end_frame();
    }
}

fn rasterize(icon: Icon, px: u32, color: Color) -> MemoryRenderBuffer {
    let pixmap = nova_raster::icons::pixmap(icon, px, color);
    // tiny-skia stores premultiplied RGBA, which is what the renderer expects.
    MemoryRenderBuffer::from_slice(pixmap.data(), Fourcc::Abgr8888, (px as i32, px as i32), 1, Transform::Normal, None)
}

/// The default pointer arrow of `px`×`px` pixels, premultiplied ARGB8888
/// (bytes B, G, R, A — the X server's order too): for cursors drawn by
/// others (X11 apps through Xwayland).
pub fn cursor_pixels(px: u32) -> Vec<u8> {
    pointer_pixels(Pointer::Arrow, px)
}

/// The format of NovaOS's pointers: the DRM cursor plane's.
pub const POINTER_FORMAT: Fourcc = Fourcc::Argb8888;

/// `pointer` of `px`×`px` pixels in [`POINTER_FORMAT`].
fn pointer_pixels(pointer: Pointer, px: u32) -> Vec<u8> {
    argb(svg_pixmap(&pointer.svg(), px).take())
}

#[cfg(test)]
mod tests {
    #[test]
    fn pointers_are_argb_for_the_cursor_plane() {
        use super::*;
        assert_eq!(POINTER_FORMAT, Fourcc::Argb8888, "Smithay puts only ARGB8888 on the cursor plane");
        let rgba = svg_pixmap(&Pointer::Arrow.svg(), 54).take();
        let px = pointer_pixels(Pointer::Arrow, 54);
        assert_eq!(px.len(), 54 * 54 * 4, "36 px at 1.5: one buffer pixel per screen pixel");
        assert_eq!(px, argb(rgba));
        assert!(px.as_chunks::<4>().0.iter().any(|p| p[3] == 255), "the arrow is opaque somewhere");
    }

    use super::*;
    use crate::pointers::CURSOR_HOTSPOT;

    #[test]
    fn icons_of_a_fade_do_not_pile_up() {
        let mut icons = IconRasterizer::default();
        let px = icons.px(16.0, 1.0);
        // A fade asks for the same icon in a new alpha every frame.
        for step in 0..=255u8 {
            icons.image(Icon::Sweep(90), px, Color::rgba(1.0, 1.0, 1.0, f32::from(step) / 255.0));
            icons.image(Icon::Sweep(360), px, Color::rgba(1.0, 1.0, 1.0, 1.0));
            icons.end_frame();
        }
        assert_eq!(icons.cache.len(), 257, "all of the fade is still recent");
        for _ in 0..EVICT_AFTER_FRAMES {
            icons.image(Icon::Sweep(360), px, Color::rgba(1.0, 1.0, 1.0, 1.0));
            icons.end_frame();
        }
        assert_eq!(icons.cache.len(), 1, "only the icon still drawn stays");
    }

    #[test]
    fn an_icon_is_never_bigger_than_the_gpu_takes_and_a_refused_one_is_not_made_again() {
        let mut icons = IconRasterizer::with_max_px(64);
        assert_eq!((icons.px(16.0, 2.0), icons.px(400.0, 2.0)), (32, 64));
        let white = Color::rgba(1.0, 1.0, 1.0, 1.0);
        assert!(icons.image(Icon::Wifi, 64, white).is_some());
        icons.failed(Icon::Wifi, 64, white);
        assert!(icons.image(Icon::Wifi, 64, white).is_none(), "remembered");
        assert_eq!(icons.cache.bytes(), ENTRY_BYTES, "and costs only its slot");
    }

    #[test]
    fn the_cursor_arrow_comes_as_pixels_of_any_size() {
        let px = 48;
        let pixels = cursor_pixels(px);
        assert_eq!(pixels.len(), (px * px * 4) as usize);
        let alpha = |x: f32, y: f32| pixels[((y as u32 * px + x as u32) * 4 + 3) as usize];
        // Just inside the tip at the hotspot, and nothing in the far corner.
        let (hx, hy) = CURSOR_HOTSPOT;
        assert_eq!(alpha((hx + 1.0) * 2.0, (hy + 2.0) * 2.0), 255);
        assert_eq!(alpha(47.0, 0.0), 0);
    }

}
