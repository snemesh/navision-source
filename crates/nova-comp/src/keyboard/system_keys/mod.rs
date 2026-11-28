// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The keys that change the system — the volume, the brightness, the
//! player — of any keyboard (the XF86 keys), which an Apple keyboard's top
//! row sends without Fn (F1 F2 brightness, F7 F8 F9 the player, F10 F11 F12
//! the sound). They are fixed: they work on the lock screen and in games.
//! Each press shows in the glass indicator ([`crate::chrome::hud`]); ⌥⇧ with a
//! level key takes a fine step, as on macOS, and a level key held down
//! repeats ([`repeat`]). Sound is `nova-sysd`'s to change
//! ([`crate::system`]); the brightness is [`brightness`]; the player is the
//! top bar's while the music is on, else `nova-sysd`'s ([`media`]).

mod brightness;
mod media;
mod repeat;

pub use brightness::BrightnessWait;
pub use repeat::Repeat;

use crate::{chrome::hud::HudKind, state::NovaState};
use nova_system::{Change, Playback};
use smithay::input::keyboard::{keysyms, Keysym};

/// A volume key moves the volume this much (GNOME's and the slider's arrow step).
const STEP: i8 = 5;
/// ⌥⇧ with a level key: a fine step.
const FINE: i8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemKey {
    VolumeUp,
    VolumeDown,
    Mute,
    BrightnessUp,
    BrightnessDown,
    Media(Playback),
}

impl SystemKey {
    /// The key of a keysym: fixed, whatever the keymap.
    pub fn of(sym: Keysym) -> Option<Self> {
        Some(match sym.raw() {
            keysyms::KEY_XF86AudioRaiseVolume => SystemKey::VolumeUp,
            keysyms::KEY_XF86AudioLowerVolume => SystemKey::VolumeDown,
            keysyms::KEY_XF86AudioMute => SystemKey::Mute,
            keysyms::KEY_XF86MonBrightnessUp => SystemKey::BrightnessUp,
            keysyms::KEY_XF86MonBrightnessDown => SystemKey::BrightnessDown,
            // ⏯ of an Apple keyboard and most others: the one key plays and pauses.
            keysyms::KEY_XF86AudioPlay => SystemKey::Media(Playback::PlayPause),
            keysyms::KEY_XF86AudioPause => SystemKey::Media(Playback::Pause),
            keysyms::KEY_XF86AudioStop => SystemKey::Media(Playback::Stop),
            keysyms::KEY_XF86AudioNext => SystemKey::Media(Playback::Next),
            keysyms::KEY_XF86AudioPrev => SystemKey::Media(Playback::Previous),
            _ => return None,
        })
    }

    /// Held down, it repeats: the keys of a level.
    fn repeats(self) -> bool {
        matches!(self, SystemKey::VolumeUp | SystemKey::VolumeDown | SystemKey::BrightnessUp | SystemKey::BrightnessDown)
    }

    /// The step of a level key, up or down; fine with ⌥⇧.
    fn step(self, fine: bool) -> i8 {
        let step = if fine { FINE } else { STEP };
        match self {
            SystemKey::VolumeDown | SystemKey::BrightnessDown => -step,
            _ => step,
        }
    }
}

impl NovaState {
    /// `key` went down as evdev code `evdev`.
    pub fn system_key(&mut self, key: SystemKey, evdev: u32) {
        let fine = self.seat.get_keyboard().is_some_and(|k| {
            let m = k.modifier_state();
            m.alt && m.shift
        });
        self.system_key_step(key, fine);
        if key.repeats() {
            self.repeat_start(key, evdev, fine);
        }
    }

    /// One press of `key` (or one repeat of it held).
    fn system_key_step(&mut self, key: SystemKey, fine: bool) {
        match key {
            SystemKey::VolumeUp | SystemKey::VolumeDown => {
                self.system_set(Change::VolumeStep(key.step(fine)));
                self.hud(HudKind::Volume);
            }
            SystemKey::Mute => {
                self.system_set(Change::ToggleMute);
                self.hud(HudKind::Volume);
            }
            SystemKey::BrightnessUp | SystemKey::BrightnessDown => self.brightness_key(key.step(fine)),
            SystemKey::Media(playback) => self.media_key(playback),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_of_sound_light_and_the_player() {
        let of = |k| SystemKey::of(Keysym::from(k));
        assert_eq!(of(keysyms::KEY_XF86AudioRaiseVolume), Some(SystemKey::VolumeUp));
        assert_eq!(of(keysyms::KEY_XF86AudioMute), Some(SystemKey::Mute));
        assert_eq!(of(keysyms::KEY_XF86MonBrightnessDown), Some(SystemKey::BrightnessDown));
        assert_eq!(of(keysyms::KEY_XF86AudioPlay), Some(SystemKey::Media(Playback::PlayPause)), "F8: plays and pauses");
        assert_eq!(of(keysyms::KEY_XF86AudioPrev), Some(SystemKey::Media(Playback::Previous)));
        assert_eq!(of(keysyms::KEY_a), None);
    }

    #[test]
    fn levels_repeat_and_step_finely_with_option_shift() {
        assert!(SystemKey::VolumeUp.repeats() && SystemKey::BrightnessDown.repeats());
        assert!(!SystemKey::Mute.repeats() && !SystemKey::Media(Playback::Next).repeats(), "a held ⏭ skips once");
        assert_eq!(SystemKey::VolumeDown.step(false), -5);
        assert_eq!(SystemKey::BrightnessUp.step(true), 1);
    }
}
