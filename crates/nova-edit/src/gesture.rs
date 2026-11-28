// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the pointer does to a field, as macOS text fields take it: a press
//! puts the caret, Shift+press and a held drag move the selection's end, a
//! double press picks a word and a triple press a line. The app hit-tests
//! the press to a byte; the field only learns where and how.

use crate::motion::{line_at, word_at};
use crate::Field;

/// One pointer gesture at a byte of the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    /// A plain press: the caret here, no selection.
    Place,
    /// Shift+press: the selection runs from its anchor to here.
    Extend,
    /// A double press: the word here.
    Word,
    /// A triple press: the line here (between line breaks).
    Line,
    /// The pointer moved with the button held: the selection's end follows.
    Drag,
}

impl Gesture {
    /// The gesture of a press with `clicks` quick presses and `shift` held.
    pub fn of_press(clicks: u32, shift: bool) -> Self {
        match clicks {
            _ if shift => Gesture::Extend,
            2 => Gesture::Word,
            n if n >= 3 => Gesture::Line,
            _ => Gesture::Place,
        }
    }
}

impl Field {
    /// Do `gesture` at byte `at` (clamped to the text).
    pub fn gesture(&mut self, at: usize, gesture: Gesture) {
        let at = at.min(self.text().len());
        match gesture {
            Gesture::Place => self.place(at, false),
            Gesture::Extend | Gesture::Drag => self.place(at, true),
            Gesture::Word => {
                let range = word_at(self.text(), at);
                self.select(range);
            }
            Gesture::Line => {
                let range = line_at(self.text(), at);
                self.select(range);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presses_place_extend_and_pick_words_and_lines() {
        let mut f = Field::new("один два\nтри четыре");
        f.gesture(2, Gesture::Place);
        assert_eq!((f.caret(), f.selection()), (2, None));
        f.gesture(8, Gesture::Drag);
        assert_eq!(f.selection(), Some(2..8));
        f.gesture(13, Gesture::Extend);
        assert_eq!(f.selection(), Some(2..13), "the anchor stays where the press was");
        f.gesture("один ".len() + 1, Gesture::Word);
        assert_eq!(f.selected(), Some("два"));
        f.gesture("один два\nт".len(), Gesture::Line);
        assert_eq!(f.selected(), Some("три четыре"));
        f.gesture(usize::MAX, Gesture::Place);
        assert_eq!(f.caret(), f.text().len(), "past the end: the end");
    }

    #[test]
    fn a_press_is_read_from_its_clicks_and_shift() {
        assert_eq!(Gesture::of_press(1, false), Gesture::Place);
        assert_eq!(Gesture::of_press(2, false), Gesture::Word);
        assert_eq!(Gesture::of_press(3, false), Gesture::Line);
        assert_eq!(Gesture::of_press(2, true), Gesture::Extend);
    }
}
