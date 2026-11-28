// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The canvas grows with the marks: a mark drawn, moved or pasted past the
//! edge of what is kept takes the kept area along with it (picture pixels
//! where there are some, the backdrop past the picture), as CleanShot and
//! Shottr do, so an arrow can point at a small screenshot from outside it.

use super::Document;
use crate::{
    geom::{union, RectF},
    mark::Mark,
};

/// Room left past a mark that took the canvas along, in points.
const MARGIN: f32 = 14.0;
/// The canvas never grows past this many picture pixels a side.
const MAX_SIDE: f32 = 16384.0;

impl Document {
    /// What crop and marks can reach: the picture, what is kept, every mark.
    pub fn world(&self) -> RectF {
        self.marks.iter().fold(union(self.image.rect(), self.crop()), |r, m| union(r, m.bounds(self.unit)))
    }

    /// The colour past the picture's edges (premultiplied RGBA).
    pub fn backdrop(&self) -> [u8; 4] {
        self.backdrop
    }

    /// The kept area takes mark `id` in where the mark itself went past
    /// it (its halo alone does not count).
    pub(super) fn grow_to(&mut self, id: u64) {
        let Some((core, full)) = self.mark(id).map(|m: &Mark| (m.extent(self.unit), m.bounds(self.unit))) else { return };
        let area = self.crop();
        let grown = grown(area, core, full, MARGIN * self.unit);
        if grown != area {
            self.crop = (grown != self.image.rect()).then_some(grown);
            self.changed();
        }
    }

    /// The mark being drawn, moved, reshaped or typed into: the window
    /// shows it past the picture, where the canvas will grow to.
    pub fn live(&self) -> Option<u64> {
        use super::Gesture;
        match &self.gesture {
            Some(Gesture::Draw { id, .. } | Gesture::Move { id, .. } | Gesture::Handle { id, .. } | Gesture::Callout { id, .. }) => Some(*id),
            Some(Gesture::Crop { .. }) => None,
            Some(Gesture::Select) | None => self.editing,
        }
    }
}

/// `area` grown on each side the mark (`core`: itself) goes past it, to
/// `margin` beyond all it draws (`full`), on whole pixels.
fn grown(area: RectF, core: RectF, full: RectF, margin: f32) -> RectF {
    let (mut x0, mut y0, mut x1, mut y1) = (area.x, area.y, area.x + area.w, area.y + area.h);
    if core.x < x0 {
        x0 = (full.x - margin).floor().max(x1 - MAX_SIDE);
    }
    if core.y < y0 {
        y0 = (full.y - margin).floor().max(y1 - MAX_SIDE);
    }
    if core.x + core.w > x1 {
        x1 = (full.x + full.w + margin).ceil().min(x0 + MAX_SIDE);
    }
    if core.y + core.h > y1 {
        y1 = (full.y + full.h + margin).ceil().min(y0 + MAX_SIDE);
    }
    RectF::new(x0, y0, x1 - x0, y1 - y0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{image::Image, mark::Shape, tool::ToolKind, Width, PALETTE};

    fn doc() -> Document {
        Document::new(Image { width: 200, height: 100, rgba: [240u8, 240, 240, 255].repeat(200 * 100) }, "Inter")
    }

    fn draw(d: &mut Document, from: (f32, f32), to: (f32, f32)) {
        d.press(from, 4.0, 1);
        d.drag(to, false);
        d.release();
    }

    #[test]
    fn only_the_sides_a_mark_passes_grow() {
        let area = RectF::new(0.0, 0.0, 100.0, 100.0);
        let r = |x, y, w, h| RectF::new(x, y, w, h);
        assert_eq!(grown(area, r(10.0, 10.0, 20.0, 20.0), r(10.0, 10.0, 20.0, 20.0), 5.0), area, "inside: nothing");
        assert_eq!(grown(area, r(2.0, 2.0, 20.0, 20.0), r(-8.0, -8.0, 40.0, 40.0), 5.0), area, "only its halo past the edge: nothing");
        assert_eq!(grown(area, r(90.0, -30.0, 20.0, 40.0), r(88.0, -32.0, 24.0, 44.0), 5.0), r(0.0, -37.0, 117.0, 137.0));
        let huge = grown(area, r(-1e6, 0.0, 10.0, 10.0), r(-1e6, 0.0, 10.0, 10.0), 5.0);
        assert_eq!(huge.w, MAX_SIDE, "never without end");
    }

    #[test]
    fn an_arrow_from_outside_takes_the_canvas_along_and_undo_gives_it_back() {
        let mut d = doc();
        assert_eq!(d.backdrop(), [240, 240, 240, 255], "the picture's own edge");
        // From above the picture into it.
        draw(&mut d, (100.0, -80.0), (100.0, 50.0));
        let area = d.crop();
        assert!(area.y < -80.0 && area.x == 0.0 && area.w == 200.0 && area.y + area.h == 100.0, "{area:?}");
        assert!(d.dirty());
        let e = d.export();
        assert_eq!(e.crop, area);
        assert!(d.undo());
        assert_eq!(d.crop(), d.image().rect(), "one step: the arrow and the canvas");
        // A mark moved out takes it along too, and so does one an agent adds.
        draw(&mut d, (20.0, 20.0), (60.0, 60.0));
        d.press((40.0, 40.0), 4.0, 1);
        d.drag((240.0, 40.0), false);
        assert_eq!(d.live(), d.selected().map(|m| m.id), "shown while it moves");
        d.release();
        assert!(d.crop().x + d.crop().w > 260.0);
        assert_eq!(d.live(), None);
        d.insert(Shape::Step { at: (-50.0, 50.0), n: 0 }, PALETTE[0].1, Width::Medium);
        assert!(d.crop().x < -50.0);
        assert!(d.world().x <= d.crop().x);
    }

    #[test]
    fn the_crop_reaches_the_grown_canvas_and_can_cut_it_back() {
        let mut d = doc();
        draw(&mut d, (100.0, -80.0), (100.0, 50.0));
        let grown = d.crop();
        d.set_tool(ToolKind::Crop);
        // The top edge dragged back down to the picture.
        d.press((grown.x + grown.w, grown.y), 4.0, 1);
        d.drag((200.0, 0.0), false);
        d.release();
        assert_eq!(d.crop(), d.image().rect());
        // And up past it again, as far as the arrow reaches.
        d.press((200.0, 0.0), 4.0, 1);
        d.drag((200.0, -1000.0), false);
        d.release();
        assert!(d.crop().y >= d.world().y && d.crop().y < 0.0, "{:?}", d.crop());
    }
}
