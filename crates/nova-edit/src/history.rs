// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Undo and redo for a field: whole states, typing (or deleting) letter by
//! letter grouped into one step until the caret moves, and a bounded past.

use std::collections::VecDeque;

/// Steps of the past a field keeps…
const STEPS: usize = 200;
/// …and bytes of text in them, whichever is reached first.
const BYTES: usize = 4 << 20;

/// A field as it was.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct State {
    pub text: String,
    pub caret: usize,
    pub anchor: usize,
}

/// What an edit does, for grouping: letters typed in a row are one step,
/// so are letters deleted in a row; anything else is a step of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Typing,
    Deleting,
    Other,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct History {
    undo: VecDeque<State>,
    redo: Vec<State>,
    /// The step edits of this kind still go into.
    open: Option<Kind>,
    bytes: usize,
}

impl History {
    /// An edit of `kind` is about to change the field from `now`.
    pub fn before(&mut self, kind: Kind, now: &State) {
        self.redo.clear();
        if kind != Kind::Other && self.open == Some(kind) {
            return;
        }
        self.open = Some(kind);
        self.push(now.clone());
    }

    /// The caret moved or the selection changed: the next edit is a new step.
    pub fn close(&mut self) {
        self.open = None;
    }

    /// The state before the last step; `now` becomes redoable.
    pub fn undo(&mut self, now: State) -> Option<State> {
        let prev = self.undo.pop_back()?;
        self.bytes -= prev.text.len();
        self.redo.push(now);
        self.open = None;
        Some(prev)
    }

    /// The state the last undo left; `now` becomes undoable again.
    pub fn redo(&mut self, now: State) -> Option<State> {
        let next = self.redo.pop()?;
        self.push(now);
        self.open = None;
        Some(next)
    }

    fn push(&mut self, state: State) {
        self.bytes += state.text.len();
        self.undo.push_back(state);
        while self.undo.len() > STEPS || (self.bytes > BYTES && self.undo.len() > 1) {
            if let Some(old) = self.undo.pop_front() {
                self.bytes -= old.text.len();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(text: &str) -> State {
        State { text: text.into(), caret: text.len(), anchor: text.len() }
    }

    #[test]
    fn typing_in_a_row_is_one_step() {
        let mut h = History::default();
        h.before(Kind::Typing, &state(""));
        h.before(Kind::Typing, &state("a"));
        h.before(Kind::Typing, &state("ab"));
        h.before(Kind::Deleting, &state("abc"));
        assert_eq!(h.undo(state("ab")), Some(state("abc")), "the deletion");
        assert_eq!(h.undo(state("abc")), Some(state("")), "all the typing at once");
        assert_eq!(h.undo(state("")), None);
        assert_eq!(h.redo(state("")), Some(state("abc")));
        assert_eq!(h.redo(state("abc")), Some(state("ab")));
        assert_eq!(h.redo(state("ab")), None);
    }

    #[test]
    fn a_moved_caret_or_another_edit_starts_a_step() {
        let mut h = History::default();
        h.before(Kind::Typing, &state(""));
        h.close();
        h.before(Kind::Typing, &state("a"));
        h.before(Kind::Other, &state("ab"));
        h.before(Kind::Other, &state("ab!"));
        assert_eq!(h.undo(state("ab!!")), Some(state("ab!")));
        assert_eq!(h.undo(state("ab!")), Some(state("ab")));
        assert_eq!(h.undo(state("ab")), Some(state("a")));
        // A new edit forgets what could be redone.
        h.before(Kind::Typing, &state("a"));
        assert_eq!(h.redo(state("ax")), None);
    }

    #[test]
    fn the_past_is_bounded() {
        let mut h = History::default();
        for i in 0..STEPS + 50 {
            h.before(Kind::Other, &state(&i.to_string()));
        }
        let mut n = 0;
        let mut last = None;
        while let Some(s) = h.undo(state("now")) {
            n += 1;
            last = Some(s);
        }
        assert_eq!(n, STEPS);
        assert_eq!(last, Some(state("50")), "the oldest go first");
        let big = "x".repeat(BYTES / 2 + 1);
        for _ in 0..3 {
            h.before(Kind::Other, &state(&big));
        }
        assert!(h.bytes <= BYTES && h.undo.len() == 1);
    }
}
