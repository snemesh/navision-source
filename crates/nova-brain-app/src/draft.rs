// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The draft as the pointer and the arrows see it: its lines as last drawn,
//! with the x of the letters on the lines in view, which lines are shown,
//! and the presses and drags that place the caret and select.
//!
//! The composer (`ui::composer`) lays the draft out and measures it; keys
//! and the pointer come between frames and use that layout. A layout drawn
//! for another revision of the text (or with dictation's preedit in it) is
//! out of date: ↑ and ↓ then go by the text's own lines, and a press does
//! nothing until the next frame.

use nova_brain::{Draft, Layout, Lines};
use std::ops::Range;

#[derive(Debug, Default)]
pub struct DraftView {
    /// The lines as drawn, and the draft revision they were drawn for.
    lines: Lines,
    revision: Option<u64>,
    /// Where the text of the first shown line starts, and the line height.
    origin: (f32, f32),
    line_h: f32,
    /// The first line shown and how many are.
    first: usize,
    shown: usize,
    /// Wheel movement not yet a whole line.
    wheel: f32,
    /// The caret and revision the view last brought into sight.
    followed: Option<(usize, u64)>,
    /// A single press is held: moving selects.
    held: bool,
}

impl DraftView {
    /// The draft's lines for the keys: as drawn, or the text's own when the
    /// drawing is out of date.
    pub fn layout(&self, draft: &Draft) -> Lines {
        if self.fresh(draft) {
            self.lines.clone()
        } else {
            Lines::plain(draft.text())
        }
    }

    /// A press over the composer, `clicks` in a row: one puts the caret
    /// there (Shift: moves the selection's end there) and starts a drag, two
    /// pick a word, three the line.
    pub fn press(&mut self, draft: &mut Draft, pos: (f32, f32), clicks: u32, extend: bool) {
        self.held = false;
        let Some(at) = self.fresh(draft).then(|| self.place(pos)).flatten() else { return };
        match clicks {
            1 => {
                draft.place(at, extend);
                self.held = true;
            }
            2 => draft.select(nova_edit::word_at(draft.text(), at)),
            _ => draft.select(nova_edit::line_at(draft.text(), at)),
        }
    }

    /// The pointer moved; true when that drags the selection (a redraw).
    pub fn drag_to(&mut self, draft: &mut Draft, pos: (f32, f32)) -> bool {
        if !self.held || !self.fresh(draft) {
            return false;
        }
        if let Some(at) = self.place(pos) {
            draft.place(at, true);
        }
        true
    }

    pub fn release(&mut self) {
        self.held = false;
    }

    /// Whether the draft has more lines than the composer shows (the wheel
    /// over it scrolls it then).
    pub fn overflows(&self) -> bool {
        self.lines.lines().len() > self.shown
    }

    /// The wheel over the composer: whole lines, positive down.
    pub fn scroll(&mut self, dy: f32) {
        self.wheel += dy;
        let step = self.line_h.max(1.0);
        let lines = (self.wheel / step).trunc();
        self.wheel -= lines * step;
        self.first = (self.first as f32 + lines).max(0.0) as usize;
    }

    /// For the drawing code: the first line to show of `count`, `shown` at
    /// a time. It stays where it was (or where the wheel put it) and moves
    /// just enough to show the caret on `caret_line` when the caret or the
    /// text changed.
    pub(crate) fn first_line(&mut self, caret_line: usize, caret: (usize, u64), count: usize, shown: usize) -> usize {
        if self.followed != Some(caret) {
            self.followed = Some(caret);
            if caret_line < self.first {
                self.first = caret_line;
            } else if caret_line >= self.first + shown {
                self.first = caret_line + 1 - shown;
            }
        }
        self.first = self.first.min(count.saturating_sub(shown));
        self.first
    }

    /// For the drawing code: the lines it drew for `revision` (None: not the
    /// draft's own text), the first `shown` from `first` with their text
    /// from `origin`, `line_h` apart.
    pub(crate) fn laid(&mut self, lines: Lines, revision: Option<u64>, first: usize, shown: usize, origin: (f32, f32), line_h: f32) {
        *self = Self { lines, revision, origin, line_h, first, shown, ..std::mem::take(self) };
    }

    fn fresh(&self, draft: &Draft) -> bool {
        self.revision == Some(draft.revision())
    }

    /// The place under `pos`: on the line under it, or the nearest line
    /// that was measured (those in view and one either side).
    fn place(&self, (x, y): (f32, f32)) -> Option<usize> {
        let count = self.lines.lines().len();
        let measured = self.measured(count);
        if measured.is_empty() {
            return None;
        }
        let row = ((y - self.origin.1) / self.line_h.max(1.0)).floor();
        let n = (self.first as f32 + row).clamp(measured.start as f32, (measured.end - 1) as f32) as usize;
        Some(self.lines.at(n, x - self.origin.0))
    }

    /// The lines the composer measures: those in view and one either side.
    pub(crate) fn measured(&self, count: usize) -> Range<usize> {
        measured(self.first, self.shown, count)
    }
}

/// Lines `first..first + shown` and one either side, within `count`.
pub(crate) fn measured(first: usize, shown: usize, count: usize) -> Range<usize> {
    first.saturating_sub(1)..(first + shown + 1).min(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "one two three\nfour" drawn 10 px a letter as "one two ", "three",
    /// "four", lines 20 px apart from (100, 50).
    fn drawn(draft: &Draft, first: usize, shown: usize) -> DraftView {
        let text = draft.text();
        let ranges = vec![0..8, 8..13, 14..18];
        let stops = ranges
            .iter()
            .enumerate()
            .map(|(n, r)| {
                let wrapped = n == 0;
                let end = if wrapped { r.end - 1 } else { r.end };
                (r.start..=end).filter(|&i| text.is_char_boundary(i)).map(|i| (i, (i - r.start) as f32 * 10.0)).collect()
            })
            .collect();
        let mut v = DraftView::default();
        v.laid(Lines::new(ranges, stops), Some(draft.revision()), first, shown, (100.0, 50.0), 20.0);
        v
    }

    #[test]
    fn a_press_places_the_caret_and_a_drag_selects() {
        let mut d = Draft::new("one two three\nfour");
        let mut v = drawn(&d, 0, 3);
        v.press(&mut d, (100.0 + 41.0, 55.0), 1, false);
        assert_eq!((d.caret(), d.selection()), (4, None));
        assert!(v.drag_to(&mut d, (100.0 + 21.0, 75.0)));
        assert_eq!(d.selected(), Some("two th"));
        v.release();
        assert!(!v.drag_to(&mut d, (0.0, 0.0)), "released: no drag");
        // Shift+click moves the end.
        v.press(&mut d, (100.0 + 40.0, 95.0), 1, true);
        assert_eq!(d.selected(), Some("two three\nfour"));
    }

    #[test]
    fn double_and_triple_clicks_pick_a_word_and_a_line() {
        let mut d = Draft::new("one two three\nfour");
        let mut v = drawn(&d, 0, 3);
        v.press(&mut d, (100.0 + 52.0, 55.0), 2, false);
        assert_eq!(d.selected(), Some("two"));
        assert!(!v.drag_to(&mut d, (300.0, 95.0)), "a double click does not drag");
        v.press(&mut d, (100.0 + 10.0, 75.0), 3, false);
        assert_eq!(d.selected(), Some("one two three"), "the line, wrapped parts together");
    }

    #[test]
    fn presses_past_the_lines_land_on_the_nearest_measured_one() {
        let mut d = Draft::new("one two three\nfour");
        let mut v = drawn(&d, 1, 1);
        v.press(&mut d, (100.0 + 500.0, -400.0), 1, false);
        assert_eq!(d.caret(), 7, "above the view: the line above the first shown, its end");
        v.press(&mut d, (0.0, 400.0), 1, false);
        assert_eq!(d.caret(), 14, "below: the line after the last shown");
    }

    #[test]
    fn an_out_of_date_drawing_is_not_used() {
        let mut d = Draft::new("one two three\nfour");
        let mut v = drawn(&d, 0, 3);
        d.type_text("!");
        v.press(&mut d, (100.0, 55.0), 1, false);
        assert_eq!(d.caret(), d.text().len(), "the press waits for a frame");
        assert_eq!(v.layout(&d), Lines::plain(d.text()), "keys go by the text's own lines");
    }

    #[test]
    fn the_view_follows_the_caret_and_the_wheel() {
        let mut v = DraftView::default();
        v.laid(Lines::default(), None, 0, 6, (0.0, 0.0), 20.0);
        assert_eq!(v.first_line(10, (100, 1), 20, 6), 5, "the caret below the view: it scrolls to show it");
        assert_eq!(v.first_line(7, (90, 1), 20, 6), 5, "still in view: it stays");
        assert_eq!(v.first_line(2, (20, 1), 20, 6), 2);
        v.scroll(50.0);
        assert_eq!(v.first_line(2, (20, 1), 20, 6), 4, "the wheel moves it while the caret stays");
        v.scroll(-1000.0);
        assert_eq!(v.first_line(2, (20, 1), 20, 6), 0);
        v.scroll(10_000.0);
        assert_eq!(v.first_line(2, (20, 1), 20, 6), 14, "not past the last line");
        assert_eq!(v.first_line(2, (20, 2), 20, 6), 2, "typing brings the caret back");
    }
}
