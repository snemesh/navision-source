// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where a pane's items lie, as last laid out: the window finds the items
//! under a band dragged over them from it — those scrolled off screen too,
//! which have no hits.

use super::rows::Grid;
use nova_anim::RectF;
use std::rc::Rc;

/// How a pane lays out its items, in content coordinates: window y plus
/// the pane's scroll.
#[derive(Debug, Clone)]
enum Layout {
    /// The icons view: cells of differing height from `top` ([`Grid`]),
    /// each holding the measured rectangles of its art and caption.
    Grid { x: f32, top: f32, grid: Rc<Grid> },
    /// The list and dual views: rows `h` high every `step` from `top`,
    /// `w` wide from `x`.
    Rows { x: f32, w: f32, top: f32, step: f32, h: f32 },
}

/// A pane's items as last laid out.
#[derive(Debug, Clone)]
pub struct Places {
    pub pane: usize,
    /// Where the items show on screen (window coordinates).
    pub view: RectF,
    /// How many items there are.
    n: usize,
    layout: Layout,
    /// The body's prims its items were drawn as, between the view's clip
    /// and its end (none drawn: empty), and the most the pane scrolls:
    /// what the window tells its viewer (`Hint::Scroll`).
    pub prims: (u32, u32),
    pub max: f32,
}

impl Places {
    /// The icons view's: the rows of `grid` from `top`.
    pub(super) fn grid(pane: usize, view: RectF, n: usize, x: f32, top: f32, grid: Rc<Grid>) -> Self {
        Self { pane, view, n, layout: Layout::Grid { x, top, grid }, prims: (0, 0), max: 0.0 }
    }

    pub(super) fn rows(pane: usize, view: RectF, n: usize, row: RectF, step: f32) -> Self {
        Self { pane, view, n, layout: Layout::Rows { x: row.x, w: row.w, top: row.y, step, h: row.h }, prims: (0, 0), max: 0.0 }
    }

    /// Rows of the shown list whose items meet `r` (content coordinates),
    /// top to bottom. Only the rows `r` spans are looked at.
    pub fn under(&self, r: RectF) -> Vec<usize> {
        let (x0, x1, y0, y1) = (r.x, r.x + r.w, r.y, r.y + r.h);
        match &self.layout {
            Layout::Rows { x, w, top, step, h } => {
                if x1 <= *x || x0 >= x + w || self.n == 0 {
                    return Vec::new();
                }
                let first = ((y0 - top - h) / step).floor().max(0.0) as usize;
                let last = (((y1 - top) / step).ceil().max(0.0) as usize).min(self.n);
                (first..last).filter(|&i| {
                    let t = top + i as f32 * step;
                    t < y1 && t + h > y0
                }).collect()
            }
            Layout::Grid { x, top, grid } => {
                let rows = grid.showing(y0 - top, y1 - top);
                let indices = (rows.start * grid.cols).min(self.n)..(rows.end * grid.cols).min(self.n);
                let local = RectF::new(x0 - x, y0 - top, r.w, r.h);
                grid.under(indices, local)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tests::Mono;
    use nova_paint::TextStyle;

    #[test]
    fn rows_under_a_band_are_those_it_meets() {
        let p = Places::rows(0, RectF::new(0.0, 100.0, 300.0, 200.0), 50, RectF::new(10.0, 100.0, 280.0, 30.0), 32.0);
        assert_eq!(p.under(RectF::new(20.0, 110.0, 10.0, 60.0)), [0, 1, 2], "100..130, 132..162, 164..194");
        assert_eq!(p.under(RectF::new(20.0, 130.5, 10.0, 1.0)), Vec::<usize>::new(), "between rows");
        assert_eq!(p.under(RectF::new(0.0, 100.0 + 45.0 * 32.0, 5.0, 900.0)), Vec::<usize>::new(), "left of the rows");
        assert_eq!(p.under(RectF::new(20.0, 100.0 + 45.0 * 32.0, 5.0, 900.0)), [45, 46, 47, 48, 49], "past the last");
    }

    #[test]
    fn cells_under_a_band_are_those_it_meets() {
        let style = TextStyle { size: 12.0, weight: 400, color: nova_theme::Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        let grid = Rc::new(Grid::build((0..10).map(|_| "a"), 4, 100.0, &style, &mut Mono));
        let h = grid.height(0);
        for i in 0..10 {
            let x = (i % 4) as f32 * 104.0;
            let y = grid.top(i / 4);
            grid.remember(i, [RectF::new(x + 20.0, y + 3.0, 60.0, 64.0), RectF::new(x + 5.0, y + 72.0, 90.0, 18.0)]);
        }
        let p = Places::grid(0, RectF::new(0.0, 0.0, 500.0, 500.0), 10, 0.0, 0.0, grid);
        assert_eq!(p.under(RectF::new(4.0, 74.0, 2.0, 2.0)), [0], "only the far left of the caption");
        assert!(p.under(RectF::new(5.0, 35.0, 8.0, 4.0)).is_empty(), "above that caption beside the art");
        assert_eq!(p.under(RectF::new(50.0, 10.0, 100.0, h)), [0, 1, 4, 5], "two cells across, two rows down");
        assert_eq!(p.under(RectF::new(1.0, 10.0, 3.0, 400.0)), Vec::<usize>::new(), "the space beside the art is no item's");
        assert_eq!(p.under(RectF::new(30.0, h - 8.0, 200.0, 10.0)), Vec::<usize>::new(), "nor the space under the names");
        assert_eq!(p.under(RectF::new(210.0, 2.0 * (h + 4.0) + 1.0, 200.0, 5.0)), Vec::<usize>::new(), "the last row has two cells");
    }
}
