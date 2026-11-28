// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the caret goes in a rope, by the rules of `nova_edit`'s fields
//! (`nova_edit::Motion`): by letters, by words (⌥← ⌥→), by rows as drawn
//! (the `Layout`), to the ends of the text; and what a double or triple
//! click picks. Places are byte indexes between letters as a reader
//! sees them (`grapheme`).

use crate::grapheme;
use nova_edit::{Layout, Motion, TextStep};
use ropey::Rope;
use std::ops::Range;

/// `at` within the text and at the start of the letter it falls in.
pub fn floor(rope: &Rope, at: usize) -> usize {
    grapheme::floor(rope, at)
}

/// Letters of words for ⌥← and ⌥→ and a double click: a letter whose
/// first character is a letter, a digit or `_` (a combining mark goes
/// with it), as in `nova_edit`.
fn in_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Back over letters outside words, then over those inside.
fn word_left(rope: &Rope, at: usize) -> usize {
    let mut to = at;
    let mut seen_word = false;
    while let Some((p, c)) = grapheme::letter_before(rope, to) {
        match (in_word(c), seen_word) {
            (false, true) => break,
            (true, _) => seen_word = true,
            _ => {}
        }
        to = p;
    }
    to
}

/// On over letters outside words, then over those inside.
fn word_right(rope: &Rope, at: usize) -> usize {
    let mut to = at;
    let mut seen_word = false;
    while let Some(c) = grapheme::first_char(rope, to) {
        match (in_word(c), seen_word) {
            (false, true) => break,
            (true, _) => seen_word = true,
            _ => {}
        }
        to = grapheme::next(rope, to);
    }
    to
}

/// The row `at` is on: the last starting at or before it.
pub fn row_of(layout: &dyn Layout, at: usize) -> usize {
    layout.row_at(at)
}

/// The end of `at`'s row; a row that wrapped at a space ends before the
/// space, so the caret stays on it.
fn row_end(rope: &Rope, layout: &dyn Layout, at: usize) -> usize {
    let rows = layout.lines();
    let n = row_of(layout, at);
    let Some(row) = rows.get(n) else { return rope.len_bytes() };
    let end = row.end.min(rope.len_bytes());
    let wrapped = rows.get(n + 1).is_some_and(|next| next.start == row.end);
    if wrapped && end > row.start {
        let last = grapheme::prev(rope, end);
        if rope.byte_slice(last..end).chars().next().is_some_and(char::is_whitespace) {
            return last;
        }
    }
    end
}

/// Where `motion` takes the caret from `at`. `goal`: the x ↑ and ↓ keep
/// across rows of other lengths; other motions forget it.
pub fn moved(rope: &Rope, at: usize, motion: Motion, layout: &dyn Layout, goal: &mut Option<f32>) -> usize {
    let at = floor(rope, at);
    let to = motion.target(at, rope.len_bytes(), layout, goal, |step| match step {
        TextStep::Left => grapheme::prev(rope, at),
        TextStep::Right => grapheme::next(rope, at),
        TextStep::WordLeft => word_left(rope, at),
        TextStep::WordRight => word_right(rope, at),
        TextStep::LineEnd => row_end(rope, layout, at),
    });
    floor(rope, to)
}

/// What a double click at `at` picks: the word there (letters, digits,
/// `_`), else the letter.
pub fn word_at(rope: &Rope, at: usize) -> Range<usize> {
    let at = floor(rope, at);
    let mut start = at;
    while let Some((p, _)) = grapheme::letter_before(rope, start).filter(|l| in_word(l.1)) {
        start = p;
    }
    let mut end = at;
    while grapheme::first_char(rope, end).is_some_and(in_word) {
        end = grapheme::next(rope, end);
    }
    if start == end {
        return at..grapheme::next(rope, at);
    }
    start..end
}

/// What a triple click at `at` picks: its line with its line break.
pub fn line_at(rope: &Rope, at: usize) -> Range<usize> {
    let line = rope.byte_to_line(at.min(rope.len_bytes()));
    let start = rope.line_to_byte(line);
    let end = if line + 1 < rope.len_lines() { rope.line_to_byte(line + 1) } else { rope.len_bytes() };
    start..end
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_edit::Lines;

    fn go(text: &str, at: usize, motion: Motion) -> usize {
        moved(&Rope::from_str(text), at, motion, &Lines::plain(text), &mut None)
    }

    #[test]
    fn letters_and_words_go_as_in_every_field() {
        let t = "привет, мир_2 ok";
        assert_eq!(go(t, 0, Motion::Right), 2, "a whole letter");
        assert_eq!(go(t, 2, Motion::Left), 0);
        assert_eq!(go(t, 0, Motion::WordRight), 12, "to the end of «привет»");
        assert_eq!(go(t, 12, Motion::WordRight), 22, "over «, » and «мир_2»");
        assert_eq!(go(t, 23, Motion::WordLeft), 14);
        assert_eq!(go(t, t.len(), Motion::WordLeft), 23);
        assert_eq!(go(t, 0, Motion::WordLeft), 0);
        assert_eq!(go(t, 5, Motion::Right), 6, "from inside a letter: its start, then on");
        // The same as nova-edit's fields on every place.
        for t in [t, "и\u{306}од бои\u{306} 👍🏽 ok", "a👍🏽🇷🇺🇷🇺👨‍👩‍👧и\u{306}b, x_y\r\nz"] {
            let mut field = nova_edit::Field::new(t);
            for at in (0..=t.len()).filter(|&i| t.is_char_boundary(i)) {
                for m in [Motion::Left, Motion::Right, Motion::WordLeft, Motion::WordRight, Motion::LineStart, Motion::LineEnd] {
                    field.place(at, false);
                    field.go(m, false, &Lines::plain(t));
                    assert_eq!(go(t, at, m), field.caret(), "{m:?} from {at} in {t:?}");
                }
            }
        }
    }

    #[test]
    fn arrows_step_over_whole_letters() {
        let t = "a👍🏽🇷🇺🇷🇺👨‍👩‍👧и\u{306}b";
        let mut at = 0;
        let mut steps = vec![];
        while at < t.len() {
            at = go(t, at, Motion::Right);
            steps.push(at);
        }
        assert_eq!(steps.len(), 7, "a, thumb, two flags, family, й, b: {steps:?}");
        while at > 0 {
            let back = go(t, at, Motion::Left);
            assert_eq!(steps.pop(), Some(at));
            at = back;
        }
        assert!(steps.is_empty());
        assert_eq!(go(t, 1 + "👍".len(), Motion::Right), 1 + "👍🏽".len(), "from between the thumb and its tone: past it");
    }

    #[test]
    fn rows_and_the_ends() {
        let t = "one\ntwo three\n";
        assert_eq!(go(t, 5, Motion::Up), 1);
        assert_eq!(go(t, 1, Motion::Down), 5);
        assert_eq!(go(t, 5, Motion::LineEnd), 13);
        assert_eq!(go(t, 7, Motion::LineStart), 4);
        assert_eq!(go(t, 9, Motion::Down), t.len(), "from the last row: the end");
        assert_eq!((go(t, 6, Motion::Start), go(t, 0, Motion::End)), (0, t.len()));
    }

    #[test]
    fn clicks_pick_words_and_lines() {
        let r = Rope::from_str("let мир_2 = 1;\nnext");
        assert_eq!(word_at(&r, 6), 4..12, "«мир_2»");
        assert_eq!(word_at(&r, 13), 13..14, "off a word: the letter");
        let nfd = Rope::from_str("x бои\u{306} 👍🏽!");
        assert_eq!(word_at(&nfd, 3), 2..10, "«бой» with a combining breve");
        assert_eq!(word_at(&nfd, 11), 11..19, "off a word: the whole emoji");
        assert_eq!(line_at(&r, 3), 0..18, "with its line break");
        assert_eq!(line_at(&r, 19), 18..22);
    }
}
