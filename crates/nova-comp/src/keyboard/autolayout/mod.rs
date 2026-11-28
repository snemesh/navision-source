// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The layout switcher: a word typed in the wrong layout is erased and
//! typed again in the right one as the space after it goes down, and a
//! double tap of the left Shift switches the word at the cursor — or, right
//! after a fix, puts it back and remembers the word. Judging words is
//! `nova-autolayout`; here are the keys: what each one typed in every
//! layout ([`keys`]), where a run of typed text ends (a click, Enter, Esc,
//! another window) or where the cursor may stand inside a word so the
//! token is spoiled (an arrow, a shortcut, a paste, a key held until it
//! repeats), and the fix played on the seat ahead of the space, as keys
//! like any other.
//!
//! It keeps away from secrets and names: nothing is followed under the
//! lock or in the password dialog, in a field a client marks as a password,
//! a PIN, a name or an address (text-input-v3), or in a password manager;
//! and only a space fixes a word, never Enter, so a password that ends a
//! line stays as typed. It costs nothing while idle: no timers, only keys.

mod keys;
mod taps;

use crate::state::NovaState;
use keys::KeyTable;
use nova_autolayout::{Plan, Stroke, Tracker};
use smithay::{
    backend::input::KeyState,
    input::keyboard::{FilterResult, Keycode},
    reexports::wayland_server::{backend::ObjectId, Resource},
    utils::SERIAL_COUNTER,
};

/// Evdev codes of the keys the switcher reads or presses.
mod key {
    pub const ESC: u32 = 1;
    pub const BACKSPACE: u32 = 14;
    pub const ENTER: u32 = 28;
    pub const SPACE: u32 = 57;
    pub const CAPS_LOCK: u32 = 58;
    /// Enter of the number pad.
    pub const KP_ENTER: u32 = 96;
    pub const LEFT_SHIFT: u32 = super::taps::LEFT_SHIFT;
    /// Keys that only modify the next one (Shift, Ctrl, Alt, Super, AltGr):
    /// they end no run themselves. Caps Lock does: a word retyped later
    /// would come out in the case of the moment.
    pub const MODIFIERS: [u32; 8] = [42, 54, 29, 97, 56, 100, 125, 126];
}

/// Apps whose fields are secrets: they get no fixes (app ids in lower case,
/// matched in part).
const SECRET_APPS: [&str; 10] = ["keepass", "1password", "bitwarden", "enpass", "lastpass", "seahorse", "secrets", "pinentry", "askpass", "polkit"];
/// Words the user put back, kept at most.
const MAX_NEVER: usize = 500;

#[derive(Default)]
pub struct AutoLayout {
    tracker: Option<Tracker>,
    /// The keymap's characters, read on first use after it changes.
    table: Option<KeyTable>,
    taps: taps::Taps,
    /// The surface the run is typed into.
    focus: Option<ObjectId>,
    /// Keys down and when they went down: one held past the repeat delay
    /// typed more than the switcher saw.
    held: Vec<(u32, u32)>,
    /// Clients' repeat delay (ms) as Settings → Клавиатура set it; 0 until
    /// told: the default.
    repeat_delay: u32,
}

impl AutoLayout {
    /// Clients repeat a held key after `ms` now.
    pub fn set_repeat_delay(&mut self, ms: u32) {
        self.repeat_delay = ms;
    }

    /// The text before the cursor is no longer known: a click, the
    /// dictation key, an agent's keys.
    pub fn reset(&mut self) {
        if let Some(t) = self.tracker.as_mut() {
            t.reset();
        }
        self.taps.clear();
    }

    /// Follow keys going down and up: true when `code` went up after being
    /// held past the repeat delay, so the client typed more than one.
    fn held(&mut self, code: u32, pressed: bool, time: u32) -> bool {
        // Modifiers do not repeat: a Shift held for a capital is no repeat.
        if key::MODIFIERS.contains(&code) {
            return false;
        }
        let at = self.held.iter().position(|&(c, _)| c == code);
        match (pressed, at) {
            (true, Some(i)) => self.held[i].1 = time,
            (true, None) if self.held.len() < 16 => self.held.push((code, time)),
            (true, None) => {}
            (false, Some(i)) => {
                let delay = if self.repeat_delay == 0 { crate::state::REPEAT_DELAY_MS as u32 } else { self.repeat_delay };
                return time.wrapping_sub(self.held.swap_remove(i).1) >= delay;
            }
            (false, None) => {}
        }
        false
    }

    /// The layouts changed: the table and the languages are read again.
    pub fn keymap_changed(&mut self) {
        self.table = None;
        self.tracker = None;
    }
}

impl NovaState {
    /// A key of a physical keyboard on its way to the client: the run
    /// follows it, and a space after a word in the wrong layout fixes the
    /// word first. True when the key went on here already (the release
    /// that ends a double Shift, sent before the switch is played).
    pub(crate) fn autolayout_key(&mut self, code: Keycode, pressed: bool, time: u32) -> bool {
        let settings = &self.settings.autolayout();
        if !settings.auto && !settings.double_shift {
            return false;
        }
        let evdev = code.raw().saturating_sub(8);
        let repeated = self.autolayout.held(evdev, pressed, time);
        // With sticky keys on, a Shift tapped is theirs (latch, lock): two
        // in a row lock Shift, they do not switch the word.
        let double_shift = self.settings.autolayout().double_shift && !self.settings.keys().access.sticky;
        if self.autolayout.taps.key(evdev, pressed, time) && double_shift {
            self.key(code, KeyState::Released, time);
            self.autolayout_manual(time);
            return true;
        }
        if !pressed {
            if repeated {
                if let Some(t) = self.autolayout.tracker.as_mut() {
                    t.spoil();
                }
            }
            return false;
        }
        if key::MODIFIERS.contains(&evdev) {
            return false;
        }
        if !self.autolayout_ready() {
            return false;
        }
        let mods = self.seat.get_keyboard().map(|k| k.modifier_state()).unwrap_or_default();
        let chord = mods.ctrl || mods.alt || mods.logo || mods.iso_level3_shift || self.input.cmd_held() || self.input.ctrl_held();
        let active = self.autolayout_active_layout();
        let chars = self.autolayout.table.as_ref().and_then(|t| t.chars(evdev, mods.shift, mods.caps_lock));
        let settings = &self.settings.autolayout();
        let Some(tracker) = self.autolayout.tracker.as_mut() else { return false };
        match evdev {
            // A new line, or the field left: the next word starts clean.
            key::ENTER | key::KP_ENTER | key::ESC => tracker.reset(),
            // Between words Caps Lock starts the run anew: the words before
            // would be retyped in the case of the moment.
            key::CAPS_LOCK if !tracker.in_word() => tracker.reset(),
            // Ctrl+V, Ctrl+⌫, ⌘←…: what is before the cursor is unknown.
            _ if chord => tracker.spoil(),
            key::BACKSPACE => tracker.backspace(),
            key::SPACE if mods.shift => tracker.reset(),
            key::SPACE => {
                // Switched off, words are followed for the double Shift only.
                let never = |w: &str| !settings.auto || settings.never.iter().any(|n| n == w);
                if let Some(plan) = tracker.space(&never) {
                    tracing::debug!(erase = plan.erase, layout = plan.layout, "autolayout: word fixed");
                    self.autolayout_play(plan, time);
                }
            }
            _ => match chars.filter(|c| c.get(active as usize).copied().flatten().is_some()) {
                Some(chars) => tracker.key(nova_autolayout::Key { code: evdev, shift: mods.shift, chars }, active),
                // Arrows, Home, Tab (a completion), Delete…: the cursor may
                // stand inside a word now.
                None => tracker.spoil(),
            },
        }
        false
    }

    /// The tracker is ready for the field in focus (and reset if the focus
    /// moved); false where the switcher keeps away.
    fn autolayout_ready(&mut self) -> bool {
        let focus = self.seat.get_keyboard().and_then(|k| k.current_focus());
        let id = focus.as_ref().map(|s| s.id());
        if id != self.autolayout.focus {
            self.autolayout.focus = id;
            self.autolayout.reset();
        }
        let barred = self.lock.hides_desktop()
            || self.password_shown()
            || self.voice.editing_key()
            // Dictated text lands before the cursor on its own.
            || self.voice.active()
            || focus.is_none_or(|s| self.protocols.text_input().wordless_on(&s))
            || self.autolayout_secret_app();
        if barred {
            self.autolayout.reset();
            return false;
        }
        if self.autolayout.table.is_none() {
            let Some(keyboard) = self.seat.get_keyboard() else { return false };
            let table = keyboard.with_xkb_state(self, |ctx| {
                let xkb = ctx.xkb().lock().ok()?;
                // Safety: the keymap is only used within this call.
                Some(KeyTable::new(unsafe { xkb.keymap() }))
            });
            let Some(table) = table else { return false };
            let mut langs: Vec<_> = self.settings.layouts().iter().map(|c| nova_autolayout::language_of_xkb(c)).collect();
            langs.resize(table.layouts(), None);
            self.autolayout.tracker = Some(Tracker::new(langs));
            self.autolayout.table = Some(table);
        }
        self.autolayout.tracker.is_some()
    }

    /// The focused window is a password manager or a password prompt.
    fn autolayout_secret_app(&self) -> bool {
        let Some(id) = self.wm.desktop().focused() else { return false };
        let app = self.wm.app_id(id).to_lowercase();
        SECRET_APPS.iter().any(|s| app.contains(s))
    }

    fn autolayout_active_layout(&mut self) -> u32 {
        let Some(keyboard) = self.seat.get_keyboard() else { return 0 };
        keyboard.with_xkb_state(self, |ctx| ctx.xkb().lock().map(|x| x.active_layout().0).unwrap_or(0))
    }

    /// Double Shift: undo the last fix (and remember the word), switch the
    /// word at the cursor, or only the layout.
    fn autolayout_manual(&mut self, time: u32) {
        let active = self.autolayout_active_layout();
        let manual = if self.autolayout_ready() { self.autolayout.tracker.as_mut().map(|t| t.manual(active)) } else { None };
        let Some(manual) = manual else {
            // Where the switcher keeps away, the layout alone.
            self.next_layout();
            return;
        };
        if let Some(word) = manual.learn {
            tracing::info!("autolayout: a fix put back, the word is kept from now on");
            let never = &mut self.settings.autolayout_mut().never;
            if !never.contains(&word) {
                never.push(word);
                if never.len() > MAX_NEVER {
                    never.remove(0);
                }
                self.settings.save();
            }
        }
        self.autolayout_play(manual.plan, time);
    }

    /// Erase, switch the layout, retype: keys straight to the client in
    /// focus, past the shortcuts, as the user would press them.
    fn autolayout_play(&mut self, plan: Plan, time: u32) {
        for _ in 0..plan.erase {
            self.autolayout_tap(key::BACKSPACE, false, time);
        }
        if plan.layout != self.autolayout_active_layout() {
            self.set_layout(plan.layout as usize);
        }
        for stroke in plan.retype {
            match stroke {
                Stroke::Space => self.autolayout_tap(key::SPACE, false, time),
                Stroke::Key { code, shift } => self.autolayout_tap(code, shift, time),
            }
        }
    }

    fn autolayout_tap(&mut self, code: u32, shift: bool, time: u32) {
        if shift {
            self.autolayout_send(key::LEFT_SHIFT, KeyState::Pressed, time);
        }
        self.autolayout_send(code, KeyState::Pressed, time);
        self.autolayout_send(code, KeyState::Released, time);
        if shift {
            self.autolayout_send(key::LEFT_SHIFT, KeyState::Released, time);
        }
    }

    fn autolayout_send(&mut self, code: u32, state: KeyState, time: u32) {
        let Some(keyboard) = self.seat.get_keyboard() else { return };
        keyboard.input::<(), _>(self, Keycode::new(code + 8), state, SERIAL_COUNTER.next_serial(), time, |_, _, _| FilterResult::Forward);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_held_past_the_repeat_delay_is_told() {
        let mut a = AutoLayout::default();
        assert!(!a.held(30, true, 1000));
        assert!(!a.held(30, false, 1100), "a quick press");
        assert!(!a.held(31, true, 2000));
        assert!(a.held(31, false, 2000 + crate::state::REPEAT_DELAY_MS as u32), "held until it repeats");
        assert!(!a.held(32, false, 5000), "a release never seen going down");
        // A key pressed again restarts its clock.
        a.held(33, true, 0);
        a.held(33, true, 500);
        assert!(!a.held(33, false, 550));
        assert!(a.held.is_empty());
        // A Shift held long for a capital letter typed nothing more.
        a.held(42, true, 0);
        assert!(!a.held(42, false, 900));
    }
}
