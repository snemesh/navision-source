// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! zwp_keyboard_shortcuts_inhibit_v1: virtual machine viewers, remote
//! desktops and games ask for every key, Alt+Tab included. Every request is
//! granted, but it only counts while that surface has keyboard focus: then
//! keys skip NovaOS's shortcuts, the dictation key and macOS translation and
//! go to the client as they are. VT switching and Ctrl+Alt+Backspace always
//! stay with NovaOS — the way out of an app that keeps every key — and so do
//! the volume keys and the key that locks the screen: walking away from a
//! fullscreen game or a remote desktop must still lock it.

use crate::{input::Shortcut, state::NovaState};
use smithay::{
    delegate_keyboard_shortcuts_inhibit,
    wayland::keyboard_shortcuts_inhibit::{
        KeyboardShortcutsInhibitHandler, KeyboardShortcutsInhibitState, KeyboardShortcutsInhibitor,
        KeyboardShortcutsInhibitorSeat,
    },
};
use std::collections::HashSet;

impl KeyboardShortcutsInhibitHandler for NovaState {
    fn keyboard_shortcuts_inhibit_state(&mut self) -> &mut KeyboardShortcutsInhibitState {
        &mut self.protocols.shortcuts_inhibit
    }

    fn new_inhibitor(&mut self, inhibitor: KeyboardShortcutsInhibitor) {
        tracing::info!(window = ?self.wm.window_id(&super::root_surface(inhibitor.wl_surface())), "shortcuts inhibited for a window");
        inhibitor.activate();
    }
}
delegate_keyboard_shortcuts_inhibit!(NovaState);

impl NovaState {
    /// The focused surface holds an active shortcuts inhibitor.
    pub fn shortcuts_inhibited(&self) -> bool {
        let Some(focus) = self.seat.get_keyboard().and_then(|k| k.current_focus()) else { return false };
        self.seat.keyboard_shortcuts_inhibitor_for_surface(&focus).is_some_and(|i| i.is_active())
    }

    /// Whether this key goes straight to the focused client (see the module docs).
    pub fn passthrough_key(&mut self, code: u32, pressed: bool) -> bool {
        let inhibited = pressed && self.shortcuts_inhibited();
        self.protocols.passthrough.route(code, pressed, inhibited)
    }
}

/// What still works while shortcuts are inhibited.
pub fn survives_inhibit(s: Shortcut) -> bool {
    matches!(s, Shortcut::Vt(_) | Shortcut::Quit | Shortcut::Lock | Shortcut::System(..))
}

/// Keys pressed while the focused client inhibited shortcuts. Their releases
/// go the same way, whatever happens to the inhibitor in between, so no key
/// is left held on either side.
#[derive(Debug, Default)]
pub struct PassthroughKeys(HashSet<u32>);

impl PassthroughKeys {
    /// `inhibited`: shortcuts of the focused surface are inhibited right now.
    pub fn route(&mut self, code: u32, pressed: bool, inhibited: bool) -> bool {
        if pressed {
            if inhibited {
                self.0.insert(code);
            }
            inhibited
        } else {
            self.0.remove(&code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_vt_quit_and_the_lock_survive() {
        assert!(survives_inhibit(Shortcut::Vt(2)));
        assert!(survives_inhibit(Shortcut::Quit));
        // #943: a window that took every key left no way to lock the screen.
        assert!(survives_inhibit(Shortcut::Lock));
        for s in [Shortcut::Tile, Shortcut::FocusNext, Shortcut::Desk(1), Shortcut::Close, Shortcut::Terminal] {
            assert!(!survives_inhibit(s), "{s:?} goes to the client");
        }
    }

    #[test]
    fn releases_follow_their_press() {
        const A: u32 = 30;
        const TAB: u32 = 15;
        let mut keys = PassthroughKeys::default();
        // Pressed while inhibited: both press and release go to the client.
        assert!(keys.route(A, true, true));
        assert!(keys.route(A, false, false), "the inhibitor went away in between");
        // Pressed before the inhibitor: the release takes the usual path too.
        assert!(!keys.route(TAB, true, false));
        assert!(!keys.route(TAB, false, true));
        // Used up.
        assert!(!keys.route(A, false, false));
    }
}
