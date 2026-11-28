// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Обзор» laid out to the window. On its desktop of its own the screen
//! takes three rows of tiles and nothing scrolls: the processor, graphics,
//! power and memory; the load chart (twice as wide), the temperatures and
//! the network; the drives, the busiest programs and the journal. A window
//! too low for that keeps the rows at their own height and scrolls; a
//! narrow one puts two tiles, or one, a row. Each tile draws itself
//! (`tiles`, `system`, `lists`) into the rect this gives it.

use super::{columns, g, lists, system, tiles, Laid, View, D};
use nova_anim::RectF;
use nova_app::Measure;

/// A tile of «Обзор».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Cell {
    Cpu,
    Gpu,
    Power,
    Memory,
    Load,
    Temps,
    Net,
    Disks,
    Busiest,
    Journal,
}

/// The rows of a wide window: the tiles and their spans of 12 columns.
const WIDE_ROWS: [&[(Cell, usize)]; 3] = [
    &[(Cell::Cpu, 3), (Cell::Gpu, 3), (Cell::Power, 3), (Cell::Memory, 3)],
    &[(Cell::Load, 6), (Cell::Temps, 3), (Cell::Net, 3)],
    &[(Cell::Disks, 4), (Cell::Busiest, 4), (Cell::Journal, 4)],
];
/// The rows of a narrow one.
const NARROW_ROWS: [&[(Cell, usize)]; 7] = [
    &[(Cell::Cpu, 6), (Cell::Gpu, 6)],
    &[(Cell::Power, 6), (Cell::Memory, 6)],
    &[(Cell::Load, 12)],
    &[(Cell::Temps, 6), (Cell::Net, 6)],
    &[(Cell::Disks, 12)],
    &[(Cell::Busiest, 12)],
    &[(Cell::Journal, 12)],
];
/// A row's own height, when the window does not choose it.
const ROW_H: f32 = 296.0;
/// The lowest a row is drawn: the rings of the first row and the bars
/// under them need this much. A window that leaves less scrolls.
const ROW_MIN: f32 = 284.0;

/// Whether the rows fill `r` (a wide window's room under the header) at
/// [`ROW_MIN`] or more: then nothing scrolls.
pub(super) fn fits(r: RectF) -> bool {
    r.w + 2.0 * g::PAD >= g::WIDE && fill_h(r.h) >= ROW_MIN
}

/// A row's height when three fill `h`.
fn fill_h(h: f32) -> f32 {
    (h - 2.0 * g::GAP) / 3.0
}

/// Where each tile goes in `r`: from `r.y` down, the rows filling `r.h`
/// when they [`fits`], else each [`ROW_H`] tall.
pub(super) fn grid(r: RectF) -> Vec<(Cell, RectF)> {
    let wide = r.w + 2.0 * g::PAD >= g::WIDE;
    let row_h = if fits(r) { fill_h(r.h) } else { ROW_H };
    let rows: &[&[(Cell, usize)]] = if wide { &WIDE_ROWS } else { &NARROW_ROWS };
    let mut y = r.y;
    let mut out = Vec::new();
    for row in rows {
        let spans: Vec<usize> = row.iter().map(|(_, n)| *n).collect();
        for (&(cell, _), (x, w)) in row.iter().zip(columns(r.x, r.w, &spans)) {
            out.push((cell, RectF::new(x, y, w, row_h)));
        }
        y += row_h + g::GAP;
    }
    out
}

/// «Обзор» in `r`; where it ends.
pub(super) fn tab(d: &mut D, v: &View, r: RectF, m: &mut dyn Measure) -> Laid {
    let Some(s) = &v.feed.snap else {
        let ink2 = d.ink2();
        d.line(r.x, r.y + 20.0, 24.0, "Читаю, что делает машина…", d.ts(15.0, 500, ink2));
        return Laid { bottom: r.y + 64.0, scroll_max: 0.0 };
    };
    let cells = grid(r);
    for &(cell, t) in &cells {
        d.tile("tile", t);
        match cell {
            Cell::Cpu => tiles::cpu(d, s, t, m),
            Cell::Gpu => tiles::gpu(d, s, v.feed.gpu_busy, t, m),
            Cell::Power => tiles::power(d, v, s, t, m),
            Cell::Memory => tiles::mem(d, s, t, m),
            Cell::Load => system::load(d, v, s, t, m),
            Cell::Temps => system::temps(d, s, t, m),
            Cell::Net => system::net(d, v, s, t, m),
            Cell::Disks => system::disks(d, s, t, m),
            Cell::Busiest => lists::busiest(d, v, s, t, m),
            Cell::Journal => lists::journal(d, v, t, m),
        }
    }
    let bottom = cells.iter().map(|(_, t)| t.y + t.h).fold(r.y, f32::max);
    Laid { bottom, scroll_max: 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The room under the header of «Мониторинг» on a 1920×1080 screen
    /// (the work area starts 50 px down there, design/tokens.json).
    fn screen() -> RectF {
        let top = super::super::content_top(50.0) + g::HEADER + g::GAP;
        RectF::new(g::PAD, top, 1920.0 - 2.0 * g::PAD, 1080.0 - top - g::BOTTOM)
    }

    #[test]
    fn on_a_full_hd_screen_three_rows_fill_it_and_nothing_scrolls() {
        let r = screen();
        assert!(fits(r), "{r:?}");
        let cells = grid(r);
        assert_eq!(cells.len(), 10, "every tile");
        let bottom = cells.iter().map(|(_, t)| t.y + t.h).fold(0.0, f32::max);
        assert!((bottom - (r.y + r.h)).abs() < 0.5, "down to the bottom: {bottom} {r:?}");
        let rows: Vec<f32> = cells.iter().map(|(_, t)| t.y).fold(Vec::new(), |mut v, y| {
            if !v.contains(&y) {
                v.push(y);
            }
            v
        });
        assert_eq!(rows.len(), 3);
        let at = |c: Cell| cells.iter().find(|(x, _)| *x == c).unwrap().1;
        assert!((at(Cell::Load).w - 2.0 * at(Cell::Temps).w - g::GAP).abs() < 0.5, "the chart twice as wide");
        assert_eq!(at(Cell::Disks).y, at(Cell::Journal).y, "drives, programs and the journal share the last row");
        for (_, t) in &cells {
            assert!(t.x >= r.x - 0.01 && t.x + t.w <= r.x + r.w + 0.5, "{t:?}");
        }
    }

    #[test]
    fn a_low_or_narrow_window_scrolls_its_rows_at_their_own_height() {
        let low = RectF::new(32.0, 130.0, 1300.0, 600.0);
        assert!(!fits(low));
        assert!(grid(low).iter().all(|(_, t)| t.h == ROW_H));
        let narrow = RectF::new(16.0, 130.0, 800.0, 2000.0);
        assert!(!fits(narrow), "two a row, however tall");
        let cells = grid(narrow);
        let at = |c: Cell| cells.iter().find(|(x, _)| *x == c).unwrap().1;
        assert_eq!(at(Cell::Cpu).y, at(Cell::Gpu).y);
        assert!(at(Cell::Load).w > 700.0, "the chart a row of its own");
    }
}
