// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Status emoji of an answer (✅ ❌ ⚠️ and their kin) drawn as the kit's
//! icons: the interface font has no colour emoji, and agents mark checks
//! with them all the time («✅ Закрываю»). Such a mark is a run of its own,
//! one square of the text's size; the text keeps the emoji, so copying gives
//! it back as written.

use super::super::B;
use nova_anim::RectF;
use nova_paint::{Icon, PlateStyle};

/// A mark drawn as an icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Glyph {
    /// ✅ ✔ ☑: done, on a green square.
    Yes,
    /// ❌ ✖ ❎: not done, on a red square.
    No,
    /// ⚠: a warning, a white «!» on an amber square.
    Warn,
}

/// The variation selector that asks for the emoji look (`✔️`): part of the mark.
const EMOJI_LOOK: char = '\u{FE0F}';

/// The glyph of `c`, if it is one. ✓ and ✗ stay letters: the font has them.
fn of(c: char) -> Option<Glyph> {
    match c {
        '✅' | '✔' | '☑' => Some(Glyph::Yes),
        '❌' | '✖' | '❎' => Some(Glyph::No),
        '⚠' => Some(Glyph::Warn),
        _ => None,
    }
}

/// Bytes `a..z` of `text` in pieces: plain text (`None`) and marks, each
/// mark with its variation selector.
pub(super) fn pieces(text: &str, a: usize, z: usize) -> Vec<(usize, usize, Option<Glyph>)> {
    let mut out = Vec::new();
    let mut at = a;
    let mut chars = text[a..z].char_indices().map(|(i, c)| (a + i, c)).peekable();
    while let Some((i, c)) = chars.next() {
        let Some(g) = of(c) else { continue };
        if at < i {
            out.push((at, i, None));
        }
        let mut end = i + c.len_utf8();
        if let Some(&(j, EMOJI_LOOK)) = chars.peek() {
            end = j + EMOJI_LOOK.len_utf8();
            chars.next();
        }
        out.push((i, end, Some(g)));
        at = end;
    }
    if at < z {
        out.push((at, z, None));
    }
    out
}

/// How wide a mark is in text of `size` px: its square and a little air.
pub(super) fn width(size: f32) -> f32 {
    (size * 1.15).round()
}

/// Draw mark `g` of text `size` px at `x` in a row from `y` of height `h`.
pub(super) fn draw(b: &mut B, g: Glyph, size: f32, x: f32, y: f32, h: f32) {
    let side = (size * 1.05).round();
    let rect = RectF::new(x + (width(size) - side) / 2.0, y + (h - side) / 2.0, side, side);
    let inner = RectF::new(rect.x + side * 0.18, rect.y + side * 0.18, side * 0.64, side * 0.64);
    let (fill, icon) = match g {
        Glyph::Yes => (b.theme.accent.success, Some(Icon::Check)),
        Glyph::No => (b.theme.accent.danger, Some(Icon::Close)),
        Glyph::Warn => (b.theme.accent.warning, None),
    };
    let on = b.theme.accent.on_accent;
    b.plate("md-glyph", rect, PlateStyle::fill(side * 0.28, fill, fill));
    match icon {
        Some(icon) => b.icon(inner, icon, on),
        None => bang(b, rect, on),
    }
}

/// «!» on a square `r`: a bar and a dot, drawn as plates so it sits
/// exactly in the middle whatever the font.
fn bang(b: &mut B, r: RectF, on: nova_theme::Color) {
    let w = (r.w * 0.15).max(1.5);
    let x = r.x + (r.w - w) / 2.0;
    b.plate("md-glyph-bar", RectF::new(x, r.y + r.h * 0.2, w, r.h * 0.42), PlateStyle::fill(w / 2.0, on, on));
    b.plate("md-glyph-dot", RectF::new(x, r.y + r.h * 0.7, w, w), PlateStyle::fill(w / 2.0, on, on));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(text: &str) -> Vec<(&str, Option<Glyph>)> {
        pieces(text, 0, text.len()).into_iter().map(|(a, z, g)| (&text[a..z], g)).collect()
    }

    #[test]
    fn marks_are_pieces_of_their_own_with_their_selector() {
        assert_eq!(cut("✅ Закрываю"), [("✅", Some(Glyph::Yes)), (" Закрываю", None)]);
        assert_eq!(cut("1. ✔️ git, ❌ PR"), [("1. ", None), ("✔️", Some(Glyph::Yes)), (" git, ", None), ("❌", Some(Glyph::No)), (" PR", None)]);
        assert_eq!(cut("⚠️"), [("⚠️", Some(Glyph::Warn))]);
    }

    #[test]
    fn text_without_marks_is_one_piece_and_the_fonts_ticks_stay_letters() {
        assert_eq!(cut("✓ готово ✗"), [("✓ готово ✗", None)]);
        assert!(cut("").is_empty());
    }
}
