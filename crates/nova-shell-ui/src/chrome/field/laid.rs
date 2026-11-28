// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A text field as it was laid out in the last frame ([`FieldLaid`]):
//! every line with the x of each place a caret can stand, the lines shown
//! and where. The app keeps the scene and reads it to turn a drag outside
//! the field into the nearest place, ↑ and ↓ into the line drawn above or
//! below (wrapping included) and a wheel over the field into lines; and
//! tells the next frame which line to show first ([`FieldTop`]).

use super::geo;
use crate::Action;
use nova_anim::RectF;
use std::ops::Range;

/// Which line of a field the app wants shown first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FieldTop {
    /// The first line shown, as the app last had it.
    pub top: usize,
    /// The caret moved (a key, a press, a drag): the field scrolls as
    /// little as brings it into view. Off after a wheel: the caret may be
    /// out of view while the user reads elsewhere.
    pub follow: bool,
}

/// A line of a field: its bytes and its stops (byte, x).
pub type LaidLine = (Range<usize>, Vec<(usize, f32)>);

/// One field as drawn: its id, its press for byte 0 (which says whose it
/// is), its rect, and every line of its text.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldLaid {
    pub id: String,
    pub action: Action,
    pub rect: RectF,
    /// Where line `first`'s text starts.
    pub origin: (f32, f32),
    /// The first line shown and how many fit.
    pub first: usize,
    pub shown: usize,
    /// Each line: its bytes in the field's text and its stops (byte, x
    /// from `origin.0`), whether shown or not.
    pub lines: Vec<LaidLine>,
}

impl FieldLaid {
    /// The line at height `y`: above the field the one before the first
    /// shown, under it the one after the last (a drag scrolls a line a
    /// move), clamped to the text's lines.
    pub fn line_at(&self, y: f32) -> usize {
        let row = ((y - self.origin.1) / geo::LINE).floor();
        let last = self.lines.len().saturating_sub(1) as f32;
        let row = if row < 0.0 { -1.0 } else if row >= self.shown as f32 { self.shown as f32 } else { row };
        (self.first as f32 + row).clamp(0.0, last) as usize
    }

    /// The place nearest to `pos`, wherever the pointer is: in the field,
    /// over it or past its sides.
    pub fn byte_at(&self, pos: (f32, f32)) -> usize {
        let Some((_, stops)) = self.lines.get(self.line_at(pos.1)) else { return 0 };
        let x = pos.0 - self.origin.0;
        stops.iter().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map_or(0, |(b, _)| *b)
    }

    /// The lines as drawn, for ↑ and ↓ ([`nova_edit::Lines`]).
    pub fn edit_lines(&self) -> nova_edit::Lines {
        let (ranges, stops) = self.lines.iter().cloned().unzip();
        nova_edit::Lines::new(ranges, stops)
    }

    /// The first line once a wheel moved `lines` (down positive); `None`
    /// when the field cannot scroll that way (the page scrolls instead).
    pub fn scrolled(&self, lines: i32) -> Option<usize> {
        let max = self.lines.len().saturating_sub(self.shown);
        let to = (self.first as i64 + lines as i64).clamp(0, max as i64) as usize;
        (to != self.first).then_some(to)
    }

    /// Whether `pos` is over the field.
    pub fn contains(&self, pos: (f32, f32)) -> bool {
        let r = self.rect;
        pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h
    }
}

/// The first line to show of `total`, `shown` at a time, the caret on line
/// `caret`: what the app asked for, moved as little as keeps the caret in
/// view when it follows; with nothing asked, from the top.
pub(super) fn first_line(top: Option<FieldTop>, caret: usize, total: usize, shown: usize) -> usize {
    let max = total.saturating_sub(shown.max(1));
    let FieldTop { top, follow } = top.unwrap_or(FieldTop { top: 0, follow: true });
    let mut first = top.min(max);
    if follow {
        if caret < first {
            first = caret;
        } else if caret >= first + shown.max(1) {
            first = caret + 1 - shown.max(1);
        }
    }
    first.min(max)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn laid() -> FieldLaid {
        // Five lines of «abc», 3 shown from line 1, text at (10, 100), letters 10 wide.
        let lines = (0..5).map(|i| {
            let s = i * 4;
            (s..s + 3, (0..=3).map(|k| (s + k, k as f32 * 10.0)).collect())
        }).collect();
        FieldLaid { id: "f".into(), action: Action::Noop, rect: RectF::new(0.0, 92.0, 200.0, 70.0), origin: (10.0, 100.0), first: 1, shown: 3, lines }
    }

    #[test]
    fn a_drag_finds_the_nearest_place_inside_and_out() {
        let f = laid();
        assert_eq!(f.byte_at((31.0, 101.0)), 4 + 2, "line 1, the stop at x 20 from the text");
        assert_eq!(f.byte_at((500.0, 120.0)), 8 + 3, "past the right: the line's end");
        assert_eq!(f.byte_at((-50.0, 120.0)), 8, "past the left: its start");
        assert_eq!(f.line_at(10.0), 0, "over the field: the line before the first shown");
        assert_eq!(f.line_at(900.0), 4, "under it: the one after the last shown");
    }

    #[test]
    fn a_wheel_scrolls_inside_its_lines_and_follows_the_caret_when_asked() {
        let f = laid();
        assert_eq!(f.scrolled(1), Some(2));
        assert_eq!(f.scrolled(5), Some(2), "no further than the last page");
        assert_eq!(f.scrolled(-3), Some(0));
        let end = FieldLaid { first: 2, ..laid() };
        assert_eq!(end.scrolled(1), None, "at its end: the page scrolls");
        assert_eq!(first_line(Some(FieldTop { top: 4, follow: false }), 0, 30, 16), 4, "a wheel leaves the caret out of view");
        assert_eq!(first_line(Some(FieldTop { top: 4, follow: true }), 2, 30, 16), 2, "the caret above: up to it");
        assert_eq!(first_line(Some(FieldTop { top: 4, follow: true }), 25, 30, 16), 10, "below: as little as shows it");
        assert_eq!(first_line(None, 3, 30, 16), 0);
        assert_eq!(first_line(None, 20, 30, 16), 5, "as fields did: the caret on the last line shown");
    }

    #[test]
    fn up_and_down_go_by_the_lines_drawn() {
        use nova_edit::Layout;
        let lines = laid().edit_lines();
        assert_eq!(lines.at(2, 21.0), 8 + 2);
    }
}
