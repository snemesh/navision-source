// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Marks by keys: ⌘C and ⌘V copy the selected mark and paste it a step
//! aside, ⌘D duplicates it, the arrows nudge it.

use super::Document;
use crate::{
    geom::{intersect, RectF},
    mark::Shape,
};

/// A pasted copy lands this many points right and down of the one before.
const PASTE_STEP: f32 = 16.0;

impl Document {
    /// ⌘C: the selected mark is kept for ⌘V; whether one was.
    pub fn copy_selected(&mut self) -> bool {
        let Some(m) = self.selected().cloned() else { return false };
        self.clip = Some((m, 0));
        true
    }

    /// ⌘V: the copied mark again, a step aside of the last copy (on the
    /// picture), selected; a step or an AI arrow takes the next number.
    pub fn paste(&mut self) -> bool {
        let (image, unit) = (self.image.rect(), self.unit);
        let Some((m, times)) = self.clip.as_mut() else { return false };
        *times += 1;
        let b = m.bounds(unit);
        let step = PASTE_STEP * unit * *times as f32;
        // Mostly off the picture: back onto the copy, and on from there.
        let seen = intersect(RectF::new(b.x + step, b.y + step, b.w, b.h), image);
        if seen.is_none_or(|r| r.w < b.w.min(image.w) / 2.0 || r.h < b.h.min(image.h) / 2.0) {
            *times = 0;
        }
        let (m, step) = (m.clone(), PASTE_STEP * unit * *times as f32);
        let mut shape = m.moved(step, step);
        if let Shape::Step { n, .. } | Shape::AiArrow { n, .. } = &mut shape {
            *n = 0;
        }
        let id = self.insert(shape, m.color, m.width);
        self.selected = Some(id);
        true
    }

    /// ⌘D: a copy of the selected mark a step aside (the clipboard stays).
    pub fn duplicate(&mut self) -> bool {
        let Some(m) = self.selected().cloned() else { return false };
        let kept = self.clip.replace((m, 0));
        let done = self.paste();
        self.clip = kept;
        done
    }

    /// An arrow key: the selected mark moves by `(dx, dy)` picture px;
    /// nudges of one mark in a row are one undo step.
    pub fn nudge(&mut self, dx: f32, dy: f32) -> bool {
        let Some(m) = self.selected().cloned() else { return false };
        if self.editing.is_some() {
            return false;
        }
        self.history.record_run(self.state(), m.id);
        let shape = m.moved(dx, dy);
        self.reshape(m.id, shape);
        self.grow_to(m.id);
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::{doc::Document, image::Image, mark::Shape, tool::ToolKind};

    fn doc() -> Document {
        Document::new(Image { width: 400, height: 300, rgba: vec![255; 400 * 300 * 4] }, "Inter")
    }

    fn draw(d: &mut Document, from: (f32, f32), to: (f32, f32)) {
        d.press(from, 4.0, 1);
        d.drag(to, false);
        d.release();
    }

    #[test]
    fn a_copied_mark_is_pasted_aside_and_numbered() {
        let mut d = doc();
        assert!(!d.paste(), "nothing copied");
        d.set_tool(ToolKind::Step);
        d.press((50.0, 50.0), 4.0, 1);
        d.release();
        assert!(d.copy_selected());
        assert!(d.paste() && d.paste());
        let steps: Vec<(f32, u32)> = d.marks().iter().filter_map(|m| if let Shape::Step { at, n } = m.shape { Some((at.0, n)) } else { None }).collect();
        assert_eq!(steps, [(50.0, 1), (66.0, 2), (82.0, 3)], "each a step further, the next number");
        assert_eq!(d.selected().map(|m| m.id), d.marks().last().map(|m| m.id), "the paste is selected");
        assert!(d.undo());
        assert_eq!(d.marks().len(), 2, "a paste is one undo step");
    }

    #[test]
    fn duplicate_keeps_the_clipboard_and_arrows_nudge() {
        let mut d = doc();
        draw(&mut d, (10.0, 10.0), (100.0, 10.0));
        d.copy_selected();
        draw(&mut d, (10.0, 200.0), (100.0, 200.0));
        assert!(d.duplicate());
        assert_eq!(d.marks()[2].shape, Shape::arrow((26.0, 216.0), (116.0, 216.0)));
        d.paste();
        assert_eq!(d.marks()[3].shape, Shape::arrow((26.0, 26.0), (116.0, 26.0)), "⌘V pastes what ⌘C copied");
        // Nudges in a row are one step.
        for _ in 0..5 {
            d.nudge(1.0, 0.0);
        }
        d.nudge(0.0, 10.0);
        assert_eq!(d.marks()[3].shape, Shape::arrow((31.0, 36.0), (121.0, 36.0)));
        assert!(d.undo());
        assert_eq!(d.marks()[3].shape, Shape::arrow((26.0, 26.0), (116.0, 26.0)));
        assert!(d.undo());
        assert_eq!(d.marks().len(), 3, "then the paste");
    }

    #[test]
    fn a_paste_off_the_picture_lands_on_the_copy() {
        let mut d = doc();
        draw(&mut d, (300.0, 280.0), (395.0, 295.0));
        d.copy_selected();
        for _ in 0..3 {
            d.paste();
        }
        assert!(d.marks().iter().skip(1).any(|m| m.shape == d.marks()[0].shape), "back on the original rather than off the edge");
    }
}
