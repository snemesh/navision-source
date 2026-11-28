// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The active window as X11 apps hear it (EWMH `_NET_ACTIVE_WINDOW` on the
//! root): the X11 window that last had the keyboard focus.
//!
//! It is written only when another X11 window gets the focus. When the
//! focus goes to a Wayland window, the shell or nowhere, X11 apps are not
//! told anything: Wine takes every change of the property for a change of
//! its foreground window, and Battle.net's sign-in page went black for good
//! once it had been made inactive and active again (desktop ↔ its window,
//! from the second time on; 2026-10-31). Before NovaOS wrote it, Smithay
//! wrote the root on every X focus change, which closed Wine's tray menus
//! within milliseconds of opening.

use crate::state::NovaState;

/// What X11 apps are to hear now: the X11 window with the focus, or, when
/// none has it, what they were told last (`None`: nothing to say).
fn to_tell(focused: Option<u32>, told: Option<u32>) -> Option<u32> {
    focused.filter(|f| told != Some(*f))
}

impl NovaState {
    /// Tells X11 apps the active window, if another X11 window got the focus.
    pub(super) fn x11_tell_active(&mut self) {
        let focused = self.xwayland.focused.as_ref().map(|w| w.window_id());
        let Some(active) = to_tell(focused, self.xwayland.active_told) else { return };
        let surface = self.xwayland.focused.clone();
        let Some(wm) = self.xwayland.running_wm() else { return };
        match wm.set_active_window(surface.as_ref()) {
            Ok(()) => self.xwayland.active_told = Some(active),
            Err(err) => tracing::debug!(%err, "cannot tell X11 apps the active window"),
        }
    }

    /// Xwayland ended or started: nothing is told.
    pub(super) fn x11_active_reset(&mut self) {
        self.xwayland.active_told = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_another_focused_x11_window_is_told() {
        assert_eq!(to_tell(Some(7), None), Some(7), "the first X11 window with the focus");
        assert_eq!(to_tell(Some(9), Some(7)), Some(9), "another one");
        assert_eq!(to_tell(Some(7), Some(7)), None, "the same one again: nothing changed for X11 apps");
        assert_eq!(to_tell(None, Some(7)), None, "the focus left X11: it stays told, no app is made inactive");
    }
}
