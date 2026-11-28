// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The desk's virtual grid that widgets stand on: cells of
//! [`CELL`] with [`GAP`] between,
//! as many as fit between the edges kept free, centred across the output
//! (so both sides keep the same margin and the top-right corner is a cell
//! like the top-left) and from under the top bar down.

use super::layout::{Size, BOTTOM, CELL, GAP, SIDE, TOP};
use nova_anim::RectF;

/// The grid on an output.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cells {
    /// The first cell's top-left corner.
    pub x0: f32,
    pub y0: f32,
    pub cols: usize,
    pub rows: usize,
}

/// From one cell to the next, logical px.
pub const STEP: f32 = CELL + GAP;

impl Cells {
    pub fn on(area: (f32, f32)) -> Cells {
        let count = |room: f32| (((room + GAP) / STEP).floor() as usize).max(1);
        let cols = count(area.0 - 2.0 * SIDE);
        let rows = count(area.1 - TOP - BOTTOM);
        let across = cols as f32 * STEP - GAP;
        Cells { x0: ((area.0 - across) / 2.0).max(SIDE).floor(), y0: TOP, cols, rows }
    }

    /// The corner of cell (`col`, `row`).
    pub fn at(&self, col: usize, row: usize) -> (f32, f32) {
        (self.x0 + col as f32 * STEP, self.y0 + row as f32 * STEP)
    }

    /// How many cells across and down a widget of `size` takes.
    pub fn span(size: Size) -> (usize, usize) {
        let (w, h) = size.px();
        (((w + GAP) / STEP).round() as usize, ((h + GAP) / STEP).round() as usize)
    }

    /// Every corner a widget of `size` can take, row by row.
    pub fn corners(&self, size: Size) -> impl Iterator<Item = (f32, f32)> + '_ {
        let (sc, sr) = Cells::span(size);
        let (cols, rows) = (self.cols.saturating_sub(sc) + 1, self.rows.saturating_sub(sr) + 1);
        (0..rows).flat_map(move |r| (0..cols).map(move |c| self.at(c, r)))
    }

    /// The corner nearest to (`x`, `y`) a widget of `size` can take.
    pub fn snap(&self, size: Size, (x, y): (f32, f32)) -> (f32, f32) {
        let (sc, sr) = Cells::span(size);
        let pick = |v: f32, from: f32, n: usize, span: usize| ((v - from) / STEP).round().clamp(0.0, n.saturating_sub(span) as f32) as usize;
        self.at(pick(x, self.x0, self.cols, sc), pick(y, self.y0, self.rows, sr))
    }

    /// Every cell's rect, to draw the grid.
    pub fn rects(&self) -> impl Iterator<Item = RectF> + '_ {
        (0..self.rows).flat_map(move |r| (0..self.cols).map(move |c| self.at(c, r))).map(|(x, y)| RectF::new(x, y, CELL, CELL))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_fits_the_output_with_even_margins_at_the_sides() {
        let g = Cells::on((1920.0, 1080.0));
        assert_eq!((g.cols, g.rows), (9, 4));
        let right = 1920.0 - (g.x0 + g.cols as f32 * STEP - GAP);
        assert!((right - g.x0).abs() <= 1.0, "left {} right {right}", g.x0);
        assert_eq!(g.y0, TOP);
        // An output of 1706×960 logical points (2560×1440 at a scale of 1.5).
        let g = Cells::on((1706.0, 960.0));
        assert_eq!((g.cols, g.rows), (8, 4));
        // 2560×1440 at a scale of 1: twelve columns.
        assert_eq!(Cells::on((2560.0, 1440.0)).cols, 12);
    }

    #[test]
    fn a_drop_snaps_to_the_nearest_cell_a_widget_fits() {
        let g = Cells::on((1920.0, 1080.0));
        assert_eq!(g.snap(Size::S, (g.x0 + 80.0, g.y0 + 120.0)), g.at(0, 1));
        assert_eq!(g.snap(Size::S, (g.x0 + 110.0, g.y0 - 40.0)), g.at(1, 0));
        // Past the right edge: the last column a wide widget fits in.
        assert_eq!(g.snap(Size::W, (5000.0, 0.0)), g.at(5, 0));
        assert_eq!(g.snap(Size::L, (5000.0, 5000.0)), g.at(7, 2));
        assert_eq!(Cells::span(Size::M), (2, 1));
        assert_eq!(g.corners(Size::L).count(), 8 * 3);
        assert_eq!(g.rects().count(), 36);
    }
}
