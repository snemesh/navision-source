// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A mark over the picture: its shape, colour and weight, how big it is,
//! and where a click finds it.

use crate::{
    arrow::{bend_through, dist_to_line, Curve, Head},
    callout::{self, TextFrame},
    geom::{dist_to_segment, inflate, span, union, Pt, RectF},
};

/// A colour as RGBA, 0–255, not premultiplied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba(pub [u8; 4]);

impl Rgba {
    pub const WHITE: Rgba = Rgba([255, 255, 255, 255]);
    /// The AI arrow's own colour (NovaOS's violet): it stands apart from
    /// the marks for people.
    pub const AI: Rgba = Rgba([0x72, 0x55, 0xD8, 255]);

    const fn hex(c: u32) -> Rgba {
        Rgba([(c >> 16) as u8, (c >> 8) as u8, c as u8, 255])
    }

    /// Light enough that dark text and halos go with it.
    pub fn is_light(self) -> bool {
        let [r, g, b, _] = self.0;
        0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32 > 160.0
    }
}

/// The colours a mark can have, as macOS Markup offers them; red first.
pub const PALETTE: [(&str, Rgba); 6] = [
    ("Красный", Rgba::hex(0xFF3B30)),
    ("Жёлтый", Rgba::hex(0xFFCC00)),
    ("Зелёный", Rgba::hex(0x34C759)),
    ("Синий", Rgba::hex(0x0A84FF)),
    ("Чёрный", Rgba::hex(0x1C1C1E)),
    ("Белый", Rgba::hex(0xFFFFFF)),
];

/// How heavy a mark is: strokes, the highlighter, text and steps grow together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Width {
    Thin,
    Medium,
    Thick,
}

impl Width {
    pub const ALL: [Width; 3] = [Width::Thin, Width::Medium, Width::Thick];

    fn pick(self, [thin, medium, thick]: [f32; 3]) -> f32 {
        match self {
            Width::Thin => thin,
            Width::Medium => medium,
            Width::Thick => thick,
        }
    }

    /// Lines, arrows, ovals and boxes; `u` is [`crate::Document::unit`].
    pub fn stroke(self, u: f32) -> f32 {
        u * self.pick([2.5, 4.0, 7.0])
    }

    pub fn marker(self, u: f32) -> f32 {
        u * self.pick([12.0, 18.0, 28.0])
    }

    /// Text size in the picture's pixels.
    pub fn text(self, u: f32) -> f32 {
        u * self.pick([16.0, 22.0, 32.0])
    }

    /// Radius of a numbered step.
    pub fn step(self, u: f32) -> f32 {
        u * self.pick([11.0, 14.0, 19.0])
    }

    /// Side of a blur block.
    pub fn block(self, u: f32) -> f32 {
        u * self.pick([7.0, 11.0, 17.0])
    }
}

/// What a mark is.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// `bend`: how far its middle is off the straight line, in lengths
    /// ([`Curve`]); 0 is straight.
    Arrow { from: Pt, to: Pt, head: Head, bend: f32 },
    /// An arrow for the AI: what it points at is described; `n` numbers
    /// it on the picture and in the answer.
    AiArrow { from: Pt, to: Pt, n: u32 },
    Line { from: Pt, to: Pt },
    Oval(RectF),
    Box(RectF),
    /// The highlighter: a wide translucent stroke through the points.
    Marker(Vec<Pt>),
    /// Text from its top left; `size` is what it takes, measured with the
    /// fonts whenever the text changes. `frame`: what it stands on; a
    /// callout's tail points at `tip`.
    Text { at: Pt, text: String, size: (f32, f32), frame: TextFrame, tip: Option<Pt> },
    /// A numbered circle (①②③) around its centre.
    Step { at: Pt, n: u32 },
    /// What is under it is pixelated.
    Blur(RectF),
    /// The picture dims around it (all spotlights together cut their holes
    /// in one dim layer under the marks, [`crate::raster::spotlight`]).
    Spot(RectF),
}

impl Shape {
    /// A straight arrow with the usual head.
    pub fn arrow(from: Pt, to: Pt) -> Shape {
        Shape::Arrow { from, to, head: Head::Filled, bend: 0.0 }
    }

    /// Plain text at `at`, to be measured.
    pub fn text(at: Pt, text: &str) -> Shape {
        Shape::Text { at, text: text.to_owned(), size: (0.0, 0.0), frame: TextFrame::Plain, tip: None }
    }
}

impl Mark {
    /// A text's plate and the tail's tip, when it stands on one.
    pub fn plate(&self, u: f32) -> Option<(RectF, Option<Pt>)> {
        match &self.shape {
            Shape::Text { at, size, frame, tip, .. } if *frame != TextFrame::Plain => {
                Some((callout::plate(*at, *size, self.width.text(u)), tip.filter(|_| *frame == TextFrame::Callout)))
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub id: u64,
    /// Bumped by every change: the window draws a mark again only then.
    pub rev: u64,
    pub shape: Shape,
    pub color: Rgba,
    pub width: Width,
}

impl Mark {
    /// Where the mark draws, halo and arrowhead included (`u`: the unit).
    pub fn bounds(&self, u: f32) -> RectF {
        let stroke = self.width.stroke(u);
        // The halo under strokes, and its drop.
        let halo = stroke * 0.6 + u * 2.0;
        match &self.shape {
            Shape::Arrow { from, to, bend, .. } => {
                // A curve stays within its ends and its control point.
                let c = Curve::new(*from, *to, *bend);
                inflate(union(span(*from, *to), span(c.c, c.c)), stroke * 2.4 + halo)
            }
            Shape::AiArrow { from, to, .. } => inflate(span(*from, *to), (stroke * 2.4).max(self.width.step(u) * 0.8 + u * 3.0) + halo),
            Shape::Line { from, to } => inflate(span(*from, *to), stroke / 2.0 + halo),
            Shape::Oval(r) | Shape::Box(r) => inflate(*r, stroke / 2.0 + halo),
            Shape::Marker(points) => {
                let r = points.iter().skip(1).fold(span(points[0], points[0]), |r, p| crate::geom::union(r, span(*p, *p)));
                inflate(r, self.width.marker(u) / 2.0 + 1.0)
            }
            Shape::Text { .. } => match self.plate(u) {
                // The plate's drop, and the tail to its tip.
                Some((plate, tip)) => {
                    let r = inflate(plate, u * 3.0);
                    tip.map_or(r, |t| union(r, inflate(span(t, t), u * 2.0)))
                }
                None => {
                    let Shape::Text { at, size, .. } = &self.shape else { unreachable!() };
                    inflate(RectF::new(at.0, at.1, size.0.max(1.0), size.1.max(1.0)), u * 2.0)
                }
            },
            Shape::Step { at, .. } => {
                let r = self.width.step(u) + u * 3.0;
                RectF::new(at.0 - r, at.1 - r, 2.0 * r, 2.0 * r + u * 1.5)
            }
            Shape::Blur(r) | Shape::Spot(r) => *r,
        }
    }

    /// Where the mark itself is, without its halo and stroke: what must
    /// pass the canvas's edge for the canvas to grow.
    pub fn extent(&self, u: f32) -> RectF {
        let dot = |p: &Pt| span(*p, *p);
        match &self.shape {
            Shape::Arrow { from, to, bend, .. } => {
                let pts = Curve::new(*from, *to, *bend).points();
                pts.iter().skip(1).fold(dot(&pts[0]), |r, p| union(r, dot(p)))
            }
            Shape::AiArrow { from, to, .. } | Shape::Line { from, to } => span(*from, *to),
            Shape::Oval(r) | Shape::Box(r) | Shape::Blur(r) | Shape::Spot(r) => *r,
            Shape::Marker(points) => points.iter().skip(1).fold(dot(&points[0]), |r, p| union(r, dot(p))),
            Shape::Text { at, size, .. } => match self.plate(u) {
                Some((plate, tip)) => tip.map_or(plate, |t| union(plate, dot(&t))),
                None => RectF::new(at.0, at.1, size.0.max(1.0), size.1.max(1.0)),
            },
            Shape::Step { at, .. } => inflate(dot(at), self.width.step(u)),
        }
    }

    /// Whether a click at `p` (within `tol` px) finds the mark: on a line's
    /// stroke, an oval's or a box's outline (what is inside stays free for
    /// new marks), anywhere on text, a step or a blur.
    pub fn hit(&self, p: Pt, u: f32, tol: f32) -> bool {
        let reach = self.width.stroke(u) / 2.0 + tol;
        match &self.shape {
            Shape::Arrow { from, to, bend, .. } => dist_to_line(p, &Curve::new(*from, *to, *bend).points()) <= reach,
            Shape::Line { from, to } => dist_to_segment(p, *from, *to) <= reach,
            Shape::AiArrow { from, to, .. } => dist_to_segment(p, *from, *to) <= reach || crate::geom::dist(p, *from) <= self.width.step(u) * 0.8 + tol,
            Shape::Box(r) | Shape::Spot(r) => {
                let outer = crate::geom::contains(inflate(*r, reach), p);
                let inner = r.w > 2.0 * reach && r.h > 2.0 * reach && crate::geom::contains(inflate(*r, -reach), p);
                outer && !inner
            }
            Shape::Oval(r) => {
                let (cx, cy, rx, ry) = (r.x + r.w / 2.0, r.y + r.h / 2.0, (r.w / 2.0).max(1.0), (r.h / 2.0).max(1.0));
                let d = (((p.0 - cx) / rx).powi(2) + ((p.1 - cy) / ry).powi(2)).sqrt();
                (d - 1.0).abs() * rx.min(ry) <= reach
            }
            Shape::Marker(points) => {
                let reach = self.width.marker(u) / 2.0 + tol;
                points.windows(2).any(|w| dist_to_segment(p, w[0], w[1]) <= reach) || (points.len() == 1 && crate::geom::dist(p, points[0]) <= reach)
            }
            Shape::Text { .. } => match self.plate(u) {
                Some((plate, tip)) => {
                    crate::geom::contains(inflate(plate, tol), p) || tip.is_some_and(|t| callout::on_tail(plate, t, p, self.width.stroke(u) + tol))
                }
                None => crate::geom::contains(inflate(self.bounds(u), tol), p),
            },
            Shape::Step { .. } => crate::geom::contains(inflate(self.bounds(u), tol), p),
            Shape::Blur(r) => crate::geom::contains(inflate(*r, tol), p),
        }
    }

    /// The mark moved by (`dx`, `dy`).
    pub fn moved(&self, dx: f32, dy: f32) -> Shape {
        let m = |p: &Pt| (p.0 + dx, p.1 + dy);
        let r = |r: &RectF| RectF::new(r.x + dx, r.y + dy, r.w, r.h);
        match &self.shape {
            Shape::Arrow { from, to, head, bend } => Shape::Arrow { from: m(from), to: m(to), head: *head, bend: *bend },
            Shape::AiArrow { from, to, n } => Shape::AiArrow { from: m(from), to: m(to), n: *n },
            Shape::Line { from, to } => Shape::Line { from: m(from), to: m(to) },
            Shape::Oval(rect) => Shape::Oval(r(rect)),
            Shape::Box(rect) => Shape::Box(r(rect)),
            Shape::Marker(points) => Shape::Marker(points.iter().map(m).collect()),
            Shape::Text { at, text, size, frame, tip } => Shape::Text { at: m(at), text: text.clone(), size: *size, frame: *frame, tip: tip.as_ref().map(m) },
            Shape::Step { at, n } => Shape::Step { at: m(at), n: *n },
            Shape::Blur(rect) => Shape::Blur(r(rect)),
            Shape::Spot(rect) => Shape::Spot(r(rect)),
        }
    }

    /// The points a selected mark can be reshaped by: a line's ends (and a
    /// curved arrow's middle, which bends it), a rectangle's corners (top
    /// left, top right, bottom right, bottom left).
    pub fn handles(&self) -> Vec<Pt> {
        match &self.shape {
            Shape::Arrow { from, to, bend, .. } if *bend != 0.0 => vec![*from, *to, Curve::new(*from, *to, *bend).middle()],
            Shape::Arrow { from, to, .. } | Shape::Line { from, to } | Shape::AiArrow { from, to, .. } => vec![*from, *to],
            Shape::Oval(r) | Shape::Box(r) | Shape::Blur(r) | Shape::Spot(r) => vec![(r.x, r.y), (r.x + r.w, r.y), (r.x + r.w, r.y + r.h), (r.x, r.y + r.h)],
            // A callout's tail goes where its tip is dragged.
            Shape::Text { frame: TextFrame::Callout, tip: Some(t), .. } => vec![*t],
            Shape::Marker(_) | Shape::Text { .. } | Shape::Step { .. } => Vec::new(),
        }
    }

    /// The shape with handle `index` of [`Self::handles`] at `to`; the
    /// opposite corner of a rectangle stays.
    pub fn reshaped(&self, index: usize, to: Pt) -> Shape {
        match &self.shape {
            Shape::Arrow { from, to: end, head, bend } => match index {
                0 => Shape::Arrow { from: to, to: *end, head: *head, bend: *bend },
                1 => Shape::Arrow { from: *from, to, head: *head, bend: *bend },
                _ => Shape::Arrow { from: *from, to: *end, head: *head, bend: bend_through(*from, *end, to) },
            },
            Shape::Line { from, to: end } => if index == 0 { Shape::Line { from: to, to: *end } } else { Shape::Line { from: *from, to } },
            Shape::AiArrow { from, to: end, n } => if index == 0 { Shape::AiArrow { from: to, to: *end, n: *n } } else { Shape::AiArrow { from: *from, to, n: *n } },
            Shape::Oval(r) | Shape::Box(r) | Shape::Blur(r) | Shape::Spot(r) => {
                let corners = [(r.x, r.y), (r.x + r.w, r.y), (r.x + r.w, r.y + r.h), (r.x, r.y + r.h)];
                let rect = span(corners[(index + 2) % 4], to);
                match self.shape {
                    Shape::Oval(_) => Shape::Oval(rect),
                    Shape::Box(_) => Shape::Box(rect),
                    Shape::Spot(_) => Shape::Spot(rect),
                    _ => Shape::Blur(rect),
                }
            }
            Shape::Text { at, text, size, frame, .. } => Shape::Text { at: *at, text: text.clone(), size: *size, frame: *frame, tip: Some(to) },
            other => other.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(shape: Shape) -> Mark {
        Mark { id: 1, rev: 0, shape, color: PALETTE[0].1, width: Width::Medium }
    }

    #[test]
    fn clicks_find_strokes_and_outlines_not_the_inside_of_a_box() {
        let line = mark(Shape::arrow((0.0, 0.0), (100.0, 0.0)));
        assert!(line.hit((50.0, 3.0), 1.0, 2.0));
        assert!(!line.hit((50.0, 10.0), 1.0, 2.0));
        let b = mark(Shape::Box(RectF::new(0.0, 0.0, 100.0, 60.0)));
        assert!(b.hit((0.0, 30.0), 1.0, 2.0), "the left edge");
        assert!(!b.hit((50.0, 30.0), 1.0, 2.0), "the inside is free for an arrow");
        let o = mark(Shape::Oval(RectF::new(0.0, 0.0, 100.0, 50.0)));
        assert!(o.hit((50.0, 0.5), 1.0, 2.0) && o.hit((100.0, 25.0), 1.0, 2.0));
        assert!(!o.hit((50.0, 25.0), 1.0, 2.0));
        let t = mark(Shape::Text { at: (10.0, 10.0), text: "hi".into(), size: (40.0, 20.0), frame: TextFrame::Plain, tip: None });
        assert!(t.hit((30.0, 20.0), 1.0, 0.0));
        let s = mark(Shape::Spot(RectF::new(0.0, 0.0, 100.0, 60.0)));
        assert!(s.hit((0.0, 30.0), 1.0, 2.0) && !s.hit((50.0, 30.0), 1.0, 2.0), "a spotlight by its edge, as a box");
        assert_eq!(s.handles().len(), 4);
        assert_eq!(s.reshaped(2, (50.0, 50.0)), Shape::Spot(RectF::new(0.0, 0.0, 50.0, 50.0)));
    }

    #[test]
    fn marks_move_and_reshape_by_their_handles() {
        let b = mark(Shape::Box(RectF::new(10.0, 10.0, 20.0, 20.0)));
        assert_eq!(b.moved(5.0, -5.0), Shape::Box(RectF::new(15.0, 5.0, 20.0, 20.0)));
        // Bottom right corner out: the top left stays.
        assert_eq!(b.reshaped(2, (50.0, 60.0)), Shape::Box(RectF::new(10.0, 10.0, 40.0, 50.0)));
        // Top left past the bottom right: still a rectangle.
        assert_eq!(b.reshaped(0, (40.0, 40.0)), Shape::Box(RectF::new(30.0, 30.0, 10.0, 10.0)));
        let a = mark(Shape::arrow((0.0, 0.0), (10.0, 0.0)));
        assert_eq!(a.reshaped(1, (5.0, 5.0)), Shape::arrow((0.0, 0.0), (5.0, 5.0)));
        assert_eq!(a.handles().len(), 2, "a straight arrow bends by its style");
        // A curved one has a middle handle that bends it.
        let c = mark(Shape::Arrow { from: (0.0, 0.0), to: (100.0, 0.0), head: Head::Open, bend: 0.2 });
        let h = c.handles();
        assert_eq!(h.len(), 3);
        assert!((h[2].1 + 20.0).abs() < 1e-3, "{h:?}");
        assert!(c.hit(h[2], 1.0, 2.0) && !c.hit((50.0, 0.0), 1.0, 2.0), "the curve, not the chord");
        assert!(c.bounds(1.0).y < -20.0);
        let Shape::Arrow { bend, head, .. } = c.reshaped(2, (50.0, 30.0)) else { panic!() };
        assert!((bend + 0.3).abs() < 1e-4 && head == Head::Open, "bent the other way: {bend}");
        assert_eq!(c.reshaped(2, (50.0, 0.5)), Shape::Arrow { from: (0.0, 0.0), to: (100.0, 0.0), head: Head::Open, bend: 0.0 }, "back onto the line: straight");
    }

    #[test]
    fn a_callout_is_found_on_its_plate_and_tail_and_its_tip_moves() {
        let c = mark(Shape::Text { at: (100.0, 100.0), text: "Тут".into(), size: (60.0, 28.0), frame: TextFrame::Callout, tip: Some((60.0, 220.0)) });
        let (plate, tip) = c.plate(1.0).unwrap();
        assert!(plate.x < 100.0 && tip == Some((60.0, 220.0)));
        assert!(c.hit((plate.x + 1.0, plate.y + 1.0), 1.0, 2.0), "the plate's corner");
        assert!(c.hit((65.0, 210.0), 1.0, 2.0), "the tail near its tip");
        assert!(!c.hit((200.0, 220.0), 1.0, 2.0));
        assert_eq!(c.handles(), vec![(60.0, 220.0)]);
        assert!(matches!(c.reshaped(0, (300.0, 40.0)), Shape::Text { tip: Some((300.0, 40.0)), at: (100.0, 100.0), .. }));
        assert!(matches!(c.moved(10.0, 0.0), Shape::Text { tip: Some((70.0, 220.0)), at: (110.0, 100.0), .. }));
        let b = c.bounds(1.0);
        assert!(b.y + b.h > 220.0 && b.x < 60.0, "the tail is within its bounds: {b:?}");
        assert!(c.extent(1.0).y + c.extent(1.0).h >= 220.0);
        // On a plate without a tail: no handles, found anywhere on the plate.
        let p = mark(Shape::Text { at: (100.0, 100.0), text: "Тут".into(), size: (60.0, 28.0), frame: TextFrame::Plate, tip: Some((60.0, 220.0)) });
        assert!(p.handles().is_empty() && p.plate(1.0).unwrap().1.is_none() && !p.hit((65.0, 210.0), 1.0, 2.0));
    }

    #[test]
    fn bounds_hold_the_arrowhead_and_grow_with_the_picture() {
        let a = mark(Shape::arrow((100.0, 100.0), (200.0, 100.0)));
        let small = a.bounds(1.0);
        let big = a.bounds(2.0);
        assert!(small.x < 100.0 && small.y + small.h > 100.0 + Width::Medium.stroke(1.0) * 2.0);
        assert!(big.h > small.h);
        assert!(PALETTE[1].1.is_light() && !PALETTE[0].1.is_light() && Rgba::WHITE.is_light());
    }
}
