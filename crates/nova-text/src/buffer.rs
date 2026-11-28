// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A document's text in a rope with a caret and a selection: edits replace
//! what is selected, motions move the caret (or, with Shift, the end of
//! the selection), every change can be undone — the counterpart of
//! `nova_edit::Field` for texts of any size. An edit costs the log of the
//! text's size, a copy of the text for another thread costs nothing
//! ([`Buffer::snapshot`]), and every edit is logged ([`Buffer::edits_since`])
//! for those who keep something of the text up to date: the rows on
//! screen, the syntax tree.

use crate::grapheme::{self, char_floor};
use crate::history::{Change, History, Kind, Sel};
use crate::motion::{floor, line_at, moved, word_at};
use nova_edit::{Clip, Command, Layout, Motion};
use ropey::Rope;
use std::borrow::Cow;
use std::collections::VecDeque;
use std::ops::Range;

/// Edits kept for those catching up ([`Buffer::edits_since`]).
const LOG: usize = 512;

/// A place as tree-sitter wants it: the line (from 0) and the byte in it.
pub type Point = (usize, usize);

/// One edit of the text, in bytes and points before and after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edit {
    pub start: usize,
    pub old_end: usize,
    pub new_end: usize,
    pub start_point: Point,
    pub old_end_point: Point,
    pub new_end_point: Point,
}

#[derive(Debug)]
pub struct Buffer {
    rope: Rope,
    caret: usize,
    anchor: usize,
    /// The x ↑ and ↓ keep across rows.
    goal: Option<f32>,
    revision: u64,
    history: History,
    /// Edits with the revision each made.
    log: VecDeque<(u64, Edit)>,
}

impl Default for Buffer {
    fn default() -> Self {
        Self::new("")
    }
}

impl Buffer {
    /// A buffer holding `text`, the caret at its start.
    pub fn new(text: &str) -> Self {
        Self { rope: Rope::from_str(text), caret: 0, anchor: 0, goal: None, revision: 0, history: History::default(), log: VecDeque::new() }
    }

    /// All of the text replaced by `text` (the file read again): the caret
    /// at the start, no undo, and a revision none before had, so whatever
    /// keeps up with the text starts over ([`Self::edits_since`] says so).
    pub fn reset(&mut self, text: Rope) {
        let revision = self.revision + 1;
        *self = Self::new("");
        self.rope = text;
        self.revision = revision;
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    /// The text for another thread: shares the rope's pieces, copies nothing.
    pub fn snapshot(&self) -> Rope {
        self.rope.clone()
    }

    pub fn len(&self) -> usize {
        self.rope.len_bytes()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    pub fn anchor(&self) -> usize {
        self.anchor
    }

    /// Changes whenever the text does.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The number of the text's state: undoing back to a saved state gives
    /// its number back ([`Self::seal`] before remembering it).
    pub fn state(&self) -> u64 {
        self.history.state()
    }

    /// The next edit starts a step of its own (the text was saved).
    pub fn seal(&mut self) {
        self.history.close();
    }

    /// The selected bytes in order; None when nothing is selected.
    pub fn selection(&self) -> Option<Range<usize>> {
        let (a, b) = (self.anchor.min(self.caret), self.anchor.max(self.caret));
        (a < b).then_some(a..b)
    }

    pub fn selected(&self) -> Option<String> {
        self.selection().map(|r| self.rope.byte_slice(r).to_string())
    }

    /// Bytes `range` of the text (borrowed when they lie in one piece).
    pub fn slice(&self, range: Range<usize>) -> Cow<'_, str> {
        let s = self.rope.byte_slice(range);
        s.as_str().map_or_else(|| Cow::Owned(s.to_string()), Cow::Borrowed)
    }

    /// The whole text, copied (for a save, a test).
    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    /// Lines, the last one after the last `\n` included.
    pub fn lines(&self) -> usize {
        self.rope.len_lines()
    }

    /// The line (from 0) byte `at` is on.
    pub fn line_of(&self, at: usize) -> usize {
        self.rope.byte_to_line(at.min(self.len()))
    }

    /// Where line `n` starts (past the last: the text's end).
    pub fn line_start(&self, n: usize) -> usize {
        if n >= self.lines() { self.len() } else { self.rope.line_to_byte(n) }
    }

    /// Line `n` without its line break.
    pub fn line(&self, n: usize) -> Cow<'_, str> {
        let r = self.line_range(n);
        self.slice(r)
    }

    /// Line `n`'s bytes without its line break.
    pub fn line_range(&self, n: usize) -> Range<usize> {
        let start = self.line_start(n);
        let next = self.line_start(n + 1);
        let end = if next > start && self.rope.byte(next - 1) == b'\n' { next - 1 } else { next };
        start..end
    }

    /// The point (line, byte in it) of `at`.
    pub fn point(&self, at: usize) -> Point {
        let line = self.line_of(at);
        (line, at - self.rope.line_to_byte(line))
    }

    /// Letters typed at the caret, over the selection if there is one.
    /// Typing in a row is one step of undo (moving the caret ends a run).
    pub fn type_text(&mut self, s: &str) {
        let span = self.span();
        self.replace(span, s, Kind::Typing);
    }

    /// Text put in at once (pasted, dictated): a step of undo of its own.
    pub fn paste(&mut self, s: &str) {
        let span = self.span();
        self.replace(span, s, Kind::Other);
    }

    /// Replace `range` with `s` as a step of its own; the caret after it.
    pub fn edit(&mut self, range: Range<usize>, s: &str) {
        self.replace(range, s, Kind::Other);
    }

    /// Several replacements as one step of undo (a replace-all, a
    /// format): `changes` must not overlap; the selection goes to `sel`
    /// (bytes of the text after them).
    pub fn edit_many(&mut self, mut changes: Vec<(Range<usize>, String)>, sel: Range<usize>) {
        if changes.is_empty() {
            return;
        }
        changes.sort_by_key(|c| std::cmp::Reverse(c.0.start));
        self.history.begin(Kind::Other, (self.caret, self.anchor));
        for (range, s) in changes {
            self.raw(range, &s, true);
        }
        // Replacements that changed nothing (a Tab over empty lines) are no step.
        self.history.drop_empty();
        self.select(sel);
    }

    /// Backspace, Delete and their word and line forms: the selection, else
    /// from the caret to where `motion` goes. At the start of a row, a
    /// deletion to it takes the line break before instead.
    pub fn delete(&mut self, motion: Motion, layout: &dyn Layout) {
        if let Some(sel) = self.selection() {
            return self.replace(sel, "", Kind::Other);
        }
        let mut to = moved(&self.rope, self.caret, motion, layout, &mut None);
        if to == self.caret {
            to = match motion {
                Motion::LineStart => moved(&self.rope, self.caret, Motion::Left, layout, &mut None),
                Motion::LineEnd => moved(&self.rope, self.caret, Motion::Right, layout, &mut None),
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
        let text = self.rope.byte_slice(sel.clone()).to_string();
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
                    return self.place(edge, false);
                }
                edge
            }
            _ => self.caret,
        };
        let mut goal = self.goal;
        let to = moved(&self.rope, from, motion, layout, &mut goal);
        self.place(to, extend);
        self.goal = goal;
    }

    /// Put the caret at `at` (a click); `extend` keeps the anchor (a drag,
    /// a Shift+click).
    pub fn place(&mut self, at: usize, extend: bool) {
        self.caret = floor(&self.rope, at);
        if !extend {
            self.anchor = self.caret;
        }
        self.goal = None;
        self.history.close();
    }

    /// Select `range`, the caret at its end.
    pub fn select(&mut self, range: Range<usize>) {
        self.anchor = floor(&self.rope, range.start);
        self.place(range.end, true);
    }

    pub fn select_all(&mut self) {
        self.select(0..self.len());
    }

    pub fn deselect(&mut self) {
        self.place(self.caret, false);
    }

    /// The word a double click at `at` picks.
    pub fn word_at(&self, at: usize) -> Range<usize> {
        word_at(&self.rope, at)
    }

    /// The line a triple click at `at` picks, with its line break.
    pub fn line_at(&self, at: usize) -> Range<usize> {
        line_at(&self.rope, at)
    }

    pub fn undo(&mut self) -> bool {
        let Some(step) = self.history.undo((self.caret, self.anchor)) else { return false };
        for c in step.changes.iter().rev() {
            self.raw(c.at..c.at + c.inserted.len(), &c.removed, false);
        }
        self.restore(step.before);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(step) = self.history.redo() else { return false };
        for c in &step.changes {
            self.raw(c.at..c.at + c.removed.len(), &c.inserted, false);
        }
        self.restore(step.after);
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
            Command::Copy => return self.selected().map(Clip::Copy),
            Command::Cut => return self.cut().map(Clip::Copy),
            Command::Paste => return Some(Clip::Paste),
        }
        None
    }

    /// The edits made since revision `rev`, oldest first; None when the
    /// log no longer reaches back that far (start over from the text).
    pub fn edits_since(&self, rev: u64) -> Option<Vec<Edit>> {
        if rev == self.revision {
            return Some(Vec::new());
        }
        let first = self.log.front()?.0;
        // The edit that made revision rev + 1 must still be there.
        if first > rev + 1 {
            return None;
        }
        Some(self.log.iter().filter(|(r, _)| *r > rev).map(|(_, e)| *e).collect())
    }

    /// What an edit replaces: the selection, else the empty span at the caret.
    fn span(&self) -> Range<usize> {
        self.selection().unwrap_or(self.caret..self.caret)
    }

    fn replace(&mut self, range: Range<usize>, s: &str, kind: Kind) {
        self.history.begin(kind, (self.caret, self.anchor));
        self.raw(range, s, true);
        // The inserted text can join the following text into one grapheme.
        // Keep the edit's exact byte range for undo, but type next after that letter.
        if !grapheme::is_boundary(&self.rope, self.caret) {
            self.caret = grapheme::next(&self.rope, self.caret);
            self.anchor = self.caret;
        }
        self.history.drop_empty();
        self.goal = None;
    }

    /// The edit itself: the text, the caret after it, the log, and (when
    /// `record`) the open step of undo.
    fn raw(&mut self, range: Range<usize>, s: &str, record: bool) {
        // Edits go where they are asked to, between letters or not: an
        // undo takes out a combining mark typed after its letter.
        let start = char_floor(&self.rope, range.start);
        let end = char_floor(&self.rope, range.end).max(start);
        // Nothing for nothing, or the same for the same: no edit, no step;
        // the caret goes after it as after any edit.
        if end - start == s.len() && self.rope.byte_slice(start..end) == s {
            (self.caret, self.anchor) = (end, end);
            return;
        }
        let (start_point, old_end_point) = (self.point(start), self.point(end));
        let removed = if record { self.rope.byte_slice(start..end).to_string() } else { String::new() };
        let c0 = self.rope.byte_to_char(start);
        self.rope.remove(c0..self.rope.byte_to_char(end));
        self.rope.insert(c0, s);
        let new_end = start + s.len();
        if record {
            self.history.record(Change { at: start, removed, inserted: s.to_string() });
        }
        self.caret = new_end;
        self.anchor = new_end;
        self.revision += 1;
        let edit = Edit { start, old_end: end, new_end, start_point, old_end_point, new_end_point: self.point(new_end) };
        self.log.push_back((self.revision, edit));
        while self.log.len() > LOG {
            self.log.pop_front();
        }
    }

    fn restore(&mut self, (caret, anchor): Sel) {
        self.caret = floor(&self.rope, caret);
        self.anchor = floor(&self.rope, anchor);
        self.goal = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_edit::Lines;

    fn lines(b: &Buffer) -> Lines {
        Lines::plain(&b.text())
    }

    #[test]
    fn typing_before_a_combining_mark_leaves_the_caret_after_the_joined_letter() {
        let mut b = Buffer::new("\u{306}");
        b.type_text("и");
        assert_eq!(b.caret(), "и\u{306}".len());
        b.type_text("x");
        assert_eq!(b.text(), "и\u{306}x");
        assert!(b.undo());
        assert_eq!(b.text(), "\u{306}");
        assert!(b.redo());
        assert_eq!(b.text(), "и\u{306}x");
    }

    #[test]
    fn edits_undo_and_redo_with_the_selection() {
        let mut b = Buffer::new("hello world");
        b.place(5, false);
        for c in [",", " ", "big"] {
            b.type_text(c);
        }
        assert_eq!(b.text(), "hello, big world");
        b.select(0..5);
        b.type_text("HI");
        assert_eq!(b.text(), "HI, big world");
        assert!(b.undo());
        assert_eq!((b.text(), b.selection()), ("hello, big world".into(), Some(0..5)), "the selection comes back");
        assert!(b.undo());
        assert_eq!((b.text(), b.caret()), ("hello world".into(), 5), "typing in a row was one step");
        assert!(!b.undo());
        assert!(b.redo() && b.redo());
        assert_eq!(b.text(), "HI, big world");
        assert!(!b.redo());
    }

    #[test]
    fn edits_that_change_nothing_are_no_step_and_keep_redo() {
        let mut b = Buffer::new("ab\n\ncd");
        let clean = b.state();
        b.paste("x");
        assert!(b.undo());
        b.paste("");
        b.select(0..2);
        b.type_text("ab");
        assert_eq!((b.caret(), b.selection()), (2, None), "the caret after it, as after any edit");
        b.edit_many(vec![(3..3, String::new()), (0..1, "a".into())], 0..0);
        assert_eq!(b.state(), clean, "nothing changed: no step, still clean");
        assert!(b.redo(), "redo is still there");
        assert_eq!(b.text(), "xab\n\ncd");
    }

    #[test]
    fn keys_do_what_they_do_in_a_field() {
        let mut b = Buffer::new("один два три");
        let mut f = nova_edit::Field::new("один два три");
        for (key, mods) in [
            (nova_edit::Key::End, nova_edit::Mods::default()),
            (nova_edit::Key::Backspace, nova_edit::Mods { alt: true, ..Default::default() }),
            (nova_edit::Key::Left, nova_edit::Mods { shift: true, alt: true, ..Default::default() }),
            (nova_edit::Key::Char('x'), nova_edit::Mods { cmd: true, ..Default::default() }),
            (nova_edit::Key::Char('z'), nova_edit::Mods { cmd: true, ..Default::default() }),
            (nova_edit::Key::Home, nova_edit::Mods { shift: true, ..Default::default() }),
        ] {
            let c = nova_edit::command(key, mods).unwrap();
            let lb = lines(&b);
            let (cb, cf) = (b.apply(&c, &lb), f.apply(&c, &Lines::plain(f.text())));
            assert_eq!(cb, cf, "{key:?}");
            assert_eq!((b.text(), b.caret(), b.selection()), (f.text().to_string(), f.caret(), f.selection()), "{key:?}");
        }
    }

    #[test]
    fn vertical_motion_keeps_its_column_across_an_empty_line() {
        let mut b = Buffer::new("abcd\n\n12345");
        let layout = lines(&b);
        b.place(4, false);
        b.go(Motion::Down, false, &layout);
        assert_eq!(b.point(b.caret()), (1, 0));
        b.go(Motion::Down, false, &layout);
        assert_eq!(b.point(b.caret()), (2, 4));
    }

    #[test]
    fn vertical_motion_after_a_paired_insertion_uses_the_new_column() {
        let mut b = Buffer::new("abcd\n\n12345");
        b.place(4, false);
        b.go(Motion::Down, false, &lines(&b));

        // Typing '(' on the empty line inserts both brackets with the caret between them.
        let at = b.caret();
        let inside = at + 1;
        b.edit_many(vec![(at..at, "()".into())], inside..inside);
        assert_eq!(b.point(b.caret()), (1, 1));
        b.go(Motion::Down, false, &lines(&b));
        assert_eq!(b.point(b.caret()), (2, 1));
    }

    #[test]
    fn backspace_and_delete_take_whole_letters_and_undo_puts_back_marks() {
        let t = "a👍🏽🇷🇺и\u{306}";
        let mut b = Buffer::new(t);
        b.place(t.len(), false);
        let l = lines(&b);
        b.delete(Motion::Left, &l);
        assert_eq!(b.text(), "a👍🏽🇷🇺", "й of two code points goes at once");
        b.delete(Motion::Left, &lines(&b));
        assert_eq!(b.text(), "a👍🏽", "a flag, not half of it");
        b.place(1, false);
        b.delete(Motion::Right, &lines(&b));
        assert_eq!(b.text(), "a", "the thumb with its tone");
        b.place(3, false);
        assert_eq!(b.caret(), 1, "no place inside what is left");
        // A breve typed after и makes one letter; undo takes only the breve.
        let mut b = Buffer::new("и");
        b.place(2, false);
        b.seal();
        b.type_text("\u{306}");
        assert_eq!((b.text().as_str(), b.caret()), ("и\u{306}", 4));
        b.undo();
        assert_eq!(b.text(), "и");
    }

    #[test]
    fn saved_states_come_back_with_undo() {
        let mut b = Buffer::new("a");
        b.place(1, false);
        b.type_text("b");
        b.seal();
        let saved = b.state();
        b.type_text("c");
        assert_ne!(b.state(), saved, "typing after a save is a new step");
        b.undo();
        assert_eq!((b.text(), b.state()), ("ab".into(), saved));
    }

    #[test]
    fn every_edit_is_logged_in_bytes_and_points() {
        let mut b = Buffer::new("ab\ncd\n");
        let rev = b.revision();
        b.edit(1..4, "XY\nZ");
        let e = b.edits_since(rev).unwrap();
        assert_eq!(e, [Edit { start: 1, old_end: 4, new_end: 5, start_point: (0, 1), old_end_point: (1, 1), new_end_point: (1, 1) }]);
        assert_eq!(b.text(), "aXY\nZd\n");
        b.undo();
        assert_eq!(b.edits_since(rev).unwrap().len(), 2, "undo is an edit too");
        assert_eq!(b.text(), "ab\ncd\n");
        for _ in 0..LOG + 5 {
            b.type_text("x");
        }
        assert!(b.edits_since(rev).is_none(), "too far back: start over");
        assert_eq!(b.edits_since(b.revision()), Some(vec![]));
    }

    #[test]
    fn a_reset_starts_whatever_keeps_up_over() {
        let mut b = Buffer::new("one");
        let rev = b.revision();
        b.reset(Rope::from_str("two"));
        assert!(b.revision() > rev && b.edits_since(rev).is_none(), "not an edit to catch up with");
        assert_eq!((b.text().as_str(), b.caret(), b.undo()), ("two", 0, false));
    }

    #[test]
    fn lines_and_many_changes_at_once() {
        let mut b = Buffer::new("one\ntwo\n");
        assert_eq!((b.lines(), b.line(1), b.line(2)), (3, Cow::Borrowed("two"), Cow::Borrowed("")));
        assert_eq!((b.line_of(5), b.point(5), b.line_range(0)), (1, (1, 1), 0..3));
        b.edit_many(vec![(0..3, "1".into()), (4..7, "2".into())], 0..3);
        assert_eq!((b.text(), b.selection()), ("1\n2\n".into(), Some(0..3)));
        b.undo();
        assert_eq!(b.text(), "one\ntwo\n", "one step");
        let big: String = "x".repeat(1 << 20);
        let mut b = Buffer::new(&big);
        for i in 0..100 {
            b.place(i * 7, false);
            b.type_text("y");
        }
        let mut n = 0;
        while b.undo() {
            n += 1;
        }
        assert_eq!(n, 100, "a big text keeps every step");
    }
}
