// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Windows in a grid without holes: dwm's `gaplessgrid` (awesome's
//! `fair`, xmonad's Grid). The number of columns is the one whose cells
//! come closest to a landscape window's shape, so an ultrawide monitor gets
//! more columns and an upright one more rows; the windows a full grid
//! would not fill go to the last columns as one more row each.

use super::span::{even, row, Axis};
use super::{Layout, LayoutConfig, Params};
use crate::Rect;

/// Cells look best near this width to height (between 4:3 and 16:9).
const CELL_ASPECT: f32 = 1.5;
/// How much a cell left empty in a full grid weighs against a cell's shape.
const EMPTY_WEIGHT: f32 = 0.5;

#[derive(Debug, Clone, Copy)]
pub struct Grid;

/// Columns for `n` windows in `a`.
fn columns(a: Rect, n: usize) -> usize {
    let score = |c: usize| {
        let rows = n.div_ceil(c);
        let aspect = (a.w / c as f32) / (a.h / rows as f32);
        (aspect / CELL_ASPECT).ln().abs() + EMPTY_WEIGHT * (c * rows - n) as f32 / n as f32
    };
    (1..=n).min_by(|&x, &y| score(x).total_cmp(&score(y))).unwrap_or(1)
}

impl Layout for Grid {
    fn id(&self) -> &'static str {
        "grid"
    }

    fn title(&self) -> &'static str {
        "Сетка"
    }

    /// Column by column, top to bottom.
    fn arrange(&self, cfg: &LayoutConfig, _: &Params, n: usize) -> Vec<Rect> {
        if n == 0 {
            return Vec::new();
        }
        let a = cfg.work_area;
        let c = columns(a, n);
        let (base, extra) = (n / c, n % c);
        even(Axis::X.of(a), c, cfg.gap)
            .into_iter()
            .enumerate()
            .flat_map(|(j, col)| row(Axis::X.rect(a, col), Axis::Y, base + usize::from(j >= c - extra), cfg.gap))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::props::{self, cfg_of};
    use super::*;

    #[test]
    fn grid_holds_its_properties() {
        props::check(&Grid, false);
    }

    #[test]
    fn columns_follow_the_monitors_shape() {
        let wide = Rect::new(0.0, 0.0, 1896.0, 934.0);
        assert_eq!([1, 2, 3, 4, 5, 6, 9].map(|n| columns(wide, n)), [1, 2, 2, 2, 3, 3, 4]);
        let ultrawide = Rect::new(0.0, 0.0, 3416.0, 1334.0);
        assert!(columns(ultrawide, 6) > columns(wide, 6) || columns(ultrawide, 4) > columns(wide, 4));
        let upright = Rect::new(0.0, 0.0, 1056.0, 1774.0);
        assert_eq!(columns(upright, 4), 1, "an upright monitor stacks rows");
    }

    #[test]
    fn leftovers_go_to_the_last_columns() {
        let c = cfg_of(Rect::new(0.0, 0.0, 1896.0, 934.0), 0.0);
        let r = Grid.arrange(&c, &Params::default(), 5);
        assert_eq!(r.iter().filter(|f| f.x == 0.0).count(), 1, "first column: one window");
        assert_eq!(r.iter().filter(|f| f.x > 1800.0 - 632.0 && f.x < 1300.0).count(), 2);
        assert_eq!(r[0].h, 934.0);
    }
}
