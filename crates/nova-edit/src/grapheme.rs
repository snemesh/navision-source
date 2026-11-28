// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where a caret may stand: between the letters a reader sees (grapheme
//! clusters — 👍🏽, 🇷🇺 and и with a combining breve are one letter each),
//! and the x of those places from a line's shaped glyphs.

use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

/// Every place between letters of `text`, its start and end included (an
/// empty text has one: 0).
pub fn boundaries(text: &str) -> impl Iterator<Item = usize> + '_ {
    text.grapheme_indices(true).map(|(i, _)| i).chain(std::iter::once(text.len()))
}

/// The place before the letter that ends at `at`; 0 at the start.
pub fn prev(text: &str, at: usize) -> usize {
    let at = floor(text, at);
    GraphemeCursor::new(at, text.len(), true).prev_boundary(text, 0).ok().flatten().unwrap_or(0)
}

/// The place after the letter that starts at `at`; the end at the end.
pub fn next(text: &str, at: usize) -> usize {
    let at = floor(text, at);
    GraphemeCursor::new(at, text.len(), true).next_boundary(text, 0).ok().flatten().unwrap_or(text.len())
}

/// `at` within the text, moved back to the start of the letter it falls
/// in (first to a character boundary, then to the letter's).
pub fn floor(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    let mut cursor = GraphemeCursor::new(at, text.len(), true);
    match cursor.is_boundary(text, 0) {
        Ok(true) => at,
        _ => cursor.prev_boundary(text, 0).ok().flatten().unwrap_or(0),
    }
}

/// A shaped glyph as the caret sees it: the bytes of its cluster in the
/// line, where it starts and how far it advances, and whether it runs
/// right to left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    pub start: usize,
    pub end: usize,
    pub x: f32,
    pub w: f32,
    pub rtl: bool,
}

/// The x of every place between letters of one line `text`, shaped once
/// into `glyphs` and `width` wide: (byte, x) in the text's order. A glyph
/// over several letters (a ligature) shares its advance among them; a
/// letter of several glyphs (a mark over its base) stands at the first.
pub fn stops(text: &str, glyphs: &[Glyph], width: f32) -> Vec<(usize, f32)> {
    let bounds: Vec<usize> = boundaries(text).collect();
    let mut xs: Vec<Option<f32>> = vec![None; bounds.len()];
    // Where the glyph that ends at a place leaves off, for places no glyph starts.
    let mut after: Vec<Option<f32>> = vec![None; bounds.len()];
    for g in glyphs {
        let (a, z) = (bounds.partition_point(|&b| b < g.start), bounds.partition_point(|&b| b < g.end));
        let n = (z - a).max(1) as f32;
        for (k, x) in xs[a..z].iter_mut().enumerate() {
            let f = k as f32 / n;
            let at = if g.rtl { g.x + g.w * (1.0 - f) } else { g.x + g.w * f };
            *x = Some(x.map_or(at, |was| if g.rtl { was.max(at) } else { was.min(at) }));
        }
        if let Some(end) = after.get_mut(z).filter(|_| bounds.get(z) == Some(&g.end)) {
            *end = Some(if g.rtl { g.x } else { g.x + g.w });
        }
    }
    if let Some(end) = xs.last_mut() {
        end.get_or_insert(width);
    }
    // A place no glyph starts (a line break, an unshaped letter) stands
    // where the glyph before it ends, else where the place before it does.
    let mut last = 0.0;
    bounds
        .into_iter()
        .zip(xs.into_iter().zip(after))
        .map(|(b, (x, after))| {
            last = x.or(after).unwrap_or(last);
            (b, last)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const THUMB: &str = "👍🏽";
    const FLAG: &str = "🇷🇺";
    const FAMILY: &str = "👨‍👩‍👧";
    /// «й» as Mac file names keep it: и and a combining breve.
    const NFD_Y: &str = "и\u{306}";

    #[test]
    fn letters_are_what_a_reader_sees() {
        for one in [THUMB, FLAG, FAMILY, NFD_Y] {
            assert_eq!(boundaries(one).collect::<Vec<_>>(), [0, one.len()], "{one:?}");
            assert_eq!(prev(one, one.len()), 0);
            assert_eq!(next(one, 0), one.len());
        }
        let t = format!("a{FLAG}{FLAG}b");
        assert_eq!(boundaries(&t).collect::<Vec<_>>(), [0, 1, 1 + FLAG.len(), 1 + 2 * FLAG.len(), t.len()], "two flags, not four halves");
        assert_eq!(boundaries("").collect::<Vec<_>>(), [0]);
        assert_eq!(prev("ab", 0), 0);
        assert_eq!(next("ab", 2), 2);
    }

    #[test]
    fn a_place_inside_a_letter_falls_back_to_its_start() {
        let t = format!("x{THUMB}y");
        assert_eq!(floor(&t, 2), 1, "inside the thumb's first code point");
        assert_eq!(floor(&t, 1 + "👍".len()), 1, "between the thumb and its skin tone");
        assert_eq!(floor(&t, 1 + THUMB.len()), 1 + THUMB.len());
        assert_eq!(floor(&t, 999), t.len());
        let y = format!("й{NFD_Y}");
        assert_eq!(floor(&y, "й".len() + "и".len()), "й".len(), "between и and its breve");
    }

    #[test]
    fn stops_come_from_one_shaping() {
        // "ab" and a ligature "fi", then a letter of two glyphs.
        let text = format!("abfi{NFD_Y}");
        let glyph = |start, end, x, w| Glyph { start, end, x, w, rtl: false };
        let glyphs = [glyph(0, 1, 0.0, 10.0), glyph(1, 2, 10.0, 10.0), glyph(2, 4, 20.0, 16.0), glyph(4, 6, 36.0, 10.0), glyph(4, 6, 38.0, 0.0)];
        let stops = stops(&text, &glyphs, 46.0);
        assert_eq!(stops, [(0, 0.0), (1, 10.0), (2, 20.0), (3, 28.0), (4, 36.0), (text.len(), 46.0)]);
        let rtl = [Glyph { start: 0, end: 2, x: 10.0, w: 10.0, rtl: true }, Glyph { start: 2, end: 4, x: 0.0, w: 10.0, rtl: true }];
        assert_eq!(super::stops("אב", &rtl, 20.0)[..2], [(0, 20.0), (2, 10.0)], "right to left: a letter starts at its right");
        assert_eq!(super::stops("a\u{0}", &[glyph(0, 1, 0.0, 8.0)], 8.0), [(0, 0.0), (1, 8.0), (2, 8.0)], "an unshaped letter stands where the one before ends");
    }
}
