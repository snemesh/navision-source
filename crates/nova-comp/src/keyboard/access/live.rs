// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The filter as the compositor keeps it: its state, the one timer that
//! stands for the slow key due soonest (armed only while one waits), what
//! the indicator of stuck modifiers shows, and «Проверить» of Settings →
//! Клавиатура. The compositor drives it from the key path
//! (`input/device_key.rs`) and the keyboard's page
//! (`settings_page/keyboard.rs`); nothing here knows the compositor.

use super::{prefs::KeyPrefs, sticky::Kind, KeyAccess, Out};
use smithay::reexports::calloop::RegistrationToken;

/// The filter and its timer.
#[derive(Debug, Default)]
pub struct Access {
    filter: KeyAccess,
    timer: Option<RegistrationToken>,
    /// What the indicator shows now: stuck modifiers and whether each is locked.
    shown: Vec<(Kind, bool)>,
    /// «Проверить» of Settings → Клавиатура: where a held key shows the repeat.
    pub(crate) try_field: TryField,
}

impl Access {
    /// A physical key at `time` ms of the input clock.
    pub fn key(&mut self, evdev: u32, pressed: bool, time: u32, p: &KeyPrefs) -> Out {
        self.filter.key(evdev, pressed, time, p)
    }

    /// The input clock reached `now`: slow keys held long enough count.
    pub fn tick(&mut self, now: u32, p: &KeyPrefs) -> Out {
        self.filter.tick(now, p)
    }

    /// In how many ms the slow keys' timer is due, only while a key waits.
    pub fn deadline(&self, now: u32) -> Option<u32> {
        self.filter.deadline(now)
    }

    /// The timer armed now (`None`: none); the one before, to remove.
    pub fn swap_timer(&mut self, timer: Option<RegistrationToken>) -> Option<RegistrationToken> {
        std::mem::replace(&mut self.timer, timer)
    }

    /// A switch went off in Settings: the keys to let go of what it kept.
    pub fn settings_changed(&mut self, p: &KeyPrefs) -> Vec<(u32, bool)> {
        self.filter.settings_changed(p)
    }

    /// The indicator follows what sticks (nothing when `show` is off):
    /// whether it changed.
    pub fn follow(&mut self, show: bool) -> bool {
        let shown = if show { self.filter.stuck() } else { Vec::new() };
        let changed = shown != self.shown;
        self.shown = shown;
        changed
    }

    /// What the indicator shows: each stuck modifier's symbol (the Mac's
    /// in macOS mode, the PC's names else) and whether it is locked.
    pub fn shown(&self, mac: bool) -> Vec<(&'static str, bool)> {
        self.shown.iter().map(|(k, locked)| (symbol(*k, mac), *locked)).collect()
    }
}

/// «Проверить»: letters typed and repeated there, and whether it has the keys.
#[derive(Debug, Default)]
pub struct TryField {
    text: String,
    focused: bool,
}

/// Letters «Проверить» keeps, the latest: it is one line to watch a held
/// key repeat in, and what went past its edge is never seen again; a key
/// held for minutes does not grow it.
const TRY_KEPT: usize = 120;

impl TryField {
    pub fn view(&self) -> nova_settings::Field {
        nova_settings::Field { text: self.text.clone(), caret: self.text.len(), anchor: self.text.len(), focused: self.focused, ..Default::default() }
    }

    pub fn focus(&mut self, on: bool) {
        self.focused = on;
        if !on {
            self.text.clear();
        }
    }

    /// A key of the Settings app: whether the field took it.
    pub fn key(&mut self, key: nova_settings::PressKey) -> bool {
        use nova_settings::PressKey as K;
        if !self.focused {
            return false;
        }
        match key {
            K::Char(c) => {
                self.text.push(c);
                let over = self.text.chars().count().saturating_sub(TRY_KEPT);
                if over > 0 {
                    let cut = self.text.char_indices().nth(over).map_or(0, |(i, _)| i);
                    self.text.drain(..cut);
                }
            }
            K::Backspace => {
                self.text.pop();
            }
            K::Enter => self.text.clear(),
            K::Escape => self.focus(false),
            _ => {}
        }
        true
    }
}

/// A modifier as the keyboard names it.
fn symbol(k: Kind, mac: bool) -> &'static str {
    match (k, mac) {
        (Kind::Ctrl, true) => "⌃",
        (Kind::Alt, true) => "⌥",
        (Kind::Shift, _) => "⇧",
        (Kind::Logo, true) => "⌘",
        (Kind::Ctrl, false) => "Ctrl",
        (Kind::Alt, false) => "Alt",
        (Kind::Logo, false) => "Super",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_try_field_keeps_the_latest_letters_and_lets_go_with_the_focus() {
        use nova_settings::PressKey as K;
        let mut f = TryField::default();
        assert!(!f.key(K::Char('a')), "without the keys it takes none");
        f.focus(true);
        for _ in 0..TRY_KEPT + 30 {
            f.key(K::Char('ы'));
        }
        assert_eq!(f.view().text.chars().count(), TRY_KEPT);
        f.key(K::Enter);
        assert!(f.view().text.is_empty() && f.view().focused);
        f.key(K::Char('b'));
        f.key(K::Escape);
        assert!(!f.view().focused && f.view().text.is_empty());
    }

    #[test]
    fn the_indicator_names_keys_as_the_keyboard_does() {
        let mut a = Access::default();
        let p = KeyPrefs { access: nova_settings::KeyAccessModel { sticky: true, ..Default::default() }, ..Default::default() };
        a.key(42, true, 0, &p);
        a.key(42, false, 10, &p);
        assert!(a.follow(true));
        assert!(!a.follow(true), "told once");
        assert_eq!(a.shown(true), vec![("⇧", false)]);
        assert!(a.follow(false) && a.shown(true).is_empty(), "off: nothing shows");
        assert_eq!(symbol(Kind::Logo, true), "⌘");
        assert_eq!(symbol(Kind::Logo, false), "Super");
    }
}
