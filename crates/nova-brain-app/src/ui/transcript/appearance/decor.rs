// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Markdown decoration (list marks and numbers, code and link plates, quote
//! bars, task boxes, table rules) borrows the age of the text it belongs to
//! (#1693), so a new fragment's skeleton never shows before its words.
//!
//! A decoration belongs to the first text unit at or right of its left edge
//! on the first selection line it overlaps: a mark to its item's first word,
//! a plate to the code or link inside it, a bar or a table rule to the first
//! line they frame; one that overlaps no line (a table row's rule, a pixel
//! under its text) to the nearest line of its row. Settled lines cost
//! nothing: their carets are not asked.
use super::{identity, paint::birth_at, Birth, Seen};
use crate::select::Line;
use nova_anim::RectF;
use nova_app::Measure;
use std::time::Instant;
use unicode_segmentation::UnicodeSegmentation;

/// Per-row memo: carets of a line are shaped at most once per row paint.
#[derive(Default)]
pub(super) struct Lines {
    units: Vec<Option<Vec<(usize, f32)>>>,
}

impl Lines {
    /// Non-blank graphemes of `line` as (byte, right edge in window x).
    fn units(&mut self, k: usize, line: &Line, m: &mut dyn Measure) -> &[(usize, f32)] {
        if self.units.len() <= k { self.units.resize(k + 1, None); }
        self.units[k].get_or_insert_with(|| {
            let mut out = Vec::new();
            let mut cuts: Vec<(usize, nova_paint::TextStyle, f32)> = Vec::new();
            if line.runs.first().is_none_or(|r| r.0 > 0) { cuts.push((0, line.style, 0.0)); }
            cuts.extend(line.runs.iter().cloned());
            for (k, (start, style, x)) in cuts.iter().enumerate() {
                let end = cuts.get(k + 1).map_or(line.text.len(), |c| c.0);
                if *start >= end { continue; }
                let text = &line.text[*start..end];
                let stops = m.caret_stops(text, style);
                for (at, g) in text.grapheme_indices(true) {
                    if g.chars().all(char::is_whitespace) { continue; }
                    let right = stops.iter().find(|s| s.0 >= at + g.len()).or(stops.last()).map_or(0.0, |s| s.1);
                    out.push((start + at, line.x + x + right));
                }
            }
            out
        })
    }
}

/// The live birth `rect` belongs to, if its text is still appearing.
pub(super) fn birth<'a>(rect: RectF, lines: &[Line], memo: &mut Lines, seen: &'a Seen, now: Instant,
    m: &mut dyn Measure) -> Option<&'a Birth> {
    let known = || lines.iter().enumerate().filter(|(_, l)| seen.starts.contains_key(&l.key));
    // One that overlaps no line (a table row's rule under its text, #2177) is its row's nearest line's.
    let apart = |l: &Line| (l.y - (rect.y + rect.h)).max(rect.y - (l.y + l.h)).max(0.0);
    let (k, line) = known().find(|(_, l)| rect.y < l.y + l.h && rect.y + rect.h.max(1.0) > l.y)
        .or_else(|| known().min_by(|a, b| apart(a.1).total_cmp(&apart(b.1))))?;
    let base = seen.starts[&line.key];
    let span = base..base + identity(&line.text).len();
    if !seen.births.iter().any(|b| b.alive(now) && b.bytes.start < span.end && b.bytes.end > span.start) { return None; }
    let units = memo.units(k, line, m);
    let at = units.iter().find(|u| u.1 > rect.x + 0.5).or(units.last())?.0;
    birth_at(seen, base + identity(&line.text[..at]).len()).filter(|b| b.alive(now))
}
