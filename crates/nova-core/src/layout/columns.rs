// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's own tiling, the default: up to three equal columns, then two
//! columns and a stack in the third — the behaviour agreed in the design
//! prototype. It has no parameters and no border to drag: a tile grabbed
//! by its edge floats the workspace.

use super::{Layout, LayoutConfig, Params};
use crate::Rect;

#[derive(Debug, Clone, Copy)]
pub struct Columns;

impl Layout for Columns {
    fn id(&self) -> &'static str {
        "columns"
    }

    fn title(&self) -> &'static str {
        "Колонки"
    }

    fn arrange(&self, cfg: &LayoutConfig, _: &Params, n: usize) -> Vec<Rect> {
        tile(cfg, n)
    }
}

/// Tiled frames for `n` windows, in stacking order.
///
/// Up to three windows share the width in equal columns. With more, the first
/// two keep full-height columns and the rest stack in the third column — the
/// behaviour agreed in the design prototype.
pub fn tile(cfg: &LayoutConfig, n: usize) -> Vec<Rect> {
    let a = cfg.work_area;
    let g = cfg.gap;
    if n == 0 {
        return Vec::new();
    }
    let cols = n.min(3);
    let cw = (a.w - g * (cols as f32 - 1.0)) / cols as f32;
    let col_x = |i: usize| a.x + i as f32 * (cw + g);
    if n <= 3 {
        return (0..n).map(|i| Rect::new(col_x(i), a.y, cw, a.h)).collect();
    }
    let stacked = n - 2;
    // So many in the third column that the gaps alone would fill it: they
    // go, and every window keeps a height inside the work area.
    let sg = if a.h - g * (stacked as f32 - 1.0) >= stacked as f32 { g } else { 0.0 };
    let sh = (a.h - sg * (stacked as f32 - 1.0)) / stacked as f32;
    (0..n)
        .map(|i| {
            if i < 2 {
                Rect::new(col_x(i), a.y, cw, a.h)
            } else {
                let j = (i - 2) as f32;
                Rect::new(col_x(2), a.y + j * (sh + sg), cw, sh)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_hold_their_properties() {
        super::super::props::check(&Columns, false);
    }

    fn cfg() -> LayoutConfig {
        LayoutConfig {
            work_area: Rect::new(12.0, 50.0, 1000.0, 800.0),
            screen: Rect::new(0.0, 0.0, 1024.0, 960.0),
            gap: 10.0,
            min_size: (320.0, 200.0),
        }
    }

    #[test]
    fn one_window_fills_work_area() {
        assert_eq!(tile(&cfg(), 1), vec![cfg().work_area]);
    }

    #[test]
    fn three_columns_share_width_with_gaps() {
        let r = tile(&cfg(), 3);
        let w = (1000.0 - 20.0) / 3.0;
        assert!(r.iter().all(|x| (x.w - w).abs() < 1e-3 && x.h == 800.0));
        assert!((r[2].x + r[2].w - 1012.0).abs() < 1e-3, "right edge stays inside work area");
    }

    #[test]
    fn more_than_three_stacks_in_third_column() {
        let r = tile(&cfg(), 5);
        assert_eq!(r[0].h, 800.0);
        assert_eq!(r[1].h, 800.0);
        let sh = (800.0 - 20.0) / 3.0;
        for (k, x) in r[2..].iter().enumerate() {
            assert_eq!(x.x, r[2].x);
            assert!((x.h - sh).abs() < 1e-3);
            assert!((x.y - (50.0 + k as f32 * (sh + 10.0))).abs() < 1e-3);
        }
    }

    #[test]
    fn a_crowded_third_column_never_gets_negative_heights() {
        let r = tile(&cfg(), 200);
        assert!(r.iter().all(|x| x.h > 0.0), "every window has a height");
        let last = r.last().unwrap();
        assert!((last.y + last.h - (50.0 + 800.0)).abs() < 1e-2, "and the column ends at the work area's bottom: {last:?}");
    }

    #[test]
    fn fit_size_respects_min_and_work_area() {
        assert_eq!(cfg().fit_size(50.0, 5000.0), (320.0, 800.0));
    }
}
