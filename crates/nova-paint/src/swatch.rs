// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An accent swatch, the kit's `.sw`: a round gradient from the accent's
//! light end to its deep one, a light inner rim, a hairline, a glow in its
//! colour, and around the chosen one a 1.5 px ring 3 px away.

use crate::{accent, PlateStyle, Prim, ShadowStyle};
use nova_anim::RectF;
use nova_theme::Color;

/// The gap between the swatch and its ring, and the ring's width.
pub const RING_GAP: f32 = 3.0;
pub const RING_W: f32 = 1.5;
/// `inset 0 1px 0 rgba(255,255,255,.4)`, `0 0 0 .5px rgba(0,0,0,.15)`.
const RIM: Color = Color::rgba(1.0, 1.0, 1.0, 0.4);
const HAIR: Color = Color::rgba(0.0, 0.0, 0.0, 0.15);

/// A swatch of an accent (light end, deep end).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Swatch {
    pub gradient: [Color; 2],
    pub chosen: bool,
}

impl Swatch {
    /// Its prims at `rect` (a square), bottom first; `text` is the colour
    /// the ring leans toward.
    pub fn prims(&self, id: &str, rect: RectF, text: Color) -> Vec<Prim> {
        let [light, deep] = self.gradient;
        let r = rect.w / 2.0;
        let shadow = |i: usize, frame: RectF, radius: f32, offset_y: f32, blur: f32, spread: f32, color: Color| Prim::Shadow { id: Prim::shadow_id(id, i), frame, style: ShadowStyle { radius, offset_y, blur, spread, color } };
        let mut out = vec![shadow(1, rect, r, 4.0, 10.0, -5.0, deep), shadow(0, rect, r, 0.0, 0.0, 0.5, HAIR)];
        out.push(Prim::Plate { id: id.to_owned(), rect, style: PlateStyle { rim: RIM, ..PlateStyle::fill(r, light, deep) } });
        if self.chosen {
            // An outer shadow never paints under its shape: grown by the gap, it is a ring.
            let g = RING_GAP;
            let around = RectF::new(rect.x - g, rect.y - g, rect.w + 2.0 * g, rect.h + 2.0 * g);
            out.push(shadow(2, around, r + g, 0.0, 0.0, RING_W, accent::ring(deep, text)));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chosen_one_is_ringed_3_px_away() {
        let rose = [Color::hex(0xF28CB4), Color::hex(0xE3578E)];
        let ink = Color::hex(0x1B1D2E);
        let rect = RectF::new(10.0, 10.0, 28.0, 28.0);
        let ring = |chosen: bool| {
            Swatch { gradient: rose, chosen }.prims("sw", rect, ink).into_iter().find_map(|p| match p {
                Prim::Shadow { id, frame, style } if id == "sw-sh2" => Some((frame, style)),
                _ => None,
            })
        };
        assert!(ring(false).is_none());
        let (frame, style) = ring(true).unwrap();
        assert_eq!((frame.x, frame.w, style.radius), (7.0, 34.0, 17.0));
        assert_eq!((style.spread, style.blur), (RING_W, 0.0));
        assert_eq!(style.color, accent::ring(rose[1], ink));
    }

    #[test]
    fn it_is_its_gradient_with_a_glow() {
        let g = [Color::hex(0x3FD0A4), Color::hex(0x02A37D)];
        let p = Swatch { gradient: g, chosen: false }.prims("sw", RectF::new(0.0, 0.0, 40.0, 40.0), Color::WHITE);
        assert!(matches!(&p[2], Prim::Plate { style, .. } if style.top == g[0] && style.bottom == g[1] && style.radius == 20.0));
        assert!(matches!(&p[0], Prim::Shadow { style, .. } if style.color == g[1] && style.offset_y == 4.0));
    }
}
