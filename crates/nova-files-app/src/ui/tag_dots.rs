// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How a tagged item shows its tags, as Finder's in macOS 26: a folder
//! takes the colour of its last coloured tag, and small overlapping dots of
//! its tags' colours stand before its name (in every view). Plain tags,
//! without a colour, show no dot, as in Finder.

use super::F;
use nova_anim::RectF;
use nova_paint::PlateStyle;

/// A dot's size, how far the next one covers it, and the room after the last.
const DOT: f32 = 9.0;
const OVERLAP: f32 = 4.0;
const AFTER: f32 = 4.0;
/// The most dots shown: a name with more keeps its first ones.
const MAX: usize = 3;

/// How wide `n` dots stand before a name, with the room after them; 0 for none.
pub(super) fn width(n: usize) -> f32 {
    match n.min(MAX) {
        0 => 0.0,
        n => DOT + (n - 1) as f32 * (DOT - OVERLAP) + AFTER,
    }
}

impl F<'_> {
    /// The dots of `colors` from `x`, centred on the line at `cy`; each
    /// ringed in the ground's colour so the one under it shows its edge.
    pub(super) fn tag_dots(&mut self, x: f32, cy: f32, colors: &[u32]) {
        let ring = if self.dark { self.p.solid_window } else { nova_theme::Color::WHITE };
        for (k, c) in colors.iter().take(MAX).enumerate() {
            let r = RectF::new(x + k as f32 * (DOT - OVERLAP), cy - DOT / 2.0, DOT, DOT);
            // Within the item's row the dots are counted in order: the k-th is always the same plate.
            let fill = nova_theme::Color::hex(*c);
            self.plate("tag-dot", r, PlateStyle { ring: ring.with_alpha(0.9), ring_w: 1.2, ..PlateStyle::fill(DOT / 2.0, fill, fill) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dots_take_room_only_when_there_are_some_and_at_most_three() {
        assert_eq!(width(0), 0.0);
        assert_eq!(width(1), DOT + AFTER);
        assert_eq!(width(3), width(5));
        assert!(width(2) > width(1));
    }
}
