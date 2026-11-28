// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window menu's row of layouts: a small picture of each, drawn by the
//! layout itself from four windows, so a new layout shows up here as it
//! tiles. The desktop's layout is lit in the accent; a click tiles the
//! desktop with the one under the pointer.

use super::*;
use nova_core::layout::{LayoutConfig, Params, LAYOUTS};

mod lp {
    /// A picture's button, at most; narrower when the menu is.
    pub const W: f32 = 38.0;
    pub const H: f32 = 28.0;
    pub const GAP: f32 = 6.0;
    /// The screen inside a button.
    pub const INSET: f32 = 5.0;
    /// Windows in a picture: enough to tell every layout apart.
    pub const WINDOWS: usize = 4;
    /// Gap between the windows of a picture.
    pub const TILE_GAP: f32 = 1.5;
}

/// Where layout `i` of [`LAYOUTS`] is in `row`, centered in it.
pub(super) fn cells(row: RectF) -> Vec<RectF> {
    let n = LAYOUTS.len() as f32;
    let w = lp::W.min((row.w - 16.0 - lp::GAP * (n - 1.0)) / n);
    let total = n * w + (n - 1.0) * lp::GAP;
    let x0 = row.x + (row.w - total) / 2.0;
    (0..LAYOUTS.len()).map(|i| RectF::new(x0 + i as f32 * (w + lp::GAP), row.y + (row.h - lp::H) / 2.0, w, lp::H)).collect()
}

/// The pictures in `row`; `current` is the shown desktop's layout.
pub(super) fn layout_row(c: &mut Ctx, row: RectF, current: &str) {
    for (i, (b, layout)) in cells(row).into_iter().zip(LAYOUTS).enumerate() {
        let action = Action::WindowMenu(WindowMenuItem::Layout(i));
        let here = layout.id() == current;
        let ink = if here {
            let [top, bottom] = c.accent();
            c.raised(format!("wmenu-layout-{i}"), b, PlateStyle::fill(8.0, top, bottom), &c.glow(c.input.theme.glow.pill, bottom));
            c.on_accent()
        } else if c.hovered(b, &action) {
            let ring = c.accent()[0];
            c.raised(format!("wmenu-layout-{i}"), b, PlateStyle { ring, ring_w: 2.0, ..c.chip(8.0) }, &c.chip_drops());
            c.text_color()
        } else {
            c.raised(format!("wmenu-layout-{i}"), b, c.chip(8.0), &c.chip_drops());
            c.text2()
        };
        let screen = RectF::new(b.x + lp::INSET, b.y + lp::INSET, b.w - 2.0 * lp::INSET, b.h - 2.0 * lp::INSET);
        let cfg = LayoutConfig { work_area: screen, screen, gap: lp::TILE_GAP, min_size: (1.0, 1.0) };
        let tiles = layout.arrange(&cfg, &Params::default(), lp::WINDOWS);
        // A layout that stacks its windows shows them fanned out a little.
        let stacked = tiles.windows(2).all(|p| p[0] == p[1]);
        for (k, t) in tiles.iter().enumerate() {
            let t = if stacked { RectF::new(t.x + k as f32 * 1.5, t.y + k as f32 * 1.5, t.w - 4.5, t.h - 4.5) } else { *t };
            let fill = ink.with_alpha(if stacked && k + 1 < tiles.len() { 0.3 } else { 0.6 });
            c.plate(format!("wmenu-layout-{i}-{k}"), t, PlateStyle::fill(1.5, fill, fill));
        }
        c.hits.push(Hit { rect: b, action });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_picture_says_its_layouts_name() {
        let action = Action::WindowMenu(WindowMenuItem::Layout(1));
        let scene = Scene::default();
        let (_, name) = super::super::access::describe(&scene, RectF::new(0.0, 0.0, 38.0, 28.0), &action).unwrap();
        assert_eq!(name, "Раскладка «Мастер и стопка»");
    }

    #[test]
    fn every_layout_has_a_cell_inside_the_row() {
        let row = RectF::new(100.0, 10.0, 320.0, 44.0);
        let cells = cells(row);
        assert_eq!(cells.len(), LAYOUTS.len());
        for (a, b) in cells.iter().zip(&cells[1..]) {
            assert!(a.x + a.w < b.x, "apart: {a:?} {b:?}");
        }
        assert!(cells[0].x >= row.x && cells.last().map(|c| c.x + c.w).unwrap() <= row.x + row.w);
        let narrow = super::cells(RectF::new(0.0, 0.0, 240.0, 44.0));
        assert!(narrow.last().map(|c| c.x + c.w).unwrap() <= 240.0, "a narrow menu narrows them");
    }
}
