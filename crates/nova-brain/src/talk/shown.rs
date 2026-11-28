// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the window shows of the talk: its phase, whether the microphone
//! listens (the pulse) and whether it hears the speakers uncancelled.

use super::{EchoStatus, ListenState, Phase, Talk};

impl Talk {
    /// Whether the microphone hears the speakers with no canceller.
    pub fn echo_uncancelled(&self) -> bool {
        self.on && self.echo == Some(EchoStatus::TextOnly)
    }

    /// The microphone listens now (for the pulse).
    pub fn listening(&self) -> bool {
        self.on && self.mic == ListenState::On
    }

    /// Words of the user's own are being heard now (not echo, not while
    /// the microphone is paused): the composer's capsule shows them.
    pub(crate) fn hears_user(&self) -> bool {
        self.on && self.user_talking && self.heard_words && !self.held
    }

    pub fn phase(&self, working: bool) -> Phase {
        match self.mic {
            _ if !self.on => Phase::Off,
            ListenState::Paused => Phase::Paused,
            // Paused, whatever its session does (it restarts dozing and back).
            _ if self.held => Phase::Held,
            ListenState::Off | ListenState::Starting => Phase::Starting,
            ListenState::On if self.speaking() => Phase::Speaking,
            ListenState::On if working || self.waiting => Phase::Thinking,
            ListenState::On => Phase::Listening,
        }
    }
}
