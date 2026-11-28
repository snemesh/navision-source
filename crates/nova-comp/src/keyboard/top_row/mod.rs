// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The rest of an Apple keyboard's top row, as macOS uses it, while NovaOS
//! runs in macOS mode with an Apple keyboard: F3 (Mission Control) opens
//! «Программы», F4 (Spotlight) the Помощник, F5 (Dictation) starts and ends
//! a dictation, F6 (Do Not Disturb) switches «Не беспокоить». The keyboard
//! sends these without Fn (hid-apple's table of the Magic Keyboard), and F6
//! as the sleep key, which logind would take to suspend the computer: while
//! the row is NovaOS's, logind is held off that key ([`inhibit`]).

mod inhibit;

pub use inhibit::SleepKeyHold;

use crate::{chrome::hud::HudKind, state::NovaState};
use nova_system::FocusMode;

/// What hid-apple sends for F3–F6 (evdev codes).
mod ev {
    pub const SCALE: u32 = 120;
    pub const SEARCH: u32 = 217;
    pub const MICMUTE: u32 = 248;
    pub const SLEEP: u32 = 142;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopKey {
    MissionControl,
    Spotlight,
    Dictation,
    DoNotDisturb,
}

impl TopKey {
    pub fn of(evdev: u32) -> Option<Self> {
        Some(match evdev {
            ev::SCALE => TopKey::MissionControl,
            ev::SEARCH => TopKey::Spotlight,
            ev::MICMUTE => TopKey::Dictation,
            ev::SLEEP => TopKey::DoNotDisturb,
            _ => return None,
        })
    }
}

impl NovaState {
    /// The top row is NovaOS's: macOS mode with an Apple keyboard. Other
    /// keyboards' search, microphone and sleep keys keep their meaning.
    pub fn top_row_ours(&self) -> bool {
        self.input.apple_keyboard() && self.mac_layout()
    }

    /// The top-row key of `evdev` while the row is NovaOS's.
    pub fn top_key_of(&self, evdev: u32) -> Option<TopKey> {
        TopKey::of(evdev).filter(|_| self.top_row_ours())
    }

    pub fn top_key(&mut self, key: TopKey) {
        match key {
            TopKey::MissionControl => self.open_apps(),
            TopKey::Spotlight => self.open_brain(&[]),
            TopKey::Dictation if self.voice_recording() => self.voice_stop(),
            TopKey::Dictation => {
                self.voice_start();
            }
            TopKey::DoNotDisturb => {
                let on = self.settings.focus_mode().is_none();
                self.set_focus(on.then_some(FocusMode::DoNotDisturb));
                self.hud(HudKind::Focus(on));
            }
        }
    }

    /// logind's hold on the sleep key follows whether F6 is NovaOS's.
    pub fn refresh_top_row(&mut self) {
        let ours = self.top_row_ours();
        self.input.sleep_key_mut().hold(ours);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_magic_keyboard_s_f3_to_f6() {
        assert_eq!(TopKey::of(120), Some(TopKey::MissionControl));
        assert_eq!(TopKey::of(217), Some(TopKey::Spotlight));
        assert_eq!(TopKey::of(248), Some(TopKey::Dictation));
        assert_eq!(TopKey::of(142), Some(TopKey::DoNotDisturb), "F6 comes as the sleep key");
        assert_eq!(TopKey::of(59), None, "F1 as a function key is the app's");
    }
}
