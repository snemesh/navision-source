// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How a text mark stands on the picture: as letters with a halo, on a
//! plate of its colour, or as a callout — the plate with a tail pointing
//! at something. Geometry and outlines, one for the window and the PNG.

use crate::geom::{contains, dist_to_segment, Pt, RectF};
use tiny_skia::{Path, PathBuilder};

/// What a text stands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextFrame {
    /// Letters with a halo, as macOS Markup draws them.
    #[default]
    Plain,
    /// A rounded plate of the mark's colour, the letters on it.
    Plate,
    /// The plate with a tail to the point it is about.
    Callout,
}

impl TextFrame {
    pub const ALL: [TextFrame; 3] = [TextFrame::Plain, TextFrame::Plate, TextFrame::Callout];

    /// Its name in the menu.
    pub fn name(self) -> &'static str {
        match self {
            TextFrame::Plain => "Обычный",
            TextFrame::Plate => "На подложке",
            TextFrame::Callout => "Выноска",
        }
    }

    /// Its name for agents (`mark_screenshot`).
    pub fn key(self) -> &'static str {
        match self {
            TextFrame::Plain => "plain",
            TextFrame::Plate => "plate",
            TextFrame::Callout => "callout",
        }
    }

    pub fn of_key(key: &str) -> Option<TextFrame> {
        TextFrame::ALL.into_iter().find(|f| f.key().eq_ignore_ascii_case(key))
    }
}

/// The plate around text whose top left is `at` and size `size`, set at
/// `px`: a little room each way, more across than down.
pub fn plate(at: Pt, size: (f32, f32), px: f32) -> RectF {
    let (dx, dy) = (px * 0.45, px * 0.2);
    RectF::new(at.0 - dx, at.1 - dy, size.0.max(px * 0.5) + 2.0 * dx, size.1 + 2.0 * dy)
}

/// How round a plate's corners are.
pub fn radius(plate: RectF, px: f32) -> f32 {
    (px * 0.42).min(plate.h / 2.0)
}

/// Where a callout's tail points when the text was only clicked into
/// place: down and to the left of it.
pub fn default_tip(at: Pt, size: (f32, f32), px: f32) -> Pt {
    (at.0 - px * 0.6, at.1 + size.1 + px * 2.4)
}

/// The tail's base, two points either side of the plate's middle across
/// the way to `tip`; none when the tip is on the plate.
fn tail(plate: RectF, tip: Pt) -> Option<(Pt, Pt)> {
    if contains(plate, tip) {
        return None;
    }
    let c = (plate.x + plate.w / 2.0, plate.y + plate.h / 2.0);
    let (dx, dy) = (tip.0 - c.0, tip.1 - c.1);
    let len = (dx * dx + dy * dy).sqrt().max(1e-3);
    let (nx, ny) = (-dy / len, dx / len);
    let half = (plate.h * 0.3).min(plate.w * 0.25);
    Some(((c.0 + nx * half, c.1 + ny * half), (c.0 - nx * half, c.1 - ny * half)))
}

/// Whether `p` is on the tail within `reach`.
pub fn on_tail(plate: RectF, tip: Pt, p: Pt, reach: f32) -> bool {
    let c = (plate.x + plate.w / 2.0, plate.y + plate.h / 2.0);
    tail(plate, tip).is_some() && dist_to_segment(p, c, tip) <= reach
}

/// The plate and, with a `tip`, its tail as one outline to fill.
pub(crate) fn outline(plate: RectF, radius: f32, tip: Option<Pt>) -> Option<Path> {
    let mut pb = PathBuilder::new();
    rounded(&mut pb, plate, radius);
    if let Some((t, (a, b))) = tip.and_then(|t| tail(plate, t).map(|base| (t, base))) {
        // The same way round as the plate, or where they overlap the
        // windings cancel and the plate gets a hole.
        let turn = (t.0 - a.0) * (b.1 - t.1) - (t.1 - a.1) * (b.0 - t.0);
        let (a, b) = if turn < 0.0 { (b, a) } else { (a, b) };
        pb.move_to(a.0, a.1);
        pb.line_to(t.0, t.1);
        pb.line_to(b.0, b.1);
        pb.close();
    }
    pb.finish()
}

/// A rectangle with corners rounded by `r`, clockwise.
pub(crate) fn rounded(pb: &mut PathBuilder, rect: RectF, r: f32) {
    let r = r.min(rect.w / 2.0).min(rect.h / 2.0).max(0.0);
    let (x0, y0, x1, y1) = (rect.x, rect.y, rect.x + rect.w, rect.y + rect.h);
    pb.move_to(x0 + r, y0);
    pb.line_to(x1 - r, y0);
    pb.quad_to(x1, y0, x1, y0 + r);
    pb.line_to(x1, y1 - r);
    pb.quad_to(x1, y1, x1 - r, y1);
    pb.line_to(x0 + r, y1);
    pb.quad_to(x0, y1, x0, y1 - r);
    pb.line_to(x0, y0 + r);
    pb.quad_to(x0, y0, x0 + r, y0);
    pb.close();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_callout_has_a_tail_only_to_a_point_off_its_plate() {
        let p = plate((10.0, 10.0), (60.0, 20.0), 16.0);
        assert!(p.x < 10.0 && p.w > 60.0 && p.h > 20.0);
        assert!(tail(p, (40.0, 20.0)).is_none(), "on the plate: no tail");
        let (a, b) = tail(p, (40.0, 120.0)).unwrap();
        assert!((a.1 - b.1).abs() < 1e-3, "pointing down, the base runs across");
        assert!(on_tail(p, (40.0, 120.0), (40.0, 90.0), 2.0) && !on_tail(p, (40.0, 120.0), (90.0, 90.0), 2.0));
        assert!(outline(p, radius(p, 16.0), Some((40.0, 120.0))).is_some());
        let tip = default_tip((10.0, 10.0), (60.0, 20.0), 16.0);
        assert!(tip.1 > p.y + p.h && tip.0 < 10.0, "below left: {tip:?}");
        for f in TextFrame::ALL {
            assert_eq!(TextFrame::of_key(f.key()), Some(f));
        }
    }
}
