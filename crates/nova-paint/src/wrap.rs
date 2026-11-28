// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Greedy word wrap to a width, the one every app and the shell use: text
//! breaks after a space, and a word wider than a whole line is split
//! between letters (never inside one: 👍🏽) instead of being cut, so no text
//! is lost and nothing runs past the edge. Only a line limit cuts: the last
//! line it allows ends with «…».
//!
//! Measuring is incremental: each word is measured once and a line's width
//! is the sum of its words and spaces (a word split between letters is
//! shaped once, [`Measure::caret_stops`]), not the whole line again after
//! every word.

use crate::{Measure, TextStyle};
use std::ops::Range;

/// Byte ranges of `line` (one paragraph, no line breaks) wrapped at `max`:
/// greedy by words, broken after a space (the spaces stay at the end of
/// the line before), a word wider than a line split after its last «/»
/// that fits (a path breaks between its folders), else between letters; so
/// is a word that does not fit beside the line's indentation (the
/// indentation is never a blank line of its own). The
/// ranges follow each other and cover all of `line`; an empty `line` is one
/// empty range.
pub fn ranges(line: &str, max: f32, style: &TextStyle, m: &mut dyn Measure) -> Vec<Range<usize>> {
    if line.is_empty() || m.text_width(line, style) <= max {
        return std::iter::once(0..line.len()).collect();
    }
    let space = m.text_width(" ", style);
    let mut out = Vec::new();
    // The line being filled is `line[start..end]`, `run` wide with its
    // trailing spaces; `end` is always where the next piece begins.
    let (mut start, mut end, mut run) = (0, 0, 0.0);
    for piece in line.split_inclusive(' ') {
        let word = piece.trim_end_matches(' ');
        let gaps = (piece.len() - word.len()) as f32 * space;
        let (at, piece_end) = (end, end + piece.len());
        if word.is_empty() {
            (end, run) = (piece_end, run + gaps);
            continue;
        }
        let w = m.text_width(word, style);
        if run + w <= max {
            (end, run) = (piece_end, run + w + gaps);
            continue;
        }
        // An indentation is not a line of its own: the word that does not
        // fit beside it starts on its line, in the room it leaves.
        let indent = if line.as_bytes()[start..end].iter().all(|&b| b == b' ') { run } else { 0.0 };
        if end > start && indent == 0.0 {
            out.push(start..end);
            start = end;
        }
        if w <= max && indent == 0.0 {
            (end, run) = (piece_end, w + gaps);
            continue;
        }
        // Wider than a line: as many letters as fit on each, at least one.
        let stops = m.caret_stops(word, style);
        let mut from = 0;
        loop {
            let base = stops[from].1;
            let room = if from == 0 { max - indent } else { max };
            let fit = stops[from + 1..].partition_point(|&(_, x)| x - base <= room);
            let to = from + fit.max(1);
            // A path breaks after a «/», as UAX #14 lets it (class SY).
            let to = if to < stops.len() - 1 { (from + 2..=to).rev().find(|&k| word.as_bytes()[stops[k].0 - 1] == b'/').unwrap_or(to) } else { to };
            if to >= stops.len() - 1 {
                (end, run) = (piece_end, stops[stops.len() - 1].1 - base + gaps);
                break;
            }
            out.push(start..at + stops[to].0);
            (start, from) = (at + stops[to].0, to);
        }
    }
    if start < line.len() {
        out.push(start..line.len());
    }
    out
}

/// Lines of text wrapped by [`lines`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Wrapped {
    pub lines: Vec<String>,
    /// Some of the text did not fit the limit; the last line ends with «…».
    pub cut: bool,
}

/// `text` in lines at most `max` wide ([`ranges`]), at most `limit` of
/// them (`usize::MAX`: no limit). Each of its own lines starts a new one;
/// blank lines between paragraphs are kept, one at most, and none at the
/// start or the end. Spaces stay as written (indentation shows), the
/// trailing ones of a line dropped; tabs count as a space. When there is
/// more than `limit` lines, the last one shown ends with «…».
pub fn lines(text: &str, max: f32, limit: usize, style: &TextStyle, m: &mut dyn Measure) -> Wrapped {
    let mut out: Vec<String> = Vec::new();
    let mut cut = false;
    'paras: for para in text.split('\n') {
        let para = para.trim_end();
        let para: std::borrow::Cow<str> = if para.contains(is_breaking_space) {
            para.chars().map(|c| if is_breaking_space(c) { ' ' } else { c }).collect::<String>().into()
        } else {
            para.into()
        };
        if para.is_empty() {
            if out.last().is_some_and(|l| !l.is_empty()) && out.len() < limit {
                out.push(String::new());
            }
            continue;
        }
        for r in ranges(&para, max, style, m) {
            if out.len() >= limit {
                cut = true;
                break 'paras;
            }
            out.push(para[r].trim_end().to_owned());
        }
    }
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    if let Some(last) = out.last_mut().filter(|_| cut) {
        *last = m.ellipsize(&format!("{last}…"), max, style);
    }
    Wrapped { lines: out, cut }
}

/// A blank other than « » that a line may break at, so it becomes one: a
/// tab, an em space. Not a no-break space (U+00A0, the narrow U+202F, the
/// figure space U+2007): it is written exactly so the words on both sides
/// stay on one line, and the word it joins is wrapped as one (UAX #14, GL).
fn is_breaking_space(c: char) -> bool {
    c != ' ' && c.is_whitespace() && !matches!(c, '\u{a0}' | '\u{202f}' | '\u{2007}')
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_theme::Color;
    use std::collections::HashMap;

    /// Every letter 10 wide; counts what it measures.
    #[derive(Default)]
    struct Mono {
        measured: HashMap<String, usize>,
    }
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, _: &TextStyle) -> f32 {
            *self.measured.entry(text.to_owned()).or_default() += 1;
            text.chars().count() as f32 * 10.0
        }
    }

    fn st() -> TextStyle {
        TextStyle { size: 10.0, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false }
    }

    fn parts(s: &str, max: f32) -> Vec<&str> {
        ranges(s, max, &st(), &mut Mono::default()).into_iter().map(|r| &s[r]).collect()
    }

    fn wrap(s: &str, max: f32, limit: usize) -> (Vec<String>, bool) {
        let w = lines(s, max, limit, &st(), &mut Mono::default());
        (w.lines, w.cut)
    }

    /// A word that does not fit beside its indentation starts on the indented line: the indentation alone is
    /// not a blank line, at the start of a text or inside it, and does not eat the line limit (#2666).
    #[test]
    fn an_indentation_is_never_a_blank_line() {
        assert_eq!(parts("  abcde", 50.0), ["  abc", "de"], "the word goes on in the room the indentation leaves");
        assert_eq!(parts("  abcde fg", 50.0), ["  abc", "de fg"]);
        assert_eq!(wrap("  abcde", 50.0, usize::MAX).0, ["  abc", "de"]);
        assert_eq!(wrap("ab\n  cdefg", 50.0, usize::MAX).0, ["ab", "  cde", "fg"], "no blank line the text did not have");
        assert_eq!(wrap("   abc", 40.0, 1), (vec!["   …".to_owned()], true), "one line allowed: it is cut, not blank and whole");
        assert_eq!(parts("      a", 50.0), ["      a"], "an indentation wider than a line still takes a letter");
    }

    #[test]
    fn ranges_break_after_spaces_and_cover_the_whole_line() {
        assert_eq!(parts("one two three four", 90.0), ["one two ", "three ", "four"]);
        assert_eq!(parts("aaaa bbbb", 45.0), ["aaaa ", "bbbb"], "the space stays on the first line");
        assert_eq!(parts("", 50.0), [""]);
        assert_eq!(parts("short", 50.0), ["short"]);
        let s = "  - a b";
        assert_eq!(parts(s, 50.0), ["  - a ", "b"], "leading spaces belong to the first line");
    }

    #[test]
    fn a_word_wider_than_a_line_is_split_between_letters() {
        let long = "/home/dev/projects/NovaOS/crates";
        let p = parts(long, 100.0);
        assert!(p.iter().all(|p| p.chars().count() <= 10), "{p:?}");
        assert_eq!(p.concat(), long);
        // After a word that fits: the long one starts its own line.
        assert_eq!(parts("ab cdefghijklmnop qr", 50.0), ["ab ", "cdefg", "hijkl", "mnop ", "qr"]);
        // A run of emoji breaks between them, not inside one.
        let thumbs = "👍🏽".repeat(20);
        let p = parts(&thumbs, 60.0);
        assert!(p.len() > 1 && p.iter().all(|p| !p.is_empty() && p.len() % "👍🏽".len() == 0), "{p:?}");
        // A letter wider than the line still goes, one a line.
        assert_eq!(parts("abc", 5.0), ["a", "b", "c"]);
    }

    #[test]
    fn a_path_breaks_after_a_slash() {
        assert_eq!(parts("/home/dev/projects/NovaOS/crates", 100.0), ["/home/dev/", "projects/", "NovaOS/", "crates"]);
        // A folder name wider than a line is split between its letters still.
        assert_eq!(parts("/a/bcdefghijklm/n", 50.0), ["/a/", "bcdef", "ghijk", "lm/n"]);
        // The leading «/» alone is no place to break.
        assert_eq!(parts("/abcdefgh", 50.0), ["/abcd", "efgh"]);
    }

    #[test]
    fn each_word_is_measured_once() {
        let text = "слово ".repeat(200);
        let mut m = Mono::default();
        let r = ranges(&text, 120.0, &st(), &mut m);
        assert!(r.len() > 50);
        assert_eq!(m.measured.get("слово"), Some(&200), "one measure per word, not per line so far");
        assert!(m.measured.keys().all(|k| k.chars().count() <= 6 || *k == text), "no growing lines measured");
    }

    #[test]
    fn lines_keep_paragraphs_and_one_blank_line_between() {
        assert_eq!(wrap("один два три\n\n\nчетыре", 80.0, usize::MAX), (vec!["один два".into(), "три".into(), String::new(), "четыре".into()], false));
        assert_eq!(wrap("\n\nа\n\nб\n\n", 50.0, usize::MAX).0, ["а", "", "б"]);
        assert_eq!(wrap("", 50.0, 3), (vec![], false));
        assert_eq!(wrap("a\tb", 50.0, 3).0, ["a b"], "a tab is a space");
        assert_eq!(wrap("  indented", 200.0, 3).0, ["  indented"], "spaces stay as written");
    }

    #[test]
    fn a_no_break_space_keeps_its_words_on_one_line() {
        // 5 letters a line: «aa bb» would fit, but «aa\u{a0}bb» is one word.
        for nb in ['\u{a0}', '\u{202f}', '\u{2007}'] {
            let (l, cut) = wrap(&format!("x aa{nb}bb cc"), 50.0, usize::MAX);
            assert_eq!((l, cut), (vec!["x".into(), format!("aa{nb}bb"), "cc".into()], false), "U+{:04X}", nb as u32);
        }
        assert_eq!(wrap("«Новый\u{a0}терминал»", 200.0, 3).0, ["«Новый\u{a0}терминал»"], "kept as written");
    }

    #[test]
    fn past_the_limit_the_last_line_ends_with_an_ellipsis() {
        // 5 letters a line.
        assert_eq!(wrap("aa bb cc", 50.0, 2), (vec!["aa bb".into(), "cc".into()], false));
        assert_eq!(wrap("aa bb cc dd ee", 50.0, 2), (vec!["aa bb".into(), "cc d…".into()], true));
        assert_eq!(wrap("aa bb c", 50.0, 1), (vec!["aa b…".into()], true));
        assert_eq!(wrap("aa\n\nbb", 50.0, 2), (vec!["aa…".into()], true), "a blank line is not the last one shown");
        let (l, cut) = wrap(&"а ".repeat(100), 20.0, 3);
        assert!(cut && l.len() == 3 && l[2].ends_with('…'), "{l:?}");
    }
}
