// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Orb lifetime follows the actual dictation lifecycle, independently of
//! settings. Its phases and its step are the shell's
//! (`nova_shell_live::orb::Orb`), so that a Remote Navision client moves it
//! as this does; VoiceHud only tells it what the dictation does, on the
//! compositor's clock.
use nova_render::{OrbPhase, OrbView};
use nova_shell_live::orb::Orb;
use std::time::Instant;
#[cfg(test)]
use std::time::Duration;

/// How this shows on a Remote Navision client ([`crate::backend::remote::registry`]):
/// the client moves the orb itself (`Draws::orb`, `backend/remote/local/orb.rs`).
pub(crate) const ON_CLIENT: crate::backend::remote::registry::OnClient = crate::backend::remote::registry::OnClient::Shared { flag: "orb" };

#[derive(Default)]
pub struct VoiceHud {
    orb: Orb,
}

impl VoiceHud {
    pub fn phase(&self) -> OrbPhase { self.orb.phase() }

    pub fn caption(&self) -> &str { self.orb.caption() }

    /// The shell's orb, as it moves.
    pub fn orb(&self) -> &Orb { &self.orb }

    pub fn show(&mut self, phase: OrbPhase, caption: &str) { self.orb.show(phase, caption, Instant::now()); }

    pub fn audio_level(&mut self, raw: f32, now: Instant) { self.orb.level(raw, now); }

    pub fn tick(&mut self, now: Instant, motion: bool) -> bool { self.orb.tick(now, motion) }

    /// What it looks like now, `time` the compositor's age.
    pub fn view(&self, time: f32, motion: bool) -> OrbView { OrbView { time, ..self.orb.view(Instant::now(), motion) } }

    pub fn preview(&mut self, phase: OrbPhase) { self.orb.preview(phase, Instant::now()); }
}

#[cfg(test)]
mod tests {
    use super::*;

    // T54: the orb's phases and its step are the shell's
    // (`nova_shell_live::orb`), so that a Remote Navision client moves it
    // as this does; VoiceHud only tells it what the dictation does. The
    // tests of how it fades, hears and moves went there with it
    // (gain_follows_time_not_update_rate, lost_audio_settles…,
    // state_transition_keeps_integrated_motion,
    // every_display_refresh_advances_the_orb); here what VoiceHud shows
    // through its own API.

    #[test]
    fn busy_states_stay_visible_and_outcomes_hide() {
        let mut hud = VoiceHud::default();
        assert_eq!(hud.phase(), OrbPhase::Hidden);
        for phase in [
            OrbPhase::Connecting,
            OrbPhase::Recording,
            OrbPhase::Processing,
        ] {
            hud.show(phase, "");
            hud.tick(Instant::now() + Duration::from_secs(600), true);
            assert_eq!(hud.phase(), phase);
        }
        for phase in [OrbPhase::Success, OrbPhase::Error, OrbPhase::Notice] {
            hud.show(phase, "message");
            assert!(hud.tick(Instant::now() + Duration::from_secs(20), true));
            assert_eq!(hud.phase(), OrbPhase::Hidden);
        }
    }
    #[test]
    fn microphone_levels_only_drive_recording() {
        let mut hud = VoiceHud::default();
        hud.show(OrbPhase::Recording, "");
        hud.audio_level(0.2, Instant::now());
        assert!(hud.view(0.0, true).level > 0.0);
        hud.show(OrbPhase::Processing, "");
        hud.audio_level(1.0, Instant::now());
        assert_eq!(hud.view(0.0, true).level, 0.0);
    }
    #[test]
    fn reduced_motion_stops_busy_animation() {
        let mut hud = VoiceHud::default();
        hud.show(OrbPhase::Processing, "");
        assert!(!hud.tick(Instant::now() + Duration::from_secs(1), false));
        assert_eq!(hud.phase(), OrbPhase::Processing);
    }

    #[test]
    fn t54_the_voice_ticker_is_the_clients() {
        use crate::backend::remote::registry::OnClient;
        assert_eq!(ON_CLIENT, OnClient::Shared { flag: "orb" }, "the Mac moves the orb itself, as Draws.orb asks");
    }

    #[test]
    fn t54_phases_and_step_are_the_shells() {
        let file = include_str!("orb.rs");
        let code = &file[..file.find("#[cfg(test)]").expect("the tests of dictation/orb.rs")];
        assert!(code.contains("nova_shell_live::orb"), "VoiceHud moves the shell's orb (nova_shell_live::orb)");
        // What makes the orb move and hide, which the client is to do alike.
        for own in [".advance(", "OrbChannels::reduced", "0.985", "from_millis(800)", "from_millis(200)", "0.045"] {
            assert!(!code.contains(own), "dictation/orb.rs still has the orb's step ({own}): it is nova_shell_live::orb's");
        }
    }
}
