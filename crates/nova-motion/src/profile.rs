// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Person profiles: one set of parameters of the motion model per kind of user.

use serde::{Deserialize, Serialize};

/// How a person moves and types. Presets are `normal`, `fast`, `careful`,
/// `elderly` and `instant` (no human timing at all). Missing fields in JSON
/// take the `normal` values.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// Jump and press at once, without any human timing.
    pub instant: bool,
    /// Fitts' law intercept, seconds.
    pub fitts_a: f64,
    /// Fitts' law slope, seconds per bit.
    pub fitts_b: f64,
    /// Multiplier for every duration and pause (1 = normal pace).
    pub speed: f64,
    /// Relative spread of movement durations.
    pub variance: f64,
    /// Largest sideways offset of the path's control points, as a fraction of distance.
    pub curvature: f64,
    /// Hand tremor amplitude, pixels.
    pub tremor: f64,
    /// Chance to overshoot a target about 600 px away (more for longer moves).
    pub overshoot: f64,
    /// Overshoot length as a fraction of distance.
    pub overshoot_size: f64,
    /// Spread of the aim point around the target's centre, as a fraction of half its size.
    pub aim_spread: f64,
    /// Pause after arriving before pressing, ms.
    pub dwell_ms: (f64, f64),
    /// How long a mouse button stays down, ms.
    pub hold_ms: (f64, f64),
    /// Gap between release and the next press of a double click, ms.
    pub double_gap_ms: (f64, f64),
    /// Mean gap between releasing one key and pressing the next, ms.
    pub key_ms: f64,
    /// How long a key stays down, ms.
    pub key_hold_ms: (f64, f64),
    /// Extra pause after a space, ms.
    pub word_pause_ms: f64,
    /// Extra pause after punctuation, ms.
    pub punct_pause_ms: f64,
    /// Chance per character to hit a neighbouring key and fix it with Backspace.
    pub typo_rate: f64,
}

impl Default for Profile {
    fn default() -> Self {
        Self::normal()
    }
}

impl Profile {
    pub fn normal() -> Self {
        Self {
            instant: false,
            fitts_a: 0.08,
            fitts_b: 0.11,
            speed: 1.0,
            variance: 0.12,
            curvature: 0.12,
            tremor: 0.35,
            overshoot: 0.25,
            overshoot_size: 0.04,
            aim_spread: 0.3,
            dwell_ms: (40.0, 120.0),
            hold_ms: (60.0, 140.0),
            double_gap_ms: (100.0, 200.0),
            key_ms: 110.0,
            key_hold_ms: (45.0, 100.0),
            word_pause_ms: 90.0,
            punct_pause_ms: 220.0,
            typo_rate: 0.0,
        }
    }

    pub fn fast() -> Self {
        Self {
            speed: 0.65,
            variance: 0.1,
            curvature: 0.09,
            tremor: 0.25,
            overshoot: 0.35,
            overshoot_size: 0.05,
            aim_spread: 0.35,
            dwell_ms: (20.0, 60.0),
            hold_ms: (50.0, 100.0),
            double_gap_ms: (70.0, 140.0),
            key_ms: 60.0,
            key_hold_ms: (35.0, 80.0),
            word_pause_ms: 40.0,
            punct_pause_ms: 120.0,
            ..Self::normal()
        }
    }

    pub fn careful() -> Self {
        Self {
            speed: 1.35,
            variance: 0.1,
            curvature: 0.1,
            tremor: 0.3,
            overshoot: 0.1,
            overshoot_size: 0.025,
            aim_spread: 0.2,
            dwell_ms: (100.0, 250.0),
            hold_ms: (80.0, 160.0),
            double_gap_ms: (120.0, 220.0),
            key_ms: 180.0,
            key_hold_ms: (60.0, 120.0),
            word_pause_ms: 160.0,
            punct_pause_ms: 350.0,
            ..Self::normal()
        }
    }

    pub fn elderly() -> Self {
        Self {
            speed: 1.8,
            variance: 0.2,
            curvature: 0.16,
            tremor: 0.9,
            overshoot: 0.4,
            overshoot_size: 0.05,
            aim_spread: 0.4,
            dwell_ms: (150.0, 400.0),
            hold_ms: (100.0, 200.0),
            double_gap_ms: (160.0, 300.0),
            key_ms: 320.0,
            key_hold_ms: (80.0, 160.0),
            word_pause_ms: 300.0,
            punct_pause_ms: 600.0,
            ..Self::normal()
        }
    }

    /// No human timing: the pointer jumps and every action happens at once.
    pub fn instant() -> Self {
        Self {
            instant: true,
            ..Self::normal()
        }
    }

    /// A preset by name, or `None` for an unknown name.
    pub fn named(name: &str) -> Option<Self> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "normal" | "human" => Self::normal(),
            "fast" => Self::fast(),
            "careful" => Self::careful(),
            "elderly" => Self::elderly(),
            "instant" => Self::instant(),
            _ => return None,
        })
    }

    /// The same person, but making typos at this rate.
    pub fn with_typos(self, rate: f64) -> Self {
        Self {
            typo_rate: rate.clamp(0.0, 1.0),
            ..self
        }
    }
}

/// Pace an agent asks for in a tool call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pace {
    #[default]
    Human,
    Fast,
    Instant,
}

impl Pace {
    pub fn profile(self) -> Profile {
        match self {
            Pace::Human => Profile::normal(),
            Pace::Fast => Profile::fast(),
            Pace::Instant => Profile::instant(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_presets() {
        assert_eq!(Profile::named("Elderly"), Some(Profile::elderly()));
        assert!(Profile::named("instant").unwrap().instant);
        assert_eq!(Profile::named("robot"), None);
        assert!(Profile::elderly().speed > Profile::careful().speed);
        assert!(Profile::fast().speed < Profile::normal().speed);
    }

    #[test]
    fn serde_fills_missing_fields_and_reads_pace() {
        let p: Profile = serde_json::from_str(r#"{"typo_rate":0.05}"#).unwrap();
        assert_eq!(p, Profile::normal().with_typos(0.05));
        let pace: Pace = serde_json::from_str(r#""fast""#).unwrap();
        assert_eq!(pace.profile(), Profile::fast());
        assert!(Pace::Instant.profile().instant);
    }
}
