// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Cutting a side of the work area into parts with gaps between them —
//! what every layout does along x or along y.

use crate::Rect;

/// One side of a rectangle: the parts of a split are laid along it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
}

impl Axis {
    /// The longer side of `r` (x when square): splitting along it keeps
    /// parts closest to square.
    pub fn longer(r: Rect) -> Axis {
        if r.h > r.w { Axis::Y } else { Axis::X }
    }

    pub fn other(self) -> Axis {
        match self {
            Axis::X => Axis::Y,
            Axis::Y => Axis::X,
        }
    }

    /// Where `r` starts along this side and how long it is there.
    pub fn of(self, r: Rect) -> (f32, f32) {
        match self {
            Axis::X => (r.x, r.w),
            Axis::Y => (r.y, r.h),
        }
    }

    /// `r` cut down to `part` along this side.
    pub fn rect(self, r: Rect, (start, len): (f32, f32)) -> Rect {
        match self {
            Axis::X => Rect::new(start, r.y, len, r.h),
            Axis::Y => Rect::new(r.x, start, r.w, len),
        }
    }
}

/// `span` in `n` equal parts with `gap` between them. A span so crowded
/// that the gaps alone would fill it loses them: every part keeps a length.
pub fn even((start, len): (f32, f32), n: usize, gap: f32) -> Vec<(f32, f32)> {
    if n == 0 {
        return Vec::new();
    }
    let k = n as f32;
    let g = if len - gap * (k - 1.0) >= k { gap } else { 0.0 };
    let size = (len - g * (k - 1.0)) / k;
    (0..n).map(|i| (start + i as f32 * (size + g), size)).collect()
}

/// `span` in two: the first takes `ratio` of what the gap leaves.
pub fn two((start, len): (f32, f32), ratio: f32, gap: f32) -> [(f32, f32); 2] {
    let g = gap_in(len, gap);
    let first = (len - g) * ratio;
    [(start, first), (start + first + g, len - g - first)]
}

/// The gap [`two`] keeps in a span of `len`.
pub fn gap_in(len: f32, gap: f32) -> f32 {
    if len - gap >= 2.0 { gap } else { 0.0 }
}

/// `r` cut along `axis` into `n` equal rectangles, first to last.
pub fn row(r: Rect, axis: Axis, n: usize, gap: f32) -> Vec<Rect> {
    even(axis.of(r), n, gap).into_iter().map(|p| axis.rect(r, p)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn even_parts_fill_the_span_with_gaps_between() {
        let p = even((10.0, 100.0), 3, 5.0);
        assert_eq!(p.len(), 3);
        assert!((p[0].1 - 30.0).abs() < 1e-4 && (p[2].0 + p[2].1 - 110.0).abs() < 1e-4);
        assert!((p[1].0 - (p[0].0 + p[0].1) - 5.0).abs() < 1e-4);
        assert!(even((0.0, 10.0), 0, 5.0).is_empty());
    }

    #[test]
    fn a_crowded_span_drops_its_gaps() {
        let p = even((0.0, 50.0), 20, 10.0);
        assert!(p.iter().all(|&(_, l)| (l - 2.5).abs() < 1e-4));
        let [a, b] = two((0.0, 8.0), 0.5, 10.0);
        assert_eq!((a, b), ((0.0, 4.0), (4.0, 4.0)));
    }

    #[test]
    fn two_keeps_the_ratio_of_what_the_gap_leaves() {
        let [a, b] = two((0.0, 110.0), 0.3, 10.0);
        assert!((a.1 - 30.0).abs() < 1e-4 && (b.0 - 40.0).abs() < 1e-4 && (b.1 - 70.0).abs() < 1e-4);
    }

    #[test]
    fn axes_cut_their_own_side() {
        let r = Rect::new(1.0, 2.0, 30.0, 40.0);
        assert_eq!(Axis::longer(r), Axis::Y);
        assert_eq!(Axis::X.rect(r, (5.0, 6.0)), Rect::new(5.0, 2.0, 6.0, 40.0));
        assert_eq!(Axis::Y.of(r), (2.0, 40.0));
        assert_eq!(row(r, Axis::Y, 2, 0.0), vec![Rect::new(1.0, 2.0, 30.0, 20.0), Rect::new(1.0, 22.0, 30.0, 20.0)]);
    }
}
