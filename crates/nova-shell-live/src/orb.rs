// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dictation orb: its phases and its step, on the caller's clock. The
//! compositor moves it as the dictation goes (`nova-comp/src/dictation/orb.rs`),
//! and Remote Navision's client moves the very same orb with what the server
//! tells of it (`nova-remote-client/src/local/orb.rs`): each call is told its
//! moment, nothing here reads the wall clock.

use nova_paint::{OrbChannels, OrbPhase, OrbView};
use std::time::{Duration, Instant};

/// How long a success shows.
const SUCCESS: Duration = Duration::from_millis(800);
/// Nothing heard for this long while recording: silence.
const SILENCE: Duration = Duration::from_millis(200);
/// How often a level is told to a client at most (30 a second).
const TOLD_EVERY: Duration = Duration::from_nanos(1_000_000_000 / 30);

/// The orb as it follows a dictation.
#[derive(Debug, Clone)]
pub struct Orb {
    phase: OrbPhase,
    caption: String,
    /// The microphone's level as it shows, after the gain.
    level: f32,
    /// The gain's peak.
    peak: f32,
    channels: OrbChannels,
    previous_level: f32,
    /// Settings' preview: it keeps its level and does not hide.
    preview: bool,
    /// When the phase was shown.
    shown: Option<Instant>,
    /// When the last level came (or the phase was shown).
    last_level: Option<Instant>,
    last_frame: Option<Instant>,
    expires: Option<Instant>,
    /// The level told to a client and when it came: at most once a 1/30 s.
    told: Option<(f32, Instant)>,
}

impl Default for Orb {
    fn default() -> Self {
        Self {
            phase: OrbPhase::Hidden,
            caption: String::new(),
            level: 0.0,
            peak: 0.35,
            channels: OrbChannels::default(),
            previous_level: 0.0,
            preview: false,
            shown: None,
            last_level: None,
            last_frame: None,
            expires: None,
            told: None,
        }
    }
}

impl Orb {
    /// The phase it shows.
    pub fn phase(&self) -> OrbPhase {
        self.phase
    }

    /// What it says under it (an error, a notice).
    pub fn caption(&self) -> &str {
        &self.caption
    }

    /// Settings' preview shows.
    pub fn is_preview(&self) -> bool {
        self.preview
    }

    /// When the phase it shows was shown; none before any.
    pub fn shown(&self) -> Option<Instant> {
        self.shown
    }

    /// The level to tell a client, as it shows, and when it came: none
    /// before one came in this phase. It changes at most 30 times a second.
    pub fn told(&self) -> Option<(f32, Instant)> {
        self.told
    }

    /// Show `phase` with `caption` from `now`.
    pub fn show(&mut self, phase: OrbPhase, caption: &str, now: Instant) {
        if self.phase == OrbPhase::Hidden {
            self.channels = OrbChannels::default();
            self.previous_level = 0.0;
            self.peak = 0.35;
            self.last_frame = Some(now);
        }
        self.phase = phase;
        self.preview = false;
        self.caption = caption.into();
        self.level = 0.0;
        self.shown = Some(now);
        self.last_level = Some(now);
        self.told = None;
        self.expires = match phase {
            OrbPhase::Success => Some(now + SUCCESS),
            OrbPhase::Error | OrbPhase::Notice => Some(now + Duration::from_secs_f32((4.0 + caption.chars().count() as f32 * 0.045).min(12.0))),
            _ => None,
        };
    }

    /// The microphone's level `raw` (0..1) heard at `now`.
    pub fn level(&mut self, raw: f32, now: Instant) {
        if self.phase != OrbPhase::Recording {
            return;
        }
        let raw = if raw.is_finite() { raw.clamp(0.0, 1.0) } else { 0.0 };
        // VOX lowers the gain peak by 0.985 per level update. Here it is per
        // 1/30 s of the audio's time, so the orb's sensitivity does not
        // depend on how often the microphone hands over audio.
        let steps = now.saturating_duration_since(self.last_level.unwrap_or(now)).as_secs_f32() * 30.0;
        self.peak = (self.peak * 0.985_f32.powf(steps)).max(raw).max(0.22);
        self.heard((raw / self.peak).min(1.0), now);
        if self.told.is_none_or(|(_, at)| now.saturating_duration_since(at) >= TOLD_EVERY) {
            self.told = Some((self.level, now));
        }
    }

    /// A level heard at `now` as the orb shows it, the gain already taken
    /// (what a server tells its client, [`Orb::told`]).
    pub fn heard(&mut self, level: f32, now: Instant) {
        if self.phase != OrbPhase::Recording {
            return;
        }
        self.level = level;
        self.last_level = Some(now);
    }

    /// Settings' preview of `phase` from `now`: it keeps its level and
    /// stays until it is put away.
    pub fn preview(&mut self, phase: OrbPhase, now: Instant) {
        let caption = match phase {
            OrbPhase::Error => "Микрофон недоступен — проверьте подключение",
            OrbPhase::Notice => "Текст в буфере обмена",
            _ => "",
        };
        self.show(phase, caption, now);
        self.expires = None;
        self.level = 0.65;
        self.preview = true;
    }

    /// Move to `now`; whether it still moves.
    pub fn tick(&mut self, now: Instant, motion: bool) -> bool {
        if self.expires.is_some_and(|end| now >= end) {
            self.phase = OrbPhase::Hidden;
            self.expires = None;
            return true;
        }
        if self.phase == OrbPhase::Hidden {
            return false;
        }
        // Sampled at the caller's frame time: a throttle of its own would
        // beat against 60/120/144 Hz vblank and repeat visible poses.
        let dt = nova_anim::clock::between(self.last_frame.unwrap_or(now), now);
        self.last_frame = Some(now);
        if !self.preview && self.last_level.is_some_and(|at| now.saturating_duration_since(at) > SILENCE) {
            self.level = 0.0;
        }
        if motion {
            self.channels.advance(self.phase, self.level, &mut self.previous_level, dt);
        } else {
            self.channels = OrbChannels::reduced(self.phase);
            self.previous_level = 0.28;
        }
        (motion && self.phase.animated()) || self.expires.is_some()
    }

    /// What it looks like at `now` (its `time` left at 0: the caller's).
    pub fn view(&self, now: Instant, motion: bool) -> OrbView {
        let opacity = self.expires.map_or(1.0, |end| (nova_anim::clock::between(now, end) / 0.3).min(1.0));
        OrbView {
            phase: self.phase,
            level: self.level,
            time: 0.0,
            opacity,
            motion,
            channels: if motion { self.channels } else { OrbChannels::reduced(self.phase) },
        }
    }
}

#[cfg(test)]
mod tests {
    // T54: the orb's phases and its step are the shell's, so that the
    // compositor and Remote Navision's client move it alike: each call is
    // told its moment (`now`), and nothing here reads the wall clock. The
    // tests start an hour ahead of it: an orb that looks at
    // `Instant::now()` hides, fades or settles at the wrong time.
    //
    // The API they take: `Orb::default()` (hidden), `phase()`, `caption()`,
    // `show(phase, caption, now)`, `level(raw, now)`, `preview(phase, now)`,
    // `tick(now, motion) -> bool` (still moves), `view(now, motion) -> OrbView`.
    // These were VoiceHud's tests (`nova-comp/src/dictation/orb.rs`), read
    // through what the orb shows instead of its fields.

    use super::*;
    use nova_paint::OrbChannels;
    use std::time::Duration;

    /// A moment an hour ahead of the wall clock.
    fn start() -> Instant {
        Instant::now() + Duration::from_secs(3_600)
    }

    fn ms(t: Instant, ms: u64) -> Instant {
        t + Duration::from_millis(ms)
    }

    #[test]
    fn orb_busy_phases_stay_and_outcomes_hide_on_the_callers_clock() {
        let t0 = start();
        let mut orb = Orb::default();
        assert_eq!(orb.phase(), OrbPhase::Hidden);
        for phase in [OrbPhase::Connecting, OrbPhase::Recording, OrbPhase::Processing] {
            orb.show(phase, "", t0);
            assert_eq!(orb.phase(), phase, "shown");
            orb.tick(t0 + Duration::from_secs(600), true);
            assert_eq!(orb.phase(), phase, "{phase:?} stays while the dictation goes on");
        }
        // Success: 800 ms. An error or a notice: 4 s and 45 ms a letter, at most 12 s.
        let cases = [(OrbPhase::Success, "", 800), (OrbPhase::Error, "message", 4_315), (OrbPhase::Notice, "message", 4_315), (OrbPhase::Notice, &"x".repeat(400), 12_000)];
        for (phase, caption, stay) in cases {
            let mut orb = Orb::default();
            orb.show(phase, caption, t0);
            assert_eq!((orb.phase(), orb.caption()), (phase, caption), "shown");
            assert!(orb.tick(ms(t0, stay - 5), true), "{phase:?} still fading {} ms in", stay - 5);
            assert_eq!(orb.phase(), phase, "{phase:?} still there {} ms in", stay - 5);
            assert!(orb.tick(ms(t0, stay + 1), true), "the frame it hides on is drawn");
            assert_eq!(orb.phase(), OrbPhase::Hidden, "{phase:?} hidden {stay} ms after it showed");
            assert!(!orb.tick(ms(t0, stay + 16), true), "and then nothing moves");
        }
    }

    #[test]
    fn orb_fades_out_over_its_last_300_ms() {
        let t0 = start();
        let mut orb = Orb::default();
        orb.show(OrbPhase::Success, "", t0);
        let opacity = |orb: &Orb, t: u64| orb.view(ms(t0, t), true).opacity;
        assert_eq!(orb.view(t0, true).phase, OrbPhase::Success, "the view shows the phase");
        assert!((opacity(&orb, 0) - 1.0).abs() < 1e-4, "whole at first: {}", opacity(&orb, 0));
        assert!((opacity(&orb, 500) - 1.0).abs() < 1e-4, "whole 300 ms before its end: {}", opacity(&orb, 500));
        assert!((opacity(&orb, 650) - 0.5).abs() < 1e-3, "half 150 ms before its end: {}", opacity(&orb, 650));
        let mut busy = Orb::default();
        busy.show(OrbPhase::Recording, "", t0);
        assert!((busy.view(ms(t0, 60_000), true).opacity - 1.0).abs() < 1e-4, "a busy orb does not fade");
    }

    #[test]
    fn orb_microphone_levels_drive_only_recording() {
        let t0 = start();
        let mut orb = Orb::default();
        orb.show(OrbPhase::Recording, "", t0);
        orb.level(0.2, ms(t0, 10));
        assert!(orb.view(ms(t0, 10), true).level > 0.0, "a level while recording");
        orb.show(OrbPhase::Processing, "", ms(t0, 20));
        orb.level(1.0, ms(t0, 30));
        assert_eq!(orb.view(ms(t0, 30), true).level, 0.0, "none while recognising");
    }

    #[test]
    fn orb_gain_follows_time_not_update_rate() {
        // One loud word, then a second of quiet speech at 10 and at 50
        // levels a second: the gain forgets the word equally fast, 0.985 a
        // 1/30 s (about 0.63 after a second), so the quiet speech shows as
        // 0.25 / 0.63.
        let t0 = start();
        let levels: Vec<f32> = [10u32, 50]
            .into_iter()
            .map(|rate| {
                let mut orb = Orb::default();
                orb.show(OrbPhase::Recording, "", t0);
                orb.level(1.0, t0);
                for i in 1..=rate {
                    orb.level(0.25, t0 + Duration::from_secs_f64(f64::from(i) / f64::from(rate)));
                }
                orb.view(ms(t0, 1_000), true).level
            })
            .collect();
        let expected = 0.25 / 0.985_f32.powi(30);
        assert!((levels[0] - expected).abs() < 0.002, "{levels:?}, expected {expected}");
        assert!((levels[0] - levels[1]).abs() < 0.001, "{levels:?}");
    }

    #[test]
    fn orb_lost_audio_settles_after_200_ms_but_preview_keeps_its_signal() {
        let t0 = start();
        let mut live = Orb::default();
        live.show(OrbPhase::Recording, "", t0);
        live.level(0.8, t0);
        live.tick(ms(t0, 150), true);
        assert!(live.view(ms(t0, 150), true).level > 0.0, "still heard 150 ms after the last level");
        live.tick(ms(t0, 250), true);
        assert_eq!(live.view(ms(t0, 250), true).level, 0.0, "nothing heard for 250 ms: silence");
        let mut preview = Orb::default();
        preview.preview(OrbPhase::Recording, t0);
        assert_eq!(preview.phase(), OrbPhase::Recording, "the preview shows");
        preview.tick(ms(t0, 2_000), true);
        assert_eq!(preview.view(ms(t0, 2_000), true).level, 0.65, "the preview keeps its level");
        assert_eq!(preview.phase(), OrbPhase::Recording, "and does not hide");
        let mut error = Orb::default();
        error.preview(OrbPhase::Error, t0);
        assert_eq!(error.caption(), "Микрофон недоступен — проверьте подключение");
        error.tick(ms(t0, 20_000), true);
        assert_eq!(error.phase(), OrbPhase::Error, "a preview stays until it is put away");
    }

    #[test]
    fn orb_phase_change_keeps_its_motion_and_hidden_starts_afresh() {
        let t0 = start();
        let mut orb = Orb::default();
        orb.show(OrbPhase::Recording, "", t0);
        orb.level(0.8, t0);
        assert!(orb.tick(ms(t0, 20), true), "recording moves");
        let before = orb.view(ms(t0, 20), true).channels;
        assert_ne!(before, OrbChannels::default(), "the envelope moved in 20 ms");
        orb.show(OrbPhase::Processing, "", ms(t0, 20));
        assert_eq!(orb.view(ms(t0, 20), true).channels, before, "from one phase to the next the envelope goes on");
        orb.show(OrbPhase::Success, "", ms(t0, 40));
        orb.tick(ms(t0, 900), true);
        assert_eq!(orb.phase(), OrbPhase::Hidden);
        orb.show(OrbPhase::Connecting, "", ms(t0, 1_000));
        assert_eq!(orb.view(ms(t0, 1_000), true).channels, OrbChannels::default(), "shown again from hidden: afresh");
    }

    #[test]
    fn orb_every_display_refresh_advances_it() {
        for hz in [60u32, 120, 144] {
            let t0 = start();
            let mut orb = Orb::default();
            orb.preview(OrbPhase::Recording, t0);
            let mut previous = 0.0;
            for frame in 1..=hz {
                let at = t0 + Duration::from_secs_f64(f64::from(frame) / f64::from(hz));
                assert!(orb.tick(at, true), "moves at {hz} Hz, frame {frame}");
                let time = orb.view(at, true).channels.time;
                assert!(time > previous, "pose repeated at {hz} Hz frame {frame}");
                previous = time;
            }
        }
    }

    #[test]
    fn orb_with_less_motion_rests_in_its_phases_pose() {
        let t0 = start();
        let mut orb = Orb::default();
        orb.show(OrbPhase::Processing, "", t0);
        assert_eq!(orb.phase(), OrbPhase::Processing, "shown");
        assert!(!orb.tick(ms(t0, 1_000), false), "nothing moves with «Меньше движения»");
        assert_eq!(orb.phase(), OrbPhase::Processing);
        assert_eq!(orb.view(ms(t0, 1_000), false).channels, OrbChannels::reduced(OrbPhase::Processing), "its phase's pose");
    }

    #[test]
    fn orb_the_same_calls_at_the_same_moments_the_same_orb() {
        // What lets a client move it as the server does: two orbs told the
        // same at the same moments show the same, whenever they are made.
        let t0 = start();
        let mut a = Orb::default();
        let mut b = Orb::default();
        for orb in [&mut a, &mut b] {
            orb.show(OrbPhase::Recording, "", t0);
        }
        for frame in 1..=60u64 {
            let at = ms(t0, frame * 16);
            for orb in [&mut a, &mut b] {
                if frame % 3 == 0 {
                    orb.level((frame as f32 * 0.37).sin().abs(), at);
                }
                orb.tick(at, true);
            }
            assert_eq!(a.view(at, true), b.view(at, true), "frame {frame}");
        }
        assert_ne!(a.view(ms(t0, 960), true).channels, OrbChannels::default(), "and it did move");
    }
}
