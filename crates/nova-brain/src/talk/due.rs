// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The talk's deadlines in one list: when the window is to wake
//! ([`Talk::due`]) and what is done once it has ([`Talk::timers`]) are read
//! from the same rows, so no deadline can be told without being served.
//!
//! #1586: the note of what was not heard after Esc («стоп») told the window
//! its deadline, but the call the woken window makes served only the quick
//! phrase's pause and the microphone asked for again: past the deadline the
//! window was told a moment gone by and drew a frame on every vblank until
//! something else pumped it (rule 2 of CLAUDE.md, the class of #1383). A
//! new deadline is a new row here, with its `due` and its `fire`; each
//! `fire` at its own `due` must end it (no longer due, or due later) — the
//! test below holds every row to that.

use super::{Do, Talk};
use std::time::Instant;

/// A deadline of the talk: when it is due, and what is done when it is.
struct Timer {
    name: &'static str,
    due: fn(&Talk) -> Option<Instant>,
    fire: fn(&mut Talk, Instant) -> Vec<Do>,
}

/// Every deadline the window wakes for.
const TIMERS: [Timer; 3] = [
    // The answer held for the pause after a quick phrase (`quick.rs`).
    Timer { name: "quick", due: Talk::quick_due, fire: Talk::tick },
    // The lost microphone asked for again (`again.rs`).
    Timer { name: "again", due: Talk::again_due, fire: Talk::again_tick },
    // The note of what was not heard, when the voice does not say (`unheard.rs`).
    Timer { name: "owed", due: Talk::owed_due, fire: Talk::owed_tick },
];

impl Talk {
    /// The nearest deadline: the window wakes then, once.
    pub fn due(&self) -> Option<Instant> {
        TIMERS.iter().filter_map(|t| (t.due)(self)).min()
    }

    /// The window woke at `now`: every deadline that is due is served.
    pub fn timers(&mut self, now: Instant) -> Vec<Do> {
        let mut out = Vec::new();
        for t in &TIMERS {
            let done = (t.fire)(self, now);
            if !done.is_empty() {
                tracing::debug!(timer = t.name, effects = done.len(), "talk: a deadline served");
            }
            out.extend(done);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{entry, finished, talking, text};
    use super::super::{Heard, ListenState, Spoke};
    use super::*;
    use crate::Item;
    use std::time::Duration;

    /// A talk with the deadline of row `name` set.
    fn set(name: &str) -> Talk {
        let mut t = talking();
        let now = Instant::now();
        match name {
            "quick" => {
                let journal = vec![entry(1, Item::user("Что в почте?"))];
                t.observe(Some(7), &journal);
                t.quick(3, 0, "Так, сейчас гляну…");
                t.spoke(1, &Spoke::Started, now);
                t.observe(Some(7), &[journal[0].clone(), text(2, "Новых писем два, оба от GitHub про сборки. Ещё")]);
                t.spoke(1, &Spoke::Ended(super::super::SpeechEnd::Done), now);
            }
            "again" => {
                t.heard(&Heard::Listening { state: ListenState::Off, echo: None, reason: Some("нет звука".into()) }, false, now);
            }
            "owed" => {
                t.observe(Some(7), &[entry(1, Item::user("Что показало ревью?")), text(2, "Ревью нашло ошибки. Они влиты."), finished(3)]);
                t.spoke(1, &Spoke::Started, now);
                t.escape().expect("speaking");
            }
            other => panic!("no test talk sets the deadline {other}: add it here"),
        }
        t
    }

    #[test]
    fn every_deadline_told_is_served_and_none_gone_by_is_left() {
        for row in &TIMERS {
            let mut t = set(row.name);
            let due = (row.due)(&t).unwrap_or_else(|| panic!("{}: the test talk has its deadline", row.name));
            assert_eq!(t.due(), Some(due), "{}: the window is told it", row.name);
            assert!(t.timers(due - Duration::from_millis(1)).is_empty(), "{}: nothing before it", row.name);
            assert!(!t.timers(due).is_empty(), "{}: something is done at it", row.name);
            assert!(t.due().is_none_or(|next| next > due), "{}: no deadline gone by is left: {:?}", row.name, t.due());
        }
    }
}
