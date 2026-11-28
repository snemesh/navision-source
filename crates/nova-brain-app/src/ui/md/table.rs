// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Tables of an answer: column widths from the cells' content within the
//! width there is (a narrow table keeps its natural widths; a wide one
//! gives every column what its longest word needs and shares the rest by
//! how much more each wants; a very wide one shrinks them all and wraps by
//! letters), cells wrapped and aligned as `:---:` says, a bold head on a
//! tint, zebra rows, hairlines, all in a frame with a strip that copies
//! the table as tab-separated lines.

use crate::words::ui as w;
use super::super::B;
use super::code::{Btn, Head};
use super::inline::{self, Text};
use super::{BackKind, Back, Lay, MdRow};
use crate::select::{Join, Line};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::markdown::{Align, Inline, Style, Table};
use nova_paint::{PlateStyle, TextStyle};
use std::sync::Arc;

const PAD_X: f32 = 12.0;
const PAD_Y: f32 = 7.0;
const LINE: f32 = 20.0;
/// What a column needs at least, its padding included.
const MIN_COL: f32 = 48.0;
/// A long word asks for no more than this; past it, it wraps by letters.
const WORD_CAP: f32 = 150.0;
/// Room under the last row, inside the frame.
const FOOT: f32 = 6.0;

/// A row of a table: per cell its lines (their `x` from the answer's left).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Row {
    pub cells: Vec<Vec<Text>>,
    /// Each column's left (from the answer's left) and width.
    pub cols: Arc<Vec<(f32, f32)>>,
    pub head: bool,
    pub zebra: bool,
    pub last: bool,
    /// The height of a line of its cells (grows with the text, [`super::Styles::k`]).
    pub line: f32,
}

impl Row {
    pub fn selectable(&self, x0: f32, y: f32, out: &mut Vec<Line>) {
        for cell in &self.cells {
            for (k, t) in cell.iter().enumerate() {
                out.push(t.line(x0, y + PAD_Y + k as f32 * self.line, self.line));
            }
        }
    }
}

/// The column widths for `natural` and `least` widths within `avail`: as
/// they are when they fit; else every column gets its least (its longest
/// word), and what is left goes first to the columns that want little
/// more (water-filling: they become whole), then to the rest by how much
/// more each wants. When not even the least widths fit, they shrink alike.
pub(super) fn widths(natural: &[f32], least: &[f32], avail: f32) -> Vec<f32> {
    let total: f32 = natural.iter().sum();
    if total <= avail {
        return natural.to_vec();
    }
    let floor: f32 = least.iter().sum();
    if floor >= avail {
        return least.iter().map(|w| w * avail / floor).collect();
    }
    let want: Vec<f32> = natural.iter().zip(least).map(|(n, l)| (n - l).max(0.0)).collect();
    let mut out = least.to_vec();
    let mut open: Vec<usize> = (0..natural.len()).collect();
    let mut extra = avail - floor;
    loop {
        let fair = extra / open.len().max(1) as f32;
        let (fits, rest): (Vec<usize>, Vec<usize>) = open.iter().partition(|&&c| want[c] <= fair);
        for &c in &fits {
            out[c] += want[c];
            extra -= want[c];
        }
        open = rest;
        if fits.is_empty() || open.is_empty() {
            break;
        }
    }
    let wanted: f32 = open.iter().map(|&c| want[c]).sum();
    for &c in &open {
        out[c] += if wanted > 0.0 { want[c] * extra / wanted } else { 0.0 };
    }
    out
}

/// What each column needs at least for its longest word (`words`), its
/// padding included: words up to a cap stay whole; the cap comes down
/// from [`WORD_CAP`] until the columns fit `avail` (longer words, paths
/// mostly, wrap by letters).
fn least(words: &[f32], avail: f32) -> Vec<f32> {
    let of = |cap: f32| words.iter().map(|w| (w.min(cap) + 2.0 * PAD_X + 1.0).max(MIN_COL)).collect::<Vec<f32>>();
    let mut cap = WORD_CAP;
    while cap > 24.0 && of(cap).iter().sum::<f32>() > avail {
        cap -= 4.0;
    }
    of(cap)
}

/// How wide `cell` is on one line, and its widest word.
fn measure(cell: &Inline, look: inline::Look, m: &mut dyn Measure) -> (f32, f32) {
    let mut whole: f32 = 0.0;
    for (a, z) in inline::breaks(cell, f32::MAX, look, m) {
        let (_, runs) = inline::line(cell, (a, z), look, m);
        whole = whole.max(runs.last().map_or(0.0, |r| r.x + r.w + if r.code { inline::CODE_PAD } else { 0.0 }));
    }
    (whole, inline::widest_word(cell, look, m))
}

/// Lay out table `t` from `x`.
pub(super) fn lay(l: &mut Lay, t: &Table, x: f32) {
    let n = t.columns();
    if n == 0 {
        return;
    }
    let styles = l.env.styles;
    let body = TextStyle { size: 13.5, ..styles.body };
    let bold = TextStyle { weight: 600, ..body };
    let body_look = move |s: Style, link: bool| styles.look(body, s, link);
    let head_look = move |s: Style, link: bool| styles.look(bold, s, link);
    let empty = Inline::default();
    let cell = |row: &[Inline], c: usize| row.get(c).unwrap_or(&empty).clone();
    let rows: Vec<(bool, Vec<Inline>)> = std::iter::once((true, t.head.clone())).filter(|(_, h)| !h.is_empty()).chain(t.rows.iter().map(|r| (false, r.clone()))).collect();
    let mut natural = vec![MIN_COL; n];
    let mut words = vec![0.0f32; n];
    for (head, row) in &rows {
        for c in 0..n {
            let look: inline::Look = if *head { &head_look } else { &body_look };
            let (whole, word) = measure(&cell(row, c), look, l.m);
            natural[c] = natural[c].max(whole + 2.0 * PAD_X + 1.0);
            words[c] = words[c].max(word);
        }
    }
    let avail = (l.width - x).max(n as f32 * 24.0);
    let ws = widths(&natural, &least(&words, avail), avail);
    let mut cols = Vec::with_capacity(n);
    let mut cx = x;
    for w in &ws {
        cols.push((cx, *w));
        cx += w;
    }
    let total = cx - x;
    let cols = Arc::new(cols);
    let from = l.rows.len();
    let key = l.key();
    l.push(super::code::HEAD, MdRow::Head(Head { key, label: w::table().into(), x, w: total, buttons: vec![Btn::Copy(t.tsv())] }));
    let count = rows.len();
    for (i, (head, row)) in rows.iter().enumerate() {
        let look: inline::Look = if *head { &head_look } else { &body_look };
        let mut cells = Vec::with_capacity(n);
        let mut tall = 1;
        for (c, &(colx, colw)) in cols.iter().enumerate() {
            let first = match (c, i) {
                (0, 0) => Join::Para,
                (0, _) => Join::Break,
                _ => Join::Tab,
            };
            let inner = (colw - 2.0 * PAD_X).max(8.0);
            let (seq, mut k) = (l.seq, l.n);
            let mut keys = || {
                k += 1;
                (seq, k - 1)
            };
            let mut lines = inline::lines(&cell(row, c), colx + PAD_X, inner, look, first, "", &mut keys, l.m);
            l.n = k;
            let align = t.align.get(c).copied().unwrap_or_default();
            for line in &mut lines {
                let w = line.width();
                line.x += match align {
                    Align::Left => 0.0,
                    Align::Center => ((inner - w) / 2.0).max(0.0),
                    Align::Right => (inner - w).max(0.0),
                };
            }
            tall = tall.max(lines.len());
            cells.push(lines);
        }
        let zebra = !head && (i - usize::from(rows[0].0)) % 2 == 1;
        let line = LINE * l.env.styles.k;
        let h = tall as f32 * line + 2.0 * PAD_Y;
        l.push(h, MdRow::Table(Row { cells, cols: cols.clone(), head: *head, zebra, last: i + 1 == count, line }));
    }
    l.push(FOOT, MdRow::Gap);
    l.backs.push(Back { from, to: l.rows.len(), kind: BackKind::Table, x, w: total });
}

/// The frame of a table.
pub(super) fn backdrop(b: &mut B, r: RectF) {
    let (top, bottom) = if b.dark { (nova_theme::Color::WHITE.with_alpha(0.05), nova_theme::Color::WHITE.with_alpha(0.035)) } else { (nova_theme::Color::WHITE.with_alpha(0.62), nova_theme::Color::WHITE.with_alpha(0.5)) };
    let style = PlateStyle { ring: b.p.hair, rim: nova_theme::Color::WHITE.with_alpha(if b.dark { 0.05 } else { 0.45 }), ..PlateStyle::fill(10.0, top, bottom) };
    b.plate("md-table-bg", r, style);
}

/// A row of a table in `r` (x: the answer's left).
pub(super) fn draw(b: &mut B, row: &Row, r: RectF, hover: Option<(f32, f32)>) {
    let Some(&(x0, _)) = row.cols.first() else { return };
    let (lx, rx) = row.cols.last().map_or((0.0, 0.0), |&(x, w)| (x0, x + w));
    let span = RectF::new(r.x + lx + 1.0, r.y, rx - lx - 2.0, r.h);
    let ink = b.text1();
    if row.head {
        let c = ink.with_alpha(if b.dark { 0.07 } else { 0.045 });
        b.plate("md-th", span, PlateStyle::fill(0.0, c, c));
    } else if row.zebra {
        let c = ink.with_alpha(if b.dark { 0.035 } else { 0.022 });
        b.plate("md-zebra", span, PlateStyle::fill(0.0, c, c));
    }
    if !row.last {
        let c = ink.with_alpha(if row.head { if b.dark { 0.16 } else { 0.12 } } else if b.dark { 0.08 } else { 0.06 });
        b.plate("md-tr", RectF::new(span.x, r.y + r.h - 1.0, span.w, 1.0), PlateStyle::fill(0.0, c, c));
    }
    let c = ink.with_alpha(if b.dark { 0.07 } else { 0.05 });
    for &(cx, _) in row.cols.iter().skip(1) {
        b.plate("md-td", RectF::new(r.x + cx, r.y, 1.0, r.h), PlateStyle::fill(0.0, c, c));
    }
    for cell in &row.cells {
        for (k, t) in cell.iter().enumerate() {
            inline::draw(b, t, RectF::new(r.x, r.y + PAD_Y + k as f32 * row.line, r.w, row.line), hover);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_tables_keep_natural_widths_and_wide_ones_share_the_rest() {
        assert_eq!(widths(&[100.0, 200.0], &[60.0, 80.0], 500.0), [100.0, 200.0], "it fits: as it is");
        // 400 wanted, 300 there: the short column takes what it wants, the long one the rest.
        let w = widths(&[100.0, 300.0], &[50.0, 50.0], 300.0);
        assert_eq!(w, [100.0, 200.0]);
        // Three long columns over 300: each its longest word, the rest by want.
        let w = widths(&[60.0, 400.0, 200.0], &[60.0, 100.0, 50.0], 300.0);
        assert_eq!(w[0], 60.0, "a narrow column is whole");
        assert!((w.iter().sum::<f32>() - 300.0).abs() < 0.01 && w[1] > w[2] && w[2] >= 50.0, "{w:?}");
        // Not even the least fits: all shrink alike.
        assert_eq!(widths(&[200.0, 200.0], &[100.0, 300.0], 200.0), [50.0, 150.0]);
        // A long word gives way to the short ones in a narrow table.
        let l = least(&[60.0, 300.0, 70.0], 300.0);
        assert!(l.iter().sum::<f32>() <= 300.0 && l[0] == 60.0 + 25.0 && l[2] == 70.0 + 25.0, "{l:?}");
    }
}
