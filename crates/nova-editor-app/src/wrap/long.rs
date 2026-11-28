// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An edit inside a long line: the rows from the first whose break the
//! edit may move (one that reads up to it, [`rows::reach`]) are laid out
//! again until a new row starts where an old one did (moved by
//! what the edit added or took): from there on the rows are the old ones,
//! moved, because a row's break depends only on where it starts
//! (`rows.rs`). Typing in a line of 100 MB costs a few rows, not the line.
//! The line is read from the rope a window at a time, never copied whole.

use super::{rows, Glyphs, Wrap};
use nova_text::{Edit, Rope};
use std::borrow::Cow;

/// Rows a line must have before this pays: a shorter one is laid out
/// whole, which is as cheap and simpler.
const ROWS: usize = 3;
/// Bytes of the line read at first for a row; doubled while a row is
/// longer (a row of many narrow letters).
const WINDOW: usize = 4096;

/// What `edits` changed, applied in turn, in bytes of the text after
/// them: from where, to where, and how much longer it got.
pub(super) fn region(edits: &[Edit]) -> Option<(usize, usize, isize)> {
    let mut out: Option<(usize, usize, isize)> = None;
    for e in edits {
        let grow = e.new_end as isize - e.old_end as isize;
        out = Some(match out {
            None => (e.start, e.new_end, grow),
            Some((lo, hi, d)) => {
                // The region so far, moved by this edit.
                let hi = if hi >= e.old_end {
                    (hi as isize + grow) as usize
                } else if hi > e.start {
                    e.new_end
                } else {
                    hi
                };
                (lo.min(e.start), hi.max(e.new_end), d + grow)
            }
        });
    }
    out
}

impl Wrap {
    /// Line `n`, its old rows `a..z`, changed from `lo` to `hi` (and by
    /// `d` bytes): laid out again from the row before `lo` until the old
    /// rows are met again. False when this does not pay or cannot be
    /// (a short line, the indent changed): the caller lays out the line.
    pub(super) fn relay_long(&mut self, text: &Rope, n: usize, (a, z): (usize, usize), (lo, hi, d): (usize, usize, isize), max: f32, g: &Glyphs) -> bool {
        if z - a < ROWS {
            return false;
        }
        let start = text.line_to_byte(n);
        let end = if n + 1 < text.len_lines() { text.line_to_byte(n + 1) - 1 } else { text.len_bytes() };
        let lead: String = text.byte_slice(start..end).chars().take_while(|&c| c == ' ' || c == '\t').collect();
        let hang = rows::hang(&lead, max, g);
        // The indent moves every row after the first: then all of them.
        if (hang - self.hang[a + 1]).abs() > 0.001 || lo <= start + lead.len() {
            return false;
        }
        // The row the edit is in, and before it those that read up to it
        // (the first row, wider by the hang, is asked too).
        let r = a + self.rows[a..z].partition_point(|r| r.start <= lo) - 1;
        let reads_to_edit = |j: usize| {
            let avail = if j == a { max } else { max - hang };
            let from = self.rows[j].start;
            // Read a window at a time (a row reads about its width), never
            // the line from the row to an edit far on.
            let until = text.char_to_byte(text.byte_to_char((lo + 1).min(end)));
            let mut window = WINDOW;
            loop {
                let to = text.char_to_byte(text.byte_to_char((from + window).min(until)));
                let s = text.byte_slice(from..to);
                let s = s.as_str().map_or_else(|| Cow::Owned(s.to_string()), Cow::Borrowed);
                match rows::reach(&s, avail, g) {
                    Some(over) => return from + over >= lo,
                    None if to >= until => return true,
                    None => window *= 2,
                }
            }
        };
        let mut r0 = r;
        while r0 > a && reads_to_edit(r0 - 1) {
            r0 -= 1;
        }
        // Tabs reach their stop from a row's start: one row more for them.
        r0 = r0.saturating_sub(1).max(a);
        if r0 > a && reads_to_edit(a) {
            r0 = a;
        }
        let mut fresh = Wrap::default();
        let (mut p, mut first) = (self.rows[r0].start, r0 == a);
        let mut window = WINDOW;
        // Where the old rows are met again (an index of them), if they are.
        let mut met = None;
        while p < end {
            let to = text.char_to_byte(text.byte_to_char((p + window).min(end)));
            let s = text.byte_slice(p..to);
            let s = s.as_str().map_or_else(|| Cow::Owned(s.to_string()), Cow::Borrowed);
            let avail = if first { max } else { max - hang };
            match rows::cut(&s, avail, g) {
                // All of the window fits, and the line goes on: a wider one.
                None if to < end => {
                    window *= 2;
                    continue;
                }
                None => break,
                Some(c) => {
                    fresh.push(p..p + c, if first { 0.0 } else { hang }, n as u32, first);
                    (p, first, window) = (p + c, false, WINDOW);
                }
            }
            if p >= hi {
                let old = (p as isize - d) as usize;
                if let Ok(k) = self.rows[r0 + 1..z].binary_search_by(|r| r.start.cmp(&old)) {
                    met = Some(r0 + 1 + k);
                    break;
                }
            }
        }
        let k = match met {
            Some(k) => k,
            None => {
                fresh.push(p..end, if first { 0.0 } else { hang }, n as u32, first);
                z
            }
        };
        let after = r0 + fresh.rows.len();
        self.rows.splice(r0..k, fresh.rows);
        self.hang.splice(r0..k, fresh.hang);
        self.line.splice(r0..k, fresh.line);
        for r in &mut self.rows[after..] {
            *r = (r.start as isize + d) as usize..(r.end as isize + d) as usize;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_inside_a_long_line_relay_a_few_rows_and_match_a_whole_layout() {
        let g = Glyphs::new(10.0);
        let mut seed = 5u64;
        let mut rnd = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n.max(1)
        };
        let pieces = ["", "x", " ", "word ", "averyverylongword", "й", "👍🏽 ", "\t", "  "];
        for round in 0..3000 {
            let line: String = (0..40 + rnd(80)).map(|_| pieces[rnd(pieces.len())]).collect();
            let start = format!("head\n  {line}\ntail {line}\n");
            let mut b = nova_text::Buffer::new(&start);
            let mut w = Wrap::build(b.rope(), b.revision(), 160.0, &g);
            let base = b.revision();
            for _ in 0..1 + rnd(3) {
                // Inside the long line only.
                let (from, to) = (b.line_start(1) + 3, b.line_range(1).end);
                let at = nova_text::floor(b.rope(), from + rnd(to - from));
                let until = nova_text::floor(b.rope(), (at + rnd(6)).min(to));
                b.edit(at..until, pieces[rnd(pieces.len())]);
            }
            let edits = b.edits_since(base).unwrap();
            w.update(b.rope(), b.revision(), &edits, &g);
            let whole = Wrap::build(b.rope(), b.revision(), 160.0, &g);
            assert_eq!((&w.rows, &w.line, &w.hang), (&whole.rows, &whole.line, &whole.hang), "round {round}: {start:?} → {:?}", b.text());
        }
    }

    #[test]
    fn the_changed_region_of_several_edits() {
        let e = |start, old_end, new_end| Edit { start, old_end, new_end, start_point: (0, 0), old_end_point: (0, 0), new_end_point: (0, 0) };
        assert_eq!(region(&[e(10, 12, 15)]), Some((10, 15, 3)));
        assert_eq!(region(&[e(10, 12, 15), e(2, 3, 2)]), Some((2, 14, 2)), "an edit before moves the region");
        assert_eq!(region(&[e(10, 12, 15), e(20, 20, 21)]), Some((10, 21, 4)), "one after widens it");
        assert_eq!(region(&[]), None);
    }
}
