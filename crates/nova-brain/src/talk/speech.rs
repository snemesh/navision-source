// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A speech of the conversation asked of the voice and not over yet: its
//! text, when it began to be heard and how long it was paused since — so
//! how much of it has been heard ([`Speech::played`]).

use std::time::{Duration, Instant};

/// A speech asked for and not over yet.
#[derive(Debug, Clone)]
pub(super) struct Speech {
    pub(super) ticket: u64,
    /// All the text given to it so far.
    pub(super) text: String,
    /// It is being heard, since then.
    pub(super) started: Option<Instant>,
    /// Asked for while the user talked: not given to the voice yet.
    pub(super) withheld: bool,
    /// More text is to come.
    pub(super) open: bool,
    /// Paused since then (the user's voice over it), and how long it was
    /// paused before: not heard meanwhile (`talk/hold.rs`).
    pub(super) paused_at: Option<Instant>,
    pub(super) paused_for: Duration,
    /// It says the agent's answer (not a quick phrase or NovaOS's own
    /// words): what of it was not heard the agent is told ([`super::unheard`]).
    pub(super) answer: bool,
    /// Characters of its text heard when it paused, as the voice said, and
    /// whether that is exact ([`super::Spoke::Heard`]); `None` once it goes
    /// on, and while the voice has not said.
    pub(super) heard: Option<(usize, bool)>,
}

impl Speech {
    pub(super) fn new(ticket: u64, text: String, withheld: bool, open: bool) -> Self {
        Speech { ticket, text, started: None, withheld, open, paused_at: None, paused_for: Duration::ZERO, answer: false, heard: None }
    }

    /// How long it has been heard by `now`: since it started, less its pauses.
    pub(super) fn played(&self, now: Instant) -> Option<Duration> {
        let paused = self.paused_for + self.paused_at.map_or(Duration::ZERO, |at| now.saturating_duration_since(at));
        self.started.map(|at| now.saturating_duration_since(at).saturating_sub(paused))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heard_is_the_time_since_it_started_less_its_pauses() {
        let t = Instant::now();
        let mut s = Speech::new(1, "Раз.".into(), false, false);
        assert_eq!(s.played(t), None, "not started");
        s.started = Some(t);
        s.paused_for = Duration::from_secs(1);
        s.paused_at = Some(t + Duration::from_secs(3));
        assert_eq!(s.played(t + Duration::from_secs(5)), Some(Duration::from_secs(2)));
    }
}
