// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the microphone's own audio says, before any engine hears it: how
//! loud it is (the orb's level), which of its levels are worth telling
//! ([`LevelGate`]) and when a pause after speech closes a phrase
//! ([`PauseDetector`]).

use std::time::Duration;
use tokio::time::Instant;

/// Asks for one finalize per pause: a loud chunk arms it, silence lasting
/// `after` since the last loud chunk fires it once.
pub struct PauseDetector {
    after: Option<Duration>,
    quiet_peak: u16,
    last_loud: Option<Instant>,
}

impl PauseDetector {
    pub fn new(after: Option<Duration>, quiet_peak: u16) -> Self {
        Self { after, quiet_peak, last_loud: None }
    }

    /// True when a finalize request should be sent now.
    pub fn on_chunk(&mut self, pcm: &[u8], now: Instant) -> bool {
        let Some(after) = self.after else { return false };
        let loud = pcm.as_chunks::<2>().0.iter().any(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs() > self.quiet_peak);
        if loud {
            self.last_loud = Some(now);
            return false;
        }
        match self.last_loud {
            Some(at) if now.duration_since(at) >= after => {
                self.last_loud = None;
                true
            }
            _ => false,
        }
    }
}

/// The orb's level of a dictation at most this often: the orb moves with
/// the voice while the user holds the key.
const DICTATION_EVERY: Duration = Duration::from_millis(16);
/// A conversation's level at most this often: its indicator shows the
/// loudest of each tenth of a second, and nothing reads it faster.
const TALK_EVERY: Duration = Duration::from_millis(100);
/// A conversation's level this close to the one last told is not told
/// again: a conversation runs for hours, and a quiet room (or a steady
/// hum) wakes nobody — not this service's writer, not the compositor's
/// loop, not the window (#1398).
const TALK_STEP: f32 = 0.05;

/// Which of the microphone's levels are told: the loudest of each window,
/// and only when it moved by a step from the one last told. Each event is
/// a wake-up of the compositor's main loop, so they are thinned here, where
/// they are made, not by who receives them.
pub(crate) struct LevelGate {
    every: Duration,
    step: f32,
    /// When the window being gathered began, and the loudest in it.
    window: Option<(Instant, f32)>,
    told: f32,
}

impl LevelGate {
    /// A dictation's: every level of each 16 ms, as the orb draws them (and
    /// as the compositor takes them for the session being alive).
    pub(crate) fn dictation() -> Self {
        Self { every: DICTATION_EVERY, step: 0.0, window: None, told: 0.0 }
    }

    /// A conversation's: at most ten a second, none while the level stays.
    pub(crate) fn talk() -> Self {
        Self { every: TALK_EVERY, step: TALK_STEP, window: None, told: 0.0 }
    }

    /// A chunk this loud was read at `now`: the level to tell, if any.
    pub(crate) fn feed(&mut self, level: f32, now: Instant) -> Option<f32> {
        let level = level.clamp(0.0, 1.0);
        let Some((began, peak)) = self.window.as_mut() else {
            // The first chunk is told at once: the indicator starts with the session.
            self.window = Some((now, 0.0));
            self.told = level;
            return Some(level);
        };
        *peak = peak.max(level);
        if now.duration_since(*began) < self.every {
            return None;
        }
        let level = std::mem::take(peak);
        *began = now;
        if self.step > 0.0 && (level - self.told).abs() < self.step {
            return None;
        }
        self.told = level;
        Some(level)
    }
}

// RMS energy from the same s16le microphone frames sent to recognition.
pub(crate) fn pcm_level(pcm: &[u8]) -> f32 {
    let mut sum = 0.0;
    let mut count = 0;
    for sample in pcm.as_chunks::<2>().0.iter().step_by(4) {
        let value = i16::from_le_bytes([sample[0], sample[1]]) as f32 / 32768.0;
        sum += value * value;
        count += 1;
    }
    if count == 0 {
        0.0
    } else {
        ((sum / count as f32).sqrt() * 22.0).powf(0.85).min(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// s16le chunk whose every sample equals `sample`.
    fn pcm(sample: i16, samples: usize) -> Vec<u8> {
        sample.to_le_bytes().repeat(samples)
    }

    const PAUSE: Duration = Duration::from_millis(50);

    #[test]
    fn silence_never_finalizes() {
        let mut detector = PauseDetector::new(Some(PAUSE), 600);
        let t0 = Instant::now();
        // Zeros and chunks whose peak equals the threshold are both silence.
        for step in 0..200u64 {
            let now = t0 + Duration::from_millis(step * 100);
            assert!(!detector.on_chunk(&pcm(0, 1600), now));
            assert!(!detector.on_chunk(&pcm(600, 1600), now));
            assert!(!detector.on_chunk(&pcm(-600, 1600), now));
        }
        assert!(!detector.on_chunk(&[], t0 + Duration::from_secs(3600)));
    }

    #[test]
    fn fires_once_after_loud_then_quiet() {
        let mut detector = PauseDetector::new(Some(PAUSE), 600);
        let t0 = Instant::now();
        // The loud chunk itself never finalizes.
        assert!(!detector.on_chunk(&pcm(601, 1600), t0));
        assert!(!detector.on_chunk(&pcm(0, 1600), t0 + Duration::from_millis(10)));
        assert!(!detector.on_chunk(&pcm(0, 1600), t0 + PAUSE - Duration::from_millis(1)));
        // Silence of exactly `pause_after` since the last loud chunk fires.
        assert!(detector.on_chunk(&pcm(0, 1600), t0 + PAUSE));
        // Only once: continuing silence does not finalize again.
        assert!(!detector.on_chunk(&pcm(0, 1600), t0 + PAUSE + Duration::from_millis(10)));
        assert!(!detector.on_chunk(&pcm(0, 1600), t0 + Duration::from_secs(3600)));
    }

    #[test]
    fn a_loud_chunk_rearms() {
        let mut detector = PauseDetector::new(Some(PAUSE), 600);
        let t0 = Instant::now();
        assert!(!detector.on_chunk(&pcm(5000, 1600), t0));
        assert!(detector.on_chunk(&pcm(0, 1600), t0 + PAUSE));
        // New speech after the finalize arms the detector again.
        let t1 = t0 + Duration::from_secs(1);
        assert!(!detector.on_chunk(&pcm(-5000, 1600), t1));
        assert!(!detector.on_chunk(&pcm(0, 1600), t1 + PAUSE - Duration::from_millis(1)));
        assert!(detector.on_chunk(&pcm(0, 1600), t1 + PAUSE));
        assert!(!detector.on_chunk(&pcm(0, 1600), t1 + PAUSE * 3));
        // A loud chunk before the pause elapses restarts the countdown.
        let t2 = t0 + Duration::from_secs(2);
        assert!(!detector.on_chunk(&pcm(5000, 1600), t2));
        assert!(!detector.on_chunk(&pcm(0, 1600), t2 + Duration::from_millis(40)));
        assert!(!detector.on_chunk(&pcm(5000, 1600), t2 + Duration::from_millis(45)));
        assert!(!detector.on_chunk(&pcm(0, 1600), t2 + Duration::from_millis(60)));
        assert!(detector.on_chunk(&pcm(0, 1600), t2 + Duration::from_millis(95)));
    }

    #[test]
    fn disabled_without_a_pause() {
        let mut detector = PauseDetector::new(None, 600);
        let t0 = Instant::now();
        assert!(!detector.on_chunk(&pcm(5000, 1600), t0));
        for secs in [1u64, 5, 60, 3600] {
            assert!(!detector.on_chunk(&pcm(0, 1600), t0 + Duration::from_secs(secs)));
        }
    }

    #[test]
    fn the_peak_is_absolute_and_strict() {
        let t0 = Instant::now();
        // One loud sample among zeros makes the whole chunk loud; the sign does not matter.
        let mut one_loud = pcm(0, 1600);
        one_loud[800..802].copy_from_slice(&(-601i16).to_le_bytes());
        let mut detector = PauseDetector::new(Some(PAUSE), 600);
        assert!(!detector.on_chunk(&one_loud, t0));
        assert!(detector.on_chunk(&pcm(0, 1600), t0 + PAUSE));
        // i16::MIN has no positive counterpart; it must count as loud, not panic.
        let mut detector = PauseDetector::new(Some(PAUSE), 600);
        assert!(!detector.on_chunk(&pcm(i16::MIN, 4), t0));
        assert!(detector.on_chunk(&pcm(0, 1600), t0 + PAUSE));
        // The threshold comes from the options, not a constant.
        let mut detector = PauseDetector::new(Some(PAUSE), 64);
        assert!(!detector.on_chunk(&pcm(65, 1600), t0));
        assert!(detector.on_chunk(&pcm(64, 1600), t0 + PAUSE));
    }

    /// Levels read every 20 ms, as the microphone gives them: what is told.
    fn told(gate: &mut LevelGate, t0: Instant, from: u64, levels: impl IntoIterator<Item = f32>) -> Vec<f32> {
        levels.into_iter().enumerate().filter_map(|(i, level)| gate.feed(level, t0 + Duration::from_millis((from + i as u64) * 20))).collect()
    }

    #[test]
    fn a_conversation_in_a_quiet_room_tells_no_level() {
        let (mut gate, t0) = (LevelGate::talk(), Instant::now());
        // The first level starts the indicator; an hour of the room's noise says nothing after it.
        let noise = (0..180_000u32).map(|i| 0.02 + 0.01 * (i % 3) as f32);
        assert_eq!(told(&mut gate, t0, 0, noise), [0.02]);
        // A steady loud hum is no news either, once told.
        assert_eq!(told(&mut gate, t0, 180_000, std::iter::repeat_n(0.6, 500)), [0.6]);
    }

    #[test]
    fn a_changing_level_is_told_ten_times_a_second_at_most() {
        let (mut gate, t0) = (LevelGate::talk(), Instant::now());
        // Ten seconds of a voice: every chunk differs from the last by more than a step.
        let voice = (0..500u32).map(|i| if i % 2 == 0 { 0.2 } else { 0.9 });
        let out = told(&mut gate, t0, 0, voice);
        assert!(out.len() <= 101, "{} levels in ten seconds", out.len());
        // The loudest of each window, not whichever chunk closed it: after the first, nothing new.
        assert_eq!(out, [0.2, 0.9]);
        // A voice that rises and falls is followed, and the fall to quiet is told once.
        let moving = (0..500u32).map(|i| 0.5 + 0.4 * (i as f32 * 0.05).sin());
        let out = told(&mut gate, t0, 500, moving);
        assert!(out.len() > 20 && out.len() <= 100, "{} levels in ten seconds", out.len());
        let quiet = told(&mut gate, t0, 1000, std::iter::repeat_n(0.01, 100));
        assert!(quiet.len() <= 2 && quiet.last() == Some(&0.01), "{quiet:?}");
    }

    #[test]
    fn a_dictation_keeps_every_level_of_its_orb() {
        let (mut gate, t0) = (LevelGate::dictation(), Instant::now());
        // The same level again and again still comes: the orb and the session's liveness take each.
        assert_eq!(told(&mut gate, t0, 0, std::iter::repeat_n(0.3, 50)).len(), 50);
    }

    #[test]
    fn the_meter_uses_actual_pcm_energy() {
        assert_eq!(pcm_level(&[0; 3200]), 0.0);
        assert_eq!(pcm_level(&[]), 0.0);
        assert_eq!(pcm_level(&[255, 127, 0, 128]), 1.0);
        let quiet = pcm_level(&[0, 4, 0, 252]);
        assert!((quiet - (0.03125_f32 * 22.0).powf(0.85)).abs() < 0.0001);
    }
}
