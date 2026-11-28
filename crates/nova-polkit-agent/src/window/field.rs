// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The password field as data: a caret and a selection over the letters
//! of a [`Secret`], moved and edited by the keys of `nova-edit` the way a
//! macOS secure field takes them. Words are hidden, so ⌥← and ⌘← both go
//! to the start; the secret is never copied or cut, and there is no undo
//! (an undo history would keep copies of it). Positions count letters.

use nova_edit::{Command, Motion};
use nova_polkit::Secret;
use std::ops::Range;

/// What a command asks of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    None,
    /// The text, caret or selection changed: draw again.
    Changed,
    /// ⌘V: read the clipboard and [`SecretField::type_text`] it.
    Paste,
}

#[derive(Debug, Default)]
pub struct SecretField {
    secret: Secret,
    /// Letters in the secret.
    len: usize,
    caret: usize,
    /// The other end of the selection.
    anchor: Option<usize>,
}

impl SecretField {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    /// The selected letters, when any.
    pub fn selection(&self) -> Option<Range<usize>> {
        let a = self.anchor?;
        (a != self.caret).then(|| a.min(self.caret)..a.max(self.caret))
    }

    fn byte(&self, letter: usize) -> usize {
        self.secret.as_str().char_indices().nth(letter).map_or(self.secret.len(), |(b, _)| b)
    }

    fn delete_range(&mut self, r: Range<usize>) {
        if r.start < r.end {
            let bytes = self.byte(r.start)..self.byte(r.end);
            self.secret.remove(bytes);
            self.len -= r.end - r.start;
            self.caret = r.start;
        }
        self.anchor = None;
    }

    /// Typed or pasted text replaces the selection. Control characters
    /// (a pasted newline) are left out; the rest goes in while it fits.
    pub fn type_text(&mut self, text: &str) -> Effect {
        if let Some(sel) = self.selection() {
            self.delete_range(sel);
        }
        self.anchor = None;
        let mut changed = false;
        for c in text.chars() {
            let at = self.byte(self.caret);
            if self.secret.insert(at, c) {
                self.caret += 1;
                self.len += 1;
                changed = true;
            }
        }
        if changed {
            Effect::Changed
        } else {
            Effect::None
        }
    }

    /// Where `motion` takes the caret from `at`.
    fn target(&self, motion: Motion, at: usize) -> usize {
        match motion {
            Motion::Left => at.saturating_sub(1),
            Motion::Right => (at + 1).min(self.len),
            Motion::WordLeft | Motion::LineStart | Motion::Up | Motion::Start => 0,
            Motion::WordRight | Motion::LineEnd | Motion::Down | Motion::End => self.len,
        }
    }

    pub fn apply(&mut self, command: Command) -> Effect {
        let before = (self.caret, self.anchor, self.len);
        match command {
            Command::Move(m) => {
                self.caret = match (self.selection(), m) {
                    // As in macOS: ← and → over a selection go to its ends.
                    (Some(sel), Motion::Left) => sel.start,
                    (Some(sel), Motion::Right) => sel.end,
                    _ => self.target(m, self.caret),
                };
                self.anchor = None;
            }
            Command::Select(m) => {
                self.anchor.get_or_insert(self.caret);
                self.caret = self.target(m, self.caret);
            }
            Command::Delete(m) => {
                let r = self.selection().unwrap_or_else(|| {
                    let t = self.target(m, self.caret);
                    t.min(self.caret)..t.max(self.caret)
                });
                self.delete_range(r);
            }
            Command::SelectAll => {
                self.anchor = Some(0);
                self.caret = self.len;
            }
            Command::Paste => return Effect::Paste,
            // A secure field: the secret is never copied, and kept nowhere to undo.
            Command::Copy | Command::Cut | Command::Undo | Command::Redo => return Effect::None,
        }
        if (self.caret, self.anchor, self.len) == before {
            Effect::None
        } else {
            Effect::Changed
        }
    }

    /// A click at letter boundary `at`; `extend` (Shift, a drag) moves the
    /// selection's end there.
    pub fn place(&mut self, at: usize, extend: bool) -> Effect {
        let at = at.min(self.len);
        let before = (self.caret, self.anchor);
        if extend {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = at;
        if (self.caret, self.anchor) == before {
            Effect::None
        } else {
            Effect::Changed
        }
    }

    /// The password, taken out; the field is empty after.
    pub fn take(&mut self) -> Secret {
        self.len = 0;
        self.caret = 0;
        self.anchor = None;
        std::mem::take(&mut self.secret)
    }

    pub fn clear(&mut self) {
        drop(self.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_edit::{command, Key, Mods};

    fn field(text: &str) -> SecretField {
        let mut f = SecretField::default();
        f.type_text(text);
        f
    }

    fn key(f: &mut SecretField, k: Key, cmd: bool, alt: bool, shift: bool) -> Effect {
        f.apply(command(k, Mods { cmd, alt, shift }).expect("an editing key"))
    }

    #[test]
    fn typing_and_backspace() {
        let mut f = field("пароль");
        assert_eq!((f.len(), f.caret()), (6, 6));
        key(&mut f, Key::Backspace, false, false, false);
        assert_eq!(f.take().as_str(), "парол");
        assert!(f.is_empty());
    }

    #[test]
    fn words_are_hidden_so_word_keys_go_to_the_ends() {
        let mut f = field("one two");
        key(&mut f, Key::Left, false, true, false);
        assert_eq!(f.caret(), 0, "⌥← to the start");
        key(&mut f, Key::Right, false, true, false);
        assert_eq!(f.caret(), 7);
        key(&mut f, Key::Backspace, false, true, false);
        assert!(f.is_empty(), "⌥⌫ takes it all");
    }

    #[test]
    fn select_all_then_type_replaces() {
        let mut f = field("abc");
        key(&mut f, Key::Char('a'), true, false, false);
        assert_eq!(f.selection(), Some(0..3));
        f.type_text("x");
        assert_eq!(f.take().as_str(), "x");
    }

    #[test]
    fn the_secret_is_never_copied_or_cut_and_there_is_no_undo() {
        let mut f = field("abc");
        key(&mut f, Key::Char('a'), true, false, false);
        for c in ['c', 'x', 'z'] {
            assert_eq!(key(&mut f, Key::Char(c), true, false, false), Effect::None, "⌘{c}");
        }
        assert_eq!(f.len(), 3);
        assert_eq!(key(&mut f, Key::Char('v'), true, false, false), Effect::Paste);
        assert_eq!(key(&mut f, Key::Char('м'), true, false, false), Effect::Paste, "⌘V on a Russian layout");
    }

    #[test]
    fn shift_arrows_select_and_arrows_collapse_to_the_ends() {
        let mut f = field("abcd");
        key(&mut f, Key::Left, false, false, true);
        key(&mut f, Key::Left, false, false, true);
        assert_eq!(f.selection(), Some(2..4));
        key(&mut f, Key::Left, false, false, false);
        assert_eq!((f.caret(), f.selection()), (2, None));
        key(&mut f, Key::Delete, false, false, false);
        assert_eq!(f.take().as_str(), "abd");
    }

    #[test]
    fn clicks_place_the_caret_and_shift_extends() {
        let mut f = field("abcd");
        assert_eq!(f.place(1, false), Effect::Changed);
        assert_eq!(f.place(1, false), Effect::None);
        f.place(9, true);
        assert_eq!(f.selection(), Some(1..4), "past the end: the end");
        f.type_text("Z");
        assert_eq!(f.take().as_str(), "aZ");
    }

    #[test]
    fn pasted_newlines_stay_out() {
        let mut f = SecretField::default();
        f.type_text("pa\nss\r\n");
        assert_eq!(f.take().as_str(), "pass");
    }
}
