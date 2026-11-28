// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent's halo with one of NovaOS's pointers in it, as one ARGB8888
//! bitmap: the DRM cursor plane takes one buffer, so the halo rides there
//! with the arrow instead of being drawn into the picture under it — a
//! moving agent's pointer then costs a plane move, not a render.
//!
//! The rings are the ones the compositor draws as plates ([`HALO_RINGS`]):
//! a fill from `from` at the top to `to` at the bottom and an edge in `from`,
//! each at its opacity times the halo's strength, which goes in steps
//! ([`HALO_STEPS`]) so a fading halo is a few dozen bitmaps, not one a frame.

use crate::{
    icons::svg_pixmap,
    pointers::{Pointer, CURSOR_SIZE},
};
use nova_theme::Color;
use resvg::{tiny_skia, usvg};

/// Rings from the outside in: radius (logical px), fill and edge opacity.
pub const HALO_RINGS: [(f32, f32, f32); 3] = [(30.0, 0.12, 0.0), (22.0, 0.18, 0.95), (14.0, 0.14, 0.0)];
/// The bitmap's side in logical px: the outer ring's diameter.
pub const HALO_SIDE: f32 = 60.0;
/// Strengths a halo is drawn at: its fade (half a second) in steps of
/// 1/64, under one a frame at 120 Hz.
pub const HALO_STEPS: u8 = 64;

/// How a halo looks: its accent's two colours and its strength in steps of
/// [`HALO_STEPS`] (`HALO_STEPS` is full).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HaloLook {
    pub from: Color,
    pub to: Color,
    pub step: u8,
}

impl HaloLook {
    /// The step of a strength of `alpha`, 0 to 1.
    pub fn step_of(alpha: f32) -> u8 {
        (alpha.clamp(0.0, 1.0) * HALO_STEPS as f32).round() as u8
    }

    fn alpha(&self) -> f32 {
        self.step.min(HALO_STEPS) as f32 / HALO_STEPS as f32
    }
}

/// Where in the bitmap (logical px) the pointer's hotspot is: its middle.
pub fn halo_hotspot() -> (f32, f32) {
    (HALO_SIDE / 2.0, HALO_SIDE / 2.0)
}

/// The rings as SVG in a [`HALO_SIDE`] square.
fn rings_svg(look: &HaloLook) -> String {
    let hex = |c: Color| {
        let [r, g, b, _] = c.to_rgba8();
        format!("#{r:02x}{g:02x}{b:02x}")
    };
    let a = look.alpha();
    let c = HALO_SIDE / 2.0;
    let mut defs = String::new();
    let mut rings = String::new();
    for (i, &(r, fill, edge)) in HALO_RINGS.iter().enumerate() {
        defs.push_str(&format!(
            r#"<linearGradient id="g{i}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{}" stop-opacity="{}"/><stop offset="1" stop-color="{}" stop-opacity="{}"/></linearGradient>"#,
            hex(look.from),
            fill * a * look.from.a,
            hex(look.to),
            fill * a * look.to.a
        ));
        rings.push_str(&format!(r#"<circle cx="{c}" cy="{c}" r="{}" fill="url(#g{i})" stroke="{}" stroke-opacity="{}" stroke-width="1"/>"#, r - 0.5, hex(look.from), edge * a * look.from.a));
    }
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {HALO_SIDE} {HALO_SIDE}"><defs>{defs}</defs>{rings}</svg>"#)
}

/// The halo with `pointer` on its middle at `scale`, premultiplied ARGB8888
/// of `side`×`side` pixels (`side` = [`HALO_SIDE`] × `scale`, rounded).
pub fn halo_pixels(pointer: Pointer, scale: f64, look: &HaloLook) -> (Vec<u8>, u32) {
    let side = (HALO_SIDE * scale as f32).round().max(1.0) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(side, side).expect("halo size is non-zero");
    match usvg::Tree::from_str(&rings_svg(look), &usvg::Options::default()) {
        Ok(tree) => {
            let s = side as f32 / HALO_SIDE;
            resvg::render(&tree, tiny_skia::Transform::from_scale(s, s), &mut pixmap.as_mut());
        }
        Err(err) => tracing::warn!(%err, "halo svg failed to parse"),
    }
    // The pointer as `named` draws it, its hotspot on the middle, on a whole pixel.
    let px = (CURSOR_SIZE * scale as f32).round().max(1.0) as u32;
    let arrow = svg_pixmap(&pointer.svg(), px);
    let (hx, hy) = pointer.hotspot();
    let (cx, cy) = halo_hotspot();
    let at = |c: f32, h: f32| ((c - h) * scale as f32).round() as i32;
    pixmap.draw_pixmap(at(cx, hx), at(cy, hy), arrow.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None);
    (crate::icons::argb(pixmap.take()), side)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(step: u8) -> HaloLook {
        HaloLook { from: Color::rgba(0.66, 0.56, 0.95, 1.0), to: Color::rgba(0.45, 0.33, 0.85, 1.0), step }
    }

    fn px(pixels: &[u8], side: u32, (x, y): (u32, u32)) -> [u8; 4] {
        let i = ((y * side + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    }

    #[test]
    fn the_arrow_sits_on_the_middle_of_its_halo() {
        let (pixels, side) = halo_pixels(Pointer::Arrow, 1.5, &look(HALO_STEPS));
        assert_eq!(side, 90, "60 px at 1.5");
        assert_eq!(pixels.len(), (side * side * 4) as usize);
        // Just below and right of the hotspot: the arrow, opaque.
        assert_eq!(px(&pixels, side, (46, 48))[3], 255);
        // On the edge ring (r 22) left of the middle: the halo, faint.
        let ring = px(&pixels, side, (45 - 33, 45))[3];
        assert!(ring > 0 && ring < 255, "ring alpha {ring}");
        // Outside the outer ring, a corner: nothing.
        assert_eq!(px(&pixels, side, (1, 1))[3], 0);
    }

    #[test]
    fn a_fading_halo_is_fainter_and_a_gone_one_leaves_the_arrow() {
        let ring = |step| px(&halo_pixels(Pointer::Arrow, 1.0, &look(step)).0, 60, (30 - 22, 30))[3];
        assert!(ring(HALO_STEPS / 2) < ring(HALO_STEPS));
        assert_eq!(ring(0), 0);
        assert_eq!(HaloLook::step_of(1.0), HALO_STEPS);
        assert_eq!(HaloLook::step_of(0.0), 0);
        assert_eq!(HaloLook::step_of(2.0), HALO_STEPS);
    }
}
