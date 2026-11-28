// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A field's text with a caret and a selection: edits replace what is
//! selected, motions move the caret or (with Shift) the end of the
//! selection, and every change can be undone.

use crate::{
    grapheme::{floor, next},
    history::{History, Kind, State},
    keys::Command,
    motion::{moved, Layout, Motion},
};
use std::ops::Range;

/// What the app does with the clipboard for a command: the field has no
/// clipboard of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Clip {
    /// Put this text on the clipboard (copied or cut).
    Copy(String),
    /// Read the clipboard and give its text to [`Field::paste`].
    Paste,
}

/// Text being edited. Places are byte indexes, always between letters
/// (grapheme clusters); the selection runs between the anchor and the caret.
#[derive(Debug, Clone, Default)]
pub struct Field {
    text: String,
    caret: usize,
    anchor: usize,
    /// The x ↑ and ↓ keep across lines.
    goal: Option<f32>,
    /// Counts changes of the text, so a layout can tell it is out of date.
    revision: u64,
    history: History,
}

impl PartialEq for Field {
    /// Fields are equal when they show the same: text, caret and selection.
    fn eq(&self, other: &Self) -> bool {
        (&self.text, self.caret, self.anchor) == (&other.text, other.caret, other.anchor)
    }
}

impl Field {
    /// A field holding `text`, the caret at its end.
    pub fn new(text: &str) -> Self {
        Self { text: text.to_string(), caret: text.len(), anchor: text.len(), ..Self::default() }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    /// Changes whenever the text does.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// The selected bytes in order; None when nothing is selected.
    pub fn selection(&self) -> Option<Range<usize>> {
        let (a, b) = (self.anchor.min(self.caret), self.anchor.max(self.caret));
        (a < b).then_some(a..b)
    }

    pub fn selected(&self) -> Option<&str> {
        self.selection().map(|r| &self.text[r])
    }

    /// Letters typed at the caret, over the selection if there is one.
    /// Typing in a row is one step of undo (selecting ends a run).
    pub fn type_text(&mut self, s: &str) {
        self.replace(self.span(), s, Kind::Typing);
    }

    /// Text put in at once (pasted, dictated): a step of undo of its own.
    pub fn paste(&mut self, s: &str) {
        self.replace(self.span(), s, Kind::Other);
    }

    /// Backspace, Delete and their word and line forms: the selection, else
    /// from the caret to where `motion` goes. At the start of a line, a
    /// deletion to it takes the line break before instead.
    pub fn delete(&mut self, motion: Motion, layout: &dyn Layout) {
        if let Some(sel) = self.selection() {
            self.replace(sel, "", Kind::Other);
            return;
        }
        let mut to = moved(&self.text, self.caret, motion, layout, &mut None);
        if to == self.caret {
            to = match motion {
                Motion::LineStart => moved(&self.text, self.caret, Motion::Left, layout, &mut None),
                Motion::LineEnd => moved(&self.text, self.caret, Motion::Right, layout, &mut None),
                _ => to,
            };
        }
        let range = self.caret.min(to)..self.caret.max(to);
        if !range.is_empty() {
            self.replace(range, "", Kind::Deleting);
        }
    }

    /// Take the selection out; its text goes to the clipboard.
    pub fn cut(&mut self) -> Option<String> {
        let sel = self.selection()?;
        let text = self.text[sel.clone()].to_string();
        self.replace(sel, "", Kind::Other);
        Some(text)
    }

    /// Move the caret; `extend` (Shift) moves only the selection's end. With
    /// a selection and no Shift, ← and → stop at its edges, and other
    /// motions start from the edge they head away from.
    pub fn go(&mut self, motion: Motion, extend: bool, layout: &dyn Layout) {
        let from = match (self.selection(), extend) {
            (Some(sel), false) => {
                let backwards = matches!(motion, Motion::Left | Motion::WordLeft | Motion::LineStart | Motion::Up | Motion::Start);
                let edge = if backwards { sel.start } else { sel.end };
                if matches!(motion, Motion::Left | Motion::Right) {
                    self.place(edge, false);
                    return;
                }
                edge
            }
            _ => self.caret,
        };
        let mut goal = self.goal;
        let to = moved(&self.text, from, motion, layout, &mut goal);
        self.place(to, extend);
        self.goal = goal;
    }

    /// Put the caret at `at` (a click); `extend` keeps the anchor (a drag,
    /// a Shift+click).
    pub fn place(&mut self, at: usize, extend: bool) {
        self.caret = floor(&self.text, at);
        if !extend {
            self.anchor = self.caret;
        }
        self.goal = None;
        self.history.close();
    }

    /// Select `range` (a double or triple click), the caret at its end.
    pub fn select(&mut self, range: Range<usize>) {
        self.anchor = floor(&self.text, range.start);
        self.place(range.end, true);
    }

    pub fn select_all(&mut self) {
        self.select(0..self.text.len());
    }

    /// Drop the selection, the caret where it is.
    pub fn deselect(&mut self) {
        self.place(self.caret, false);
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.history.undo(self.state()) else { return false };
        self.restore(prev);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.history.redo(self.state()) else { return false };
        self.restore(next);
        true
    }

    /// Do what a key asked for; the clipboard's part is the app's.
    pub fn apply(&mut self, command: &Command, layout: &dyn Layout) -> Option<Clip> {
        match *command {
            Command::Move(m) => self.go(m, false, layout),
            Command::Select(m) => self.go(m, true, layout),
            Command::Delete(m) => self.delete(m, layout),
            Command::SelectAll => self.select_all(),
            Command::Undo => {
                self.undo();
            }
            Command::Redo => {
                self.redo();
            }
            Command::Copy => return self.selected().map(|s| Clip::Copy(s.to_string())),
            Command::Cut => return self.cut().map(Clip::Copy),
            Command::Paste => return Some(Clip::Paste),
        }
        None
    }

    /// The text, trimmed; the field is left empty with no past (a message
    /// was sent).
    pub fn take(&mut self) -> String {
        let text = std::mem::take(&mut self.text).trim().to_string();
        *self = Self { revision: self.revision + 1, ..Self::default() };
        text
    }

    /// What an edit replaces: the selection, else the empty span at the caret.
    fn span(&self) -> Range<usize> {
        self.selection().unwrap_or(self.caret..self.caret)
    }

    fn replace(&mut self, range: Range<usize>, s: &str, kind: Kind) {
        // Nothing for nothing, or the same for the same: no step of undo,
        // and redo stays; the caret goes after it as after any edit.
        if self.text[range.clone()] == *s {
            (self.caret, self.anchor, self.goal) = (range.end, range.end, None);
            return;
        }
        self.history.before(kind, &self.state());
        self.text.replace_range(range.clone(), s);
        self.caret = range.start + s.len();
        // The text put in can join a mark after it into one letter (и
        // before a combining breve): the caret goes past that letter.
        if floor(&self.text, self.caret) != self.caret {
            self.caret = next(&self.text, self.caret);
        }
        self.anchor = self.caret;
        self.goal = None;
        self.revision += 1;
    }

    fn state(&self) -> State {
        State { text: self.text.clone(), caret: self.caret, anchor: self.anchor }
    }

    fn restore(&mut self, s: State) {
        self.text = s.text;
        self.caret = floor(&self.text, s.caret);
        self.anchor = floor(&self.text, s.anchor);
        self.goal = None;
        self.revision += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::Lines;

    fn field(text: &str) -> Field {
        Field::new(text)
    }

    fn plain(f: &Field) -> Lines {
        Lines::plain(f.text())
    }

    #[test]
    fn an_edit_that_changes_nothing_is_no_step() {
        let mut f = field("abc");
        f.select(0..3);
        f.type_text("x");
        assert!(f.undo());
        f.select(3..3);
        f.type_text("");
        f.select(0..1);
        f.type_text("a");
        assert_eq!((f.caret(), f.selection()), (1, None));
        assert!(f.redo(), "redo is still there");
        assert_eq!(f.text(), "x");
        assert!(f.undo() && !f.undo(), "and no empty step behind it");
    }

    #[test]
    fn typing_replaces_the_selection() {
        let mut f = field("Привет, мир");
        f.select(0.."Привет".len());
        assert_eq!(f.selected(), Some("Привет"));
        f.type_text("П");
        f.type_text("ока");
        assert_eq!((f.text(), f.selection()), ("Пока, мир", None));
        assert_eq!(f.caret(), "Пока".len());
    }

    #[test]
    fn select_all_then_copy_cut_or_delete() {
        let mut f = field("ls -la");
        let l = plain(&f);
        assert_eq!(f.apply(&Command::Copy, &l), None, "nothing selected, nothing copied");
        f.apply(&Command::SelectAll, &l);
        assert_eq!(f.apply(&Command::Copy, &l), Some(Clip::Copy("ls -la".into())));
        assert_eq!(f.apply(&Command::Cut, &l), Some(Clip::Copy("ls -la".into())));
        assert!(f.is_empty());
        assert_eq!(f.apply(&Command::Paste, &l), Some(Clip::Paste), "the app reads the clipboard");
        f.paste("echo hi");
        f.select_all();
        f.delete(Motion::Left, &plain(&f));
        assert!(f.is_empty(), "Backspace takes the selection");
    }

    #[test]
    fn shift_extends_and_plain_arrows_collapse_to_the_edges() {
        let mut f = field("one two three");
        let l = plain(&f);
        f.place(4, false);
        f.go(Motion::WordRight, true, &l);
        f.go(Motion::Right, true, &l);
        assert_eq!(f.selected(), Some("two "));
        f.go(Motion::Left, false, &l);
        assert_eq!((f.caret(), f.selection()), (4, None), "← goes to the selection's start");
        f.go(Motion::LineEnd, true, &l);
        f.go(Motion::WordLeft, true, &l);
        assert_eq!(f.selected(), Some("two "), "Shift moves only the end back");
        f.go(Motion::Right, false, &l);
        assert_eq!(f.caret(), 8);
        f.place(2, false);
        f.place(9, true);
        assert_eq!(f.selected(), Some("e two t"), "a drag or Shift+click keeps the anchor");
        f.go(Motion::WordRight, false, &l);
        assert_eq!(f.caret(), "one two three".len(), "a word motion leaves from the edge it heads away from");
    }

    #[test]
    fn deletions_by_letter_word_and_line() {
        let mut f = field("first line\nsudo bash ~/format.sh");
        let l = plain(&f);
        f.delete(Motion::WordLeft, &l);
        assert_eq!(f.text(), "first line\nsudo bash ~/format.");
        f.delete(Motion::Left, &plain(&f));
        f.delete(Motion::LineStart, &plain(&f));
        assert_eq!(f.text(), "first line\n");
        f.delete(Motion::LineStart, &plain(&f));
        assert_eq!(f.text(), "first line", "at a line's start ⌘⌫ joins the lines");
        f.place(0, false);
        f.delete(Motion::WordRight, &plain(&f));
        assert_eq!(f.text(), " line");
        f.delete(Motion::LineEnd, &plain(&f));
        assert_eq!(f.text(), "");
        f.delete(Motion::Left, &plain(&f));
        assert_eq!(f.text(), "", "nothing to delete");
    }

    #[test]
    fn undo_takes_back_typing_at_once_and_redo_brings_it() {
        let mut f = field("");
        for c in ["l", "s", " ", "-", "l"] {
            f.type_text(c);
        }
        f.delete(Motion::Left, &plain(&f));
        f.paste("a | wc");
        assert_eq!(f.text(), "ls -a | wc");
        assert!(f.undo());
        assert_eq!(f.text(), "ls -");
        assert!(f.undo());
        assert_eq!(f.text(), "ls -l");
        assert!(f.undo());
        assert_eq!((f.text(), f.caret()), ("", 0));
        assert!(!f.undo());
        assert!(f.redo() && f.redo());
        assert_eq!(f.text(), "ls -");
        // Moving the caret ends a run of typing.
        let mut f = field("ab");
        f.type_text("c");
        f.go(Motion::Left, false, &plain(&f));
        f.type_text("X");
        f.undo();
        assert_eq!(f.text(), "abc");
        let before = f.revision();
        f.undo();
        assert_eq!(f.text(), "ab");
        assert!(f.revision() > before, "undo changes the revision");
    }

    #[test]
    fn up_and_down_through_a_selection_and_back() {
        let mut f = field("long line\nab\nanother");
        let l = plain(&f);
        f.place(7, false);
        f.go(Motion::Down, true, &l);
        f.go(Motion::Down, true, &l);
        assert_eq!(f.selected(), Some("ne\nab\nanother"));
        f.go(Motion::Up, true, &l);
        assert_eq!(f.selected(), Some("ne\nab"));
        f.go(Motion::Start, false, &l);
        assert_eq!((f.caret(), f.selection()), (0, None));
    }

    #[test]
    fn take_empties_the_field_and_forgets_the_past() {
        let mut f = field("  Поставь Docker \n");
        let before = f.revision();
        assert_eq!(f.take(), "Поставь Docker");
        assert!(f.is_blank() && f.revision() > before);
        assert!(!f.undo());
    }

    #[test]
    fn backspace_and_delete_take_whole_letters() {
        for letter in ["👍🏽", "🇷🇺", "👨‍👩‍👧", "и\u{306}"] {
            let mut f = field(&format!("a{letter}"));
            f.delete(Motion::Left, &plain(&f));
            assert_eq!(f.text(), "a", "Backspace on {letter:?}");
            let mut f = field(&format!("{letter}b"));
            f.place(0, false);
            f.delete(Motion::Right, &plain(&f));
            assert_eq!(f.text(), "b", "Delete on {letter:?}");
        }
    }

    #[test]
    fn the_caret_and_the_selection_never_split_a_letter() {
        let mut f = field("x👍🏽y");
        f.place("x👍".len(), false);
        assert_eq!(f.caret(), 1, "a click between the thumb and its skin tone lands before them");
        f.go(Motion::Right, true, &plain(&f));
        assert_eq!(f.selected(), Some("👍🏽"), "Shift+→ takes the whole thumb");
        f.select(2.."x👍🏽".len());
        assert_eq!(f.selected(), Some("👍🏽"), "a selection's start falls back to its letter's start");
        f.type_text("!");
        assert_eq!(f.text(), "x!y");
    }

    /// A letter typed before a combining mark joins it into one letter
    /// (и + breve = й): the caret goes past it, and the next letter typed
    /// does not land inside «й».
    #[test]
    fn typing_before_a_combining_mark_puts_the_caret_past_the_letter_it_makes() {
        let mut f = field("\u{306}");
        f.place(0, false);
        f.type_text("и");
        assert_eq!(f.caret(), "и\u{306}".len());
        f.type_text("x");
        assert_eq!(f.text(), "и\u{306}x");
        assert!(f.undo() && f.text() == "\u{306}", "typing is still one step of undo: {:?}", f.text());
    }
}
