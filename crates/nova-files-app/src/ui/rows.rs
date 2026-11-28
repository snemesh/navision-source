// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Rows of the scrolled views: which are on screen and where. The icons
//! view's rows differ in height, so its layout is kept between frames and
//! made again only when the items, the columns or the label width change:
//! a frame looks at the rows on screen, not at every item of the folder.

use super::g;
use super::text::{letters, style_key, sure_wrap, wraps, Letters, StyleKey};
use nova_app::Measure;
use nova_anim::RectF;
use nova_files::Pane;
use nova_paint::TextStyle;
use std::{cell::RefCell, collections::BTreeMap, ops::Range, rc::Rc};

/// Rows of `h` with `gap` that show in `area` after scrolling, if only in
/// part (the view clips them, [`super::F::clip`]): (index, y). Only the
/// rows near the screen are looked at.
pub(super) fn visible_rows(n: usize, top: f32, h: f32, gap: f32, area: RectF, scroll: f32) -> Vec<(usize, f32)> {
    let step = h + gap;
    let first = (((area.y - h - top + scroll) / step).floor().max(0.0) as usize).min(n);
    let last = ((((area.y + area.h - top + scroll) / step).ceil().max(0.0) as usize).saturating_add(1)).min(n);
    (first..last.max(first))
        .map(|i| (i, top + i as f32 * step - scroll))
        .filter(|(_, y)| shows(*y, h, area))
        .collect()
}

/// Something `h` high at `y` shows in `area`, if only in part (half a
/// pixel of it does not count).
pub(super) fn shows(y: f32, h: f32, area: RectF) -> bool {
    y + h > area.y + 0.5 && y < area.y + area.h - 0.5
}

/// The icons view's rows: a row is as tall as its tallest label (one or
/// two lines).
#[derive(Debug, PartialEq)]
pub(super) struct Grid {
    pub cols: usize,
    /// Where each row starts, from the top of the first; one more entry
    /// for the end of the last.
    tops: Vec<f32>,
    /// Only laid-out items have geometry. Keep it with this revision and width
    /// so autoscrolling a band can still reach captions that left the viewport.
    targets: RefCell<BTreeMap<usize, [RectF; 2]>>,
}

/// What a grid depends on: the shown items (their revision), the columns,
/// the label width and style.
type Key = (u64, usize, u32, StyleKey);

/// A cell's height with `lines` lines of label.
pub(super) fn cell_h(lines: f32) -> f32 {
    12.0 + 52.0 + 8.0 + lines * 16.0 + 2.0 + 10.0
}

impl Grid {
    /// The grid of `pane`, made once per change and reused every frame.
    pub fn of(pane: &Pane, cols: usize, label_max: f32, label: &TextStyle, m: &mut dyn Measure) -> Rc<Grid> {
        let key = (pane.revision(), cols, label_max.to_bits(), style_key(label));
        cached(key, || Grid::build(pane.items().map(|e| e.name.as_str()), cols, label_max, label, m))
    }

    pub fn build<'a>(names: impl Iterator<Item = &'a str>, cols: usize, label_max: f32, label: &TextStyle, m: &mut dyn Measure) -> Grid {
        let cols = cols.max(1);
        let names: Vec<&str> = names.collect();
        // Most labels are surely one line or surely two by their letters'
        // widths alone: guessed on several cores; the rest measured here,
        // or in a huge folder taken as two lines (a row a line taller at
        // worst, never a label cut) — shaping half a million names would
        // take seconds.
        let table = letters(label, m);
        let guesses = guess(&names, label_max, &table);
        let exact = names.len() <= MEASURED;
        let wrap: Vec<bool> = names.iter().zip(guesses).map(|(n, g)| g.unwrap_or_else(|| !exact || wraps(n, label_max, label, m))).collect();
        let mut tops = vec![0.0];
        let mut y = 0.0;
        for row in wrap.chunks(cols) {
            y += cell_h(if row.contains(&true) { 2.0 } else { 1.0 }) + g::CELL_GAP;
            tops.push(y);
        }
        Grid { cols, tops, targets: RefCell::default() }
    }

    pub fn remember(&self, index: usize, targets: [RectF; 2]) {
        self.targets.borrow_mut().insert(index, targets);
    }

    pub fn under(&self, indices: Range<usize>, band: RectF) -> Vec<usize> {
        let meets = |r: &RectF| r.x < band.x + band.w && r.x + r.w > band.x && r.y < band.y + band.h && r.y + r.h > band.y;
        self.targets.borrow().range(indices).filter(|(_, pair)| pair.iter().any(meets)).map(|(&i, _)| i).collect()
    }

    pub fn rows(&self) -> usize {
        self.tops.len() - 1
    }

    pub fn top(&self, r: usize) -> f32 {
        self.tops[r.min(self.rows())]
    }

    /// Height of row `r`'s cells.
    pub fn height(&self, r: usize) -> f32 {
        self.tops[r + 1] - self.tops[r] - g::CELL_GAP
    }

    pub fn content_h(&self) -> f32 {
        self.tops[self.rows()]
    }

    /// Rows any of which lies between `from` and `to`: a scrolled view
    /// draws them, cut at its edges.
    pub fn showing(&self, from: f32, to: f32) -> Range<usize> {
        let n = self.rows();
        let first = self.tops[1..=n].partition_point(|&next| next <= from);
        first..self.tops[..n].partition_point(|&t| t < to).max(first)
    }
}

/// Up to this many labels, those the guess is unsure of are shaped to
/// be sure. Why: shaping costs microseconds a label, and in a big folder
/// half the names can sit near the cell's width: a million of them would
/// hold the frame for seconds. What it cuts: past it, an unsure label is
/// taken as two lines, so its row may be one line taller than it needs —
/// never a label cut short. At this size shaping all unsure labels stays
/// within a frame (they are remembered between frames); a million-item
/// folder lays out in about 12 ms. Nobody sees an error: at worst a gap.
const MEASURED: usize = 20_000;

/// Below this many labels the guesses stay on this thread: starting
/// threads costs more than guessing (measured: ~1 ms for 32 thousand).
const ALONE: usize = 32_768;

/// [`sure_wrap`] of every name, on several threads for many names.
fn guess(names: &[&str], max: f32, table: &Letters) -> Vec<Option<bool>> {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    if names.len() < ALONE || cores == 1 {
        return names.iter().map(|n| sure_wrap(n, max, table)).collect();
    }
    let size = names.len().div_ceil(cores);
    std::thread::scope(|s| {
        let parts: Vec<_> = names.chunks(size).map(|c| s.spawn(move || c.iter().map(|n| sure_wrap(n, max, table)).collect::<Vec<_>>())).collect();
        parts.into_iter().flat_map(|h| h.join().unwrap_or_else(|p| std::panic::resume_unwind(p))).collect()
    })
}

/// The last grid made, for `key`; `build` runs only when the key changed.
fn cached(key: Key, build: impl FnOnce() -> Grid) -> Rc<Grid> {
    thread_local! {
        static LAST: RefCell<Option<(Key, Rc<Grid>)>> = const { RefCell::new(None) };
    }
    if let Some(hit) = LAST.with(|l| l.borrow().as_ref().filter(|(k, _)| *k == key).map(|(_, g)| g.clone())) {
        return hit;
    }
    let grid = Rc::new(build());
    LAST.with(|l| *l.borrow_mut() = Some((key, grid.clone())));
    grid
}

#[cfg(test)]
mod tests {
    use super::super::tests::Mono;
    use super::*;

    #[test]
    fn visible_rows_are_the_rows_on_screen_found_without_walking_them_all() {
        let naive = |n: usize, top: f32, h: f32, gap: f32, area: RectF, scroll: f32| -> Vec<(usize, f32)> {
            (0..n).map(|i| (i, top + i as f32 * (h + gap) - scroll)).filter(|(_, y)| *y + h > area.y + 0.5 && *y < area.y + area.h - 0.5).collect()
        };
        let area = RectF::new(0.0, 40.0, 300.0, 500.0);
        for (n, scroll) in [(0, 0.0), (3, 0.0), (1000, 0.0), (1000, 123.4), (1000, 9_999.0), (200_000, 1_234_567.0), (10, 5_000.0), (1000, -80.0), (30, 700.5)] {
            for (top, h, gap) in [(40.0, 36.0, 0.0), (70.0, 40.0, 2.0)] {
                assert_eq!(visible_rows(n, top, h, gap, area, scroll), naive(n, top, h, gap, area, scroll), "n {n} scroll {scroll}");
            }
        }
    }

    #[test]
    fn a_row_is_as_tall_as_its_tallest_label() {
        let style = TextStyle { size: 12.0, weight: 400, color: nova_theme::Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        // Mono: 6.6 px a letter; 60 px fit 9 letters.
        let names = ["short", "a-much-longer-name.txt", "x", "y"];
        let grid = Grid::build(names.into_iter(), 3, 60.0, &style, &mut Mono);
        assert_eq!(grid.rows(), 2);
        assert_eq!(grid.height(0), cell_h(2.0), "the long name takes two lines");
        assert_eq!(grid.height(1), cell_h(1.0));
        assert_eq!(grid.content_h(), cell_h(2.0) + cell_h(1.0) + 2.0 * g::CELL_GAP);
        assert_eq!(grid.showing(cell_h(2.0) + g::CELL_GAP, 10_000.0), 1..2);
        assert_eq!(grid.showing(0.0, 1.0), 0..1);
        assert_eq!(grid.showing(-50.0, 1.0), 0..1, "pulled past the top");
        assert_eq!(grid.showing(cell_h(2.0) - 1.0, cell_h(2.0) + g::CELL_GAP + 1.0), 0..2, "the first ends, the second starts");
        assert_eq!(grid.showing(1e6, 2e6), 2..2);
    }

    #[test]
    fn guesses_on_many_threads_lay_out_as_measuring_every_label() {
        let style = TextStyle { size: 12.0, weight: 400, color: nova_theme::Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        let names: Vec<String> = (0..40_000).map(|i| if i % 3 == 0 { format!("файл-{i}") } else { format!("a-rather-long-name-{i}.txt") }).collect();
        let grid = Grid::build(names.iter().map(String::as_str), 4, 60.0, &style, &mut Mono);
        let mut tops = vec![0.0];
        let mut y = 0.0;
        for row in names.chunks(4) {
            y += cell_h(if row.iter().any(|n| Mono.text_width(n, &style) > 60.0) { 2.0 } else { 1.0 }) + g::CELL_GAP;
            tops.push(y);
        }
        assert_eq!((grid.cols, grid.tops), (4, tops));
    }

    #[test]
    fn the_grid_is_made_again_only_when_what_it_depends_on_changes() {
        let style = TextStyle { size: 12.0, weight: 400, color: nova_theme::Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        let built = std::cell::Cell::new(0);
        let get = |rev: u64, cols: usize| {
            cached((rev, cols, 60f32.to_bits(), style_key(&style)), || {
                built.set(built.get() + 1);
                Grid::build(["a", "b"].into_iter(), cols, 60.0, &style, &mut Mono)
            })
        };
        get(u64::MAX, 2);
        get(u64::MAX, 2);
        assert_eq!(built.get(), 1, "a frame with nothing changed reuses the layout");
        get(u64::MAX, 1);
        get(u64::MAX - 1, 1);
        assert_eq!(built.get(), 3, "new columns or new items lay it out again");
    }
}
