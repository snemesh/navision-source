// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Modifier keys xkb spends on switching the keyboard layout.
//!
//! With the default switch, Alt+Shift (`grp:alt_shift_toggle`), the second
//! of the two keys is not a modifier for xkb: it types `ISO_Next_Group`
//! and turns the layout. So xkb's state says Alt alone while the user holds
//! Alt and Shift, and Alt+Shift+T would run Alt+T. Here such keys are
//! remembered while held and count as the modifier they are on the
//! keyboard — for shell shortcuts only; clients keep xkb's state. A
//! shortcut taken with them turns the layout back: Alt+Shift+T tiles and
//! leaves the language as it was, Alt+Shift alone still switches it.

use smithay::input::keyboard::{Keysym, ModifiersState};

/// evdev codes of the modifier keys.
mod ev {
    pub const LEFTCTRL: u32 = 29;
    pub const RIGHTCTRL: u32 = 97;
    pub const LEFTSHIFT: u32 = 42;
    pub const RIGHTSHIFT: u32 = 54;
    pub const LEFTALT: u32 = 56;
    pub const RIGHTALT: u32 = 100;
    pub const LEFTMETA: u32 = 125;
    pub const RIGHTMETA: u32 = 126;
}

/// `ISO_Next_Group` … `ISO_Last_Group_Lock`: the keysyms that turn the layout.
fn turns_layout(sym: Keysym) -> bool {
    (Keysym::ISO_Next_Group.raw()..=Keysym::ISO_Last_Group_Lock.raw()).contains(&sym.raw())
}

/// Which modifier a key is on the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Modifier {
    Ctrl,
    Alt,
    Shift,
    Logo,
}

fn modifier(evdev: u32) -> Option<Modifier> {
    match evdev {
        ev::LEFTCTRL | ev::RIGHTCTRL => Some(Modifier::Ctrl),
        ev::LEFTALT | ev::RIGHTALT => Some(Modifier::Alt),
        ev::LEFTSHIFT | ev::RIGHTSHIFT => Some(Modifier::Shift),
        ev::LEFTMETA | ev::RIGHTMETA => Some(Modifier::Logo),
        _ => None,
    }
}

#[derive(Debug, Default)]
pub struct GroupKeys {
    /// Modifier keys held now that turned the layout when pressed; a few
    /// at most, one per physical modifier key.
    held: Vec<(u32, Modifier)>,
    /// The layout before the first of them, while one is held and no
    /// shortcut has turned it back yet.
    before: Option<u32>,
}

impl GroupKeys {
    /// A key went down or up; `sym` is what xkb made of it, `layout` the
    /// layout before xkb saw it.
    pub fn note(&mut self, evdev: u32, pressed: bool, sym: Keysym, layout: u32) {
        if !pressed {
            self.held.retain(|(code, _)| *code != evdev);
            if self.held.is_empty() {
                self.before = None;
            }
            return;
        }
        let Some(m) = modifier(evdev).filter(|_| turns_layout(sym)) else { return };
        if self.held.iter().any(|(code, _)| *code == evdev) {
            return; // auto-repeat
        }
        if self.held.is_empty() {
            self.before = Some(layout);
        }
        self.held.push((evdev, m));
    }

    /// `mods` with the held keys xkb did not count.
    pub fn fill(&self, mods: &ModifiersState) -> ModifiersState {
        let mut out = *mods;
        for (_, m) in &self.held {
            match m {
                Modifier::Ctrl => out.ctrl = true,
                Modifier::Alt => out.alt = true,
                Modifier::Shift => out.shift = true,
                Modifier::Logo => out.logo = true,
            }
        }
        out
    }

    /// A shortcut ran: the layout to turn back to, once per switch.
    pub fn take_turned(&mut self) -> Option<u32> {
        if self.held.is_empty() {
            return None;
        }
        self.before.take()
    }

    /// No key counts as held any more (the lock starts).
    pub fn forget(&mut self) {
        self.held.clear();
        self.before = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::input::keyboard::xkb;

    const T: u32 = 20;

    /// xkb as NovaOS sets it up by default: us and ru, Alt+Shift switches.
    fn alt_shift_xkb() -> Option<xkb::State> {
        let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let map = xkb::Keymap::new_from_names(&ctx, "evdev", "pc105", "us,ru", "", Some("grp:alt_shift_toggle".into()), xkb::KEYMAP_COMPILE_NO_FLAGS)?;
        Some(xkb::State::new(&map))
    }

    #[test]
    fn xkb_does_not_count_the_shift_that_switches_the_layout() {
        // Needs xkeyboard-config; a machine without it has nothing to show.
        let Some(mut state) = alt_shift_xkb() else { return };
        let (alt, shift) = (xkb::Keycode::new(ev::LEFTALT + 8), xkb::Keycode::new(ev::LEFTSHIFT + 8));
        state.update_key(alt, xkb::KeyDirection::Down);
        let sym = state.key_get_one_sym(shift);
        state.update_key(shift, xkb::KeyDirection::Down);
        assert!(turns_layout(sym), "Shift with Alt held types {sym:?}");
        assert!(!state.mod_name_is_active(xkb::MOD_NAME_SHIFT, xkb::STATE_MODS_EFFECTIVE), "xkb says Alt alone");
        assert_eq!(state.serialize_layout(xkb::STATE_LAYOUT_EFFECTIVE), 1, "and the layout turned");

        let mut keys = GroupKeys::default();
        keys.note(ev::LEFTALT, true, Keysym::Alt_L, 0);
        keys.note(ev::LEFTSHIFT, true, sym, 0);
        let mods = ModifiersState { alt: true, ..Default::default() };
        let filled = keys.fill(&mods);
        assert!(filled.alt && filled.shift, "here Alt+Shift: {filled:?}");
    }

    #[test]
    fn a_shortcut_turns_the_layout_back_once() {
        let mut keys = GroupKeys::default();
        keys.note(ev::LEFTALT, true, Keysym::Alt_L, 0);
        assert_eq!(keys.take_turned(), None, "Alt alone turned nothing");
        keys.note(ev::LEFTSHIFT, true, Keysym::ISO_Next_Group, 0);
        keys.note(ev::LEFTSHIFT, true, Keysym::ISO_Next_Group, 1); // auto-repeat
        keys.note(T, true, Keysym::t, 1);
        assert_eq!(keys.take_turned(), Some(0), "back to the layout before Alt+Shift");
        assert_eq!(keys.take_turned(), None, "a second T leaves it");
        assert!(keys.fill(&ModifiersState::default()).shift, "Shift still counts while held");
        keys.note(ev::LEFTSHIFT, false, Keysym::ISO_Next_Group, 0);
        assert!(!keys.fill(&ModifiersState::default()).shift);
        assert_eq!(keys.take_turned(), None);
    }

    #[test]
    fn plain_modifiers_and_other_switches_are_xkbs() {
        let mut keys = GroupKeys::default();
        keys.note(ev::LEFTSHIFT, true, Keysym::Shift_L, 0);
        keys.note(ev::LEFTCTRL, true, Keysym::Control_L, 0);
        // Ctrl+Space or Super+Space: Space turns the layout, it is no modifier.
        keys.note(57, true, Keysym::ISO_Next_Group, 0);
        assert_eq!(keys.fill(&ModifiersState::default()), ModifiersState::default());
        assert_eq!(keys.take_turned(), None);
        keys.note(ev::RIGHTALT, true, Keysym::ISO_Next_Group, 1);
        keys.forget();
        assert_eq!(keys.fill(&ModifiersState::default()), ModifiersState::default());
    }
}
