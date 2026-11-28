// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sound sets: what each [`Sound`] is made of in each [`Theme`]. Levels
//! are at full volume; the user's volume and the system's scale them down.

mod glass;
mod light;
mod soft;

use crate::synth::finish;
use crate::Sound;
use serde::{Deserialize, Serialize};

/// Settings → Звуки → «Набор звуков» (`settings.json` → `sounds.theme`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// «Мягкий»: ticks of noise a few milliseconds long, with no pitch to
    /// ring, each a little different; quiet puffs for what comes and goes.
    #[default]
    Soft,
    /// «Стекло»: glassy pitched ticks and chimes.
    Glass,
    /// «Лёгкий»: the light knock of the launch videos, made to its measure.
    Light,
}

impl Theme {
    pub const ALL: &'static [Theme] = &[Theme::Soft, Theme::Light, Theme::Glass];

    /// Its name, as Settings shows it.
    pub fn name(self) -> &'static str {
        match self {
            Theme::Soft => "Мягкий",
            Theme::Glass => "Стекло",
            Theme::Light => "Лёгкий",
        }
    }

    /// Its key in `settings.json`.
    pub fn key(self) -> &'static str {
        match self {
            Theme::Soft => "soft",
            Theme::Glass => "glass",
            Theme::Light => "light",
        }
    }

    /// The set whose [`Theme::key`] is `key`.
    pub fn from_key(key: &str) -> Option<Theme> {
        Theme::ALL.iter().copied().find(|t| t.key() == key)
    }
}

/// The samples of `sound` in `theme` at [`crate::RATE`], mono, peak under
/// 0.25, over by 0.9 s. `variant` nudges it: a hover by the icon, so a run
/// along the Dock is not one sound over and over; a key by the key; a
/// desktop switch's direction (odd: to the left).
pub fn render(theme: Theme, sound: Sound, variant: u32) -> Vec<f32> {
    let mut out = match theme {
        Theme::Soft => soft::render(sound, variant),
        Theme::Glass => glass::render(sound, variant),
        Theme::Light => light::render(sound, variant),
    };
    // A bell would ring on for seconds: its tail is faded out by 0.9 s.
    finish(&mut out, 0.15, 0.9);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::at;

    fn peak(s: &[f32]) -> f32 {
        s.iter().fold(0.0, |m, x| m.max(x.abs()))
    }

    #[test]
    fn every_sound_is_short_quiet_and_not_silent() {
        for &t in Theme::ALL {
            for &s in Sound::ALL {
                let pcm = render(t, s, 0);
                let p = peak(&pcm);
                assert!(p > 0.02 && p < 0.25, "{t:?} {s:?} peaks at {p}");
                assert!(pcm.len() <= at(0.9), "{t:?} {s:?} lasts {} samples", pcm.len());
                assert!(pcm.last().unwrap().abs() < 1e-3, "{t:?} {s:?} ends on a step");
            }
        }
    }

    #[test]
    fn a_hover_is_short_and_no_louder_than_a_press() {
        for &t in Theme::ALL {
            let hover = render(t, Sound::Hover, 0);
            assert!(hover.len() < at(0.06), "{t:?}: a hover tick is over in 60 ms: {}", hover.len());
            // A key may be shorter still: typing is many in a row.
            for &s in Sound::ALL.iter().filter(|&&s| s != Sound::Key && s != Sound::Output && s != Sound::Scroll) {
                assert!(render(t, s, 0).len() >= hover.len(), "{t:?} {s:?} is shorter than a hover");
            }
            assert!(peak(&hover) < peak(&render(t, Sound::Press, 0)), "{t:?}");
        }
    }

    #[test]
    fn a_scroll_is_under_a_hover_in_every_set_and_short() {
        for &t in Theme::ALL {
            let hover = (0..16).map(|v| peak(&render(t, Sound::Hover, v))).fold(f32::MAX, f32::min);
            for v in 0..16 {
                let scroll = render(t, Sound::Scroll, v);
                assert!(peak(&scroll) < hover, "{t:?} {v}: scroll {} against hover {hover}", peak(&scroll));
                assert!(scroll.len() <= render(t, Sound::Hover, 0).len(), "{t:?} {v}: no longer than a hover");
            }
        }
    }

    #[test]
    fn a_key_is_heard_beside_a_hover_and_under_a_press() {
        // At 0.03 a key was 8 dB under a press: at a third of the volume
        // nobody heard the terminal type.
        for &t in Theme::ALL {
            let key = (0..8).map(|v| peak(&render(t, Sound::Key, v))).fold(f32::MAX, f32::min);
            let (hover, press) = (peak(&render(t, Sound::Hover, 0)), peak(&render(t, Sound::Press, 0)));
            assert!(key >= hover * 0.7, "{t:?}: key {key} against hover {hover}");
            assert!(key <= press * 1.05, "{t:?}: key {key} against press {press}");
        }
    }

    #[test]
    fn the_system_types_in_another_tone_a_little_under_the_keys() {
        for &t in Theme::ALL {
            let key = (0..8).map(|v| peak(&render(t, Sound::Key, v * 2))).fold(0.0, f32::max);
            for v in 0..8 {
                let out = render(t, Sound::Output, v);
                assert!(peak(&out) <= key, "{t:?}: the system's typing is no louder than a key");
                assert!(peak(&out) >= key * 0.6, "{t:?}: but heard");
                assert_ne!(out, render(t, Sound::Key, v * 2), "{t:?}: a tone of its own");
            }
            assert!(render(t, Sound::Output, 0).len() <= render(t, Sound::Hover, 0).len(), "{t:?}: as short as a tick: many in a row");
        }
    }

    #[test]
    fn the_soft_ticks_are_a_few_milliseconds_and_each_a_little_different() {
        // Measured on the soft clicks this set is after: 4 to 11 ms to
        // -40 dB, decaying in about 2 ms.
        for s in [Sound::Hover, Sound::Key] {
            let pcm = render(Theme::Soft, s, 0);
            let p = peak(&pcm);
            let last = pcm.iter().rposition(|x| x.abs() > p * 0.01).unwrap();
            assert!(last < at(0.012), "{s:?} rings for {} samples", last);
        }
        assert_ne!(render(Theme::Soft, Sound::Hover, 1), render(Theme::Soft, Sound::Hover, 2));
        assert_eq!(render(Theme::Soft, Sound::Hover, 3), render(Theme::Soft, Sound::Hover, 3), "the same each time");
    }

    #[test]
    fn a_variant_nudges_the_glass_hover_and_turns_the_desk_switch() {
        let pitches: std::collections::HashSet<u32> = (0..12).map(|v| (glass::detune(v) * 1000.0) as u32).collect();
        assert!(pitches.len() > 4, "{pitches:?}");
        assert!((0..100).all(|v| (glass::detune(v) - 1.0).abs() <= 0.0301));
        for &t in Theme::ALL {
            assert_ne!(render(t, Sound::Desk, 0), render(t, Sound::Desk, 1), "{t:?}");
        }
    }

    #[test]
    fn a_theme_goes_by_its_name_on_the_wire() {
        assert_eq!(serde_json::to_string(&Theme::Soft).unwrap(), "\"soft\"");
        assert_eq!(serde_json::from_str::<Theme>("\"glass\"").unwrap(), Theme::Glass);
        for &t in Theme::ALL {
            assert_eq!(serde_json::to_string(&t).unwrap(), format!("\"{}\"", t.key()));
            assert_eq!(Theme::from_key(t.key()), Some(t));
        }
    }
}
#[cfg(test)]
mod probe {
    #[test]
    #[ignore]
    fn levels() {
        for &t in super::Theme::ALL {
            for &s in crate::Sound::ALL {
                let pcm = super::render(t, s, 0);
                let p = pcm.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                let last = pcm.iter().rposition(|x| x.abs() > p * 0.01).unwrap_or(0);
                println!("{t:?} {s:?} peak {p:.3} len {:.1} ms to -40dB {:.1} ms", pcm.len() as f32 / 48.0, last as f32 / 48.0);
            }
        }
    }
}
