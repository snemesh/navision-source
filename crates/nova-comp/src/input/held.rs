// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Keys pressed before the lock (or the password dialog, or typing the
//! voice engine's key) and released under it, and the other way round.
//!
//! While locked, keys go to the locker as they are: past the dictation key,
//! the macOS translation and the trackers that pair each press with its
//! release. A release that went to the locker never reaches those trackers,
//! so the lock starts by forgetting every press that waits for its release,
//! and macOS mode keeps following the physical ⌘ and Ctrl under the lock:
//! a ⌘ held as the screen locked and let go under it no longer turns the
//! first Q after the unlock into ⌘Q. The password dialog and the typing of
//! the voice engine's key get keys as they are too, and are followed the
//! same way (`key_path`).
//!
//! The other way round: a ⌘ pressed under the lock is in xkb as the logo
//! key (the locker got it as it is). Let go after the unlock, macOS mode
//! would keep that release to itself, and xkb would hold Super down — every
//! client seeing Mod4, every Super shortcut firing — until the next lock.
//! So such a ⌘ is remembered, and its release goes to xkb as well.

use crate::{
    input::InputState,
    keyboard::mackeys::{ev, is_cmd},
    state::NovaState,
};

impl InputState {
    /// macOS mode: follow the physical ⌘ and Ctrl, whatever path the key
    /// takes. True for a ⌘ key, which macOS mode keeps from clients.
    pub fn follow_mac_modifiers(&mut self, evdev: u32, pressed: bool) -> bool {
        if is_cmd(evdev) {
            self.cmd_held = pressed;
            return true;
        }
        if evdev == ev::LEFTCTRL || evdev == ev::RIGHTCTRL {
            self.ctrl_held = pressed;
        }
        false
    }

    /// A key xkb gets as it is, past macOS mode (the locker's, the password
    /// dialog's): a ⌘ pressed there is down in xkb until its release gets
    /// there too.
    pub fn follow_as_is(&mut self, evdev: u32, pressed: bool) {
        self.follow_mac_modifiers(evdev, pressed);
        if is_cmd(evdev) {
            self.cmd_in_xkb.retain(|k| *k != evdev);
            if pressed {
                self.cmd_in_xkb.push(evdev);
            }
        }
    }

    /// macOS mode's translation meets a key: `None` for any key but ⌘
    /// (Ctrl is followed and goes on). For ⌘, which it keeps from clients,
    /// whether its release goes to xkb too: xkb got its press as it is.
    pub fn mac_modifier(&mut self, evdev: u32, pressed: bool) -> Option<bool> {
        if !self.follow_mac_modifiers(evdev, pressed) {
            return None;
        }
        Some(!pressed && self.cmd_left_down(evdev))
    }

    /// The ⌘ key `evdev` goes up past the paths that give keys as they are:
    /// whether xkb still holds it from a press there (told once).
    pub fn cmd_left_down(&mut self, evdev: u32) -> bool {
        let before = self.cmd_in_xkb.len();
        self.cmd_in_xkb.retain(|k| *k != evdev);
        self.cmd_in_xkb.len() != before
    }

    /// No press waits for its release any more; ⌘ and Ctrl count as up.
    fn forget_held(&mut self) {
        self.cmd_held = false;
        self.ctrl_held = false;
        self.mac_sent.clear();
        self.group_keys.forget();
        self.taken_keys.forget();
        self.swallowed_keys = Default::default();
    }
}

impl NovaState {
    /// The lock starts: from now on releases go to the locker.
    pub fn forget_held_keys(&mut self) {
        self.input.forget_held();
        self.protocols.forget_passthrough();
        *self.voice.forwarded_mut() = Default::default();
    }

    /// A key xkb gets as it is (under the lock, in the password dialog):
    /// macOS mode still follows ⌘ and Ctrl.
    pub fn follow_key_as_is(&mut self, evdev: u32, pressed: bool) {
        if self.mac_layout() {
            self.input.follow_as_is(evdev, pressed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyboard::keymap::Keymap;

    fn input() -> InputState {
        InputState::new((800.0, 600.0), Keymap::default())
    }

    #[test]
    fn cmd_released_under_the_lock_is_up_after_it() {
        let mut input = input();
        assert!(input.follow_mac_modifiers(ev::LEFTMETA, true));
        assert!(input.cmd_held);
        input.forget_held();
        assert!(!input.cmd_held, "the lock starts with ⌘ up");
        // Pressed under the lock and still held at the unlock: known.
        input.follow_mac_modifiers(ev::LEFTMETA, true);
        assert!(input.cmd_held);
        input.follow_mac_modifiers(ev::LEFTMETA, false);
        assert!(!input.cmd_held);
    }

    #[test]
    fn cmd_pressed_under_the_lock_goes_up_in_xkb_after_it() {
        // #944: its release after the unlock was kept from xkb, which held
        // Super down for every client until the next lock.
        let mut input = input();
        input.follow_as_is(ev::LEFTMETA, true);
        assert!(input.cmd_held);
        // Unlocked; the key goes up on the usual path.
        assert!(input.follow_mac_modifiers(ev::LEFTMETA, false));
        assert!(input.cmd_left_down(ev::LEFTMETA), "xkb hears the release");
        assert!(!input.cmd_left_down(ev::LEFTMETA), "once");
        // Pressed and let go under the lock: xkb saw both.
        input.follow_as_is(ev::RIGHTMETA, true);
        input.follow_as_is(ev::RIGHTMETA, false);
        assert!(!input.cmd_left_down(ev::RIGHTMETA));
        // An ordinary ⌘ never reached xkb.
        input.follow_mac_modifiers(ev::LEFTMETA, true);
        input.follow_mac_modifiers(ev::LEFTMETA, false);
        assert!(!input.cmd_left_down(ev::LEFTMETA));
    }

    #[test]
    fn ctrl_is_followed_but_reaches_clients() {
        let mut input = input();
        assert!(!input.follow_mac_modifiers(ev::RIGHTCTRL, true), "Ctrl is not kept from clients");
        assert!(input.ctrl_held);
        assert!(!input.follow_mac_modifiers(30, true), "nor any other key");
        input.follow_mac_modifiers(ev::RIGHTCTRL, false);
        assert!(!input.ctrl_held);
    }

    #[test]
    fn the_lock_forgets_presses_waiting_for_their_release() {
        let mut input = input();
        input.mac_sent.insert(16, Some((vec![ev::LEFTCTRL], 16)));
        input.swallowed_keys.press(28);
        input.forget_held();
        assert!(input.mac_sent.is_empty());
        assert!(!input.swallowed_keys.release(28), "a release after the unlock reaches the client");
    }
}
