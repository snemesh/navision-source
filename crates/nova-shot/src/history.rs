// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Undo and redo: what the marks and the crop were before each change.

use crate::{geom::RectF, mark::Mark};

#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub marks: Vec<Mark>,
    pub crop: Option<RectF>,
}

/// Steps kept: a long session must not keep every drag forever.
const DEPTH: usize = 200;

#[derive(Debug, Default)]
pub struct History {
    undo: Vec<State>,
    redo: Vec<State>,
    /// The run the last record began (see [`History::record_run`]).
    run: Option<u64>,
    /// What the last record ended: the redo, and the oldest step when the
    /// history was full. Back with [`History::drop_last`], as the change
    /// changed nothing (a click that only selects must not cost the
    /// oldest step).
    ended: Option<(Vec<State>, Option<State>)>,
}

impl History {
    /// Remember `before`, the state a change is about to leave; a new
    /// change ends what could be redone.
    pub fn record(&mut self, before: State) {
        self.run = None;
        self.undo.push(before);
        let oldest = (self.undo.len() > DEPTH).then(|| self.undo.remove(0));
        self.ended = Some((std::mem::take(&mut self.redo), oldest));
    }

    /// Like [`History::record`], but changes of one `run` in a row (the
    /// nudges of one mark) are one step: only the first is remembered.
    pub fn record_run(&mut self, before: State, run: u64) {
        if self.run == Some(run) && !self.undo.is_empty() {
            self.ended = None;
            self.redo.clear();
            return;
        }
        self.record(before);
        self.run = Some(run);
    }

    /// Forget the last record: the change it was for changed nothing, so
    /// what could be redone before it can be again.
    pub fn drop_last(&mut self) {
        self.run = None;
        self.undo.pop();
        if let Some((redo, oldest)) = self.ended.take() {
            self.redo = redo;
            if let Some(oldest) = oldest {
                self.undo.insert(0, oldest);
            }
        }
    }

    /// The state before the last change; `now` can be redone.
    pub fn undo(&mut self, now: State) -> Option<State> {
        self.run = None;
        self.ended = None;
        let before = self.undo.pop()?;
        self.redo.push(now);
        Some(before)
    }

    pub fn redo(&mut self, now: State) -> Option<State> {
        self.run = None;
        self.ended = None;
        let after = self.redo.pop()?;
        self.undo.push(now);
        Some(after)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(n: usize) -> State {
        State { marks: Vec::new(), crop: Some(RectF::new(0.0, 0.0, n as f32, 1.0)) }
    }

    #[test]
    fn undo_and_redo_walk_back_and_forth() {
        let mut h = History::default();
        h.record(state(0));
        h.record(state(1));
        assert_eq!(h.undo(state(2)), Some(state(1)));
        assert_eq!(h.undo(state(1)), Some(state(0)));
        assert_eq!(h.undo(state(0)), None);
        assert_eq!(h.redo(state(0)), Some(state(1)));
        h.record(state(5));
        assert!(!h.can_redo(), "a new change ends the redo");
    }

    /// A full history: a record taken back gives the oldest step back too,
    /// and what could be redone.
    #[test]
    fn a_dropped_record_keeps_the_oldest_step_of_a_full_history() {
        let mut h = History::default();
        for n in 0..DEPTH {
            h.record(state(n));
        }
        let click = |h: &mut History| {
            for _ in 0..5 {
                h.record(state(99));
                h.drop_last();
            }
        };
        click(&mut h);
        h.undo(state(DEPTH));
        click(&mut h);
        assert!(h.can_redo(), "nothing changed, the redo stays");
        let mut oldest = None;
        while let Some(s) = h.undo(state(0)) {
            oldest = Some(s);
        }
        assert_eq!(oldest, Some(state(0)), "the oldest of the {DEPTH} steps kept");
    }

    #[test]
    fn a_run_is_one_step_until_something_else() {
        let mut h = History::default();
        h.record_run(state(0), 7);
        h.record_run(state(1), 7);
        h.record_run(state(2), 7);
        h.record_run(state(3), 8);
        assert_eq!(h.undo(state(4)), Some(state(3)));
        assert_eq!(h.undo(state(3)), Some(state(0)), "the first of the run");
        h.redo(state(0));
        h.record_run(state(9), 7);
        assert_eq!(h.undo(state(10)), Some(state(9)), "after an undo a run starts anew");
    }

    /// A record dropped as its change changed nothing gives back the redo it ended.
    #[test]
    fn a_dropped_record_keeps_the_redo() {
        let mut h = History::default();
        h.record(state(0));
        h.undo(state(1));
        h.record(state(0));
        assert!(!h.can_redo());
        h.drop_last();
        assert!(h.can_redo(), "nothing changed: the redo is back");
        assert_eq!(h.redo(state(0)), Some(state(1)));
        assert!(!h.can_redo());
    }
}
