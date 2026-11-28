// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where a caret may stand in a rope: between the letters a reader sees
//! (grapheme clusters — 👍🏽, 🇷🇺 and и with a combining breve are one
//! letter each), as `nova_edit::grapheme` has it for a string. The rope's
//! pieces are fed to `unicode-segmentation`'s `GraphemeCursor` one at a
//! time, as ropey's own example of stepping by graphemes does: a step
//! reads the pieces around the place, never the whole text.

use ropey::Rope;
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete};

/// The piece of `rope` holding byte `at` (the last one at the end) and
/// where it starts.
fn piece(rope: &Rope, at: usize) -> (&str, usize) {
    let (chunk, start, _, _) = rope.chunk_at_byte(at.min(rope.len_bytes()));
    (chunk, start)
}

/// Feeds the cursor the piece that ends at `end`, for the context it asked.
fn context(rope: &Rope, cursor: &mut GraphemeCursor, end: usize) {
    let (chunk, start) = piece(rope, end - 1);
    cursor.provide_context(chunk, start);
}

/// `at` on a character boundary: the start of the character it falls in.
pub(crate) fn char_floor(rope: &Rope, at: usize) -> usize {
    let at = at.min(rope.len_bytes());
    rope.char_to_byte(rope.byte_to_char(at))
}

/// Whether a letter starts (or the text ends) at `at`, a character boundary.
pub fn is_boundary(rope: &Rope, at: usize) -> bool {
    let mut cursor = GraphemeCursor::new(at, rope.len_bytes(), true);
    let (mut chunk, mut start) = piece(rope, at);
    loop {
        match cursor.is_boundary(chunk, start) {
            Ok(b) => return b,
            Err(GraphemeIncomplete::PreContext(end)) => context(rope, &mut cursor, end),
            // Asked for the piece before or after: never for is_boundary,
            // but a wrong answer is better than a loop.
            Err(GraphemeIncomplete::PrevChunk) if start > 0 => (chunk, start) = piece(rope, start - 1),
            Err(_) => return true,
        }
    }
}

/// The place before the letter that ends at `at`; 0 at the start.
pub fn prev(rope: &Rope, at: usize) -> usize {
    let at = floor(rope, at);
    let mut cursor = GraphemeCursor::new(at, rope.len_bytes(), true);
    let (mut chunk, mut start) = piece(rope, at.saturating_sub(1));
    loop {
        match cursor.prev_boundary(chunk, start) {
            Ok(b) => return b.unwrap_or(0),
            Err(GraphemeIncomplete::PrevChunk) if start > 0 => (chunk, start) = piece(rope, start - 1),
            Err(GraphemeIncomplete::PreContext(end)) => context(rope, &mut cursor, end),
            Err(_) => return char_floor(rope, at.saturating_sub(1)),
        }
    }
}

/// The place after the letter that starts at `at`; the end at the end.
pub fn next(rope: &Rope, at: usize) -> usize {
    let at = floor(rope, at);
    let len = rope.len_bytes();
    let mut cursor = GraphemeCursor::new(at, len, true);
    let (mut chunk, mut start) = piece(rope, at);
    loop {
        match cursor.next_boundary(chunk, start) {
            Ok(b) => return b.unwrap_or(len),
            Err(GraphemeIncomplete::NextChunk) if start + chunk.len() < len => (chunk, start) = piece(rope, start + chunk.len()),
            Err(GraphemeIncomplete::PreContext(end)) => context(rope, &mut cursor, end),
            Err(_) => return len,
        }
    }
}

/// `at` within the text, moved back to the start of the letter it falls
/// in (first to a character boundary, then to the letter's).
pub fn floor(rope: &Rope, at: usize) -> usize {
    let at = char_floor(rope, at);
    if is_boundary(rope, at) {
        return at;
    }
    let mut cursor = GraphemeCursor::new(at, rope.len_bytes(), true);
    let (mut chunk, mut start) = piece(rope, at.saturating_sub(1));
    loop {
        match cursor.prev_boundary(chunk, start) {
            Ok(b) => return b.unwrap_or(0),
            Err(GraphemeIncomplete::PrevChunk) if start > 0 => (chunk, start) = piece(rope, start - 1),
            Err(GraphemeIncomplete::PreContext(end)) => context(rope, &mut cursor, end),
            Err(_) => return at,
        }
    }
}

/// The first character of the letter starting at `at`.
pub(crate) fn first_char(rope: &Rope, at: usize) -> Option<char> {
    (at < rope.len_bytes()).then(|| rope.char(rope.byte_to_char(at)))
}

/// The first character of the letter ending at `at`, and where it starts.
pub(crate) fn letter_before(rope: &Rope, at: usize) -> Option<(usize, char)> {
    (at > 0).then(|| {
        let p = prev(rope, at);
        (p, rope.char(rope.byte_to_char(p)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const THUMB: &str = "👍🏽";
    const FLAG: &str = "🇷🇺";
    const FAMILY: &str = "👨‍👩‍👧";
    /// «й» as Mac file names keep it: и and a combining breve.
    const NFD_Y: &str = "и\u{306}";

    /// The places of `text` as nova-edit's fields have them.
    fn field_places(text: &str) -> Vec<usize> {
        nova_edit::grapheme::boundaries(text).collect()
    }

    /// A rope cut into many small pieces, so letters lie across them.
    fn chopped(text: &str) -> Rope {
        let mut b = ropey::RopeBuilder::new();
        let mut cut = 0;
        for (i, _) in text.char_indices().skip(1) {
            b.append(&text[cut..i]);
            cut = i;
        }
        b.append(&text[cut..]);
        b.finish()
    }

    #[test]
    fn letters_are_what_a_reader_sees_in_a_rope_as_in_a_field() {
        let one = format!("a{THUMB}{FLAG}{FLAG}{FAMILY}{NFD_Y}b\r\nй");
        let long = one.repeat(400);
        for text in [one.as_str(), long.as_str(), "", "plain ascii"] {
            for rope in [Rope::from_str(text), chopped(&text[..text.len().min(4000)])] {
                let t = rope.to_string();
                let want = field_places(&t);
                let mut at = 0;
                let mut got = vec![0];
                while at < rope.len_bytes() {
                    at = next(&rope, at);
                    got.push(at);
                }
                assert_eq!(got, want, "forward: {t:?}");
                let mut back = vec![];
                at = rope.len_bytes();
                loop {
                    back.push(at);
                    if at == 0 {
                        break;
                    }
                    at = prev(&rope, at);
                }
                back.reverse();
                assert_eq!(back, want, "backward");
                for i in (0..=t.len()).filter(|&i| t.is_char_boundary(i)) {
                    assert_eq!(floor(&rope, i), nova_edit::grapheme::floor(&t, i), "floor {i}");
                }
            }
        }
    }

    #[test]
    fn a_place_inside_a_letter_falls_back_to_its_start() {
        let r = Rope::from_str(&format!("x{THUMB}y{FLAG}{FLAG}"));
        assert_eq!(floor(&r, 2), 1, "inside the thumb's first code point");
        assert_eq!(floor(&r, 1 + "👍".len()), 1, "between the thumb and its skin tone");
        let second_flag = 1 + THUMB.len() + 1 + FLAG.len();
        assert_eq!(floor(&r, second_flag + 4), second_flag, "between the halves of the second flag");
        assert_eq!(floor(&r, 999), r.len_bytes());
        assert_eq!((first_char(&r, 1), letter_before(&r, 1 + THUMB.len())), (Some('👍'), Some((1, '👍'))));
        assert_eq!((first_char(&r, r.len_bytes()), letter_before(&r, 0)), (None, None));
    }
}
