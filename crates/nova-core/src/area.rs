// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Rectangles of the screenshot's area picker: a drag's selection, moving
//! and resizing it within its screen. Shared by the compositor's picker,
//! a Mac's under its own pointer and the capture program.

use crate::Rect;

/// The smallest selection the handles leave.
pub const AREA_MIN: f32 = 8.0;

pub fn contains(r: Rect, x: f32, y: f32) -> bool {
    x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h
}

/// The panel's first selection: the middle of the screen.
pub fn default_area(s: Rect) -> Rect {
    let (w, h) = ((s.w / 2.0).round(), (s.h / 2.0).round());
    Rect::new((s.x + (s.w - w) / 2.0).round(), (s.y + (s.h - h) / 2.0).round(), w, h)
}

pub fn clamp_point((x, y): (f64, f64), s: Rect) -> (f64, f64) {
    (x.clamp(s.x as f64, (s.x + s.w) as f64), y.clamp(s.y as f64, (s.y + s.h) as f64))
}

/// The rectangle with corners `a` and `b`, on whole logical pixels.
pub fn between(a: (f64, f64), b: (f64, f64)) -> Rect {
    let (x0, x1) = (a.0.min(b.0).round() as f32, a.0.max(b.0).round() as f32);
    let (y0, y1) = (a.1.min(b.1).round() as f32, a.1.max(b.1).round() as f32);
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

/// `r` moved by (`dx`, `dy`), kept inside `s`.
pub fn moved_within(r: Rect, dx: f32, dy: f32, s: Rect) -> Rect {
    let x = (r.x + dx).round().clamp(s.x, (s.x + s.w - r.w).max(s.x));
    let y = (r.y + dy).round().clamp(s.y, (s.y + s.h - r.h).max(s.y));
    Rect::new(x, y, r.w, r.h)
}

/// `r` with handle `index` moved to `to` (the corners and the middles of
/// the edges, clockwise from the top left): corners move two edges, edge
/// middles one. Never smaller than [`AREA_MIN`].
pub fn resized(r: Rect, index: usize, to: (f32, f32)) -> Rect {
    let (mut x0, mut y0, mut x1, mut y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
    let (left, top, right, bottom) = match index {
        0 => (true, true, false, false),
        1 => (false, true, false, false),
        2 => (false, true, true, false),
        3 => (false, false, true, false),
        4 => (false, false, true, true),
        5 => (false, false, false, true),
        6 => (true, false, false, true),
        _ => (true, false, false, false),
    };
    let (tx, ty) = (to.0.round(), to.1.round());
    if left {
        x0 = tx.min(x1 - AREA_MIN);
    }
    if right {
        x1 = tx.max(x0 + AREA_MIN);
    }
    if top {
        y0 = ty.min(y1 - AREA_MIN);
    }
    if bottom {
        y1 = ty.max(y0 + AREA_MIN);
    }
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}
