// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Ctrl+Shift alone switches the layout, as on Windows: the switch comes
//! when the pair is let go with no other key, click, wheel or swipe while
//! it was held.
//! xkb's `grp:ctrl_shift_toggle` switches on the press instead, so every
//! Ctrl+Shift+C, Ctrl+Shift+T a terminal or a browser has would also flip
//! the layout and reach the app in the other one. Measured on key events
//! alone: no timer.

/// Evdev codes of the two Ctrls and the two Shifts.
const CTRL: [u32; 2] = [29, 97];
const SHIFT: [u32; 2] = [42, 54];

#[derive(Debug, Default)]
pub struct ModSwitch {
    /// Ctrls and Shifts held now, by side.
    ctrl: [bool; 2],
    shift: [bool; 2],
    /// Both a Ctrl and a Shift were down together since the last time
    /// none was held.
    paired: bool,
    /// Another key or a click came while one of them was held: this
    /// press is a shortcut, not a switch.
    spoiled: bool,
}

impl ModSwitch {
    /// A key went down or up: true when it ends a Ctrl+Shift alone.
    pub fn key(&mut self, code: u32, pressed: bool) -> bool {
        let side = |keys: [u32; 2]| keys.iter().position(|k| *k == code);
        match (side(CTRL), side(SHIFT)) {
            (Some(i), _) => self.ctrl[i] = pressed,
            (_, Some(i)) => self.shift[i] = pressed,
            _ => {
                if pressed && self.held() {
                    self.spoiled = true;
                }
                return false;
            }
        }
        if pressed {
            self.paired |= self.ctrl.contains(&true) && self.shift.contains(&true);
            return false;
        }
        // The first of the pair let go fires; the rest of the release is quiet.
        let fire = self.paired && !self.spoiled;
        if fire {
            self.paired = false;
            self.spoiled = true;
        }
        if !self.held() {
            *self = Self::default();
        }
        fire
    }

    /// A click while Ctrl or Shift is held (Ctrl+Shift+click selects in
    /// many apps): not a switch.
    pub fn click(&mut self) {
        if self.held() {
            self.spoiled = true;
        }
    }

    /// The wheel turned or fingers swiped while Ctrl or Shift is held
    /// (Ctrl+Shift+wheel scrolls sideways or zooms in many apps): not a
    /// switch either.
    pub fn scroll(&mut self) {
        self.click();
    }

    fn held(&self) -> bool {
        self.ctrl.contains(&true) || self.shift.contains(&true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LCTRL: u32 = 29;
    const RCTRL: u32 = 97;
    const LSHIFT: u32 = 42;
    const RSHIFT: u32 = 54;
    const C: u32 = 46;

    fn run(events: &[(u32, bool)]) -> Vec<bool> {
        let mut s = ModSwitch::default();
        events.iter().map(|&(c, p)| s.key(c, p)).collect()
    }

    #[test]
    fn the_pair_alone_switches_on_release() {
        assert_eq!(run(&[(LCTRL, true), (LSHIFT, true), (LSHIFT, false), (LCTRL, false)]), [false, false, true, false]);
        assert_eq!(run(&[(LSHIFT, true), (RCTRL, true), (LSHIFT, false), (RCTRL, false)]), [false, false, true, false]);
        assert_eq!(run(&[(RCTRL, true), (RSHIFT, true), (RCTRL, false), (RSHIFT, false)]), [false, false, true, false]);
    }

    #[test]
    fn a_shortcut_with_the_pair_does_not_switch() {
        assert_eq!(run(&[(LCTRL, true), (LSHIFT, true), (C, true), (C, false), (LSHIFT, false), (LCTRL, false)]), [false; 6]);
    }

    #[test]
    fn one_modifier_alone_does_not_switch() {
        assert_eq!(run(&[(LCTRL, true), (LCTRL, false), (LSHIFT, true), (LSHIFT, false)]), [false; 4]);
        assert_eq!(run(&[(LCTRL, true), (C, true), (C, false), (LCTRL, false)]), [false; 4]);
    }

    #[test]
    fn it_switches_again_next_time() {
        let pair = [(LCTRL, true), (LSHIFT, true), (LSHIFT, false), (LCTRL, false)];
        let twice: Vec<_> = pair.iter().chain(pair.iter()).copied().collect();
        assert_eq!(run(&twice).iter().filter(|f| **f).count(), 2);
    }

    #[test]
    fn shift_let_go_and_pressed_again_while_ctrl_held_switches_once() {
        assert_eq!(run(&[(LCTRL, true), (LSHIFT, true), (LSHIFT, false), (LSHIFT, true), (LSHIFT, false), (LCTRL, false)]).iter().filter(|f| **f).count(), 1);
    }

    #[test]
    fn a_click_spoils_it() {
        let mut s = ModSwitch::default();
        s.key(LCTRL, true);
        s.key(LSHIFT, true);
        s.click();
        assert!(!s.key(LSHIFT, false));
        assert!(!s.key(LCTRL, false));
        // And it is clean for the next time.
        s.key(LCTRL, true);
        s.key(LSHIFT, true);
        assert!(s.key(LCTRL, false));
    }

    #[test]
    fn the_wheel_spoils_it() {
        let mut s = ModSwitch::default();
        s.key(LCTRL, true);
        s.key(LSHIFT, true);
        s.scroll();
        assert!(!s.key(LSHIFT, false), "Ctrl+Shift+wheel is the app's, not a switch");
        assert!(!s.key(LCTRL, false));
        // The wheel alone, with nothing held, spoils nothing.
        s.scroll();
        s.key(LCTRL, true);
        s.key(LSHIFT, true);
        assert!(s.key(LCTRL, false));
    }
}
