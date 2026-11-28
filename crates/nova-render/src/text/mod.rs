// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Text with the system's fonts: shaped, measured and rasterized on the
//! CPU by `nova-raster` (the Remote Navision client shapes with the same
//! code), drawn from GPU textures ([`textures`]).

pub use nova_raster::text::preload;
mod textures;
mod fog;
mod instances;

use nova_paint::{Measure, TextStyle};
use nova_raster::text::{Raster, Shape, TextShaper};
use std::rc::Rc;
use textures::Textures;

/// Shapes and rasterizes text with system fonts ([`TextShaper`]); keeps
/// finished strings as textures of the renderer.
pub struct TextRasterizer {
    shaper: TextShaper,
    textures: Textures,
    fog: fog::Fog,
    instances: instances::Instances,
}

impl TextRasterizer {
    pub fn new(ui_family: &str, mono_family: &str) -> Self {
        Self { shaper: TextShaper::new(ui_family, mono_family), textures: Textures::default(), fog: fog::Fog::default(),
            instances: instances::Instances::default() }
    }

    /// The window's own reading and monospace families
    /// ([`TextShaper::set_families`]); strings made with the old ones go.
    pub fn set_families(&mut self, read: &[&str], mono: Option<&str>, theme_mono: &str) {
        if self.shaper.set_families(read, mono, theme_mono) {
            self.textures.clear();
        }
    }

    pub fn end_frame(&mut self) {
        self.shaper.end_frame();
        self.textures.end_frame();
        self.fog.end_frame();
        self.instances.end_frame();
    }

    /// How many strings were rasterized so far, and the bytes of the
    /// textures kept now.
    pub fn made(&self) -> (u64, usize) {
        (self.shaper.made(), self.textures.bytes() + self.fog.bytes())
    }

    /// Width of a string in logical px without rasterizing it ([`TextShaper::measure`]).
    pub fn measure(&mut self, text: &str, style: &TextStyle) -> f32 {
        self.shaper.measure(text, style)
    }

    /// Where a caret can stand in `text` and the x of each place ([`TextShaper::caret_stops`]).
    pub fn caret_stops(&mut self, text: &str, style: &TextStyle) -> Rc<[(usize, f32)]> {
        self.shaper.caret_stops(text, style)
    }

    /// `text` cut to fit `max` logical px, ending in "…" ([`TextShaper::ellipsize`]).
    pub fn ellipsize(&mut self, text: &str, max: f32, style: &TextStyle) -> String {
        self.shaper.ellipsize(text, max, style)
    }

    /// `text` in `color`, or white glyphs ([`TextShaper::rasterize`]).
    pub(crate) fn rasterize(&mut self, text: &str, style: &TextStyle, scale: f64, color: Option<[u8; 4]>, max_px: i32) -> Raster {
        self.shaper.rasterize(text, style, scale, color, max_px)
    }
}

/// The chrome lays out text with the rasterizer's cached widths and cuts.
impl Measure for TextRasterizer {
    fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
        self.measure(text, style)
    }

    fn ellipsize(&mut self, text: &str, max: f32, style: &TextStyle) -> String {
        TextRasterizer::ellipsize(self, text, max, style)
    }

    fn caret_stops(&mut self, text: &str, style: &TextStyle) -> Vec<(usize, f32)> {
        TextRasterizer::caret_stops(self, text, style).to_vec()
    }
}
