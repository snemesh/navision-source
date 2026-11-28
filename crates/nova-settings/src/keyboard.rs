// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Клавиатура, its pages Сочетания and «Залипание и повторы»:
//! languages, the layout now, the switcher, Apple keyboards and key
//! repeat; the keymap in effect; how key presses count (sticky, slow and
//! bounce keys). The sliders' ranges ([`KeySlider`]) live here, so the
//! page and the compositor read one track the same way.

use crate::keys::Field;
use serde::{Deserialize, Serialize};

/// What Клавиатура shows.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct KeyboardModel {
    /// (name, badge) per layout, in switching order.
    pub layouts: Vec<(String, String)>,
    pub active_layout: usize,
    /// The ways to switch layouts, and the chosen one.
    pub switches: Vec<String>,
    pub switch: usize,
    /// Every language offered, and whether it is enabled.
    pub langs: Vec<(String, bool)>,
    pub mac_layout: bool,
    pub iso_swap: bool,
    /// The layout switcher: words fixed as typed, double Shift.
    pub auto_layout: bool,
    pub double_shift: bool,
    /// Key repeat: a held key repeats this many times a second, after this
    /// many milliseconds.
    #[serde(default = "default_rate")]
    pub repeat_rate: u32,
    #[serde(default = "default_delay")]
    pub repeat_delay: u32,
    /// «Проверить»: the field where a held key shows how it repeats.
    #[serde(default)]
    pub try_field: Field,
}

fn default_rate() -> u32 {
    KeySlider::RepeatRate.default_value()
}

fn default_delay() -> u32 {
    KeySlider::RepeatDelay.default_value()
}

/// A slider of the keyboard's pages, along its range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeySlider {
    /// Repeats a second: «Медленно» on the left, «Быстро» on the right.
    RepeatRate,
    /// Milliseconds before a held key repeats: «Долго» on the left.
    RepeatDelay,
    /// Milliseconds a key is held before it counts (slow keys): «Коротко» on the left.
    SlowDelay,
    /// Milliseconds after a key goes up when it does not count again (bounce keys).
    BounceInterval,
}

impl KeySlider {
    pub const ALL: [KeySlider; 4] = [KeySlider::RepeatRate, KeySlider::RepeatDelay, KeySlider::SlowDelay, KeySlider::BounceInterval];

    /// (least, most, default) along the slider. Repeat: macOS goes from
    /// about 0.5 to 30 a second and 0.2 to 1.8 s; GNOME's default is 33 a
    /// second after 0.5 s. NovaOS's default stays what it always was: 25
    /// a second after 0.2 s. Slow and bounce keys: GNOME's defaults (0.3 s),
    /// the bounce range as the page shows it (0.1 to 1 s).
    pub const fn range(self) -> (u32, u32, u32) {
        match self {
            KeySlider::RepeatRate => (2, 50, 25),
            KeySlider::RepeatDelay => (100, 1500, 200),
            KeySlider::SlowDelay => (100, 1500, 300),
            KeySlider::BounceInterval => (100, 1000, 300),
        }
    }

    pub const fn default_value(self) -> u32 {
        self.range().2
    }

    /// The delay before repeat grows to the left: the track reads «Долго → Коротко».
    const fn reversed(self) -> bool {
        matches!(self, KeySlider::RepeatDelay)
    }

    /// Where `value` stands along the track, 0 to 1.
    pub fn place(self, value: u32) -> f32 {
        let (lo, hi, _) = self.range();
        let t = (value.clamp(lo, hi) - lo) as f32 / (hi - lo) as f32;
        if self.reversed() { 1.0 - t } else { t }
    }

    /// The value at `place` along the track (0 to 1), in whole steps: one
    /// a second for the rate, 10 ms for the delays.
    pub fn value_at(self, place: f32) -> u32 {
        let (lo, hi, _) = self.range();
        let t = place.clamp(0.0, 1.0);
        let t = if self.reversed() { 1.0 - t } else { t };
        let v = lo as f32 + t * (hi - lo) as f32;
        let step = if self == KeySlider::RepeatRate { 1.0 } else { 10.0 };
        (((v / step).round() * step) as u32).clamp(lo, hi)
    }

    /// The value in words, as the row's subtitle shows it: «25 в секунду», «0,2 с».
    pub fn words(self, value: u32) -> String {
        match self {
            KeySlider::RepeatRate => format!("{value} в секунду"),
            _ => seconds(value),
        }
    }
}

/// Milliseconds as seconds the Russian way: «0,25 с», «1 с».
fn seconds(ms: u32) -> String {
    let s = format!("{:.2}", ms as f32 / 1000.0);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{} с", s.replace('.', ","))
}

/// What «Залипание и повторы» shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyAccessModel {
    pub sticky: bool,
    pub sticky_shift5: bool,
    pub sticky_lock: bool,
    pub sticky_show: bool,
    pub sticky_sound: bool,
    pub slow: bool,
    /// Milliseconds a key is held before it counts.
    pub slow_delay: u32,
    pub slow_sound: bool,
    pub bounce: bool,
    /// Milliseconds after a key goes up when it does not count again.
    pub bounce_interval: u32,
}

impl Default for KeyAccessModel {
    fn default() -> Self {
        KeyAccessModel {
            sticky: false,
            sticky_shift5: true,
            sticky_lock: true,
            sticky_show: true,
            sticky_sound: true,
            slow: false,
            slow_delay: KeySlider::SlowDelay.default_value(),
            slow_sound: true,
            bounce: false,
            bounce_interval: KeySlider::BounceInterval.default_value(),
        }
    }
}

/// What its controls do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyboardAction {
    /// The layout now, by index into [`KeyboardModel::layouts`].
    Layout(usize),
    /// The keys that switch it: index into [`KeyboardModel::switches`].
    Switch(usize),
    /// Turn a language of [`KeyboardModel::langs`] on or off.
    Lang(usize),
    /// «Проверить» takes the keys (a click into it, the caret's place).
    TryFocus,
}

/// One shortcut: its name and its keycaps.
pub type Shortcut = (String, Vec<String>);

/// What Сочетания shows.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ShortcutsModel {
    pub shortcuts: Vec<Shortcut>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slider_reads_its_value_back_and_keeps_the_old_defaults() {
        for k in KeySlider::ALL {
            let (lo, hi, def) = k.range();
            assert_eq!(k.value_at(k.place(def)), def, "{k:?}");
            assert_eq!(k.value_at(0.0).min(k.value_at(1.0)), lo);
            assert_eq!(k.value_at(0.0).max(k.value_at(1.0)), hi);
        }
        assert_eq!((KeySlider::RepeatRate.default_value(), KeySlider::RepeatDelay.default_value()), (25, 200), "as before the page");
        assert!(KeySlider::RepeatDelay.place(1500) < 0.01, "«Долго» on the left");
        assert_eq!(KeySlider::RepeatRate.value_at(2.0), 50, "held to the track");
    }

    #[test]
    fn values_read_in_words() {
        assert_eq!(KeySlider::RepeatRate.words(25), "25 в секунду");
        assert_eq!(KeySlider::RepeatDelay.words(200), "0,2 с");
        assert_eq!(KeySlider::SlowDelay.words(250), "0,25 с");
        assert_eq!(KeySlider::BounceInterval.words(1000), "1 с");
    }

    #[test]
    fn an_old_model_without_repeat_reads_the_defaults() {
        let m: KeyboardModel = serde_json::from_str(r#"{"layouts":[],"active_layout":0,"switches":[],"switch":0,"langs":[],"mac_layout":false,"iso_swap":false,"auto_layout":true,"double_shift":true}"#).unwrap();
        assert_eq!((m.repeat_rate, m.repeat_delay), (25, 200));
    }
}
