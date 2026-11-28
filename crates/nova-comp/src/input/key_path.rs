// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The order in which the steps of a keyboard device's key take it before
//! xkb and the shortcuts, over a narrow port ([`KeyPort`]): the screenshot
//! panel, the lock, the password dialog, the command bar, key capture, the
//! dictation key, the layout switcher and the macOS translation take it in
//! turn. `NovaState` is the port's adapter (`device_key`); the tests walk
//! the paths without a compositor.

/// What the path of a device's key asks of the shell. Keys are evdev codes.
pub(crate) trait KeyPort {
    /// Ctrl+Shift alone switches the layout once let go; the key goes on.
    fn mod_switch(&mut self, evdev: u32, pressed: bool);
    /// A held level key stops repeating, wherever its release goes.
    fn system_key_up(&mut self, evdev: u32);
    /// The key holding a button of the screenshot panel lets it go.
    fn shot_key_up(&mut self, evdev: u32) -> bool;
    /// The lock hides the desktop: the locker gets keys as they are.
    fn locked(&self) -> bool;
    /// The password dialog is shown: it gets keys as they are.
    fn password_shown(&self) -> bool;
    fn command_bar_open(&self) -> bool;
    /// Settings → Клавиатура: macOS mode.
    fn mac_layout(&self) -> bool;
    /// macOS mode's translation (⌘ kept, keys pressed with it re-sent): whether it used the key.
    fn mac_key(&mut self, evdev: u32, pressed: bool, time: u32) -> bool;
    /// To xkb and the shortcuts.
    fn xkb(&mut self, evdev: u32, pressed: bool, time: u32);
    /// A key xkb gets as it is, past macOS mode, which still follows ⌘ and Ctrl (`held`).
    fn follow_as_is(&mut self, evdev: u32, pressed: bool);
    /// Settings capturing a key (the dictation key's).
    fn capture_key(&mut self, evdev: u32, pressed: bool) -> bool;
    /// The screenshot picker takes every key pressed (a countdown only Esc).
    fn shot_key(&mut self, evdev: u32) -> bool;
    /// A key for the voice engine is being typed in Settings.
    fn editing_key(&self) -> bool;
    /// A client inhibiting shortcuts gets keys as they are.
    fn passthrough_key(&mut self, evdev: u32, pressed: bool) -> bool;
    fn dictation_key(&mut self, evdev: u32, pressed: bool, time: u32) -> bool;
    fn voice_guards_submit(&mut self, evdev: u32, pressed: bool) -> bool;
    /// Typing in the wrong layout is fixed before the space goes on.
    fn autolayout_key(&mut self, evdev: u32, pressed: bool, time: u32) -> bool;
    fn refresh_layout_label(&mut self);
}

/// A key of a keyboard device (or of the headless backend's virtual
/// keyboard), after the ISO swap and the filter of how presses count.
pub(crate) fn route<P: KeyPort>(p: &mut P, evdev: u32, pressed: bool, time: u32) {
    p.mod_switch(evdev, pressed);
    if !pressed {
        p.system_key_up(evdev);
        // Even under the lock (`shot::press`).
        if p.shot_key_up(evdev) {
            return;
        }
    }
    if p.locked() || p.password_shown() {
        // The locker and the password dialog (`crate::chrome::password`)
        // get keys as they are: no dictation key, no key capture, no macOS
        // translation, which still follows ⌘ and Ctrl (`held`): a ⌘ let go
        // there is up after it, a ⌘ pressed there goes up in xkb after it.
        p.follow_as_is(evdev, pressed);
        p.xkb(evdev, pressed, time);
        return;
    }
    if p.command_bar_open() {
        // So does the command bar, but for ⌘ reading as Ctrl in macOS
        // mode (`crate::chrome::command_bar`).
        if !(p.mac_layout() && p.mac_key(evdev, pressed, time)) {
            p.xkb(evdev, pressed, time);
        }
        return;
    }
    if p.capture_key(evdev, pressed) {
        return;
    }
    if pressed && p.shot_key(evdev) {
        return;
    }
    // A client inhibiting shortcuts gets keys as they are (handlers::shortcuts_inhibit).
    if !p.editing_key() && p.passthrough_key(evdev, pressed) {
        p.xkb(evdev, pressed, time);
        return;
    }
    // The dictation key is taken before macOS shortcut translation.
    if !p.editing_key() && p.dictation_key(evdev, pressed, time) {
        return;
    }
    if p.voice_guards_submit(evdev, pressed) {
        return;
    }
    if !p.editing_key() && p.autolayout_key(evdev, pressed, time) {
        return;
    }
    if p.editing_key() {
        // The voice engine's key is typed as it is, past macOS mode,
        // which follows ⌘ and Ctrl as for the password dialog.
        p.follow_as_is(evdev, pressed);
    } else if p.mac_layout() && p.mac_key(evdev, pressed, time) {
        p.refresh_layout_label();
        return;
    }
    p.xkb(evdev, pressed, time);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{input::InputState, keyboard::{keymap::Keymap, mackeys::ev}};

    const Q: u32 = 16;

    /// The shell in macOS mode, its macOS translation kept to ⌘ and what
    /// is pressed with it; xkb is the keys it got.
    struct Shell {
        input: InputState,
        locked: bool,
        password: bool,
        editing: bool,
        xkb: Vec<(u32, bool)>,
        translated: Vec<u32>,
    }

    impl Shell {
        fn new() -> Self {
            let input = InputState::new((800.0, 600.0), Keymap::default());
            Self { input, locked: false, password: false, editing: false, xkb: Vec::new(), translated: Vec::new() }
        }

        fn key(&mut self, evdev: u32, pressed: bool) {
            route(self, evdev, pressed, 0);
        }

        /// Keys xkb holds down now.
        fn down_in_xkb(&self) -> Vec<u32> {
            let mut down = Vec::new();
            for &(k, pressed) in &self.xkb {
                down.retain(|d| *d != k);
                if pressed {
                    down.push(k);
                }
            }
            down
        }
    }

    impl KeyPort for Shell {
        fn mod_switch(&mut self, _: u32, _: bool) {}
        fn system_key_up(&mut self, _: u32) {}
        fn shot_key_up(&mut self, _: u32) -> bool { false }
        fn locked(&self) -> bool { self.locked }
        fn password_shown(&self) -> bool { self.password }
        fn command_bar_open(&self) -> bool { false }
        fn mac_layout(&self) -> bool { true }
        fn mac_key(&mut self, evdev: u32, pressed: bool, _: u32) -> bool {
            // The head of `NovaState::mac_key`, as it is.
            if let Some(to_xkb) = self.input.mac_modifier(evdev, pressed) {
                if to_xkb {
                    self.xkb.push((evdev, false));
                }
                return true;
            }
            if pressed && self.input.cmd_held() {
                self.translated.push(evdev);
                return true;
            }
            false
        }
        fn xkb(&mut self, evdev: u32, pressed: bool, _: u32) { self.xkb.push((evdev, pressed)); }
        fn follow_as_is(&mut self, evdev: u32, pressed: bool) { self.input.follow_as_is(evdev, pressed); }
        fn capture_key(&mut self, _: u32, _: bool) -> bool { false }
        fn shot_key(&mut self, _: u32) -> bool { false }
        fn editing_key(&self) -> bool { self.editing }
        fn passthrough_key(&mut self, _: u32, _: bool) -> bool { false }
        fn dictation_key(&mut self, _: u32, _: bool, _: u32) -> bool { false }
        fn voice_guards_submit(&mut self, _: u32, _: bool) -> bool { false }
        fn autolayout_key(&mut self, _: u32, _: bool, _: u32) -> bool { false }
        fn refresh_layout_label(&mut self) {}
    }

    #[test]
    fn cmd_let_go_in_the_password_dialog_is_up_after_it() {
        let mut shell = Shell::new();
        shell.key(ev::LEFTMETA, true);
        // An agent's `nova-sudo` asks for the password under the held ⌘.
        shell.password = true;
        shell.key(ev::LEFTMETA, false);
        shell.password = false;
        assert!(!shell.input.cmd_held(), "⌘ let go in the dialog still counts as held");
        shell.key(Q, true);
        assert!(shell.translated.is_empty(), "a plain Q after the dialog read as ⌘Q");
        assert_eq!(shell.xkb.last(), Some(&(Q, true)));
    }

    #[test]
    fn ctrl_let_go_in_the_password_dialog_is_up_after_it() {
        let mut shell = Shell::new();
        shell.key(ev::LEFTCTRL, true);
        shell.password = true;
        shell.key(ev::LEFTCTRL, false);
        shell.password = false;
        assert!(!shell.input.ctrl_held(), "Ctrl let go in the dialog still counts as held");
    }

    #[test]
    fn cmd_pressed_in_the_password_dialog_goes_up_in_xkb_after_it() {
        let mut shell = Shell::new();
        shell.password = true;
        shell.key(ev::LEFTMETA, true);
        assert_eq!(shell.down_in_xkb(), [ev::LEFTMETA], "the dialog gets ⌘ as the logo key");
        shell.password = false;
        shell.key(ev::LEFTMETA, false);
        assert!(shell.down_in_xkb().is_empty(), "xkb holds Super after the dialog closed");
        assert!(!shell.input.cmd_held());
    }

    #[test]
    fn cmd_across_typing_the_voice_key_is_followed() {
        let mut shell = Shell::new();
        shell.editing = true;
        shell.key(ev::LEFTMETA, true);
        shell.editing = false;
        shell.key(ev::LEFTMETA, false);
        assert!(shell.down_in_xkb().is_empty(), "xkb holds Super after the voice key was typed");
        shell.key(ev::LEFTMETA, true);
        shell.editing = true;
        shell.key(ev::LEFTMETA, false);
        shell.editing = false;
        assert!(!shell.input.cmd_held(), "⌘ let go while typing the voice key still counts as held");
    }

    #[test]
    fn the_lock_follows_cmd_both_ways() {
        let mut shell = Shell::new();
        shell.key(ev::LEFTMETA, true);
        shell.locked = true;
        shell.key(ev::LEFTMETA, false);
        shell.key(ev::LEFTMETA, true);
        shell.locked = false;
        shell.key(ev::LEFTMETA, false);
        assert!(!shell.input.cmd_held());
        assert!(shell.down_in_xkb().is_empty());
    }

    #[test]
    fn an_ordinary_cmd_never_reaches_xkb() {
        let mut shell = Shell::new();
        shell.key(ev::LEFTMETA, true);
        shell.key(Q, true);
        shell.key(ev::LEFTMETA, false);
        assert_eq!(shell.translated, [Q]);
        assert!(shell.xkb.is_empty());
    }
}
