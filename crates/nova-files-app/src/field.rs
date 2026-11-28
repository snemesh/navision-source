// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Files' text fields as the pointer and the arrows see them: where the
//! letters of each stood when it was last drawn, how far its text is
//! scrolled to show the caret, and the presses and drags that place the
//! caret and select.
//!
//! The drawing code (`ui::field`) lays a field out and measures it; the
//! pointer comes between frames and uses that. A drawing of other text (or
//! with the input method's preedit in it) is out of date: a press then does
//! nothing until the next frame, and the arrows go by the text's own letters.

use nova_edit::{Field, Lines};
use nova_files::Focus;

/// The caret's width, kept free at the end of a field's text.
pub const CARET: f32 = 1.5;

/// One field as last drawn.
#[derive(Debug, Default)]
pub struct FieldView {
    /// Every place a caret can stand in the text and its x from the text's start.
    stops: Vec<(usize, f32)>,
    /// The text they were measured on; None: not the field's own (a
    /// preedit was in it) or never drawn.
    drawn: Option<String>,
    /// Where x 0 of the text was in the window: its left edge less the scroll.
    origin: f32,
    /// How far the text is scrolled left to show the caret.
    scroll: f32,
    /// A single press is held: moving selects.
    held: bool,
}

impl FieldView {
    /// The field's line for the keys: as drawn, or the text's own when the
    /// drawing is out of date.
    pub fn layout(&self, field: &Field) -> Lines {
        if self.fresh(field) {
            let line = 0..field.text().len();
            Lines::new(vec![line], vec![self.stops.clone()])
        } else {
            Lines::plain(field.text())
        }
    }

    /// A press at `x` in the field, `clicks` in a row: one puts the caret
    /// there (`extend`, Shift: moves the selection's end there) and starts a
    /// drag, two pick a word, three the whole text.
    pub fn press(&mut self, field: &mut Field, x: f32, clicks: u32, extend: bool) {
        self.held = false;
        if !self.fresh(field) {
            return;
        }
        let at = self.place(x);
        match clicks {
            1 => {
                field.place(at, extend);
                self.held = true;
            }
            2 => field.select(nova_edit::plain_word_at(field.text(), at)),
            _ => field.select_all(),
        }
    }

    /// The pointer moved to `x`; true when that drags the selection (a
    /// redraw). Past the field's ends the caret goes on into the hidden
    /// text, and the next frame scrolls it into view.
    pub fn drag_to(&mut self, field: &mut Field, x: f32) -> bool {
        if !self.held || !self.fresh(field) {
            return false;
        }
        field.place(self.place(x), true);
        true
    }

    pub fn release(&mut self) {
        self.held = false;
    }

    /// For the drawing code: the scroll that shows the caret at `caret` px
    /// from the text's start in a box `w` wide, for text `text_w` wide,
    /// moved as little as possible. A field without the keys shows its start.
    pub(crate) fn follow(&mut self, caret: f32, text_w: f32, w: f32, focused: bool) -> f32 {
        let scroll = if !focused {
            0.0
        } else if caret < self.scroll {
            caret
        } else if caret + CARET > self.scroll + w {
            caret + CARET - w
        } else {
            self.scroll
        };
        self.scroll = scroll.clamp(0.0, (text_w + CARET - w).max(0.0));
        self.scroll
    }

    /// For the drawing code: the places it measured on `drawn` (None: not
    /// the field's own text), the text's x 0 at `origin` in the window.
    pub(crate) fn laid(&mut self, stops: Vec<(usize, f32)>, drawn: Option<String>, origin: f32) {
        (self.stops, self.drawn, self.origin) = (stops, drawn, origin);
    }

    fn fresh(&self, field: &Field) -> bool {
        self.drawn.as_deref() == Some(field.text())
    }

    /// The place nearest to `x` (window px).
    fn place(&self, x: f32) -> usize {
        let x = x - self.origin;
        self.stops.iter().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map_or(0, |s| s.0)
    }
}

/// Files' fields: the search, the new name and the name to save under.
#[derive(Debug, Default)]
pub struct FieldViews {
    search: FieldView,
    rename: FieldView,
    name: FieldView,
    address: FieldView,
    tag: FieldView,
}

impl FieldViews {
    pub fn get(&self, which: Focus) -> &FieldView {
        match which {
            Focus::Search => &self.search,
            Focus::Rename => &self.rename,
            Focus::Name => &self.name,
            Focus::GoTo => &self.address,
            Focus::Tag => &self.tag,
        }
    }

    pub fn get_mut(&mut self, which: Focus) -> &mut FieldView {
        match which {
            Focus::Search => &mut self.search,
            Focus::Rename => &mut self.rename,
            Focus::Name => &mut self.name,
            Focus::GoTo => &mut self.address,
            Focus::Tag => &mut self.tag,
        }
    }

    /// The button went up: no field is dragged.
    pub fn release(&mut self) {
        self.search.release();
        self.rename.release();
        self.name.release();
        self.tag.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_edit::Layout;

    /// `text` drawn 10 px a letter from x 100, scrolled by `scroll`.
    fn drawn(text: &str, scroll: f32) -> FieldView {
        let stops = text.char_indices().map(|(i, _)| i).chain([text.len()]).enumerate().map(|(n, i)| (i, n as f32 * 10.0)).collect();
        let mut v = FieldView::default();
        v.laid(stops, Some(text.into()), 100.0 - scroll);
        v
    }

    #[test]
    fn a_press_places_the_caret_and_a_drag_selects() {
        let mut f = Field::new("report-2024.pdf");
        let mut v = drawn(f.text(), 0.0);
        v.press(&mut f, 100.0 + 31.0, 1, false);
        assert_eq!((f.caret(), f.selection()), (3, None));
        assert!(v.drag_to(&mut f, 100.0 + 94.0));
        assert_eq!(f.selected(), Some("ort-20"));
        v.release();
        assert!(!v.drag_to(&mut f, 0.0), "released: no drag");
        v.press(&mut f, 100.0 + 1000.0, 1, true);
        assert_eq!(f.selected(), Some("ort-2024.pdf"), "Shift+click moves the end; past the end: the end");
    }

    #[test]
    fn double_and_triple_clicks_pick_a_word_and_everything() {
        let mut f = Field::new("report-2024.pdf");
        let mut v = drawn(f.text(), 0.0);
        v.press(&mut f, 100.0 + 22.0, 2, false);
        assert_eq!(f.selected(), Some("report"), "a word of the name, as on a Mac");
        assert!(!v.drag_to(&mut f, 300.0), "a double click does not drag");
        v.press(&mut f, 100.0 + 22.0, 3, false);
        assert_eq!(f.selected(), Some("report-2024.pdf"));
    }

    #[test]
    fn a_scrolled_field_places_by_what_shows() {
        let mut f = Field::new("abcdefghij");
        let mut v = drawn(f.text(), 40.0);
        v.press(&mut f, 100.0 + 1.0, 1, false);
        assert_eq!(f.caret(), 4, "the left edge shows the fifth letter");
    }

    #[test]
    fn an_out_of_date_drawing_is_not_used() {
        let mut f = Field::new("photo");
        let mut v = drawn(f.text(), 0.0);
        assert_eq!(v.layout(&f).x(0, 2), 20.0, "measured");
        f.type_text("s");
        v.press(&mut f, 100.0, 1, false);
        assert_eq!(f.caret(), "photos".len(), "the press waits for a frame");
        assert_eq!(v.layout(&f), Lines::plain("photos"), "keys go by the text's own letters");
    }

    #[test]
    fn the_scroll_follows_the_caret() {
        let mut v = FieldView::default();
        assert_eq!(v.follow(50.0, 80.0, 100.0, true), 0.0, "it all fits");
        assert_eq!(v.follow(250.0, 300.0, 100.0, true), 150.0 + CARET, "the caret at the right edge");
        assert_eq!(v.follow(200.0, 300.0, 100.0, true), 150.0 + CARET, "still in view: it stays");
        assert_eq!(v.follow(20.0, 300.0, 100.0, true), 20.0, "back to the left edge");
        assert_eq!(v.follow(20.0, 60.0, 100.0, true), 0.0, "text deleted: it all fits again");
        assert_eq!(v.follow(250.0, 300.0, 100.0, false), 0.0, "without the keys: the start");
    }
}
