// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Messages into Codex's running turn: `turn/steer` with the turn's id
//! (`expectedTurnId`: Codex refuses it once that turn is over), as T3
//! Code's Codex adapter does (MIT, github.com/pingdotgg/t3code,
//! `CodexAdapterV2.ts`). A steer Codex refuses (the turn ended meanwhile,
//! a Codex without the method) is not lost: it goes as the next turn —
//! at once if no turn runs, else when the running one completes, all such
//! messages in one turn. A service's note ([`crate::Protocol::note`]) is
//! of its turn alone: refused, it is dropped.

use std::collections::{HashMap, HashSet};

/// A message and the paths of its pictures.
pub(super) type Said = (String, Vec<String>);

#[derive(Default)]
pub(super) struct Steers {
    /// Asked and not answered yet, by request id.
    asked: HashMap<u64, Said>,
    /// Refused while a turn ran: they go when it completes.
    after: Vec<Said>,
    /// Notes asked and not answered yet, by request id.
    notes: HashSet<u64>,
}

/// What became of an answer to a request.
pub(super) enum Answered {
    /// Not a steer's.
    Other,
    /// Codex took it.
    Taken,
    /// Codex refused it: send it as a turn of its own, now.
    Again(Said),
}

impl Steers {
    pub(super) fn asked(&mut self, id: u64, said: Said) {
        self.asked.insert(id, said);
    }

    pub(super) fn noted(&mut self, id: u64) {
        self.notes.insert(id);
    }

    /// The answer to request `id`; `refused`: an error. A refusal while
    /// a turn runs waits for its end.
    pub(super) fn answered(&mut self, id: u64, refused: bool, turn_runs: bool) -> Answered {
        if self.notes.remove(&id) {
            if refused {
                tracing::info!(id, "codex: a note came after its turn; dropped");
            }
            return Answered::Taken;
        }
        let Some(said) = self.asked.remove(&id) else { return Answered::Other };
        if !refused {
            return Answered::Taken;
        }
        tracing::info!(id, turn_runs, "codex: a steer was refused; it goes as a turn of its own");
        if turn_runs {
            self.after.push(said);
            return Answered::Taken;
        }
        Answered::Again(said)
    }

    /// The refused steers, as one message, once no turn runs.
    pub(super) fn take_after(&mut self) -> Option<Said> {
        if self.after.is_empty() {
            return None;
        }
        let all = std::mem::take(&mut self.after);
        let text = all.iter().map(|(t, _)| t.as_str()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
        Some((text, all.into_iter().flat_map(|(_, p)| p).collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_steer_waits_for_the_turn_or_goes_at_once() {
        let mut s = Steers::default();
        s.asked(4, ("раз".into(), vec![]));
        s.asked(5, ("два".into(), vec!["/p.png".into()]));
        s.asked(6, ("три".into(), vec![]));
        assert!(matches!(s.answered(3, true, true), Answered::Other));
        assert!(matches!(s.answered(4, false, true), Answered::Taken));
        assert!(matches!(s.answered(5, true, true), Answered::Taken), "waits for the turn");
        assert!(matches!(s.answered(6, true, false), Answered::Again((t, _)) if t == "три"), "no turn: at once");
        assert_eq!(s.take_after(), Some(("два".into(), vec!["/p.png".into()])));
        assert_eq!(s.take_after(), None);
    }

    #[test]
    fn a_refused_note_is_dropped_never_a_turn_of_its_own() {
        let mut s = Steers::default();
        s.noted(7);
        s.noted(8);
        assert!(matches!(s.answered(7, true, false), Answered::Taken), "no turn: dropped, not sent again");
        assert!(matches!(s.answered(8, true, true), Answered::Taken));
        assert_eq!(s.take_after(), None, "nothing waits for the turn's end");
        assert!(matches!(s.answered(7, false, true), Answered::Other), "answered once");
    }
}
