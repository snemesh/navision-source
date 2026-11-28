// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The document being marked up: the picture, its marks and crop (the
//! kept area, which grows past the picture with the marks), the current
//! tool and style, the selection, the text being typed, and undo.
//! The window turns the pointer and keys into these calls, in the
//! picture's pixels.

use crate::{
    arrow::{ArrowStyle, CURVED},
    callout::TextFrame,
    export::Export,
    geom::{contains, dist, intersect, span, Pt, RectF},
    history::{History, State},
    image::{border_colour, Image},
    mark::{Mark, Rgba, Shape, Width, PALETTE},
    raster::Fonts,
    tool::{Tool, ToolKind},
};
use std::sync::{Arc, Mutex};

mod canvas;
mod clip;
mod style;
mod typing;

pub use typing::{Edit, Typed};

/// What a press started.
enum Gesture {
    /// A new mark from `from`; `clean`: the picture had no changes before.
    Draw { id: u64, from: Pt, tool: &'static dyn Tool, clean: bool },
    Move { id: u64, from: Pt, start: Shape },
    Handle { id: u64, index: usize, start: Shape },
    Crop { drag: CropDrag, from: Pt, start: RectF, clean: bool },
    /// A new callout: its tail points where the press was, the text goes
    /// where the pointer is let go.
    Callout { id: u64, from: Pt },
    /// A drag in the text being typed: it selects.
    Select,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum CropDrag {
    Corner(usize),
    Move,
    New,
}

/// The smallest crop: anything less is a slip.
const CROP_MIN: f32 = 8.0;

pub struct Document {
    image: Arc<Image>,
    /// Picture pixels per point: strokes and text grow with the picture.
    pub unit: f32,
    marks: Vec<Mark>,
    /// What is kept when it is not the picture: a part of it, or more
    /// than it once marks went past its edges ([`canvas`]).
    crop: Option<RectF>,
    /// What fills the canvas past the picture: its edge's colour.
    backdrop: [u8; 4],
    pub tool: ToolKind,
    pub color: Rgba,
    pub width: Width,
    /// How new arrows look.
    pub arrow: ArrowStyle,
    /// What new text stands on.
    pub text_frame: TextFrame,
    selected: Option<u64>,
    /// The text mark being typed into.
    editing: Option<u64>,
    /// What the text had when typing started (to tell whether it changed).
    editing_before: Option<String>,
    /// Its style changed while typing (a change even with the text as it was).
    editing_restyled: bool,
    /// The text being typed with its caret, selection and undo; the
    /// mark shows it.
    typing: nova_edit::Field,
    /// What dictation is still hearing, shown at the caret in the mark
    /// until it is committed.
    preedit: String,
    /// The mark ⌘C copied, and how many times it was pasted since.
    clip: Option<(Mark, u32)>,
    gesture: Option<Gesture>,
    history: History,
    next_id: u64,
    next_rev: u64,
    /// Bumped by every change; equal to `saved` once written.
    changes: u64,
    saved: u64,
    fonts: Arc<Mutex<Option<Fonts>>>,
    family: String,
}

impl Document {
    /// Marks over `image`; text is set in `family` (the theme's UI font).
    pub fn new(image: Image, family: &str) -> Self {
        let long = image.width.max(image.height) as f32;
        let backdrop = border_colour(&image);
        Self {
            image: Arc::new(image),
            unit: (long / 1600.0).max(1.0),
            backdrop,
            marks: Vec::new(),
            crop: None,
            tool: ToolKind::Arrow,
            color: PALETTE[0].1,
            width: Width::Medium,
            arrow: ArrowStyle::default(),
            text_frame: TextFrame::default(),
            selected: None,
            editing: None,
            editing_before: None,
            editing_restyled: false,
            typing: nova_edit::Field::default(),
            preedit: String::new(),
            clip: None,
            gesture: None,
            history: History::default(),
            next_id: 1,
            next_rev: 1,
            changes: 0,
            saved: 0,
            fonts: Arc::new(Mutex::new(None)),
            family: family.to_owned(),
        }
    }

    pub fn image(&self) -> &Arc<Image> {
        &self.image
    }

    /// The fonts, loaded on first use; shared with the window and saving.
    pub fn fonts(&self) -> Arc<Mutex<Option<Fonts>>> {
        self.fonts.clone()
    }

    pub fn family(&self) -> &str {
        &self.family
    }

    pub fn marks(&self) -> &[Mark] {
        &self.marks
    }

    /// What is kept: the crop, the canvas grown past the picture, or all of it.
    pub fn crop(&self) -> RectF {
        self.crop.unwrap_or_else(|| self.image.rect())
    }

    pub fn selected(&self) -> Option<&Mark> {
        self.selected.and_then(|id| self.mark(id))
    }

    pub fn editing(&self) -> Option<&Mark> {
        self.editing.and_then(|id| self.mark(id))
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// Changed since it was last written.
    pub fn dirty(&self) -> bool {
        self.changes != self.saved
    }

    /// A count that moves with every change.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// The state of `changes` was written.
    pub fn mark_saved(&mut self, changes: u64) {
        self.saved = changes;
    }

    /// What saving needs, taken now.
    pub fn export(&self) -> Export {
        Export { image: self.image.clone(), marks: self.marks.clone(), crop: self.crop(), unit: self.unit, backdrop: self.backdrop }
    }

    fn mark(&self, id: u64) -> Option<&Mark> {
        self.marks.iter().find(|m| m.id == id)
    }

    fn mark_mut(&mut self, id: u64) -> Option<&mut Mark> {
        self.marks.iter_mut().find(|m| m.id == id)
    }

    fn state(&self) -> State {
        State { marks: self.marks.clone(), crop: self.crop }
    }

    fn changed(&mut self) {
        self.changes += 1;
    }

    /// A gesture left the picture as it was: `clean`, it had no changes
    /// before it, so it has none now (closing writes nothing).
    fn unchanged(&mut self, clean: bool) {
        if clean {
            self.saved = self.changes;
        }
    }

    fn rev(&mut self) -> u64 {
        self.next_rev += 1;
        self.next_rev
    }

    /// Set a mark's shape (a new revision of it).
    fn reshape(&mut self, id: u64, shape: Shape) {
        let rev = self.rev();
        if let Some(m) = self.mark_mut(id) {
            if m.shape != shape {
                m.shape = shape;
                m.rev = rev;
            }
        }
        self.changed();
    }

    fn add(&mut self, shape: Shape) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let rev = self.rev();
        self.marks.push(Mark { id, rev, shape, color: self.color, width: self.width });
        self.changed();
        id
    }

    /// The topmost mark at `p`.
    fn hit(&self, p: Pt, tol: f32) -> Option<u64> {
        self.marks.iter().rev().find(|m| m.hit(p, self.unit, tol)).map(|m| m.id)
    }

    /// A mark made by a program rather than the pointer (an agent's arrow):
    /// text is measured, a step or an AI arrow without a number gets the
    /// next one, an AI arrow is violet. One undo step.
    pub fn insert(&mut self, mut shape: Shape, color: Rgba, width: Width) -> u64 {
        self.finish_text();
        self.history.record(self.state());
        let next = |marks: &[Mark], step: bool| {
            marks.iter().filter_map(|m| match m.shape {
                Shape::Step { n, .. } if step => Some(n),
                Shape::AiArrow { n, .. } if !step => Some(n),
                _ => None,
            }).max().unwrap_or(0) + 1
        };
        let color = match &mut shape {
            Shape::Text { text, size, .. } => {
                *size = self.text_size(text, width);
                color
            }
            Shape::Step { n, .. } if *n == 0 => {
                *n = next(&self.marks, true);
                color
            }
            Shape::AiArrow { n, .. } => {
                if *n == 0 {
                    *n = next(&self.marks, false);
                }
                Rgba::AI
            }
            _ => color,
        };
        let id = self.next_id;
        self.next_id += 1;
        let rev = self.rev();
        self.marks.push(Mark { id, rev, shape, color, width });
        self.changed();
        self.grow_to(id);
        id
    }

    /// A press at `p` (picture px); `tol`: how near counts, in picture px;
    /// `clicks`: 2 for a double click.
    pub fn press(&mut self, p: Pt, tol: f32, clicks: u32) {
        self.press_with(p, tol, clicks, false);
    }

    /// A press, `extend`: with Shift (in the text being typed it moves the
    /// selection's end there).
    pub fn press_with(&mut self, p: Pt, tol: f32, clicks: u32, extend: bool) {
        self.gesture = None;
        // A click in the text being typed puts the caret there or selects.
        if self.editing().is_some_and(|m| m.hit(p, self.unit, tol)) {
            return self.press_text(p, clicks, extend);
        }
        self.finish_text();
        if self.tool == ToolKind::Crop {
            let start = self.crop();
            let corners = [(start.x, start.y), (start.x + start.w, start.y), (start.x + start.w, start.y + start.h), (start.x, start.y + start.h)];
            let drag = match corners.iter().position(|c| dist(*c, p) <= tol * 1.5) {
                Some(i) => CropDrag::Corner(i),
                None if contains(start, p) => CropDrag::Move,
                None => CropDrag::New,
            };
            self.history.record(self.state());
            self.gesture = Some(Gesture::Crop { drag, from: p, start, clean: !self.dirty() });
            return;
        }
        // The selected mark's handles first, then any mark under the press.
        if let Some(m) = self.selected() {
            if let Some(index) = m.handles().iter().position(|h| dist(*h, p) <= tol * 1.5) {
                let (id, start) = (m.id, m.shape.clone());
                self.history.record(self.state());
                self.gesture = Some(Gesture::Handle { id, index, start });
                return;
            }
        }
        if let Some(id) = self.hit(p, tol) {
            self.selected = Some(id);
            let m = self.mark(id).expect("hit");
            if clicks >= 2 && matches!(m.shape, Shape::Text { .. }) {
                return self.start_text(id, Some(p));
            }
            let start = m.shape.clone();
            self.history.record(self.state());
            self.gesture = Some(Gesture::Move { id, from: p, start });
            return;
        }
        self.selected = None;
        match self.tool {
            ToolKind::Step => {
                let n = self.marks.iter().filter_map(|m| if let Shape::Step { n, .. } = m.shape { Some(n) } else { None }).max().unwrap_or(0) + 1;
                self.history.record(self.state());
                let id = self.add(Shape::Step { at: p, n });
                self.selected = Some(id);
            }
            ToolKind::Text => self.new_text(p),
            kind => {
                if let Some(tool) = kind.drawing() {
                    let clean = !self.dirty();
                    self.history.record(self.state());
                    let mut shape = tool.start(p);
                    match &mut shape {
                        Shape::AiArrow { n, .. } => *n = self.ai_arrows().iter().map(|a| a.0).max().unwrap_or(0) + 1,
                        Shape::Arrow { head, bend, .. } => {
                            *head = self.arrow.head;
                            *bend = if self.arrow.curved { CURVED } else { 0.0 };
                        }
                        _ => {}
                    }
                    let ai = matches!(shape, Shape::AiArrow { .. });
                    let id = self.add(shape);
                    if ai {
                        if let Some(m) = self.mark_mut(id) {
                            m.color = Rgba::AI;
                        }
                    }
                    self.gesture = Some(Gesture::Draw { id, from: p, tool, clean });
                }
            }
        }
    }

    /// The pointer moved to `p` with the button held; `straight`: Shift.
    pub fn drag(&mut self, p: Pt, straight: bool) {
        // The crop reaches the canvas the marks grew, not only the picture.
        let image = if matches!(self.gesture, Some(Gesture::Crop { .. })) { self.world() } else { self.image.rect() };
        match self.gesture.as_ref() {
            Some(Gesture::Callout { id, from }) => {
                let (id, from) = (*id, *from);
                self.place_callout(id, from, p);
            }
            Some(Gesture::Select) => self.put_caret(p, true),
            Some(Gesture::Draw { id, from, tool, .. }) => {
                let (id, from, tool) = (*id, *from, *tool);
                let Some(mut shape) = self.mark(id).map(|m| m.shape.clone()) else { return };
                tool.drag(&mut shape, from, p, straight);
                self.reshape(id, shape);
            }
            Some(Gesture::Move { id, from, start }) => {
                let (id, (dx, dy)) = (*id, (p.0 - from.0, p.1 - from.1));
                let Some(m) = self.mark(id) else { return };
                let shape = Mark { shape: start.clone(), ..m.clone() }.moved(dx, dy);
                self.reshape(id, shape);
            }
            Some(Gesture::Handle { id, index, .. }) => {
                let (id, index) = (*id, *index);
                let Some(shape) = self.mark(id).map(|m| m.reshaped(index, p)) else { return };
                self.reshape(id, shape);
            }
            Some(Gesture::Crop { drag, from, start, .. }) => {
                let p = (p.0.clamp(image.x, image.x + image.w), p.1.clamp(image.y, image.y + image.h));
                let crop = match *drag {
                    CropDrag::Corner(i) => {
                        let s = *start;
                        let corners = [(s.x, s.y), (s.x + s.w, s.y), (s.x + s.w, s.y + s.h), (s.x, s.y + s.h)];
                        span(corners[(i + 2) % 4], p)
                    }
                    CropDrag::Move => {
                        let s = *start;
                        let x = (s.x + p.0 - from.0).clamp(image.x, image.x + image.w - s.w);
                        let y = (s.y + p.1 - from.1).clamp(image.y, image.y + image.h - s.h);
                        RectF::new(x, y, s.w, s.h)
                    }
                    CropDrag::New => span(*from, p),
                };
                self.crop = Some(crop);
                self.changed();
            }
            None => {}
        }
    }

    /// The button went up: a drawn mark too small to be one goes, a
    /// gesture that changed nothing leaves no undo step.
    pub fn release(&mut self) {
        let Some(gesture) = self.gesture.take() else { return };
        match gesture {
            Gesture::Draw { id, tool, clean, .. } => {
                let keep = self.mark(id).is_some_and(|m| tool.keep(&m.shape, m.width, self.unit));
                if keep {
                    self.selected = Some(id);
                    self.grow_to(id);
                } else {
                    self.marks.retain(|m| m.id != id);
                    self.history.drop_last();
                    self.changed();
                    self.unchanged(clean);
                }
            }
            Gesture::Move { id, start, .. } => {
                if self.mark(id).is_some_and(|m| m.shape == start) {
                    self.history.drop_last();
                } else {
                    self.grow_to(id);
                }
            }
            Gesture::Handle { id, start, .. } => {
                if self.mark(id).is_some_and(|m| m.shape == start) {
                    self.history.drop_last();
                } else {
                    self.grow_to(id);
                }
            }
            // Typing goes on; the canvas grows once it is done.
            Gesture::Callout { .. } | Gesture::Select => {}
            Gesture::Crop { start, clean, .. } => {
                let crop = self.crop.and_then(|c| intersect(c, self.world()));
                self.crop = match crop {
                    Some(c) if c.w >= CROP_MIN && c.h >= CROP_MIN => Some(round(c)),
                    _ => Some(start),
                };
                if self.crop == Some(self.image.rect()) {
                    self.crop = None;
                }
                self.changed();
                if self.crop.unwrap_or_else(|| self.image.rect()) == start {
                    self.history.drop_last();
                    self.unchanged(clean);
                }
            }
        }
    }

    pub fn set_tool(&mut self, tool: ToolKind) {
        self.finish_text();
        self.tool = tool;
        if tool == ToolKind::Crop {
            self.selected = None;
        }
    }

    /// The AI arrows by number: (n, from, to). What the AI is asked about;
    /// when it changes, the answer is stale.
    pub fn ai_arrows(&self) -> Vec<(u32, Pt, Pt)> {
        let mut out: Vec<(u32, Pt, Pt)> = self.marks.iter().filter_map(|m| if let Shape::AiArrow { from, to, n } = m.shape { Some((n, from, to)) } else { None }).collect();
        out.sort_by_key(|a| a.0);
        out
    }

    /// Delete or Backspace: the selected mark goes.
    pub fn delete_selected(&mut self) -> bool {
        let Some(id) = self.selected.take() else { return false };
        if self.editing == Some(id) {
            self.editing = None;
        }
        self.history.record(self.state());
        self.marks.retain(|m| m.id != id);
        self.changed();
        true
    }

    /// Esc: typing ends, else the selection goes.
    pub fn escape(&mut self) {
        if self.editing.is_some() {
            self.finish_text();
        } else {
            self.selected = None;
        }
    }

    pub fn undo(&mut self) -> bool {
        self.finish_text();
        let Some(before) = self.history.undo(self.state()) else { return false };
        self.restore(before);
        true
    }

    pub fn redo(&mut self) -> bool {
        self.finish_text();
        let Some(after) = self.history.redo(self.state()) else { return false };
        self.restore(after);
        true
    }

    fn restore(&mut self, s: State) {
        self.marks = s.marks;
        self.crop = s.crop;
        self.selected = None;
        self.gesture = None;
        self.changed();
    }

    /// The picture's area a press at `p` would reach within `tol`: for the
    /// window's pointer (a hand over marks and handles).
    pub fn over_mark(&self, p: Pt, tol: f32) -> bool {
        self.tool != ToolKind::Crop && (self.hit(p, tol).is_some() || self.selected().is_some_and(|m| m.handles().iter().any(|h| dist(*h, p) <= tol * 1.5)))
    }

    /// The spotlights' areas: the picture dims around them.
    pub fn spots(&self) -> Vec<RectF> {
        self.marks.iter().filter_map(|m| if let Shape::Spot(r) = m.shape { Some(r) } else { None }).collect()
    }

}

fn round(r: RectF) -> RectF {
    let (x0, y0) = (r.x.round(), r.y.round());
    RectF::new(x0, y0, (r.x + r.w).round() - x0, (r.y + r.h).round() - y0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> Document {
        Document::new(Image { width: 400, height: 300, rgba: vec![255; 400 * 300 * 4] }, "Inter")
    }

    fn draw(d: &mut Document, from: Pt, to: Pt) {
        d.press(from, 4.0, 1);
        d.drag(((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0), false);
        d.drag(to, false);
        d.release();
    }

    /// As many boxes as the history keeps, then clicks that only select a
    /// mark: every box can still be undone, and what was undone redone.
    #[test]
    fn selecting_clicks_cost_no_undo_step() {
        let mut d = Document::new(Image { width: 2000, height: 2000, rgba: vec![255; 2000 * 2000 * 4] }, "Inter");
        d.set_tool(ToolKind::Box);
        for i in 0..200 {
            let (x, y) = ((i % 20) as f32 * 90.0 + 20.0, (i / 20) as f32 * 150.0 + 20.0);
            draw(&mut d, (x, y), (x + 60.0, y + 100.0));
        }
        // The first box's edge, clicked: it is selected, nothing moves.
        let click = |d: &mut Document| {
            for _ in 0..5 {
                d.press((20.0, 50.0), 4.0, 1);
                d.release();
            }
        };
        click(&mut d);
        assert_eq!(d.marks().len(), 200, "the clicks changed nothing");
        assert!(d.undo());
        click(&mut d);
        assert!(d.can_redo(), "nor ended what could be redone");
        let mut undone = 1;
        while d.undo() {
            undone += 1;
        }
        assert_eq!((undone, d.marks().len()), (200, 0), "every box can be undone");
    }

    #[test]
    fn a_drag_draws_a_mark_and_a_click_does_not() {
        let mut d = doc();
        d.press((10.0, 10.0), 4.0, 1);
        d.release();
        assert!(d.marks().is_empty() && !d.can_undo(), "a click leaves nothing");
        draw(&mut d, (10.0, 10.0), (200.0, 100.0));
        assert_eq!(d.marks().len(), 1);
        assert_eq!(d.selected().map(|m| m.id), Some(d.marks()[0].id), "a new mark is selected");
        assert!(d.dirty() && d.can_undo());
        assert!(d.undo());
        assert!(d.marks().is_empty());
        assert!(d.redo());
        assert_eq!(d.marks().len(), 1);
    }

    #[test]
    fn a_press_on_a_mark_moves_it_and_its_handles_reshape_it() {
        let mut d = doc();
        draw(&mut d, (10.0, 10.0), (110.0, 10.0));
        let before = d.marks()[0].clone();
        // Grab the middle of the arrow and move it down.
        d.press((60.0, 10.0), 4.0, 1);
        d.drag((60.0, 50.0), false);
        d.release();
        assert_eq!(d.marks()[0].shape, Shape::arrow((10.0, 50.0), (110.0, 50.0)));
        assert!(d.marks()[0].rev > before.rev, "a new revision");
        // Its end handle.
        d.press((110.0, 50.0), 4.0, 1);
        d.drag((150.0, 90.0), false);
        d.release();
        assert_eq!(d.marks()[0].shape, Shape::arrow((10.0, 50.0), (150.0, 90.0)));
        assert_eq!(d.marks().len(), 1, "no new mark on the way");
        // A press on a mark that does not move it leaves no undo step.
        d.undo();
        let steps = d.marks().to_vec();
        d.press((60.0, 50.0), 4.0, 1);
        d.release();
        assert!(d.undo());
        assert_ne!(d.marks(), steps.as_slice(), "the step undone was the move");
    }

    #[test]
    fn ai_arrows_are_numbered_violet_and_listed() {
        let mut d = doc();
        d.set_tool(ToolKind::AiArrow);
        draw(&mut d, (10.0, 10.0), (100.0, 100.0));
        draw(&mut d, (300.0, 10.0), (200.0, 150.0));
        let arrows = d.ai_arrows();
        assert_eq!(arrows.iter().map(|a| a.0).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(arrows[1].2, (200.0, 150.0));
        assert!(d.marks().iter().all(|m| m.color == Rgba::AI));
        // A colour for the selected AI arrow leaves it violet.
        d.set_color(PALETTE[2].1);
        assert_eq!(d.marks()[1].color, Rgba::AI);
        // Deleting the first keeps the second's number; the next is 3.
        d.press((55.0, 55.0), 4.0, 1);
        d.release();
        d.delete_selected();
        draw(&mut d, (20.0, 200.0), (120.0, 260.0));
        assert_eq!(d.ai_arrows().iter().map(|a| a.0).collect::<Vec<_>>(), [2, 3]);
    }

    #[test]
    fn programs_insert_marks_numbered_and_measured() {
        let mut d = doc();
        d.insert(Shape::Step { at: (10.0, 10.0), n: 0 }, PALETTE[0].1, Width::Medium);
        d.insert(Shape::Step { at: (40.0, 10.0), n: 0 }, PALETTE[0].1, Width::Medium);
        d.insert(Shape::AiArrow { from: (0.0, 0.0), to: (50.0, 50.0), n: 0 }, PALETTE[2].1, Width::Thick);
        d.insert(Shape::text((5.0, 100.0), "Тут"), PALETTE[3].1, Width::Medium);
        let ns: Vec<u32> = d.marks().iter().filter_map(|m| if let Shape::Step { n, .. } = m.shape { Some(n) } else { None }).collect();
        assert_eq!(ns, [1, 2]);
        assert_eq!(d.ai_arrows()[0].0, 1);
        assert_eq!(d.marks()[2].color, Rgba::AI, "an AI arrow is always violet");
        assert!(matches!(d.marks()[3].shape, Shape::Text { size, .. } if size.0 > 10.0));
        assert!(d.undo());
        assert_eq!(d.marks().len(), 3);
    }

    #[test]
    fn arrows_take_the_style_and_it_restyles_the_selected_one() {
        use crate::arrow::Head;
        let mut d = doc();
        d.set_arrow(ArrowStyle { head: Head::Wedge, curved: true });
        draw(&mut d, (10.0, 10.0), (200.0, 10.0));
        let Shape::Arrow { head, bend, .. } = d.marks()[0].shape else { panic!() };
        assert_eq!((head, bend), (Head::Wedge, CURVED));
        // Straight and open: the selected arrow follows, one undo step.
        d.set_arrow(ArrowStyle { head: Head::Open, curved: false });
        assert_eq!(d.marks()[0].shape, Shape::Arrow { from: (10.0, 10.0), to: (200.0, 10.0), head: Head::Open, bend: 0.0 });
        assert!(d.undo());
        assert!(matches!(d.marks()[0].shape, Shape::Arrow { head: Head::Wedge, .. }));
        // Its middle handle bends it.
        let mid = d.marks()[0].handles()[2];
        d.press((10.0, 10.0), 4.0, 1);
        d.release();
        d.press(mid, 4.0, 1);
        d.drag((mid.0, mid.1 - 20.0), false);
        d.release();
        let Shape::Arrow { bend, .. } = d.marks()[0].shape else { panic!() };
        assert!(bend > CURVED, "{bend}");
        // Bent along the top edge, a straight arrow takes the canvas up with it.
        let mut d = doc();
        draw(&mut d, (10.0, 4.0), (390.0, 4.0));
        assert_eq!(d.crop(), d.image().rect());
        d.set_arrow(ArrowStyle { head: Head::Filled, curved: true });
        assert!(d.crop().y < 0.0, "{:?}", d.crop());
    }

    #[test]
    fn steps_count_up_and_style_changes_the_selection() {
        let mut d = doc();
        d.set_tool(ToolKind::Step);
        d.press((50.0, 50.0), 4.0, 1);
        d.release();
        d.press((150.0, 50.0), 4.0, 1);
        d.release();
        let ns: Vec<u32> = d.marks().iter().map(|m| if let Shape::Step { n, .. } = m.shape { n } else { 0 }).collect();
        assert_eq!(ns, [1, 2]);
        d.set_color(PALETTE[3].1);
        assert_eq!(d.marks()[1].color, PALETTE[3].1, "the selected step");
        assert_eq!(d.marks()[0].color, PALETTE[0].1);
        assert!(d.delete_selected());
        assert_eq!(d.marks().len(), 1);
    }

    #[test]
    fn text_is_typed_measured_and_dropped_when_empty() {
        let mut d = doc();
        d.set_tool(ToolKind::Text);
        d.press((20.0, 20.0), 4.0, 1);
        assert!(d.editing().is_some());
        d.edit(Edit::Insert("Тут".into()));
        d.edit(Edit::Newline);
        d.edit(Edit::Insert("ошибка".into()));
        let Shape::Text { text, size, .. } = &d.marks()[0].shape else { panic!() };
        assert_eq!(text, "Тут\nошибка");
        assert!(size.1 > Width::Medium.text(d.unit) * 2.0, "two lines high: {size:?}");
        d.edit(Edit::Done);
        assert!(d.editing().is_none() && d.marks().len() == 1);
        // A text left empty is not kept, nor undoable.
        d.press((200.0, 200.0), 4.0, 1);
        d.edit(Edit::Done);
        assert_eq!(d.marks().len(), 1);
        assert!(d.undo());
        assert!(d.marks().is_empty(), "the one undo step was the first text");
    }

    #[test]
    fn the_crop_is_dragged_kept_on_the_picture_and_undone() {
        let mut d = doc();
        d.set_tool(ToolKind::Crop);
        // The bottom right corner of the whole picture, inwards.
        d.press((400.0, 300.0), 4.0, 1);
        d.drag((300.0, 200.0), false);
        d.release();
        assert_eq!(d.crop(), RectF::new(0.0, 0.0, 300.0, 200.0));
        // Moved past the edge: it stays on the picture.
        d.press((150.0, 100.0), 4.0, 1);
        d.drag((900.0, 900.0), false);
        d.release();
        assert_eq!(d.crop(), RectF::new(100.0, 100.0, 300.0, 200.0));
        // A slip makes no crop of a few pixels.
        d.press((10.0, 10.0), 4.0, 1);
        d.drag((12.0, 12.0), false);
        d.release();
        assert_eq!(d.crop(), RectF::new(100.0, 100.0, 300.0, 200.0));
        d.undo();
        d.undo();
        assert_eq!(d.crop(), d.image().rect());
        assert_eq!(d.export().crop, d.image().rect());
    }

    /// After an undo, a click that only selects a mark or a slip of a drawing
    /// tool changes nothing: what could be redone still can.
    #[test]
    fn a_gesture_that_changes_nothing_keeps_the_redo() {
        let mut d = doc();
        draw(&mut d, (10.0, 10.0), (110.0, 10.0));
        draw(&mut d, (10.0, 200.0), (110.0, 200.0));
        assert!(d.undo() && d.can_redo());
        d.press((60.0, 10.0), 4.0, 1);
        d.release();
        assert!(d.can_redo(), "a click that selected a mark");
        d.press((300.0, 250.0), 4.0, 1);
        d.release();
        assert!(d.can_redo(), "a press that drew nothing");
        assert!(d.redo());
        assert_eq!(d.marks().len(), 2);
    }

    /// A press on a handle that does not move it leaves no undo step.
    #[test]
    fn a_still_press_on_a_handle_leaves_no_undo_step() {
        let mut d = doc();
        draw(&mut d, (10.0, 10.0), (110.0, 10.0));
        d.press((110.0, 10.0), 4.0, 1);
        d.release();
        assert!(d.undo());
        assert!(d.marks().is_empty(), "the first undo takes the arrow away");
    }

    /// A slip of the arrow or a crop click that changes nothing leaves a
    /// clean picture clean; one changed before stays changed.
    #[test]
    fn a_gesture_that_changes_nothing_does_not_dirty() {
        let mut d = doc();
        d.press((10.0, 10.0), 4.0, 1);
        d.release();
        assert!(d.marks().is_empty() && !d.dirty(), "a slip of the arrow");
        d.set_tool(ToolKind::Crop);
        d.press((50.0, 50.0), 4.0, 1);
        d.release();
        assert!(!d.can_undo() && !d.dirty(), "a still crop click");
        d.set_tool(ToolKind::Arrow);
        draw(&mut d, (10.0, 10.0), (110.0, 10.0));
        d.press((300.0, 250.0), 4.0, 1);
        d.release();
        assert!(d.dirty(), "the arrow drawn before is still unsaved");
    }
}
