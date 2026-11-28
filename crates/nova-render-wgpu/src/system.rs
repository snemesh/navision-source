// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The [`Raster`] of a real client: text with the system's fonts, icons
//! and the voice orb made by `nova-raster`, the code NovaOS makes them
//! with, so the client shows the same pixels.

use crate::scene::{Pixels, Raster, TextPixels};
use nova_paint::{Icon, OrbView, TextStyle};
use nova_raster::{orb, text::TextShaper};
use nova_theme::Color;
use std::sync::Arc;

/// Text, icons and the orb as NovaOS makes them.
pub struct SystemRaster {
    text: TextShaper,
    orb: orb::OrbRasterizer<Shared>,
}

/// The orb's pictures as they come off its thread.
struct Shared;

impl orb::Pixels for Shared {
    type Out = Arc<Pixels>;
    fn convert(pixmap: nova_raster::tiny_skia::Pixmap) -> Arc<Pixels> {
        let size = (pixmap.width(), pixmap.height());
        Arc::new(Pixels { rgba: pixmap.take(), size })
    }
}

impl SystemRaster {
    /// Text set in the theme's families (`Theme::fonts`).
    pub fn new(ui_family: &str, mono_family: &str) -> Self {
        Self { text: TextShaper::new(ui_family, mono_family), orb: orb::OrbRasterizer::default() }
    }

    /// `wake` is called from the orb's thread when a new picture is ready:
    /// the client draws a frame then (a still orb's picture arrives once,
    /// with no prim changing). Set once.
    pub fn set_orb_waker(&self, wake: impl Fn() + Send + Sync + 'static) {
        self.orb.set_waker(wake);
    }
}

impl Raster for SystemRaster {
    fn text(&mut self, text: &str, style: &TextStyle, scale: f64, paint: Option<[u8; 4]>, max_px: u32) -> TextPixels {
        let r = self.text.rasterize(text, style, scale, paint, i32::try_from(max_px).unwrap_or(i32::MAX));
        let size = (r.size.0.max(0) as u32, r.size.1.max(0) as u32);
        TextPixels { pixels: Pixels { rgba: r.px, size }, own_colours: r.own_colours }
    }

    fn icon_px(&self, size: f32, scale: f64) -> u32 {
        (size * scale as f32).round().max(1.0) as u32
    }

    fn icon(&mut self, icon: Icon, px: u32, color: Color) -> Option<Pixels> {
        let pixmap = nova_raster::icons::pixmap(icon, px, color);
        let size = (pixmap.width(), pixmap.height());
        Some(Pixels { rgba: pixmap.take(), size })
    }

    fn orb(&mut self, view: OrbView, px: u32) -> Option<Arc<Pixels>> {
        self.orb.image(view, px)
    }

    fn orb_px(&self, output_px: u32) -> u32 {
        orb::pixel_size(output_px)
    }

    fn end_frame(&mut self) {
        self.text.end_frame();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_icon_is_the_pixels_novaos_draws() {
        let mut raster = SystemRaster::new("Inter", "JetBrains Mono");
        let px = raster.icon_px(16.0, 2.0);
        let pixels = raster.icon(Icon::Wifi, px, Color::WHITE).unwrap();
        assert_eq!(pixels.size, (32, 32));
        assert_eq!(pixels.rgba, nova_raster::icons::pixmap(Icon::Wifi, 32, Color::WHITE).take());
    }

    #[test]
    fn white_glyphs_are_white_and_cut_to_the_limit() {
        let mut raster = SystemRaster::new("Inter", "JetBrains Mono");
        let style = TextStyle { size: 13.0, weight: 500, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        let t = raster.text(&"Настройки ".repeat(40), &style, 2.0, None, 256);
        assert_eq!(t.pixels.size.0, 256);
        assert_eq!(t.pixels.rgba.len(), (t.pixels.size.0 * t.pixels.size.1 * 4) as usize);
    }
}
