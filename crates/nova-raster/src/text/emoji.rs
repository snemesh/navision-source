// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Emoji asked for in colour stay in colour. A character with a text form
//! too (❤ U+2764, ☺, ✌) is found in NovaOS's own family first (Inter has
//! ❤) and comes out a flat glyph, even written «❤️» — with U+FE0F, which
//! asks for its emoji form; the shaper's font fallback does not look at
//! that selector. So a grapheme that carries U+FE0F is set in the colour
//! emoji font ([`FAMILY`]); the rest of the line stays in its family, and
//! emoji with no text form (👍, 🔥) reach the colour font by the usual
//! fallback as before. Without the font installed the run falls back as
//! any other text does.

use nova_edit::grapheme;
use std::ops::Range;

/// The colour emoji font (`fonts-noto-color-emoji`, OFL 1.1).
pub const FAMILY: &str = "Noto Color Emoji";

/// Variation selector 16: «draw the character before me as an emoji».
const EMOJI_FORM: char = '\u{FE0F}';

/// `text` cut into runs, in order: `true` for a run of graphemes that ask
/// for their emoji form, `false` for the rest. `None`: nothing in `text`
/// asks for it (the common case: one run, no work).
pub fn runs(text: &str) -> Option<Vec<(Range<usize>, bool)>> {
    if !text.contains(EMOJI_FORM) {
        return None;
    }
    let mut out: Vec<(Range<usize>, bool)> = Vec::new();
    let bounds: Vec<usize> = grapheme::boundaries(text).collect();
    for pair in bounds.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let emoji = text[from..to].contains(EMOJI_FORM);
        match out.last_mut() {
            Some((range, kind)) if *kind == emoji && range.end == from => range.end = to,
            _ => out.push((from..to, emoji)),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_is_one_run_untouched() {
        assert_eq!(runs("Готово 👍 и 🔥"), None);
        assert_eq!(runs(""), None);
    }

    #[test]
    fn a_heart_with_its_emoji_selector_is_a_run_of_its_own() {
        let text = "Нравится ❤️ очень";
        let r = runs(text).unwrap();
        let parts: Vec<(&str, bool)> = r.iter().map(|(range, e)| (&text[range.clone()], *e)).collect();
        assert_eq!(parts, vec![("Нравится ", false), ("❤️", true), (" очень", false)]);
    }

    #[test]
    fn emoji_side_by_side_join_and_runs_cover_the_text() {
        let text = "❤️☺️ ok ✌️";
        let r = runs(text).unwrap();
        assert_eq!(r.iter().map(|(range, _)| range.len()).sum::<usize>(), text.len());
        assert_eq!(r.iter().map(|(_, e)| *e).collect::<Vec<_>>(), vec![true, false, true]);
        assert_eq!(&text[r[0].0.clone()], "❤️☺️");
    }
}
