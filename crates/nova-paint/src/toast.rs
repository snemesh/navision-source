// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An app's message at the bottom of its window, laid out one way: the
//! prototype's toast (`design/prototype`, `#toast`) — a pill of glass,
//! 12 px text with 10 by 18 px around it, centred. Each app drew its own:
//! five sizes, weights and paddings for the same thing (#1055).
//!
//! [`lay`] says where the pill and its text go; the glass under it is the
//! app's own (one blurs what is behind, one cannot), and so is how long
//! the message stays.

use crate::{Measure, TextStyle};
use nova_anim::RectF;

/// The text: its size and weight.
pub const SIZE: f32 = 12.0;
pub const WEIGHT: u16 = 400;
/// Between the pill's edge and the text, across and down.
const PAD: (f32, f32) = (18.0, 10.0);
/// What the pill keeps clear at each side of the area.
const MARGIN: f32 = 40.0;

/// How high the pill is.
pub const HEIGHT: f32 = SIZE * 1.3 + 2.0 * PAD.1;

/// A toast as laid out.
#[derive(Debug, Clone, PartialEq)]
pub struct Laid {
    pub rect: RectF,
    /// The text as it fits, cut with «…» when it is longer than the area.
    pub text: String,
    /// Where the text starts; it is centred down the pill
    /// (`line(text_x, rect.y, rect.h, …)`).
    pub text_x: f32,
}

impl Laid {
    /// The pill's radius: a capsule.
    pub fn radius(&self) -> f32 {
        self.rect.h / 2.0
    }

    /// Where a sign `side` wide goes before the text ([`lay`]'s `lead`
    /// made room for it).
    pub fn sign(&self, side: f32) -> RectF {
        RectF::new(self.rect.x + PAD.0 - 6.0, self.rect.y + (self.rect.h - side) / 2.0, side, side)
    }
}

/// `text` in style `st` (of [`SIZE`] and [`WEIGHT`]) in a pill centred in
/// `area`, its bottom `above` the area's; `lead`: room before the text
/// for a sign (0: none).
pub fn lay(text: &str, area: RectF, above: f32, lead: f32, st: &TextStyle, m: &mut dyn Measure) -> Laid {
    let room = (area.w - 2.0 * MARGIN - 2.0 * PAD.0 - lead).max(0.0);
    let text = m.ellipsize(text, room, st);
    let w = 2.0 * PAD.0 + lead + m.text_width(&text, st);
    let rect = RectF::new((area.x + (area.w - w) / 2.0).round(), area.y + area.h - above - HEIGHT, w, HEIGHT);
    Laid { rect, text_x: rect.x + PAD.0 + lead, text }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every letter 6 px wide.
    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, _: &TextStyle) -> f32 {
            text.chars().count() as f32 * 6.0
        }
    }

    fn style() -> TextStyle {
        TextStyle { size: SIZE, weight: WEIGHT, color: nova_theme::Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false }
    }

    #[test]
    fn a_toast_is_a_centred_pill_over_the_bottom_and_a_long_one_is_cut() {
        let area = RectF::new(100.0, 50.0, 600.0, 400.0);
        let t = lay("Скопировано", area, 20.0, 0.0, &style(), &mut Mono);
        assert_eq!((t.rect.w, t.rect.h), (11.0 * 6.0 + 36.0, HEIGHT));
        assert_eq!(t.rect.x + t.rect.w / 2.0, 400.0, "centred");
        assert_eq!(t.rect.y + t.rect.h, 430.0, "20 over the bottom");
        assert_eq!((t.text_x, t.radius()), (t.rect.x + 18.0, HEIGHT / 2.0));
        let long = lay(&"я".repeat(300), area, 20.0, 0.0, &style(), &mut Mono);
        assert!(long.text.ends_with('…') && long.rect.x >= area.x + MARGIN && long.rect.x + long.rect.w <= area.x + area.w - MARGIN, "{long:?}");
        // A sign before the text takes its room and stands inside the pill.
        let signed = lay("Готово", area, 20.0, 34.0, &style(), &mut Mono);
        let sign = signed.sign(26.0);
        assert!(sign.x > signed.rect.x && sign.x + sign.w < signed.text_x && sign.y > signed.rect.y, "{signed:?} {sign:?}");
    }
}
