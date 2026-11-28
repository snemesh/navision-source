// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The tools of the toolbar and how a drawing tool makes a mark from a
//! press and a drag. Tools are values behind [`Tool`]: another kind of
//! mark (the AI arrow) is one more implementation.

use crate::{
    geom::{dist, snap45, span, square, Pt},
    mark::{Shape, Width},
};

/// The toolbar's tools, in its order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolKind {
    Arrow,
    /// An arrow the AI describes what it points at.
    AiArrow,
    Oval,
    Box,
    Line,
    Marker,
    Text,
    Step,
    Blur,
    /// Everything but the area dims.
    Spot,
    Crop,
}

impl ToolKind {
    pub const ALL: [ToolKind; 11] = [ToolKind::Arrow, ToolKind::AiArrow, ToolKind::Oval, ToolKind::Box, ToolKind::Line, ToolKind::Marker, ToolKind::Text, ToolKind::Step, ToolKind::Blur, ToolKind::Spot, ToolKind::Crop];

    /// Its name in the toolbar's hint.
    pub fn name(self) -> &'static str {
        match self {
            ToolKind::Arrow => "Стрелка",
            ToolKind::AiArrow => "AI-стрелка",
            ToolKind::Oval => "Овал",
            ToolKind::Box => "Прямоугольник",
            ToolKind::Line => "Линия",
            ToolKind::Marker => "Маркер",
            ToolKind::Text => "Текст",
            ToolKind::Step => "Номер",
            ToolKind::Blur => "Размытие",
            ToolKind::Spot => "Прожектор",
            ToolKind::Crop => "Обрезка",
        }
    }

    /// Its key, by the Latin letter on it: on another layout the same
    /// physical key picks it ([`nova_edit::latin`]).
    pub fn key(self) -> char {
        match self {
            ToolKind::Arrow => 'a',
            ToolKind::AiArrow => 'i',
            ToolKind::Oval => 'o',
            ToolKind::Box => 'r',
            ToolKind::Line => 'l',
            ToolKind::Marker => 'h',
            ToolKind::Text => 't',
            ToolKind::Step => 'n',
            ToolKind::Blur => 'b',
            ToolKind::Spot => 's',
            ToolKind::Crop => 'c',
        }
    }

    /// The tool of a typed letter, in any layout.
    pub fn of_key(c: char) -> Option<ToolKind> {
        let c = nova_edit::latin(c);
        ToolKind::ALL.into_iter().find(|t| t.key() == c)
    }

    /// The tool that drags out a mark, if this is one (text, steps and
    /// the crop work by clicks of their own).
    pub fn drawing(self) -> Option<&'static dyn Tool> {
        match self {
            ToolKind::Arrow => Some(&Segment { arrow: true }),
            ToolKind::AiArrow => Some(&AiSegment),
            ToolKind::Line => Some(&Segment { arrow: false }),
            ToolKind::Oval => Some(&Frame { kind: FrameKind::Oval }),
            ToolKind::Box => Some(&Frame { kind: FrameKind::Box }),
            ToolKind::Blur => Some(&Frame { kind: FrameKind::Blur }),
            ToolKind::Spot => Some(&Frame { kind: FrameKind::Spot }),
            ToolKind::Marker => Some(&Marker),
            ToolKind::Text | ToolKind::Step | ToolKind::Crop => None,
        }
    }
}

/// How a drawing tool turns a press and a drag into a mark.
pub trait Tool: Sync {
    /// The mark a press at `at` starts.
    fn start(&self, at: Pt) -> Shape;
    /// The mark as the pointer goes from `from` to `to` with the button
    /// held; `straight`: Shift (45° lines, squares and circles).
    fn drag(&self, shape: &mut Shape, from: Pt, to: Pt, straight: bool);
    /// Whether the finished mark is kept: a click is not a mark.
    fn keep(&self, shape: &Shape, width: Width, u: f32) -> bool;
}

/// Arrows and lines; an arrow keeps the style it started with.
struct Segment {
    arrow: bool,
}

impl Tool for Segment {
    fn start(&self, at: Pt) -> Shape {
        if self.arrow { Shape::arrow(at, at) } else { Shape::Line { from: at, to: at } }
    }

    fn drag(&self, shape: &mut Shape, from: Pt, to: Pt, straight: bool) {
        let to = if straight { snap45(from, to) } else { to };
        *shape = match *shape {
            Shape::Arrow { head, bend, .. } => Shape::Arrow { from, to, head, bend },
            _ if self.arrow => Shape::arrow(from, to),
            _ => Shape::Line { from, to },
        };
    }

    fn keep(&self, shape: &Shape, width: Width, u: f32) -> bool {
        match shape {
            Shape::Arrow { from, to, .. } | Shape::Line { from, to } => dist(*from, *to) >= width.stroke(u) * 2.0,
            _ => false,
        }
    }
}

/// The AI arrow: an arrow whose number the document gives it.
struct AiSegment;

impl Tool for AiSegment {
    fn start(&self, at: Pt) -> Shape {
        Shape::AiArrow { from: at, to: at, n: 0 }
    }

    fn drag(&self, shape: &mut Shape, from: Pt, to: Pt, straight: bool) {
        let to = if straight { snap45(from, to) } else { to };
        let n = if let Shape::AiArrow { n, .. } = shape { *n } else { 0 };
        *shape = Shape::AiArrow { from, to, n };
    }

    fn keep(&self, shape: &Shape, width: Width, u: f32) -> bool {
        matches!(shape, Shape::AiArrow { from, to, .. } if dist(*from, *to) >= width.stroke(u) * 2.0)
    }
}

#[derive(Clone, Copy)]
enum FrameKind {
    Oval,
    Box,
    Blur,
    Spot,
}

/// Ovals, boxes, blurs and spotlights: a rectangle dragged out.
struct Frame {
    kind: FrameKind,
}

impl Frame {
    fn shape(&self, r: crate::geom::RectF) -> Shape {
        match self.kind {
            FrameKind::Oval => Shape::Oval(r),
            FrameKind::Box => Shape::Box(r),
            FrameKind::Blur => Shape::Blur(r),
            FrameKind::Spot => Shape::Spot(r),
        }
    }
}

impl Tool for Frame {
    fn start(&self, at: Pt) -> Shape {
        self.shape(span(at, at))
    }

    fn drag(&self, shape: &mut Shape, from: Pt, to: Pt, straight: bool) {
        let to = if straight { square(from, to) } else { to };
        *shape = self.shape(span(from, to));
    }

    fn keep(&self, shape: &Shape, width: Width, u: f32) -> bool {
        match shape {
            Shape::Oval(r) | Shape::Box(r) | Shape::Blur(r) | Shape::Spot(r) => r.w.max(r.h) >= width.stroke(u) * 3.0 && r.w.min(r.h) >= 2.0,
            _ => false,
        }
    }
}

/// The highlighter: it follows the pointer; Shift keeps it straight.
struct Marker;

impl Tool for Marker {
    fn start(&self, at: Pt) -> Shape {
        Shape::Marker(vec![at])
    }

    fn drag(&self, shape: &mut Shape, from: Pt, to: Pt, straight: bool) {
        let Shape::Marker(points) = shape else { return };
        if straight {
            *points = vec![from, (to.0, from.1)];
        } else if points.last().is_none_or(|last| dist(*last, to) >= 1.5) {
            points.push(to);
        }
    }

    fn keep(&self, shape: &Shape, _: Width, _: f32) -> bool {
        matches!(shape, Shape::Marker(points) if points.len() >= 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_pick_tools_in_either_layout() {
        assert_eq!(ToolKind::of_key('A'), Some(ToolKind::Arrow));
        assert_eq!(ToolKind::of_key('ф'), Some(ToolKind::Arrow));
        assert_eq!(ToolKind::of_key('с'), Some(ToolKind::Crop));
        assert_eq!(ToolKind::of_key('Ы'), Some(ToolKind::Spot), "by the key, in either case");
        assert_eq!(ToolKind::of_key('z'), None);
        let mut keys: Vec<char> = ToolKind::ALL.iter().map(|t| t.key()).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), ToolKind::ALL.len(), "no key for two tools");
    }

    #[test]
    fn a_drag_shapes_the_mark_and_a_click_makes_none() {
        let arrow = ToolKind::Arrow.drawing().unwrap();
        let mut s = arrow.start((10.0, 10.0));
        assert!(!arrow.keep(&s, Width::Medium, 1.0), "a click");
        arrow.drag(&mut s, (10.0, 10.0), (110.0, 14.0), true);
        let Shape::Arrow { to, .. } = s else { panic!() };
        assert!((to.1 - 10.0).abs() < 0.01, "Shift keeps it level: {to:?}");
        // A styled arrow keeps its style while dragged.
        let mut s = Shape::Arrow { from: (0.0, 0.0), to: (0.0, 0.0), head: crate::arrow::Head::Wedge, bend: 0.2 };
        arrow.drag(&mut s, (0.0, 0.0), (50.0, 50.0), false);
        assert_eq!(s, Shape::Arrow { from: (0.0, 0.0), to: (50.0, 50.0), head: crate::arrow::Head::Wedge, bend: 0.2 });
        assert!(arrow.keep(&s, Width::Medium, 1.0));
        let oval = ToolKind::Oval.drawing().unwrap();
        let mut s = oval.start((50.0, 50.0));
        oval.drag(&mut s, (50.0, 50.0), (10.0, 80.0), true);
        assert_eq!(s, Shape::Oval(crate::geom::RectF::new(10.0, 50.0, 40.0, 40.0)), "a circle");
        let marker = ToolKind::Marker.drawing().unwrap();
        let mut s = marker.start((0.0, 0.0));
        for x in 1..20 {
            marker.drag(&mut s, (0.0, 0.0), (x as f32, (x % 3) as f32), false);
        }
        assert!(matches!(&s, Shape::Marker(p) if p.len() > 5));
        assert!(ToolKind::Text.drawing().is_none() && ToolKind::Crop.drawing().is_none());
    }
}
