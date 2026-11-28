// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Appearance of newly arriving answer text; shared by settings and the window.

use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextEffect {
    Off,
    Fade,
    #[default]
    // Serde fallback (https://serde.rs/variant-attrs.html): a newer effect
    // must not discard the other appearance preferences in an older reader.
    #[serde(other)]
    Fog,
}

impl TextEffect {
    pub const ALL: [Self; 3] = [Self::Off, Self::Fade, Self::Fog];
    pub const LABELS: [&'static str; 3] = ["Без эффекта", "Плавно", "Из тумана"];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&e| e == self).unwrap_or(2)
    }

    pub fn at(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or_default()
    }

    pub fn label(self) -> &'static str {
        Self::LABELS[self.index()]
    }
}

// A visible UI adjustment range: 100 ms remains perceptible, 1500 ms lets
// text settle without a prolonged reveal. These bounds only clamp the chosen
// animation duration; they never cancel work, streaming or a busy process.
pub const DURATION_MIN_MS: u32 = 100;
pub const DURATION_MAX_MS: u32 = 1500;
pub const DURATION_DEFAULT_MS: u32 = 650;
pub const DURATION_STEPS_MS: [u32; 5] = [100, 350, 650, 1000, 1500];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextAppearance {
    pub effect: TextEffect,
    pub duration_ms: u32,
}

impl Default for TextAppearance {
    fn default() -> Self {
        Self { effect: TextEffect::Fog, duration_ms: DURATION_DEFAULT_MS }
    }
}

impl TextAppearance {
    pub fn sane(self) -> Self {
        Self { duration_ms: self.duration_ms.clamp(DURATION_MIN_MS, DURATION_MAX_MS), ..self }
    }

    pub fn duration(self) -> Duration {
        Duration::from_millis(self.sane().duration_ms.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effects_and_duration_are_a_stable_contract() {
        for (i, effect) in TextEffect::ALL.into_iter().enumerate() {
            assert_eq!(TextEffect::at(i), effect);
            assert_eq!(effect.index(), i);
            assert_eq!(effect.label(), TextEffect::LABELS[i]);
            let wire = serde_json::to_string(&effect).unwrap();
            assert_eq!(serde_json::from_str::<TextEffect>(&wire).unwrap(), effect);
        }
        assert_eq!(TextEffect::at(99), TextEffect::Fog);
        for (input, expected) in [(0, 100), (650, 650), (u32::MAX, 1500)] {
            let appearance = TextAppearance { duration_ms: input, ..Default::default() };
            assert_eq!(appearance.sane().duration_ms, expected);
            assert_eq!(appearance.duration().as_millis(), u128::from(expected));
        }
    }
}
