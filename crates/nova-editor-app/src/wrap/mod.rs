// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The text as the editor draws it: its lines wrapped to the view's width
//! at spaces (a word longer than the row breaks anywhere), the rows after
//! a line's first hanging past its indent, as the UI kit's editor has it,
//! and where every place a caret can stand lies on its row. An edit lays
//! out again only the lines it touched ([`Wrap::update`]); the rows after
//! them move along.
//!
//! The editor's font is monospace, so a letter is one advance wide; tabs
//! reach the next stop of `glyphs::TAB` advances, and letters outside ASCII take
//! what the window measured for them ([`Glyphs::learn`]), two advances for
//! wide ones until then. A letter is what a reader sees (a grapheme:
//! 👍🏽 or и with a breve) and is as wide as its first character; the
//! caret stands only between letters. Laying out a whole file is one pass
//! over its letters, done when the width or the font changed.

use nova_edit::Layout;
use nova_text::{Edit, Rope};
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

mod glyphs;
mod head;
mod long;
mod rows;

use glyphs::{first, letters};
pub use glyphs::Glyphs;
pub use head::HEAD;

/// Texts from this size are laid out on several threads: below it one
/// thread takes a few milliseconds, less than starting the others.
const PARALLEL: usize = 4 << 20;
/// Threads at most, of those the machine has: past this the parts are
/// small and joining their rows is what takes the time.
const MAX_THREADS: usize = 16;

/// The rows of a text laid out.
#[derive(Debug, Default)]
pub struct Wrap {
    /// Byte ranges: rows of one line touch, the `\n` lies between lines.
    rows: Vec<Range<usize>>,
    /// Per row: how far it is indented (the rows after a line's first hang).
    hang: Vec<f32>,
    /// Per row: its line (from 0), and whether it is the line's first row.
    line: Vec<(u32, bool)>,
    /// What it was laid out for: the text's revision and its [`Size`].
    key: Option<(u64, Size)>,
    /// Only the text's start is laid out ([`Wrap::head`]): what is shown
    /// while the whole of a big text is laid out on the worker.
    head: bool,
}

/// What rows are laid out for besides the text: the width (its bits), the
/// advance (its bits) and the version of the letters' widths.
pub type Size = (u32, u32, u64);

/// The [`Size`] of rows `width` px wide in the letters of `g`.
pub fn size(width: f32, g: &Glyphs) -> Size {
    (width.to_bits(), g.advance.to_bits(), g.version())
}

/// A line of a rope without its line break.
fn line_text(rope: &Rope, n: usize) -> (usize, Cow<'_, str>) {
    let start = rope.line_to_byte(n);
    let s = rope.line(n);
    let len = s.len_bytes() - usize::from(s.len_bytes() > 0 && s.byte(s.len_bytes() - 1) == b'\n');
    let s = s.byte_slice(..len);
    (start, s.as_str().map_or_else(|| Cow::Owned(s.to_string()), Cow::Borrowed))
}

impl Wrap {
    /// Whether it was laid out for this text and size (whole or its head).
    pub fn fits(&self, rev: u64, size: Size) -> bool {
        self.key == Some((rev, size))
    }

    /// Whether it was laid out for this size (maybe for an older text).
    pub fn same_size(&self, size: Size) -> bool {
        self.key.is_some_and(|k| k.1 == size)
    }

    /// The revision of the text it was laid out for.
    pub fn rev(&self) -> Option<u64> {
        self.key.map(|k| k.0)
    }

    /// The size it was laid out for.
    pub fn size(&self) -> Option<Size> {
        self.key.map(|k| k.1)
    }

    /// Whether only the text's start is laid out.
    pub fn is_head(&self) -> bool {
        self.head
    }

    /// `text` (of revision `rev`) in rows of at most `width` px. A big
    /// text is laid out in parts on several threads at once (lines lay
    /// out alone), so opening a file of 100 MB or a new width does not
    /// hold the window.
    pub fn build(text: &Rope, rev: u64, width: f32, g: &Glyphs) -> Self {
        let max = Self::max(width, g);
        let lines = text.len_lines();
        let threads = if text.len_bytes() < PARALLEL { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get()).min(MAX_THREADS) };
        let mut w = if threads <= 1 {
            Self::part(text, 0..lines, max, g)
        } else {
            let cuts: Vec<usize> = (0..=threads).map(|i| lines * i / threads).collect();
            let parts: Vec<Wrap> = std::thread::scope(|s| {
                let jobs: Vec<_> = cuts.windows(2).map(|c| s.spawn(move || Self::part(text, c[0]..c[1], max, g))).collect();
                jobs.into_iter().map(|j| j.join().unwrap_or_default()).collect()
            });
            let mut w = Wrap::default();
            for p in parts {
                w.rows.extend(p.rows);
                w.hang.extend(p.hang);
                w.line.extend(p.line);
            }
            w
        };
        w.key = Some((rev, size(width, g)));
        w
    }

    /// The rows of `lines` of `text`.
    fn part(text: &Rope, lines: Range<usize>, max: f32, g: &Glyphs) -> Self {
        let mut w = Wrap::default();
        if lines.is_empty() {
            return w;
        }
        let last = lines.end >= text.len_lines();
        let from = text.line_to_byte(lines.start);
        let to = if last { text.len_bytes() } else { text.line_to_byte(lines.end) };
        // The rope's pieces one after another, cut at line breaks: a line
        // inside one piece is read where it lies, one across pieces is
        // gathered first.
        let (mut start, mut n, mut at) = (from, lines.start as u32, from);
        let mut across = String::new();
        for chunk in text.byte_slice(from..to).chunks() {
            let mut rest = chunk;
            while let Some(i) = rest.find('\n') {
                if across.is_empty() {
                    w.line_rows(&rest[..i], start, n, max, g);
                } else {
                    across.push_str(&rest[..i]);
                    w.line_rows(&across, start, n, max, g);
                    across.clear();
                }
                at += i + 1;
                start = at;
                n += 1;
                rest = &rest[i + 1..];
            }
            across.push_str(rest);
            at += rest.len();
        }
        // The text's last line, after its last line break.
        if last {
            w.line_rows(&across, start, n, max, g);
        }
        w
    }

    fn max(width: f32, g: &Glyphs) -> f32 {
        width.max(g.advance * 12.0)
    }

    /// Lay out again only what `edits` (from the revision it is of to
    /// `rev`) touched in `text`, as it is now.
    pub fn update(&mut self, text: &Rope, rev: u64, edits: &[Edit], g: &Glyphs) {
        let Some((first, old_last, new_last)) = touched(edits) else {
            self.key = self.key.map(|k| (rev, k.1));
            return;
        };
        let max = Self::max(f32::from_bits(self.key.map_or(0, |k| k.1 .0)), g);
        let a = self.line.partition_point(|l| (l.0 as usize) < first);
        let z = self.line.partition_point(|l| (l.0 as usize) <= old_last);
        // Inside one long line: only the rows around the edit.
        if first == old_last && first == new_last {
            if let Some(region) = long::region(edits) {
                if self.relay_long(text, first, (a, z), region, max, g) {
                    self.key = self.key.map(|k| (rev, k.1));
                    return;
                }
            }
        }
        // Where the old text went on after the lines touched.
        let old_next = self.rows.get(z).map(|r| r.start);
        let new_last = new_last.min(text.len_lines().saturating_sub(1));
        let mut fresh = Wrap::default();
        for n in first..=new_last {
            let (start, line) = line_text(text, n);
            fresh.line_rows(&line, start, n as u32, max, g);
        }
        let new_next = if new_last + 1 < text.len_lines() { text.line_to_byte(new_last + 1) } else { text.len_bytes() + 1 };
        let db = old_next.map_or(0, |o| new_next as isize - o as isize);
        let dl = new_last as isize - old_last as isize;
        let after = a + fresh.rows.len();
        self.rows.splice(a..z, fresh.rows);
        self.hang.splice(a..z, fresh.hang);
        self.line.splice(a..z, fresh.line);
        for i in after..self.rows.len() {
            let r = &mut self.rows[i];
            *r = (r.start as isize + db) as usize..(r.end as isize + db) as usize;
            self.line[i].0 = (self.line[i].0 as isize + dl) as u32;
        }
        self.key = self.key.map(|k| (rev, k.1));
    }

    fn line_rows(&mut self, line: &str, start: usize, ln: u32, max: f32, g: &Glyphs) {
        // Most lines of code: ASCII without tabs that fits, one row.
        if line.len() as f32 * g.advance <= max && line.is_ascii() && !line.contains('\t') {
            return self.push(start..start + line.len(), 0.0, ln, true);
        }
        let lead = line.len() - line.trim_start_matches([' ', '\t']).len();
        let hang = rows::hang(&line[..lead], max, g);
        let (mut row, mut first_row) = (0, true);
        while let Some(c) = rows::cut(&line[row..], if first_row { max } else { max - hang }, g) {
            self.push(start + row..start + row + c, if first_row { 0.0 } else { hang }, ln, first_row);
            (row, first_row) = (row + c, false);
        }
        self.push(start + row..start + line.len(), if first_row { 0.0 } else { hang }, ln, first_row);
    }

    fn push(&mut self, range: Range<usize>, hang: f32, ln: u32, first: bool) {
        self.rows.push(range);
        self.hang.push(hang);
        self.line.push((ln, first));
    }

    pub fn rows(&self) -> usize {
        self.rows.len()
    }

    pub fn range(&self, n: usize) -> Range<usize> {
        self.rows.get(n).cloned().unwrap_or(0..0)
    }

    pub fn hang(&self, n: usize) -> f32 {
        self.hang.get(n).copied().unwrap_or(0.0)
    }

    /// Row `n`'s line (from 0), when it is the line's first row.
    pub fn line_number(&self, n: usize) -> Option<usize> {
        self.line.get(n).filter(|l| l.1).map(|l| l.0 as usize)
    }

    /// Row `n`'s line (from 0).
    pub fn line_of_row(&self, n: usize) -> usize {
        self.line.get(n).map_or(0, |l| l.0 as usize)
    }

    /// The row the place `at` is on: the last starting at or before it
    /// (where a line wraps, the next row's start).
    pub fn row_of(&self, at: usize) -> usize {
        self.rows.partition_point(|r| r.start <= at).saturating_sub(1)
    }

    /// The rows over `text`, for the motions of `nova_edit`.
    pub fn laid<'a>(&'a self, text: &'a Rope, g: &'a Glyphs) -> Laid<'a> {
        Laid { wrap: self, text, g }
    }

    /// The rows with the places of only those around `places` (the caret,
    /// the selection's ends): all a key's motion reads, and nothing of the
    /// text, which the key goes on to change.
    pub fn near(&self, text: &Rope, g: &Glyphs, places: &[usize]) -> Near<'_> {
        let laid = self.laid(text, g);
        let mut stops = HashMap::new();
        for &p in places {
            let n = self.row_of(p);
            for row in n.saturating_sub(1)..(n + 2).min(self.rows.len()) {
                stops.entry(row).or_insert_with(|| laid.stops(row));
            }
        }
        Near { wrap: self, stops }
    }
}

/// The lines `edits` touched, applied one after another: the first, the
/// last of them in the text before the edits, and the last in the text
/// after them. None for no edits.
fn touched(edits: &[Edit]) -> Option<(usize, usize, usize)> {
    let mut region: Option<(usize, usize, usize)> = None;
    for e in edits {
        let (s, oe, ne) = (e.start_point.0, e.old_end_point.0, e.new_end_point.0);
        region = Some(match region {
            None => (s, oe, ne),
            Some((rs, r_old, r_cur)) => {
                // Lines past the region map to the old text by the region's growth.
                let grow = r_cur as isize - r_old as isize;
                let first = rs.min(s);
                let old_last = if oe > r_cur { (oe as isize - grow) as usize } else { r_old };
                let cur_last = if r_cur > oe { (r_cur as isize + ne as isize - oe as isize) as usize } else { ne };
                (first, old_last.max(first), cur_last.max(ne))
            }
        });
    }
    region
}

/// A [`Wrap`] with the places of a few rows ([`Wrap::near`]).
pub struct Near<'a> {
    wrap: &'a Wrap,
    stops: HashMap<usize, Vec<(usize, f32)>>,
}

impl Layout for Near<'_> {
    fn lines(&self) -> &[Range<usize>] {
        &self.wrap.rows
    }

    fn x(&self, n: usize, at: usize) -> f32 {
        let stops = self.stops.get(&n).map(Vec::as_slice).unwrap_or_default();
        self.wrap.hang(n) + stops.iter().rev().find(|s| s.0 <= at).map_or(0.0, |s| s.1)
    }

    fn at(&self, n: usize, x: f32) -> usize {
        let x = x - self.wrap.hang(n);
        let stops = self.stops.get(&n).map(Vec::as_slice).unwrap_or_default();
        stops.iter().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map_or(self.wrap.range(n).start, |s| s.0)
    }
}

/// A [`Wrap`] with its text and widths: where places lie on the rows.
pub struct Laid<'a> {
    wrap: &'a Wrap,
    text: &'a Rope,
    g: &'a Glyphs,
}

impl Laid<'_> {
    fn row_text(&self, n: usize) -> (usize, Cow<'_, str>) {
        let r = self.wrap.range(n);
        let r = r.start.min(self.text.len_bytes())..r.end.min(self.text.len_bytes());
        let s = self.text.byte_slice(r.clone());
        (r.start, s.as_str().map_or_else(|| Cow::Owned(s.to_string()), Cow::Borrowed))
    }

    /// The x of `at` on row `n`, from the row's text start (no hang).
    pub fn x_in(&self, n: usize, at: usize) -> f32 {
        let (start, s) = self.row_text(n);
        let mut x = 0.0;
        for (i, l) in letters(&s) {
            if start + i >= at {
                break;
            }
            x += self.g.step(first(l), x);
        }
        x
    }

    /// The text from `from` to `to` on row `n` as it is drawn: tabs as
    /// spaces to their stop, control characters as spaces.
    pub fn shown(&self, n: usize, from: usize, to: usize) -> String {
        let (start, s) = self.row_text(n);
        let mut out = String::new();
        let mut x = 0.0;
        for (i, l) in letters(&s) {
            let c = first(l);
            let w = self.g.step(c, x);
            if (from..to).contains(&(start + i)) {
                match c {
                    '\t' => out.extend(std::iter::repeat_n(' ', (w / self.g.advance).round().max(1.0) as usize)),
                    c if c.is_control() => out.push(' '),
                    _ => out.push_str(l),
                }
            }
            x += w;
        }
        out
    }
}

impl Laid<'_> {
    /// Every place a caret can stand on row `n` and its x (no hang). A row
    /// the line goes on from ends before its last place: its end is the
    /// next row's start.
    pub fn stops(&self, n: usize) -> Vec<(usize, f32)> {
        let (start, s) = self.row_text(n);
        let wraps = self.wrap.rows.get(n + 1).is_some_and(|next| next.start == start + s.len());
        let mut out = Vec::with_capacity(s.len() + 1);
        let mut x = 0.0;
        for (i, l) in letters(&s) {
            out.push((start + i, x));
            x += self.g.step(first(l), x);
        }
        if !wraps {
            out.push((start + s.len(), x));
        }
        out
    }
}

impl Layout for Laid<'_> {
    fn lines(&self) -> &[Range<usize>] {
        &self.wrap.rows
    }

    fn x(&self, n: usize, at: usize) -> f32 {
        self.wrap.hang(n) + self.x_in(n, at)
    }

    fn at(&self, n: usize, x: f32) -> usize {
        let x = x - self.wrap.hang(n);
        let stops = self.stops(n);
        stops.iter().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map_or(self.wrap.range(n).start, |s| s.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_edit::{Field, Motion};

    fn rows(w: &Wrap, text: &str) -> Vec<String> {
        (0..w.rows()).map(|n| text[w.range(n)].to_string()).collect()
    }

    #[test]
    fn long_lines_wrap_at_spaces_and_hang_past_their_indent() {
        let g = Glyphs::new(10.0);
        let text = "  one two three four\nshort\n";
        let w = Wrap::build(&Rope::from_str(text), 1, 120.0, &g);
        assert_eq!(rows(&w, text), ["  one two ", "three ", "four", "short", ""]);
        assert_eq!((w.hang(0), w.hang(1), w.hang(3)), (0.0, 40.0, 0.0), "indent 2 + 2 advances");
        assert_eq!((w.line_number(0), w.line_number(1), w.line_number(3), w.line_number(4)), (Some(0), None, Some(1), Some(2)));
        assert_eq!((w.row_of(0), w.row_of(10), w.row_of(21)), (0, 1, 3), "a wrap's end is the next row's start");
        let word = "abcdefghijklmnopqrstuvwxyz";
        let w = Wrap::build(&Rope::from_str(word), 1, 120.0, &g);
        assert_eq!(rows(&w, word), ["abcdefghijkl", "mnopqrstuv", "wxyz"], "a word breaks anywhere, hanging by 2");
        assert!(w.fits(1, size(120.0, &g)) && !w.fits(2, size(120.0, &g)) && !w.fits(1, size(121.0, &g)));
    }

    #[test]
    fn tabs_reach_their_stop_and_wide_letters_take_two() {
        let mut g = Glyphs::new(10.0);
        let text = "a\tb\n漢x";
        let w = Wrap::build(&Rope::from_str(text), 1, 1000.0, &g);
        let rope = Rope::from_str(text);
        let l = w.laid(&rope, &g);
        assert_eq!((l.x_in(0, 1), l.x_in(0, 2), l.x_in(0, 3)), (10.0, 40.0, 50.0));
        assert_eq!(l.shown(0, 0, 3), "a   b");
        assert_eq!(l.x_in(1, 7), 20.0, "漢 is two advances wide until measured");
        assert!(!g.knows('漢') && g.knows('a') && g.knows('\t'));
        assert!(g.learn('漢', 18.0), "the guess was off");
        assert!(!g.learn('漢', 18.0));
        let rope = Rope::from_str(text);
        let l = w.laid(&rope, &g);
        assert_eq!(l.x_in(1, 7), 18.0);
    }

    #[test]
    fn a_letter_of_several_code_points_is_one_place_and_one_width() {
        let g = Glyphs::new(10.0);
        let text = "👍🏽и\u{306}🇷🇺x";
        let rope = Rope::from_str(text);
        let w = Wrap::build(&rope, 1, 1000.0, &g);
        let l = w.laid(&rope, &g);
        let thumb = "👍🏽".len();
        let y = thumb + "и\u{306}".len();
        let x = y + "🇷🇺".len();
        assert_eq!(l.stops(0), [(0, 0.0), (thumb, 20.0), (y, 30.0), (x, 40.0), (text.len(), 50.0)], "the tone, the breve and the flag's half take no place");
        assert_eq!(l.shown(0, 0, text.len()), text);
        assert_eq!(l.at(0, 24.0), thumb);
    }

    #[test]
    fn the_caret_moves_along_rows_as_drawn() {
        let g = Glyphs::new(10.0);
        let text = "  one two three four\nab";
        let w = Wrap::build(&Rope::from_str(text), 1, 120.0, &g);
        let rope = Rope::from_str(text);
        let l = w.laid(&rope, &g);
        // From "t" of "two" (x 60) down: "three " hangs at 40, x 60 is its "r".
        let mut f = Field::new(text);
        f.place(6, false);
        f.go(Motion::Down, false, &l);
        assert_eq!(f.caret(), 12);
        f.go(Motion::LineEnd, false, &l);
        assert_eq!(f.caret(), 15, "a wrapped row ends before its space");
        assert_eq!(l.at(0, 1000.0), 9, "past a wrapped row's end: its last place");
        assert_eq!(l.at(3, 1000.0), text.len(), "the last row's end");
        assert_eq!(l.at(0, 14.0), 1);
    }

    #[test]
    fn a_key_moves_as_well_with_the_rows_near_the_caret_only() {
        let g = Glyphs::new(10.0);
        let text = "  one two three four\nab";
        let w = Wrap::build(&Rope::from_str(text), 1, 120.0, &g);
        let rope = Rope::from_str(text);
        let near = w.near(&rope, &g, &[6]);
        let mut f = Field::new(text);
        f.place(6, false);
        f.go(Motion::Down, false, &near);
        assert_eq!(f.caret(), 12, "as with every row's places");
        f.go(Motion::Up, false, &near);
        assert_eq!(f.caret(), 6);
    }

    #[test]
    fn an_edit_lays_out_again_only_what_it_touched_and_comes_out_as_a_whole_layout() {
        let g = Glyphs::new(10.0);
        let mut seed = 7u64;
        let mut rnd = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n.max(1)
        };
        let pieces = ["", "x", " ", "word ", "\n", "  indented line that is quite long indeed\n", "a\nb\n", "\t"];
        for round in 0..300 {
            let start: String = (0..rnd(12)).map(|_| pieces[rnd(pieces.len())]).collect();
            let mut b = nova_text::Buffer::new(&start);
            let mut w = Wrap::build(b.rope(), b.revision(), 120.0, &g);
            let base = b.revision();
            for _ in 0..1 + rnd(4) {
                let len = b.len();
                let a = nova_text::floor(b.rope(), rnd(len + 1));
                let z = nova_text::floor(b.rope(), (a + rnd(12)).min(len));
                b.edit(a..z, pieces[rnd(pieces.len())]);
            }
            w.update(b.rope(), b.revision(), &b.edits_since(base).unwrap(), &g);
            let whole = Wrap::build(b.rope(), b.revision(), 120.0, &g);
            assert_eq!((&w.rows, &w.line, &w.hang), (&whole.rows, &whole.line, &whole.hang), "round {round}: {start:?} → {:?}", b.text());
            assert!(w.fits(b.revision(), size(120.0, &g)));
        }
    }

    #[test]
    fn a_big_text_laid_out_in_parts_is_the_text_laid_out_at_once() {
        let g = Glyphs::new(10.0);
        let line = "  a line of words that wraps somewhere\tи ещё 👍🏽 немного\n\n";
        let text = Rope::from_str(&line.repeat(PARALLEL / line.len() + 3));
        let parts = Wrap::build(&text, 1, 150.0, &g);
        let mut whole = Wrap::part(&text, 0..text.len_lines(), Wrap::max(150.0, &g), &g);
        whole.key = parts.key;
        assert_eq!((parts.rows.len(), parts.line.last()), (whole.rows.len(), whole.line.last()));
        assert!(parts.rows == whole.rows && parts.hang == whole.hang && parts.line == whole.line);
    }
}
