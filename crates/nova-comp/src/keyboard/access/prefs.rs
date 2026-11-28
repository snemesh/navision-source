// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the keyboard's pages keep in settings.json (`"keys"`): key repeat
//! and how presses count. A file from before them reads the old behaviour:
//! 25 repeats a second after 0.2 s, every press as it is.

use nova_settings::{KeyAccessModel, KeySlider, SettingKey};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyPrefs {
    /// A held key repeats this many times a second…
    pub repeat_rate: u32,
    /// …after this many milliseconds.
    pub repeat_delay: u32,
    #[serde(flatten)]
    pub access: KeyAccessModel,
}

impl Default for KeyPrefs {
    fn default() -> Self {
        KeyPrefs { repeat_rate: KeySlider::RepeatRate.default_value(), repeat_delay: KeySlider::RepeatDelay.default_value(), access: KeyAccessModel::default() }
    }
}

impl KeyPrefs {
    /// The value of a slider.
    pub fn value(&self, k: KeySlider) -> u32 {
        match k {
            KeySlider::RepeatRate => self.repeat_rate,
            KeySlider::RepeatDelay => self.repeat_delay,
            KeySlider::SlowDelay => self.access.slow_delay,
            KeySlider::BounceInterval => self.access.bounce_interval,
        }
    }

    /// A slider set to `value`, held to its range.
    pub fn set(&mut self, k: KeySlider, value: u32) {
        let (lo, hi, _) = k.range();
        let v = value.clamp(lo, hi);
        match k {
            KeySlider::RepeatRate => self.repeat_rate = v,
            KeySlider::RepeatDelay => self.repeat_delay = v,
            KeySlider::SlowDelay => self.access.slow_delay = v,
            KeySlider::BounceInterval => self.access.bounce_interval = v,
        }
    }

    /// The switch `key` is, if it is one of these.
    pub fn switch_mut(&mut self, key: SettingKey) -> Option<&mut bool> {
        let a = &mut self.access;
        Some(match key {
            SettingKey::StickyKeys => &mut a.sticky,
            SettingKey::StickyShift5 => &mut a.sticky_shift5,
            SettingKey::StickyLock => &mut a.sticky_lock,
            SettingKey::StickyShow => &mut a.sticky_show,
            SettingKey::StickySound => &mut a.sticky_sound,
            SettingKey::SlowKeys => &mut a.slow,
            SettingKey::SlowSound => &mut a.slow_sound,
            SettingKey::BounceKeys => &mut a.bounce,
            _ => return None,
        })
    }

    /// Repeat as smithay takes it: (rate a second, delay in ms).
    pub fn repeat(&self) -> (i32, i32) {
        let rate = self.repeat_rate.clamp(KeySlider::RepeatRate.range().0, KeySlider::RepeatRate.range().1);
        let delay = self.repeat_delay.clamp(KeySlider::RepeatDelay.range().0, KeySlider::RepeatDelay.range().1);
        (rate as i32, delay as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_file_reads_the_old_behaviour() {
        let p: KeyPrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(p.repeat(), (25, 200));
        assert!(!p.access.sticky && !p.access.slow && !p.access.bounce);
        let p: KeyPrefs = serde_json::from_str(r#"{"repeat_rate": 1000, "sticky": true}"#).unwrap();
        assert_eq!(p.repeat().0, 50, "held to the slider's range");
        assert!(p.access.sticky && p.access.sticky_lock, "the rest as default");
    }

    #[test]
    fn every_switch_of_the_page_is_here() {
        let mut p = KeyPrefs::default();
        for k in [SettingKey::StickyKeys, SettingKey::StickyShift5, SettingKey::StickyLock, SettingKey::StickyShow, SettingKey::StickySound, SettingKey::SlowKeys, SettingKey::SlowSound, SettingKey::BounceKeys] {
            assert!(p.switch_mut(k).is_some(), "{k:?}");
        }
        assert!(p.switch_mut(SettingKey::Dust).is_none());
        p.set(KeySlider::SlowDelay, 5);
        assert_eq!(p.value(KeySlider::SlowDelay), 100);
    }
}
