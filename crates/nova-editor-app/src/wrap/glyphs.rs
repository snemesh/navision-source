// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How wide letters are in the editor's monospace: one advance for
//! ASCII, tabs to the next stop of [`TAB`] advances, what the window
//! measured for the rest ([`Glyphs::learn`]) and two advances for wide
//! ones until then; and a line's letters as a reader sees them
//! (graphemes, [`letters`]), each as wide as its first character.

use std::collections::HashMap;
use unicode_segmentation::{GraphemeIndices, UnicodeSegmentation};

/// Advances between tab stops.
pub const TAB: usize = 4;
/// Letters measured are kept up to this many.
const MEASURED: usize = 4096;
/// Widths of letters in the editor's monospace, logical px.
#[derive(Debug, Clone)]
pub struct Glyphs {
    pub(super) advance: f32,
    measured: HashMap<char, f32>,
    /// Goes up whenever a letter's width changes: rows laid out with an
    /// older one may break elsewhere now.
    version: u64,
}

impl Glyphs {
    pub fn new(advance: f32) -> Self {
        Self { advance: advance.max(1.0), measured: HashMap::new(), version: 0 }
    }

    pub fn advance(&self) -> f32 {
        self.advance
    }

    /// The font changed: every letter is measured again.
    pub fn set_advance(&mut self, advance: f32) {
        if (advance - self.advance).abs() > 0.01 {
            let version = self.version + 1;
            *self = Self { version, ..Self::new(advance) };
        }
    }

    /// Which widths these are: another version lays a text out anew.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Whether `c`'s width is known without measuring it.
    pub fn knows(&self, c: char) -> bool {
        plain(c) || c == '\t' || c.is_control() || self.measured.contains_key(&c)
    }

    /// `c` measured `w` wide; true when that is not what was assumed (the
    /// text must be laid out again).
    pub fn learn(&mut self, c: char, w: f32) -> bool {
        let before = self.width(c);
        if self.measured.len() >= MEASURED {
            self.measured.clear();
        }
        self.measured.insert(c, w);
        let changed = (before - w).abs() > 0.25;
        self.version += u64::from(changed);
        changed
    }

    /// How wide `c` is, `x` px into its row (a tab reaches the next stop).
    pub fn step(&self, c: char, x: f32) -> f32 {
        if c == '\t' {
            let stop = self.advance * TAB as f32;
            return stop - x.rem_euclid(stop);
        }
        self.width(c)
    }

    fn width(&self, c: char) -> f32 {
        if plain(c) || c.is_control() {
            return self.advance;
        }
        self.measured.get(&c).copied().unwrap_or_else(|| self.advance * guess(c))
    }
}

fn plain(c: char) -> bool {
    (' '..='~').contains(&c)
}

/// Advances a letter takes until it is measured.
fn guess(c: char) -> f32 {
    match c as u32 {
        0x300..=0x36F | 0x200B..=0x200F | 0xFE00..=0xFE0F => 0.0,
        0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1F64F | 0x1F900..=0x1F9FF | 0x20000..=0x3FFFD => 2.0,
        _ => 1.0,
    }
}

/// The letters of a line: where each starts and its text. A line of
/// ASCII is read by bytes (every byte a letter, but for `\r\n`, which no
/// line holds), anything else by graphemes.
pub(super) enum Letters<'a> {
    Ascii(&'a str, usize),
    Mixed(GraphemeIndices<'a>),
}

pub(super) fn letters(s: &str) -> Letters<'_> {
    if s.is_ascii() { Letters::Ascii(s, 0) } else { Letters::Mixed(s.grapheme_indices(true)) }
}

impl<'a> Iterator for Letters<'a> {
    type Item = (usize, &'a str);

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Letters::Ascii(s, i) => {
                let at = *i;
                (at < s.len()).then(|| {
                    *i += 1;
                    (at, &s[at..at + 1])
                })
            }
            Letters::Mixed(g) => g.next(),
        }
    }
}

/// The character a letter's width is the width of.
pub(super) fn first(letter: &str) -> char {
    letter.chars().next().unwrap_or(' ')
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_of_ascii_and_of_the_rest() {
        assert_eq!(letters("ab").collect::<Vec<_>>(), [(0, "a"), (1, "b")]);
        assert_eq!(letters("a👍🏽").map(|l| l.1).collect::<Vec<_>>(), ["a", "👍🏽"]);
        assert_eq!((first("👍🏽"), first("")), ('👍', ' '));
        let g = Glyphs::new(10.0);
        assert_eq!((g.step('\t', 15.0), g.step('a', 0.0), g.step('\u{306}', 0.0)), (25.0, 10.0, 0.0));
    }

    #[test]
    fn the_version_moves_only_when_a_width_does() {
        let mut g = Glyphs::new(10.0);
        let v = g.version();
        assert!(!g.learn('ж', 10.0), "measured as guessed");
        assert_eq!(g.version(), v);
        assert!(g.learn('漢', 18.0));
        let v = g.version();
        assert!(v > 0);
        g.set_advance(10.0);
        assert_eq!(g.version(), v, "the same font");
        g.set_advance(12.0);
        assert!(g.version() > v && g.advance() == 12.0, "another font: widths anew, the version on");
    }
}
