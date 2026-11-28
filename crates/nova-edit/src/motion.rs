// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the caret goes: by letters (grapheme clusters, [`crate::grapheme`]),
//! words, lines as drawn and to the ends of the text; and what a double or
//! a triple click picks.

use crate::grapheme::{self, floor};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// A way to move the caret (or the end of the selection, with Shift).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    /// ⌥← or Ctrl+←: to the start of this or the previous word.
    WordLeft,
    /// ⌥→ or Ctrl+→: to the end of this or the next word.
    WordRight,
    /// ⌘← or Home: the start of the line as drawn.
    LineStart,
    /// ⌘→ or End: its end.
    LineEnd,
    /// The line above as drawn, keeping the caret's x; from the first line,
    /// the start of the text.
    Up,
    /// The line below; from the last, the end of the text.
    Down,
    /// ⌘↑ or Ctrl+Home: the start of the text.
    Start,
    /// ⌘↓ or Ctrl+End: its end.
    End,
}

/// Motions whose target depends on the storage and its grapheme boundaries.
#[derive(Clone, Copy)]
pub enum TextStep { Left, Right, WordLeft, WordRight, LineEnd }

impl Motion {
    /// Resolve a caret motion from a grapheme boundary. The storage supplies the
    /// text-dependent steps. Field and rope share the row geometry and goal x.
    pub fn target(self, at: usize, len: usize, layout: &dyn Layout, goal: &mut Option<f32>, step: impl FnOnce(TextStep) -> usize) -> usize {
        let target = match self {
            Self::Start => 0,
            Self::End => len,
            Self::LineStart => layout.lines().get(layout.row_at(at)).map_or(0, |line| line.start),
            Self::Left => step(TextStep::Left),
            Self::Right => step(TextStep::Right),
            Self::WordLeft => step(TextStep::WordLeft),
            Self::WordRight => step(TextStep::WordRight),
            Self::LineEnd => step(TextStep::LineEnd),
            Self::Up | Self::Down => return layout.vertical(at, self == Self::Down, len, goal),
        };
        *goal = None;
        target
    }
}

/// The text as drawn: its lines and where the letters stand on them.
pub trait Layout {
    /// The lines as byte ranges of the text, in order. A wrapped line ends
    /// where the next begins; after a line break the `\n` lies between two.
    fn lines(&self) -> &[Range<usize>];
    /// The x of the place `at` on line `n`.
    fn x(&self, n: usize, at: usize) -> f32;
    /// The place on line `n` nearest to `x`.
    fn at(&self, n: usize, x: f32) -> usize;

    /// The row at a byte offset, preferring the next row at a soft wrap.
    fn row_at(&self, at: usize) -> usize {
        self.lines().partition_point(|line| line.start <= at).saturating_sub(1)
    }

    /// Vertical movement keeps the original x through short rows.
    fn vertical(&self, at: usize, down: bool, end: usize, goal: &mut Option<f32>) -> usize {
        let row = self.row_at(at);
        let x = *goal.get_or_insert_with(|| self.x(row, at));
        if down {
            if row + 1 >= self.lines().len() { end } else { self.at(row + 1, x) }
        } else if row == 0 {
            0
        } else {
            self.at(row - 1, x)
        }
    }
}

/// Lines with the x of every place a caret can stand on them, as a field
/// measured them; lines it did not measure have no places and send the
/// caret to their start.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lines {
    ranges: Vec<Range<usize>>,
    /// Per line: (byte index, x), left to right.
    stops: Vec<Vec<(usize, f32)>>,
}

impl Lines {
    /// Lines and their stops (missing stops: an empty list).
    pub fn new(ranges: Vec<Range<usize>>, mut stops: Vec<Vec<(usize, f32)>>) -> Self {
        stops.resize(ranges.len(), Vec::new());
        Self { ranges, stops }
    }

    /// The text's own lines, nothing wrapped, every letter one wide: ↑ and ↓
    /// keep the column. For a field nobody measured.
    pub fn plain(text: &str) -> Self {
        let mut ranges = Vec::new();
        let mut stops = Vec::new();
        let mut start = 0;
        for line in text.split('\n') {
            let s: Vec<(usize, f32)> = grapheme::boundaries(line).enumerate().map(|(n, i)| (start + i, n as f32)).collect();
            ranges.push(start..start + line.len());
            stops.push(s);
            start += line.len() + 1;
        }
        Self { ranges, stops }
    }
}

impl Layout for Lines {
    fn lines(&self) -> &[Range<usize>] {
        &self.ranges
    }

    fn x(&self, n: usize, at: usize) -> f32 {
        let stops = self.stops.get(n).map(Vec::as_slice).unwrap_or_default();
        stops.iter().rev().find(|s| s.0 <= at).or(stops.first()).map_or(0.0, |s| s.1)
    }

    fn at(&self, n: usize, x: f32) -> usize {
        let Some(range) = self.ranges.get(n) else { return 0 };
        let stops = self.stops.get(n).map(Vec::as_slice).unwrap_or_default();
        stops.iter().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map_or(range.start, |s| s.0)
    }
}

/// The line `at` is on: the last starting at or before it (at a wrap, the
/// next line's start).
pub(crate) fn line_of(layout: &dyn Layout, at: usize) -> usize {
    layout.row_at(at)
}

/// Where `motion` takes the caret from `at`. `goal`: the x that ↑ and ↓
/// keep across lines of other lengths; other motions forget it.
pub(crate) fn moved(text: &str, at: usize, motion: Motion, layout: &dyn Layout, goal: &mut Option<f32>) -> usize {
    let at = floor(text, at);
    let to = motion.target(at, text.len(), layout, goal, |step| match step {
        TextStep::Left => grapheme::prev(text, at),
        TextStep::Right => grapheme::next(text, at),
        TextStep::WordLeft => word_left(text, at),
        TextStep::WordRight => word_right(text, at),
        TextStep::LineEnd => line_end(text, layout, at),
    });
    floor(text, to)
}

/// Letters of words for ⌥← and ⌥→: a letter (grapheme) whose first
/// character is a letter, a digit or `_` (a combining mark goes with it).
fn in_word(g: &str) -> bool {
    g.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_')
}

/// Back over letters outside words, then over those `inside`: where that stops.
fn back_over(text: &str, at: usize, inside: impl Fn(&str) -> bool) -> usize {
    let mut letters = text[..at].grapheme_indices(true).rev().peekable();
    let mut to = at;
    while let Some((i, _)) = letters.next_if(|(_, g)| !inside(g)) {
        to = i;
    }
    while let Some((i, _)) = letters.next_if(|(_, g)| inside(g)) {
        to = i;
    }
    to
}

/// On over letters outside words, then over those `inside`: where that stops.
fn on_over(text: &str, at: usize, inside: impl Fn(&str) -> bool) -> usize {
    let mut letters = text[at..].grapheme_indices(true).peekable();
    let mut to = at;
    while let Some((i, g)) = letters.next_if(|(_, g)| !inside(g)) {
        to = at + i + g.len();
    }
    while let Some((i, g)) = letters.next_if(|(_, g)| inside(g)) {
        to = at + i + g.len();
    }
    to
}

fn word_left(text: &str, at: usize) -> usize {
    back_over(text, at, in_word)
}

fn word_right(text: &str, at: usize) -> usize {
    on_over(text, at, in_word)
}

/// The run of letters `inside` around `at`; off one, the letter at `at`.
fn run_at(text: &str, at: usize, inside: impl Fn(&str) -> bool) -> Range<usize> {
    let start = text[..at].grapheme_indices(true).rev().take_while(|(_, g)| inside(g)).last().map_or(at, |(i, _)| i);
    let end = text[at..].grapheme_indices(true).take_while(|(_, g)| inside(g)).last().map_or(at, |(i, g)| at + i + g.len());
    if start == end {
        return at..grapheme::next(text, at);
    }
    start..end
}

/// The end of `at`'s line. A line that wrapped at a space ends before the
/// space, so the caret stays on it rather than at the next line's start.
fn line_end(text: &str, layout: &dyn Layout, at: usize) -> usize {
    let lines = layout.lines();
    let n = line_of(layout, at);
    let Some(line) = lines.get(n) else { return text.len() };
    let end = line.end.min(text.len());
    let wrapped = lines.get(n + 1).is_some_and(|next| next.start == line.end);
    match text.get(line.start..end).and_then(|t| t.char_indices().next_back()) {
        Some((i, c)) if wrapped && c.is_whitespace() => line.start + i,
        _ => end,
    }
}

/// What a double click at `at` picks: a word with what paths and commands
/// are made of (`~/format.sh`, `user@host:22`), without a full stop, colon
/// or comma after it. Off a word, the letter at `at`.
pub fn word_at(text: &str, at: usize) -> Range<usize> {
    let at = floor(text, at);
    let inside = |g: &str| g.chars().next().is_some_and(|c| c.is_alphanumeric() || "_-./~@#%+=:$".contains(c));
    let run = run_at(text, at, inside);
    let end = run.start + text[run.clone()].trim_end_matches(['.', ':', ',']).len();
    if end == run.start {
        return at..grapheme::next(text, at);
    }
    run.start..end
}

/// What a double click at `at` picks in a name or a search: letters and
/// digits as ⌥← and ⌥→ step over them, so `report` of `report-2024.pdf`.
/// Off a word, the letter at `at`.
pub fn plain_word_at(text: &str, at: usize) -> Range<usize> {
    run_at(text, floor(text, at), in_word)
}

/// What a triple click at `at` picks: its line between line breaks.
pub fn line_at(text: &str, at: usize) -> Range<usize> {
    let at = floor(text, at);
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    start..end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(text: &str, at: usize, motion: Motion) -> usize {
        moved(text, at, motion, &Lines::plain(text), &mut None)
    }

    #[test]
    fn letters_step_over_whole_characters() {
        let t = "Привет";
        assert_eq!(go(t, 4, Motion::Left), 2);
        assert_eq!(go(t, 4, Motion::Right), 6);
        assert_eq!(go(t, 0, Motion::Left), 0, "nowhere to go");
        assert_eq!(go(t, t.len(), Motion::Right), t.len());
        assert_eq!(go(t, 3, Motion::Right), 4, "a place inside a letter falls back to its start");
    }

    #[test]
    fn words_step_like_option_arrows_on_a_mac() {
        let t = "sudo bash ~/format.sh, потом";
        assert_eq!(&t[..go(t, t.len(), Motion::WordLeft)], "sudo bash ~/format.sh, ");
        let at = "sudo bash ~/format.sh".len();
        assert_eq!(&t[..go(t, at, Motion::WordLeft)], "sudo bash ~/format.");
        assert_eq!(&t[..go(t, 0, Motion::WordRight)], "sudo");
        assert_eq!(&t[..go(t, 4, Motion::WordRight)], "sudo bash");
        assert_eq!(&t[..go(t, "sudo bash".len(), Motion::WordRight)], "sudo bash ~/format");
        assert_eq!(go(t, 0, Motion::WordLeft), 0);
        assert_eq!(go(t, t.len(), Motion::WordRight), t.len());
    }

    #[test]
    fn lines_and_the_text_have_ends() {
        let t = "one\ntwo\nthree";
        let at = "one\ntw".len();
        assert_eq!(&t[go(t, at, Motion::LineStart)..], "two\nthree");
        assert_eq!(&t[..go(t, at, Motion::LineEnd)], "one\ntwo");
        assert_eq!(go(t, at, Motion::Start), 0);
        assert_eq!(go(t, at, Motion::End), t.len());
    }

    #[test]
    fn up_and_down_keep_the_column_across_short_lines() {
        let t = "long line\nab\nanother";
        let lines = Lines::plain(t);
        let mut goal = None;
        let at = "long li".len();
        let down = moved(t, at, Motion::Down, &lines, &mut goal);
        assert_eq!(&t[..down], "long line\nab", "a short line: its end");
        let down = moved(t, down, Motion::Down, &lines, &mut goal);
        assert_eq!(&t[..down], "long line\nab\nanother", "the column comes back: 7");
        let up = moved(t, down, Motion::Up, &lines, &mut goal);
        assert_eq!(&t[..up], "long line\nab");
        assert_eq!(moved(t, 3, Motion::Up, &lines, &mut None), 0, "up from the first line: the start");
        assert_eq!(moved(t, down, Motion::Down, &lines, &mut None), t.len(), "down from the last: the end");
        moved(t, down, Motion::Left, &lines, &mut goal);
        assert_eq!(goal, None, "other motions forget the column");
    }

    #[test]
    fn a_wrapped_line_ends_before_the_space_it_broke_at() {
        // "one two three" drawn as "one two " and "three".
        let t = "one two three";
        let lines = Lines::new(vec![0..8, 8..13], vec![]);
        assert_eq!(moved(t, 2, Motion::LineEnd, &lines, &mut None), 7);
        assert_eq!(moved(t, 8, Motion::LineStart, &lines, &mut None), 8, "the wrap point is the next line's start");
        assert_eq!(moved(t, 9, Motion::LineEnd, &lines, &mut None), 13);
        assert_eq!(moved(t, 9, Motion::Up, &lines, &mut None), 0, "an unmeasured line: its start");
    }

    #[test]
    fn measured_lines_find_the_nearest_place() {
        let lines = Lines::new(vec![0..3, 4..6], vec![vec![(0, 0.0), (1, 8.0), (2, 15.0), (3, 25.0)], vec![(4, 0.0), (5, 12.0), (6, 20.0)]]);
        assert_eq!(lines.x(0, 2), 15.0);
        assert_eq!(lines.at(0, 19.0), 2);
        assert_eq!(lines.at(1, 100.0), 6);
        assert_eq!(lines.at(5, 1.0), 0, "no such line");
    }

    #[test]
    fn a_double_click_picks_a_word_or_a_whole_path() {
        let t = "Запусти sudo bash ~/format.sh: готово.";
        let pick = |at: usize| &t[word_at(t, at)];
        assert_eq!(pick("Запусти sudo bash ~/for".len()), "~/format.sh");
        assert_eq!(pick(4), "Запусти");
        assert_eq!(pick(t.len() - 3), "готово");
        assert_eq!(pick("Запусти sudo bash ~/format.sh:".len()), "~/format.sh", "just after a word: that word");
        assert_eq!(&"a  b"[word_at("a  b", 2)], " ", "between words: the letter there");
        assert_eq!(word_at("", 0), 0..0);
    }

    #[test]
    fn a_double_click_in_a_name_picks_a_plain_word() {
        let t = "отчёт-2024.pdf";
        let pick = |at: usize| &t[plain_word_at(t, at)];
        assert_eq!(pick(2), "отчёт");
        assert_eq!(pick("отчёт".len()), "отчёт", "just after a word: that word");
        assert_eq!(pick("отчёт-20".len()), "2024");
        assert_eq!(pick(t.len()), "pdf");
        assert_eq!(&"a  b"[plain_word_at("a  b", 2)], " ", "between words: the letter there");
        assert_eq!(plain_word_at("", 0), 0..0);
    }

    #[test]
    fn a_triple_click_picks_the_line() {
        let t = "first\nsecond line\nthird";
        assert_eq!(&t[line_at(t, 9)], "second line");
        assert_eq!(&t[line_at(t, 0)], "first");
        assert_eq!(&t[line_at(t, t.len())], "third");
    }

    #[test]
    fn arrows_step_over_whole_letters() {
        let t = "a👍🏽🇷🇺👨‍👩‍👧и\u{306}b";
        let mut at = 0;
        let mut steps = vec![];
        while at < t.len() {
            at = go(t, at, Motion::Right);
            steps.push(at);
        }
        assert_eq!(steps.len(), 6, "a, thumb, flag, family, й, b: {steps:?}");
        while at > 0 {
            let back = go(t, at, Motion::Left);
            assert_eq!(steps.pop(), Some(at));
            at = back;
        }
        assert!(steps.is_empty());
        assert_eq!(go(t, 2, Motion::Right), 1 + "👍🏽".len(), "from inside the thumb: past it");
    }

    #[test]
    fn words_keep_combining_letters_and_skip_emoji() {
        // «йод» and «бой» with й as и and a breve (NFD, as in Mac file names).
        let t = "и\u{306}од бои\u{306} 👍🏽 ok";
        assert_eq!(&t[..go(t, 0, Motion::WordRight)], "и\u{306}од");
        let boy = "и\u{306}од бои\u{306}".len();
        assert_eq!(&t[go(t, boy, Motion::WordLeft)..boy], "бои\u{306}");
        assert_eq!(&t[..go(t, boy, Motion::WordRight)], t, "over the thumb to the end of ok");
        assert_eq!(&t[plain_word_at(t, 1)], "и\u{306}од", "a double click on й");
        assert_eq!(&t[word_at(t, t.find('👍').unwrap())], "👍🏽", "off a word: the whole emoji");
        assert_eq!(Lines::plain("👍🏽ab").x(0, "👍🏽".len()), 1.0, "an emoji is one column");
    }
}
