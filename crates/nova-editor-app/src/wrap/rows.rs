// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where a line breaks into rows. A row holds as many letters as fit,
//! spaces hang over its edge, and it breaks after its last space
//! (anywhere in a word with none). Where a row breaks depends only on
//! where it starts and how wide it may be — so a long line edited in the
//! middle is laid out again from the row before the edit until a row
//! starts where an old one did (`long.rs`), as CodeMirror and Zed's wrap
//! map do, instead of from its start.

use super::glyphs::{first, Glyphs};
use unicode_segmentation::UnicodeSegmentation;

/// How far the rows after a line's first hang: past its indent and two
/// advances more, at most half the width.
pub(super) fn hang(lead: &str, max: f32, g: &Glyphs) -> f32 {
    let lead_w = lead.chars().fold(0.0, |x, c| x + g.step(c, x));
    (lead_w + 2.0 * g.advance).min(max / 2.0)
}

/// The bytes of the row that starts `rest` (the line from the row's start
/// on), `avail` px wide; None when all of `rest` fits.
pub(super) fn cut(rest: &str, avail: f32, g: &Glyphs) -> Option<usize> {
    ascii_cut(rest.as_bytes(), avail, g.advance).unwrap_or_else(|| letters_cut(rest, avail, g))
}

/// How far the row that starts `rest` reads to choose its break: to the
/// first letter that does not fit (spaces past the edge skipped) — which
/// may lie rows further on, past a short row of a line's indent. An edit
/// at or before it may move the break. None: all of `rest` fits.
pub(super) fn reach(rest: &str, avail: f32, g: &Glyphs) -> Option<usize> {
    let mut x = 0.0f32;
    for (i, letter) in rest.grapheme_indices(true) {
        let c = first(letter);
        let w = g.step(c, x);
        if x + w > avail && i > 0 && c != ' ' {
            return Some(i);
        }
        x += w;
    }
    None
}

/// [`cut`] by counting, when what the row reads is ASCII without tabs
/// (every letter one advance): a row of a 100 MB line costs a look at its
/// own end. None (the outer) when it is not such a row.
#[allow(clippy::option_option)] // None: not for counting; Some(None): all of it fits.
fn ascii_cut(b: &[u8], avail: f32, adv: f32) -> Option<Option<usize>> {
    let fit = ((avail / adv) as usize).max(1);
    let mut over = fit.min(b.len());
    while over < b.len() && b[over] == b' ' {
        over += 1;
    }
    if b[..over].iter().any(|&c| c >= 0x80 || c == b'\t') || b.get(over).is_some_and(|&c| c >= 0x80) {
        return None;
    }
    if over >= b.len() {
        return Some(None);
    }
    Some(Some(b[..over].iter().rposition(|&c| c == b' ').map_or(over, |p| p + 1)))
}

/// [`cut`] letter by letter: tabs to their stop, letters as wide as the
/// window measured them.
fn letters_cut(rest: &str, avail: f32, g: &Glyphs) -> Option<usize> {
    let mut x = 0.0f32;
    // Just after the last space of the row: where it breaks best.
    let mut brk = None;
    for (i, letter) in rest.grapheme_indices(true) {
        let c = first(letter);
        let w = g.step(c, x);
        if x + w > avail && i > 0 && c != ' ' {
            return Some(brk.unwrap_or(i));
        }
        x += w;
        if c == ' ' || c == '\t' {
            brk = Some(i + letter.len());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counting_breaks_where_letter_by_letter_does() {
        let g = Glyphs::new(10.0);
        let mut seed = 11u64;
        let mut rnd = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n.max(1)
        };
        let words = ["a", "word", "   ", " ", "averyveryverylongwordindeed", "x y"];
        for _ in 0..2000 {
            let line: String = (0..rnd(30)).map(|_| words[rnd(words.len())]).collect();
            for avail in [10.0, 125.0, 160.0, 400.0] {
                assert_eq!(ascii_cut(line.as_bytes(), avail, 10.0), Some(letters_cut(&line, avail, &g)), "{line:?} in {avail}");
            }
        }
    }

    #[test]
    fn rows_break_after_spaces_that_hang_and_anywhere_in_a_long_word() {
        let g = Glyphs::new(10.0);
        assert_eq!(cut("one two three", 75.0, &g), Some(8), "after «one two »");
        assert_eq!(cut("one    two", 45.0, &g), Some(7), "the spaces hang over the edge");
        assert_eq!(cut("abcdefgh", 45.0, &g), Some(4), "a word too long: anywhere");
        assert_eq!(cut("ab", 45.0, &g), None);
        assert_eq!(cut("a\tb c", 45.0, &g), Some(2), "a tab reaches its stop (40) and breaks like a space");
        assert_eq!(cut("тест слово", 45.0, &g), Some("тест ".len()), "not ASCII: letter by letter");
        assert_eq!(cut("x", 1.0, &g), None, "a row holds at least a letter");
        assert_eq!(hang("  ", 1000.0, &g), 40.0);
        assert_eq!((cut("  abcdefgh", 45.0, &g), reach("  abcdefgh", 45.0, &g)), (Some(2), Some(4)), "an indent's row reads on past its end");
        assert_eq!(reach("ab", 45.0, &g), None);
    }
}
