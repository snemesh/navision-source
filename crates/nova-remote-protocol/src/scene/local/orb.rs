// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dictation orb, drawn by the client: the server says its phase, what
//! it says, whether it is Settings' preview, the microphone's level as the
//! orb shows it (at most 30 times a second) and when the phase was shown
//! and the level came; the client moves it on its own clock with the
//! shell's orb (`nova_shell_live::orb::Orb`) and lays it out with the
//! shell's code (`nova_shell_ui::build`). The envelope, its time and how
//! see-through it is are the client's own.

use nova_anim::RectF;
use nova_paint::OrbPhase;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OrbModel {
    /// The part of the screen the shell is laid out in (logical points of the screen).
    pub zone: RectF,
    /// The caption names the Mac's keys.
    pub mac_keys: bool,
    pub phase: OrbPhase,
    /// An error's or a notice's words.
    pub caption: String,
    /// Settings' preview: it keeps its level and does not hide.
    pub preview: bool,
    /// The microphone's level as the orb shows it, after the gain.
    pub level: f32,
    /// When the phase was shown.
    pub shown: OrbMoment,
    /// When `level` came; none before any in this phase.
    pub heard: Option<OrbMoment>,
}

/// A moment of the server: a number it gives it, and how long before the
/// model was gathered it was. The same moment told again is no news: its
/// equality leaves `ago_ms` out.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct OrbMoment {
    pub started: u64,
    #[serde(default)]
    pub ago_ms: u64,
}

impl PartialEq for OrbMoment {
    fn eq(&self, other: &Self) -> bool {
        self.started == other.started
    }
}

impl OrbMoment {
    /// How long before the model was gathered.
    pub fn ago(&self) -> Duration {
        Duration::from_millis(self.ago_ms)
    }
}
