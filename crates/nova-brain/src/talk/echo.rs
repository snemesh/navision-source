// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! When the microphone may hear the assistant, and what of it: the
//! speakers play or have just stopped ([`super::ECHO_TAIL`]), and the
//! speeches whose words may come back in a phrase.

use super::{Talk, ECHO_TAIL};
use std::time::Instant;

impl Talk {
    /// What the microphone may hear of the assistant in a phrase begun at
    /// `since`: everything queued (the speech playing among it) and the
    /// speeches heard until [`ECHO_TAIL`] before it. An answer heard a minute
    /// ago cannot come back: with the last six all in, a question about
    /// them was half their words and thrown away as echo (#1108).
    pub(super) fn echo_reference(&self, since: Instant) -> Vec<String> {
        let recent = self.said.iter().filter(|(_, at)| since.saturating_duration_since(*at) < ECHO_TAIL).map(|(text, _)| text.clone());
        recent.chain(self.speeches.iter().map(|s| s.text.clone())).collect()
    }

    /// The speakers play, or stopped so lately their echo may still come.
    /// A speech paused for the user's voice is silent: its echo ends
    /// [`ECHO_TAIL`] after the pause, and what the user says after that
    /// is theirs, even in the answer's words (a question about it).
    pub(super) fn echo_time(&self, now: Instant) -> bool {
        let playing = self.speeches.iter().any(|s| !s.withheld && !self.paused.contains(&s.ticket));
        playing || self.spoke_at.is_some_and(|at| now.saturating_duration_since(at) < ECHO_TAIL)
    }
}
