// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Points and rectangles in the picture's pixels.

pub use nova_anim::RectF;

/// A point: (x, y).
pub type Pt = (f32, f32);

/// The rectangle with corners `a` and `b`.
pub fn span(a: Pt, b: Pt) -> RectF {
    let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
    let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
    RectF::new(x0, y0, x1 - x0, y1 - y0)
}

pub fn inflate(r: RectF, d: f32) -> RectF {
    RectF::new(r.x - d, r.y - d, r.w + 2.0 * d, r.h + 2.0 * d)
}

pub fn contains(r: RectF, p: Pt) -> bool {
    p.0 >= r.x && p.1 >= r.y && p.0 <= r.x + r.w && p.1 <= r.y + r.h
}

/// The smallest rectangle holding both.
pub fn union(a: RectF, b: RectF) -> RectF {
    let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
    let (x1, y1) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
    RectF::new(x0, y0, x1 - x0, y1 - y0)
}

/// What two rectangles share, if anything.
pub fn intersect(a: RectF, b: RectF) -> Option<RectF> {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let (x1, y1) = ((a.x + a.w).min(b.x + b.w), (a.y + a.h).min(b.y + b.h));
    (x1 > x0 && y1 > y0).then(|| RectF::new(x0, y0, x1 - x0, y1 - y0))
}

pub fn dist(a: Pt, b: Pt) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// How far `p` is from the segment `a`–`b`.
pub fn dist_to_segment(p: Pt, a: Pt, b: Pt) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    if len2 <= f32::EPSILON {
        return dist(p, a);
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0);
    dist(p, (a.0 + t * dx, a.1 + t * dy))
}

/// `to` moved so that `from`–`to` runs at a multiple of 45° (Shift).
pub fn snap45(from: Pt, to: Pt) -> Pt {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let len = (dx * dx + dy * dy).sqrt();
    let step = std::f32::consts::FRAC_PI_4;
    let angle = (dy.atan2(dx) / step).round() * step;
    (from.0 + len * angle.cos(), from.1 + len * angle.sin())
}

/// `to` moved so that the rectangle from `from` is a square (Shift).
pub fn square(from: Pt, to: Pt) -> Pt {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let side = dx.abs().max(dy.abs());
    (from.0 + side.copysign(dx), from.1 + side.copysign(dy))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangles_and_distances() {
        assert_eq!(span((10.0, 20.0), (4.0, 2.0)), RectF::new(4.0, 2.0, 6.0, 18.0));
        assert_eq!(union(RectF::new(0.0, 0.0, 2.0, 2.0), RectF::new(5.0, 1.0, 1.0, 4.0)), RectF::new(0.0, 0.0, 6.0, 5.0));
        assert_eq!(intersect(RectF::new(0.0, 0.0, 4.0, 4.0), RectF::new(2.0, 2.0, 4.0, 4.0)), Some(RectF::new(2.0, 2.0, 2.0, 2.0)));
        assert_eq!(intersect(RectF::new(0.0, 0.0, 1.0, 1.0), RectF::new(2.0, 2.0, 1.0, 1.0)), None);
        assert_eq!(dist_to_segment((5.0, 3.0), (0.0, 0.0), (10.0, 0.0)), 3.0);
        assert_eq!(dist_to_segment((-4.0, 3.0), (0.0, 0.0), (10.0, 0.0)), 5.0, "past the end: to the end point");
    }

    #[test]
    fn shift_snaps_lines_and_squares() {
        let p = snap45((0.0, 0.0), (10.0, 1.0));
        assert!((p.0 - 10.05).abs() < 0.01 && p.1.abs() < 0.001, "{p:?}");
        let p = snap45((0.0, 0.0), (10.0, 9.0));
        assert!((p.0 - p.1).abs() < 0.001, "diagonal: {p:?}");
        assert_eq!(square((0.0, 0.0), (-3.0, 8.0)), (-8.0, 8.0));
    }
}
