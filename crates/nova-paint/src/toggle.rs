// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A toggle, the kit's `.tg`, the same in the shell and in the apps: a
//! thin-glass bead running in a groove pressed into the tile; on, the groove
//! fills with the accent and the bead sits right. A dead toggle reads like a
//! dead button: everything at 45 % (the ground's `liquid.disabled`), the
//! accent drained of its colour.

use crate::{Ground, Prim, Thin};
use nova_anim::RectF;
use nova_theme::Color;

/// The track: 44 × 26.
pub const SIZE: (f32, f32) = (44.0, 26.0);
/// Between the track and the bead.
const INSET: f32 = 3.0;

/// A toggle as it is right now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Toggle {
    pub on: bool,
    /// Dead: it does not move, takes no hover and no keyboard focus; the
    /// caller says why when it is clicked.
    pub disabled: bool,
}

impl Toggle {
    pub fn new(on: bool) -> Toggle {
        Toggle { on, disabled: false }
    }

    pub fn disabled(self, disabled: bool) -> Toggle {
        Toggle { disabled, ..self }
    }

    /// Its prims with the top-left at (`x`, `y`), bottom first: the groove
    /// (in `accent`, light end and deep end, when on), then the bead
    /// (`knob`, white in the light theme).
    pub fn prims(&self, id: &str, x: f32, y: f32, accent: [Color; 2], knob: Color, ground: &Ground) -> Vec<Prim> {
        let (w, h) = SIZE;
        let groove = Thin::groove(h, self.on.then_some(accent), ground);
        let k = h - 2.0 * INSET;
        let bx = if self.on { x + w - INSET - k } else { x + INSET };
        let bead = Thin::bead(k, knob, ground);
        let dead = ground.liquid.disabled;
        let (groove, bead) = if self.disabled { (groove.disabled(dead), bead.disabled(dead)) } else { (groove, bead) };
        let mut out = groove.prims(&format!("{id}-track"), RectF::new(x, y, w, h));
        out.extend(bead.prims(&format!("{id}-knob"), RectF::new(bx, y + INSET, k, k)));
        out
    }

    /// Where it takes clicks, with its top-left at (`x`, `y`).
    pub fn rect(x: f32, y: f32) -> RectF {
        RectF::new(x, y, SIZE.0, SIZE.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PlateStyle;

    fn ground() -> Ground {
        Ground::designed(false, Color::rgba(0.12, 0.12, 0.31, 0.3), Color::rgba(0.16, 0.16, 0.43, 0.12), Color::WHITE)
    }

    fn plates(p: &[Prim]) -> Vec<(String, RectF, PlateStyle)> {
        p.iter().filter_map(|p| if let Prim::Plate { id, rect, style } = p { Some((id.clone(), *rect, *style)) } else { None }).collect()
    }

    #[test]
    fn on_puts_the_bead_right_and_fills_the_groove() {
        let acc = [Color::hex(0x8FB0FF), Color::hex(0x3A6BF0)];
        let off = plates(&Toggle::new(false).prims("t", 10.0, 20.0, acc, Color::WHITE, &ground()));
        let on = plates(&Toggle::new(true).prims("t", 10.0, 20.0, acc, Color::WHITE, &ground()));
        assert_eq!((off[0].0.as_str(), off[1].0.as_str()), ("t-track", "t-knob"));
        assert_eq!(off[1].1, RectF::new(13.0, 23.0, 20.0, 20.0));
        assert_eq!(on[1].1, RectF::new(31.0, 23.0, 20.0, 20.0));
        assert!(on[0].2.bottom.b > on[0].2.bottom.r, "the accent fills it");
        assert_eq!(Toggle::rect(10.0, 20.0), RectF::new(10.0, 20.0, 44.0, 26.0));
    }

    #[test]
    fn a_dead_toggle_is_faint_and_grey() {
        let acc = [Color::hex(0x8FB0FF), Color::hex(0x3A6BF0)];
        let live = plates(&Toggle::new(true).prims("t", 0.0, 0.0, acc, Color::WHITE, &ground()));
        let dead = plates(&Toggle::new(true).disabled(true).prims("t", 0.0, 0.0, acc, Color::WHITE, &ground()));
        let (l, d) = (live[0].2.bottom, dead[0].2.bottom);
        assert!((d.a - l.a * 0.45).abs() < 1e-4, "45 % like a dead button");
        assert!((d.r - d.g).abs() < 1e-4 && (d.g - d.b).abs() < 1e-4, "grey, not the accent");
        assert!((dead[1].2.top.a - live[1].2.top.a * 0.45).abs() < 1e-4, "the bead fades too");
        assert_eq!(live[1].1, dead[1].1, "it stays where it is");
    }
}
