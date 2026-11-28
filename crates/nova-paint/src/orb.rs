// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Native port of VOX OrbHTML.swift (2d9c751). Animation channels use seconds,
//! independently of microphone event frequency and compositor refresh rate.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum OrbPhase {
    #[default]
    Hidden,
    Connecting,
    Recording,
    Processing,
    Success,
    Error,
    Notice,
}
impl OrbPhase {
    pub fn animated(self) -> bool {
        matches!(self, Self::Connecting | Self::Recording | Self::Processing)
    }
}
#[derive(Debug, Default, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct OrbView {
    pub phase: OrbPhase,
    pub level: f32,
    pub time: f32,
    pub opacity: f32,
    pub motion: bool,
    pub channels: OrbChannels,
}

#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct OrbChannels {
    pub energy: f32,
    pub speed: f32,
    pub glow: f32,
    pub off_mul: f32,
    pub sat: f32,
    pub level: f32,
    pub flow: f32,
    pub hue_shift: f32,
    pub kick: f32,
    pub time: f32,
}
impl Default for OrbChannels {
    fn default() -> Self {
        Self {
            energy: 0.5,
            speed: 0.35,
            glow: 0.45,
            off_mul: 1.0,
            sat: 56.0,
            level: 0.2,
            flow: 0.2,
            hue_shift: 0.0,
            kick: 0.0,
            time: 0.0,
        }
    }
}
impl OrbChannels {
    pub fn reduced(phase: OrbPhase) -> Self {
        let mut s = Self::default();
        let (s_energy, _, glow, off_mul, sat) = Self::target(phase);
        s.energy = s_energy;
        s.speed = 0.0;
        s.glow = glow;
        s.off_mul = off_mul;
        s.sat = sat;
        s.level = 0.28;
        s.flow = 0.28;
        s.time = 0.35;
        s
    }
    fn target(phase: OrbPhase) -> (f32, f32, f32, f32, f32) {
        match phase {
            OrbPhase::Recording => (1.3, 1.1, 1.15, 1.0, 90.0),
            OrbPhase::Processing => (0.95, 1.5, 0.9, 0.5, 94.0),
            _ => (0.5, 0.35, 0.45, 1.0, 56.0),
        }
    }
    pub fn advance(&mut self, phase: OrbPhase, raw: f32, previous: &mut f32, dt: f32) {
        let dt = dt.clamp(0.0, 0.05);
        if dt == 0.0 {
            return;
        }
        let speaking = phase == OrbPhase::Recording;
        let busy = phase == OrbPhase::Processing;
        let level = if speaking {
            raw
        } else if busy {
            0.5 + 0.2 * (self.time * 1.6).sin() + 0.08 * (self.time * 4.3).sin()
        } else {
            0.2 + 0.08 * (self.time * 0.8).sin()
        };
        let pitch =
            (0.5 + (self.time * 1.3).sin() * (self.time * 0.37 + 1.0).sin() * 0.28).clamp(0.0, 1.0);
        if speaking
            && ((level - *previous) / dt.max(0.001) > 1.6 || level - self.level > 0.16)
            && self.kick < 0.35
        {
            self.kick = 1.0;
        }
        *previous = level;
        self.kick = (self.kick - dt * 2.2).max(0.0);
        let smooth = |a: f32, b: f32, rate: f32| a + (b - a) * (1.0 - (-dt * rate).exp());
        self.level = smooth(
            self.level,
            level,
            if level > self.level { 8.0 } else { 4.0 },
        );
        self.flow = smooth(self.flow, self.level, 4.0);
        let (energy, speed, glow, off_mul, sat) = Self::target(phase);
        self.energy = smooth(self.energy, energy, 3.0);
        self.speed = smooth(self.speed, speed, 2.5);
        self.glow = smooth(self.glow, glow, 3.0);
        self.off_mul = smooth(self.off_mul, off_mul, 2.0);
        self.sat = smooth(self.sat, sat, 2.5);
        self.time += dt * self.speed * if speaking { 0.3 + self.flow * 5.5 } else { 1.0 };
        self.hue_shift = if busy {
            (self.hue_shift + dt * 100.0).rem_euclid(360.0)
        } else {
            smooth(
                self.hue_shift,
                if speaking { (pitch - 0.5) * 90.0 } else { 0.0 },
                2.5,
            )
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn speech_envelope_matches_original_javascript() {
        // Evaluated advanceChannels from VOX 2d9c751 in Duktape: 120 frames,
        // silence -> loud syllable -> quiet speech -> silence, each 0.5 seconds.
        let mut s = OrbChannels::default();
        let mut previous = 0.0;
        for i in 0..120 {
            let level = match i {
                0..30 => 0.0,
                30..60 => 0.8,
                60..90 => 0.15,
                _ => 0.0,
            };
            s.advance(OrbPhase::Recording, level, &mut previous, 1.0 / 60.0);
        }
        for (actual, expected) in [
            (s.energy, 1.298017),
            (s.speed, 1.0949465),
            (s.glow, 1.1482649),
            (s.sat, 89.77091),
            (s.level, 0.03194617),
            (s.flow, 0.11321105),
            (s.hue_shift, -10.874876),
            (s.time, 4.053964),
        ] {
            assert!((actual - expected).abs() < 0.0001, "{actual} != {expected}");
        }
        assert_eq!(s.kick, 0.0);
    }
    #[test]
    fn speech_onset_flashes_and_silence_settles() {
        let mut s = OrbChannels::default();
        let mut previous = 0.0;
        s.advance(OrbPhase::Recording, 1.0, &mut previous, 1.0 / 60.0);
        assert!(s.kick > 0.9);
        let before = s.time;
        for _ in 0..240 {
            s.advance(OrbPhase::Recording, 0.0, &mut previous, 1.0 / 60.0);
        }
        assert!(s.level < 0.00001 && s.flow < 0.0001);
        assert_eq!(s.kick, 0.0);
        assert!(s.time > before);
    }
}
