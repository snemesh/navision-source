// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The rows of a text's start only: what a big text shows at once while
//! the whole of it is laid out on the worker (`crate::layout`). Lines are
//! laid out from the first until [`HEAD`] bytes are covered; a line that
//! goes on past them (a file of one long line) is read a window at a time
//! and stops at the first row that reaches past them. Rows end where the
//! whole layout ends them, so the head is the start of the whole.

use super::{line_text, rows, size, Glyphs, Wrap};
use nova_text::Rope;
use std::borrow::Cow;

/// Bytes of the text the head covers: many screens of rows, laid out in
/// well under a millisecond.
pub const HEAD: usize = 256 << 10;
/// Bytes read past where a long line's head stops: a row of the head must
/// end inside them to be known whole (a row is a window's width).
const SLACK: usize = 64 << 10;

impl Wrap {
    /// The rows of `text`'s first `bytes` (and the rest of the row they
    /// end in), `width` px wide; the whole text when it is no longer.
    pub fn head(text: &Rope, rev: u64, width: f32, g: &Glyphs, bytes: usize) -> Self {
        let max = Self::max(width, g);
        let mut w = Wrap::default();
        let mut n = 0;
        while n < text.len_lines() {
            let start = text.line_to_byte(n);
            if start > bytes && n > 0 {
                break;
            }
            let end = if n + 1 < text.len_lines() { text.line_to_byte(n + 1) - 1 } else { text.len_bytes() };
            if end <= bytes.saturating_add(SLACK) {
                let (start, line) = line_text(text, n);
                w.line_rows(&line, start, n as u32, max, g);
            } else {
                w.long_head(text, (start, end), n as u32, bytes, max, g);
                break;
            }
            n += 1;
        }
        w.key = Some((rev, size(width, g)));
        w.head = w.rows.last().is_none_or(|r| r.end < text.len_bytes()) && text.len_bytes() > 0;
        w
    }

    /// The rows of line `ln` (bytes `start..end`) up to the first that
    /// reaches past `bytes`: as many as are sure, read from a window of
    /// the line, never the whole of it.
    fn long_head(&mut self, text: &Rope, (start, end): (usize, usize), ln: u32, bytes: usize, max: f32, g: &Glyphs) {
        let to = text.char_to_byte(text.byte_to_char(bytes.max(start).saturating_add(SLACK).min(end)));
        let s = text.byte_slice(start..to);
        let line = s.as_str().map_or_else(|| Cow::Owned(s.to_string()), Cow::Borrowed);
        let lead = line.len() - line.trim_start_matches([' ', '\t']).len();
        let hang = rows::hang(&line[..lead], max, g);
        let (mut row, mut first) = (0, true);
        // Only rows the window ends: the last piece of it may go on in the line.
        while let Some(c) = rows::cut(&line[row..], if first { max } else { max - hang }, g) {
            self.push(start + row..start + row + c, if first { 0.0 } else { hang }, ln, first);
            (row, first) = (row + c, false);
            if start + row > bytes {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same_start(head: &Wrap, whole: &Wrap) {
        let n = head.rows.len();
        assert!(n > 0 && n <= whole.rows.len());
        assert_eq!((&head.rows[..], &head.hang[..], &head.line[..]), (&whole.rows[..n], &whole.hang[..n], &whole.line[..n]));
    }

    #[test]
    fn the_head_of_many_lines_is_the_start_of_the_whole() {
        let g = Glyphs::new(10.0);
        let text = Rope::from_str(&"  a line of words that wraps somewhere\tи ещё 👍🏽\n\n".repeat(400));
        let whole = Wrap::build(&text, 1, 150.0, &g);
        let head = Wrap::head(&text, 1, 150.0, &g, 1000);
        same_start(&head, &whole);
        assert!(head.is_head() && !whole.is_head() && head.rows.len() < whole.rows.len());
        assert!(head.rows.last().unwrap().end >= 1000, "it covers what it was asked to");
        assert!(head.fits(1, size(150.0, &g)));
    }

    #[test]
    fn the_head_of_one_long_line_reads_only_its_start() {
        let g = Glyphs::new(10.0);
        for line in ["word ".repeat(200_000), "жук ".repeat(100_000), "x".repeat(300_000)] {
            let text = Rope::from_str(&line);
            let whole = Wrap::build(&text, 1, 200.0, &g);
            let head = Wrap::head(&text, 1, 200.0, &g, 4096);
            same_start(&head, &whole);
            assert!(head.is_head(), "{}", &line[..10]);
            let end = head.rows.last().unwrap().end;
            assert!((4096..4096 + 64).contains(&end), "stops just past what was asked: {end}");
        }
    }

    #[test]
    fn a_short_text_is_its_own_head_whole() {
        let g = Glyphs::new(10.0);
        for s in ["", "one\ntwo\n", "  a b c d e f g h i j k l m n o p q r s t u v w x y z"] {
            let text = Rope::from_str(s);
            let (head, whole) = (Wrap::head(&text, 3, 120.0, &g, HEAD), Wrap::build(&text, 3, 120.0, &g));
            assert!(!head.is_head(), "{s:?}");
            assert_eq!((&head.rows, &head.hang, &head.line), (&whole.rows, &whole.hang, &whole.line), "{s:?}");
        }
    }
}
