// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Keyboard focus of X11 windows, told to the X server through a seat of its
//! own, and to X11 apps as the active window.

use crate::state::NovaState;
use smithay::{
    input::{
        keyboard::{KeyboardTarget, XkbConfig},
        Seat,
    },
    utils::SERIAL_COUNTER,
    xwayland::X11Surface,
};

impl NovaState {
    /// Keyboard focus moved to `window` (or away from X11): tell the X
    /// server, as ICCCM asks — `SetInputFocus` for windows that take input,
    /// `WM_TAKE_FOCUS` for those that ask for it.
    ///
    /// Smithay does exactly that in the X11 window's `KeyboardTarget`,
    /// which also passes the Wayland side on to the seat it is given. The
    /// seat's keyboard focus here stays a `WlSurface` (Xwayland's surface
    /// gets the real `wl_keyboard.enter`), so the X side runs through a
    /// seat of its own that no client sees.
    pub fn focus_x11(&mut self, window: Option<X11Surface>) {
        if self.xwayland.focused == window {
            return;
        }
        let Some(seat) = self.x11_focus_seat() else { return };
        let serial = SERIAL_COUNTER.next_serial();
        if let Some(old) = self.xwayland.focused.take() {
            KeyboardTarget::leave(&old, &seat, self, serial);
        }
        if let Some(new) = &window {
            KeyboardTarget::enter(new, &seat, self, Vec::new(), serial);
            if let Some(wm) = self.xwayland.running_wm() {
                if let Err(err) = wm.raise_window(new) {
                    tracing::debug!(%err, "cannot raise an X11 window");
                }
            }
        }
        self.xwayland.focused = window;
        // EWMH `_NET_ACTIVE_WINDOW` (`active.rs`).
        self.x11_tell_active();
    }

    fn x11_focus_seat(&mut self) -> Option<Seat<NovaState>> {
        if self.xwayland.focus_seat.is_none() {
            let mut seat = self.protocols.new_seat("x11-focus");
            if let Err(err) = seat.add_keyboard(XkbConfig::default(), 200, 25) {
                tracing::warn!(?err, "no X11 keyboard focus");
                return None;
            }
            self.xwayland.focus_seat = Some(seat);
        }
        self.xwayland.focus_seat.clone()
    }
}
