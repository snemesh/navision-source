// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An arrow's geometry: its style (the head and whether it bends), the
//! curve from tail to tip, where a click finds it, and the outlines that
//! draw it — one for the window and the PNG alike.

use crate::geom::{dist, dist_to_segment, Pt};
use tiny_skia::{Path, PathBuilder};

/// The head an arrow ends in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Head {
    /// A filled triangle, as macOS Markup draws it.
    #[default]
    Filled,
    /// Two strokes, as a pen draws one.
    Open,
    /// A filled triangle at both ends.
    Double,
    /// The shaft widens from a thin tail into the head, like a brush stroke.
    Wedge,
}

impl Head {
    pub const ALL: [Head; 4] = [Head::Filled, Head::Open, Head::Double, Head::Wedge];

    /// Its name in the menu.
    pub fn name(self) -> &'static str {
        match self {
            Head::Filled => "Классическая",
            Head::Open => "Открытая",
            Head::Double => "Двусторонняя",
            Head::Wedge => "Клин",
        }
    }

    /// Its name for agents (`mark_screenshot`).
    pub fn key(self) -> &'static str {
        match self {
            Head::Filled => "filled",
            Head::Open => "open",
            Head::Double => "double",
            Head::Wedge => "wedge",
        }
    }

    pub fn of_key(key: &str) -> Option<Head> {
        Head::ALL.into_iter().find(|h| h.key().eq_ignore_ascii_case(key))
    }
}

/// How new arrows look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ArrowStyle {
    pub head: Head,
    /// New arrows bend ([`CURVED`]); their middle handle bends them more.
    pub curved: bool,
}

/// How far a curved arrow bends when drawn: its middle this many lengths
/// off the straight line, to the left of the way it points.
pub const CURVED: f32 = 0.18;

/// A bend smaller than this is a straight arrow.
const STRAIGHT: f32 = 0.02;

/// The curve of an arrow from `from` to `to` bent by `bend` (its middle
/// `bend` lengths off the straight line, to the left of the way it
/// points): a quadratic Bézier with control point `c`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Curve {
    pub a: Pt,
    pub c: Pt,
    pub b: Pt,
}

impl Curve {
    pub fn new(from: Pt, to: Pt, bend: f32) -> Curve {
        let mid = ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
        // Left of the way it points, on a screen whose y goes down.
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let n = (dy, -dx);
        // B(½) = ¼a + ½c + ¼b: the middle lands `bend` lengths off.
        Curve { a: from, c: (mid.0 + 2.0 * bend * n.0, mid.1 + 2.0 * bend * n.1), b: to }
    }

    pub fn at(&self, t: f32) -> Pt {
        let u = 1.0 - t;
        let (k0, k1, k2) = (u * u, 2.0 * u * t, t * t);
        (k0 * self.a.0 + k1 * self.c.0 + k2 * self.b.0, k0 * self.a.1 + k1 * self.c.1 + k2 * self.b.1)
    }

    /// The point in the middle of the curve: the handle that bends it.
    pub fn middle(&self) -> Pt {
        self.at(0.5)
    }

    /// The curve as a line through points close enough to draw it.
    pub fn points(&self) -> Vec<Pt> {
        let bent = dist_to_segment(self.c, self.a, self.b);
        if bent < 0.25 {
            return vec![self.a, self.b];
        }
        let n = ((bent.sqrt() * 4.0) as usize).clamp(8, 48);
        (0..=n).map(|i| self.at(i as f32 / n as f32)).collect()
    }
}

/// The bend that puts an arrow's middle at `p` (its middle handle dragged
/// there); a nearly straight one is straight.
pub fn bend_through(from: Pt, to: Pt, p: Pt) -> f32 {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let len2 = dx * dx + dy * dy;
    if len2 < 1.0 {
        return 0.0;
    }
    let mid = ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
    // Along the left normal (dy, −dx), in lengths.
    let bend = ((p.0 - mid.0) * dy - (p.1 - mid.1) * dx) / len2;
    if bend.abs() < STRAIGHT { 0.0 } else { bend.clamp(-1.0, 1.0) }
}

/// How far `p` is from a line through `points`.
pub fn dist_to_line(p: Pt, points: &[Pt]) -> f32 {
    match points {
        [] => f32::INFINITY,
        [one] => dist(p, *one),
        _ => points.windows(2).map(|w| dist_to_segment(p, w[0], w[1])).fold(f32::INFINITY, f32::min),
    }
}

/// The length of a line through `points`.
fn length(points: &[Pt]) -> f32 {
    points.windows(2).map(|w| dist(w[0], w[1])).sum()
}

/// The line through `points` with `start` cut off its start and `end` off
/// its end (along it).
fn trim(points: &[Pt], start: f32, end: f32) -> Vec<Pt> {
    let total = length(points);
    let (from, to) = (start.max(0.0), (total - end.max(0.0)).max(start + 0.01));
    let mut out = Vec::new();
    let mut walked = 0.0;
    for w in points.windows(2) {
        let seg = dist(w[0], w[1]);
        let (s, e) = (walked, walked + seg);
        let at = |d: f32| {
            let t = if seg > 0.0 { ((d - s) / seg).clamp(0.0, 1.0) } else { 0.0 };
            (w[0].0 + (w[1].0 - w[0].0) * t, w[0].1 + (w[1].1 - w[0].1) * t)
        };
        if e >= from && s <= to {
            if out.is_empty() {
                out.push(at(from.max(s)));
            }
            out.push(at(to.min(e)));
        }
        walked = e;
    }
    if out.len() < 2 {
        out = vec![points[0], points[0]];
    }
    out
}

/// The point `d` along the line back from its end, and the unit way the
/// line runs there (towards the end).
fn back_from_end(points: &[Pt], d: f32) -> (Pt, Pt) {
    let tip = *points.last().expect("a line has points");
    let mut left = d;
    for w in points.windows(2).rev() {
        let seg = dist(w[0], w[1]);
        if seg >= left || std::ptr::eq(w.as_ptr(), points.as_ptr()) {
            let t = if seg > 0.0 { (1.0 - left / seg).max(0.0) } else { 0.0 };
            let at = (w[0].0 + (w[1].0 - w[0].0) * t, w[0].1 + (w[1].1 - w[0].1) * t);
            let (ux, uy) = (tip.0 - at.0, tip.1 - at.1);
            let len = (ux * ux + uy * uy).sqrt().max(1e-3);
            return (at, (ux / len, uy / len));
        }
        left -= seg;
    }
    (points[0], (1.0, 0.0))
}

/// What draws an arrow: lines stroked at their width, shapes filled.
pub(crate) struct Outline {
    /// (path, width): the shaft, an open head.
    pub strokes: Vec<(Path, f32)>,
    /// Filled heads, a wedge's body.
    pub fills: Vec<Path>,
}

/// The arrow along `points` (tail first) in `head`'s style, `w` thick
/// (pixmap px); none when it has no length.
pub(crate) fn outline(points: &[Pt], head: Head, w: f32) -> Option<Outline> {
    let len = length(points);
    if len < 0.5 {
        return None;
    }
    let size = (w * 4.2).max(9.0).min(len * 0.6);
    let mut out = Outline { strokes: Vec::new(), fills: Vec::new() };
    match head {
        Head::Filled | Head::Double => {
            let double = head == Head::Double;
            let size = if double { size.min(len * 0.4) } else { size };
            // The shaft stops inside the heads, so its round end hides there.
            let cut = size * 0.8;
            out.strokes.push((polyline(&trim(points, if double { cut } else { 0.0 }, cut))?, w));
            out.fills.push(triangle(points, size, size * 0.62)?);
            if double {
                let back: Vec<Pt> = points.iter().rev().copied().collect();
                out.fills.push(triangle(&back, size, size * 0.62)?);
            }
        }
        Head::Open => {
            let (base, (ux, uy)) = back_from_end(points, size * 0.9);
            let tip = *points.last()?;
            let half = size * 0.55;
            out.strokes.push((polyline(&trim(points, 0.0, w * 0.3))?, w));
            let mut pb = PathBuilder::new();
            pb.move_to(base.0 - uy * half, base.1 + ux * half);
            pb.line_to(tip.0, tip.1);
            pb.line_to(base.0 + uy * half, base.1 - ux * half);
            out.strokes.push((pb.finish()?, w));
        }
        Head::Wedge => {
            let size = (size * 1.2).min(len * 0.6);
            let body = trim(points, 0.0, size * 0.8);
            out.fills.push(wedge(&body, w * 0.12, w * 0.85)?);
            out.fills.push(triangle(points, size, size * 0.62)?);
        }
    }
    Some(out)
}

fn polyline(points: &[Pt]) -> Option<Path> {
    let mut pb = PathBuilder::new();
    pb.move_to(points[0].0, points[0].1);
    for p in &points[1..] {
        pb.line_to(p.0, p.1);
    }
    pb.finish()
}

/// A head `size` long and `half` wide each way at the end of `points`.
fn triangle(points: &[Pt], size: f32, half: f32) -> Option<Path> {
    let tip = *points.last()?;
    let (base, (ux, uy)) = back_from_end(points, size);
    let mut pb = PathBuilder::new();
    pb.move_to(tip.0, tip.1);
    pb.line_to(base.0 - uy * half, base.1 + ux * half);
    pb.line_to(base.0 + uy * half, base.1 - ux * half);
    pb.close();
    pb.finish()
}

/// A band along `points` whose half width grows from `thin` to `wide`.
fn wedge(points: &[Pt], thin: f32, wide: f32) -> Option<Path> {
    let total = length(points).max(1e-3);
    let mut walked = 0.0;
    let mut left = Vec::with_capacity(points.len());
    let mut right = Vec::with_capacity(points.len());
    for (i, p) in points.iter().enumerate() {
        if i > 0 {
            walked += dist(points[i - 1], *p);
        }
        // The way the line runs here: from the point before to the one after.
        let (a, b) = (points[i.saturating_sub(1)], points[(i + 1).min(points.len() - 1)]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = (dx * dx + dy * dy).sqrt().max(1e-3);
        let (nx, ny) = (-dy / l, dx / l);
        let hw = thin + (wide - thin) * (walked / total);
        left.push((p.0 + nx * hw, p.1 + ny * hw));
        right.push((p.0 - nx * hw, p.1 - ny * hw));
    }
    let mut pb = PathBuilder::new();
    pb.move_to(left[0].0, left[0].1);
    for p in left.iter().skip(1).chain(right.iter().rev()) {
        pb.line_to(p.0, p.1);
    }
    pb.close();
    pb.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bend_puts_the_middle_off_the_line_and_back() {
        let c = Curve::new((0.0, 0.0), (100.0, 0.0), 0.2);
        let m = c.middle();
        // Pointing right, left of the way is up (y goes down).
        assert!((m.0 - 50.0).abs() < 1e-3 && (m.1 + 20.0).abs() < 1e-3, "{m:?}");
        assert!((bend_through((0.0, 0.0), (100.0, 0.0), m) - 0.2).abs() < 1e-4);
        assert_eq!(bend_through((0.0, 0.0), (100.0, 0.0), (50.0, 1.0)), 0.0, "nearly straight is straight");
        assert_eq!(Curve::new((0.0, 0.0), (100.0, 0.0), 0.0).points().len(), 2);
        let pts = c.points();
        assert!(pts.len() > 8 && pts[0] == (0.0, 0.0) && *pts.last().unwrap() == (100.0, 0.0));
        assert!(dist_to_line((50.0, -20.0), &pts) < 0.5, "the line passes the middle");
        assert!(dist_to_line((50.0, 0.0), &pts) > 15.0, "not the straight line");
    }

    #[test]
    fn every_head_draws_and_trimming_keeps_the_line() {
        let pts = Curve::new((0.0, 0.0), (200.0, 0.0), 0.15).points();
        for head in Head::ALL {
            let o = outline(&pts, head, 4.0).unwrap_or_else(|| panic!("{head:?}"));
            assert!(!o.strokes.is_empty() || !o.fills.is_empty());
            assert_eq!(o.fills.len(), match head {
                Head::Filled => 1,
                Head::Open => 0,
                Head::Double | Head::Wedge => 2,
            });
            assert_eq!(Head::of_key(head.key()), Some(head));
        }
        assert!(outline(&[(1.0, 1.0), (1.0, 1.0)], Head::Filled, 4.0).is_none());
        let t = trim(&[(0.0, 0.0), (10.0, 0.0), (20.0, 0.0)], 5.0, 5.0);
        assert_eq!((t[0], *t.last().unwrap()), ((5.0, 0.0), (15.0, 0.0)));
        let (at, way) = back_from_end(&[(0.0, 0.0), (10.0, 0.0)], 4.0);
        assert_eq!((at, way), ((6.0, 0.0), (1.0, 0.0)));
    }
}
