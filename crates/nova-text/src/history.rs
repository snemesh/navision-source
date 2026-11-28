// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Undo and redo by edits, not by copies of the text: a step keeps what
//! its changes took out and put in, and the selection before and after,
//! so a step of a 16 MB file costs what was typed. Letters typed (or
//! deleted) in a row are one step until the caret moves; the past is
//! bounded by steps and by the bytes the steps keep.
//!
//! Every state the text can be in has a number ([`History::state`]): a
//! save remembers it, and undoing back to it makes the text clean again.

use std::collections::VecDeque;

/// Steps kept…
const STEPS: usize = 2000;
/// …and bytes of text in them, whichever is reached first.
const BYTES: usize = 64 << 20;

/// One change: at byte `at`, `removed` was replaced by `inserted`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Change {
    pub at: usize,
    pub removed: String,
    pub inserted: String,
}

impl Change {
    fn bytes(&self) -> usize {
        self.removed.len() + self.inserted.len()
    }
}

/// Where the caret and the anchor were.
pub(crate) type Sel = (usize, usize);

#[derive(Debug, Clone)]
pub(crate) struct Step {
    pub changes: Vec<Change>,
    pub before: Sel,
    /// Set when it is undone, for its redo.
    pub after: Sel,
    /// The state the text is in once this step is done.
    id: u64,
}

/// What an edit is, for grouping: letters typed in a row are one step,
/// so are letters deleted in a row; anything else is a step of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Typing,
    Deleting,
    Other,
}

#[derive(Debug, Default)]
pub(crate) struct History {
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    open: Option<Kind>,
    bytes: usize,
    next: u64,
    /// The state before the oldest step kept.
    base: u64,
}

impl History {
    /// An edit of `kind` starts with the selection at `sel`: a new step,
    /// unless it goes on with the open one. Redo stays until the edit
    /// records a change: an edit that changes nothing loses no redo.
    pub fn begin(&mut self, kind: Kind, sel: Sel) {
        if kind != Kind::Other && self.open == Some(kind) && !self.undo.is_empty() {
            return;
        }
        self.open = Some(kind);
        self.next += 1;
        self.undo.push_back(Step { changes: Vec::new(), before: sel, after: sel, id: self.next });
    }

    /// A change of the step begun.
    pub fn record(&mut self, change: Change) {
        self.drop_redo();
        self.bytes += change.bytes();
        if let Some(step) = self.undo.back_mut() {
            // Letters typed one after another make one change.
            if let Some(last) = step.changes.last_mut() {
                if last.removed.is_empty() && change.removed.is_empty() && last.at + last.inserted.len() == change.at {
                    last.inserted.push_str(&change.inserted);
                    return self.trim();
                }
            }
            step.changes.push(change);
        }
        self.trim();
    }

    /// The caret moved or the text was saved: the next edit is a new step.
    pub fn close(&mut self) {
        self.open = None;
    }

    /// The last step, to be undone; `now` is where redo will put the selection.
    pub fn undo(&mut self, now: Sel) -> Option<Step> {
        let mut step = self.undo.pop_back()?;
        self.bytes -= step.changes.iter().map(Change::bytes).sum::<usize>();
        step.after = now;
        self.open = None;
        self.redo.push(step.clone());
        Some(step)
    }

    /// The last step undone, to be done again.
    pub fn redo(&mut self) -> Option<Step> {
        let step = self.redo.pop()?;
        self.bytes += step.changes.iter().map(Change::bytes).sum::<usize>();
        self.open = None;
        self.undo.push_back(step.clone());
        self.trim();
        Some(step)
    }

    /// The number of the state the text is in.
    pub fn state(&self) -> u64 {
        self.undo.back().map_or(self.base, |s| s.id)
    }

    /// A step begun that changed nothing goes (a deletion at the start).
    pub fn drop_empty(&mut self) {
        if self.undo.back().is_some_and(|s| s.changes.is_empty()) {
            self.undo.pop_back();
            self.open = None;
        }
    }

    fn drop_redo(&mut self) {
        self.redo.clear();
    }

    fn trim(&mut self) {
        while self.undo.len() > STEPS || (self.bytes > BYTES && self.undo.len() > 1) {
            if let Some(old) = self.undo.pop_front() {
                self.bytes -= old.changes.iter().map(Change::bytes).sum::<usize>();
                self.base = old.id;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(at: usize, removed: &str, inserted: &str) -> Change {
        Change { at, removed: removed.into(), inserted: inserted.into() }
    }

    #[test]
    fn typing_in_a_row_is_one_step_with_one_change() {
        let mut h = History::default();
        let s0 = h.state();
        for (i, c) in ["a", "b", "c"].iter().enumerate() {
            h.begin(Kind::Typing, (i, i));
            h.record(change(i, "", c));
        }
        let step = h.undo((3, 3)).unwrap();
        assert_eq!(step.changes, [change(0, "", "abc")]);
        assert_eq!((step.before, step.after), ((0, 0), (3, 3)));
        assert_eq!(h.state(), s0, "back where it started");
        assert!(h.undo((0, 0)).is_none());
        assert_eq!(h.redo().unwrap().changes.len(), 1);
    }

    #[test]
    fn states_tell_saved_from_changed() {
        let mut h = History::default();
        h.begin(Kind::Other, (0, 0));
        h.record(change(0, "", "x"));
        let saved = h.state();
        h.close();
        h.begin(Kind::Typing, (1, 1));
        h.record(change(1, "", "y"));
        assert_ne!(h.state(), saved);
        h.undo((2, 2));
        assert_eq!(h.state(), saved);
        h.redo();
        assert_ne!(h.state(), saved);
        h.undo((2, 2));
        h.begin(Kind::Other, (1, 1));
        h.record(change(1, "", "z"));
        assert_ne!(h.state(), saved, "a new edit after an undo is a new state");
        assert!(h.redo().is_none(), "and the redo is gone");
    }

    #[test]
    fn an_edit_that_changes_nothing_keeps_redo() {
        let mut h = History::default();
        h.begin(Kind::Other, (0, 0));
        h.record(change(0, "", "x"));
        h.undo((1, 1));
        h.begin(Kind::Other, (0, 0));
        h.drop_empty();
        assert!(h.redo().is_some(), "an empty step took no redo");
    }

    #[test]
    fn the_past_is_bounded_and_a_big_file_keeps_many_steps() {
        let mut h = History::default();
        for i in 0..STEPS + 10 {
            h.begin(Kind::Other, (i, i));
            h.record(change(i, "", "x"));
        }
        assert_eq!(h.undo.len(), STEPS);
        let mut n = 0;
        while h.undo((0, 0)).is_some() {
            n += 1;
        }
        assert_eq!(n, STEPS, "small edits keep the whole depth, whatever the file's size");
    }
}
