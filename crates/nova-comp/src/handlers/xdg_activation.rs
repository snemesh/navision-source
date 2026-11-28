// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! xdg_activation_v1: how one window hands focus to another — a link clicked
//! in a terminal raising the browser, an app NovaOS started showing its
//! window. A window is focused, and its desktop shown, only for a token that
//! proves the user asked for it:
//! - a client's token made from an input event it got while it had keyboard
//!   focus (a key press, or the click that focused it);
//! - a token NovaOS gave an app it launched (`XDG_ACTIVATION_TOKEN`);
//! - a token NovaOS gave a program whose tray icon was just clicked, or one
//!   that program asks for itself right after the click.
//!
//! Anything else is ignored: no focus stealing.

use crate::{handlers::Protocols, state::NovaState, windows::activate::activate};
use smithay::{
    delegate_xdg_activation,
    input::Seat,
    reexports::wayland_server::{protocol::wl_surface::WlSurface, Resource},
    utils::Serial,
    wayland::xdg_activation::{XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData},
};
use std::time::Duration;

/// A client's token is good while what the user did is still what they are doing.
const CLIENT_TOKEN_TTL: Duration = Duration::from_secs(10);
/// Apps NovaOS starts can take a while to show their first window.
const LAUNCH_TOKEN_TTL: Duration = Duration::from_secs(30);

/// Marks the tokens NovaOS made for apps it launched.
struct Launched;

impl XdgActivationHandler for NovaState {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.protocols.activation
    }

    fn token_created(&mut self, _token: XdgActivationToken, data: XdgActivationTokenData) -> bool {
        self.protocols.prune_tokens();
        let valid = self.input_token_valid(&data) || self.tray_clicked_client(&data);
        tracing::debug!(valid, app_id = ?data.app_id, "activation token requested");
        valid
    }

    fn request_activation(&mut self, token: XdgActivationToken, data: XdgActivationTokenData, surface: WlSurface) {
        // A token is used once.
        self.protocols.activation.remove_token(&token);
        self.protocols.prune_tokens();
        let launched = data.user_data.get::<Launched>().is_some();
        if launched {
            // The app NovaOS started is there: its dock icon stops hopping.
            self.start_shown(token.as_str());
        }
        if !token_fresh(data.timestamp.elapsed(), launched) {
            tracing::debug!(launched, "activation token expired");
            return;
        }
        let Some(id) = self.wm.window_id(&surface) else { return };
        if launched && self.window_motion.knows(id) {
            // A window the app had already: no new one flies from the dock.
            self.window_motion.launch_over(token.as_str());
        }
        if self.tab_drops.waiting(id) {
            // A new tab asking to be shown (foot does, with the token it
            // was started with): it is, once it has drawn and its drop is
            // over it (`windows::tabs::drop`).
            return;
        }
        if self.is_testing_window(id) { return; }
        self.activate_window(id);
    }
}
delegate_xdg_activation!(NovaState);

impl Protocols {
    /// A token for an app NovaOS is about to start, passed to it as
    /// `XDG_ACTIVATION_TOKEN` and `DESKTOP_STARTUP_ID`.
    pub fn launch_token(&mut self) -> String {
        self.prune_tokens();
        let data = XdgActivationTokenData::default();
        data.user_data.insert_if_missing(|| Launched);
        let (token, _) = self.activation.create_external_token(data);
        token.as_str().to_owned()
    }

    /// A token for a program whose tray icon the user just clicked, handed
    /// to it with the click: good as long as a client's own.
    pub fn click_token(&mut self) -> String {
        self.prune_tokens();
        let (token, _) = self.activation.create_external_token(XdgActivationTokenData::default());
        token.as_str().to_owned()
    }

    /// Forget tokens nobody used in time.
    fn prune_tokens(&mut self) {
        self.activation.retain_tokens(|_, d| token_fresh(d.timestamp.elapsed(), d.user_data.get::<Launched>().is_some()));
    }
}

impl NovaState {
    /// Focus a window on whatever monitor and desktop it is, showing that
    /// desktop there ([`activate`]).
    pub fn activate_window(&mut self, id: nova_core::WindowId) {
        for cmd in activate(self.wm.desktop(), id) {
            self.exec(cmd);
        }
    }

    /// The token comes from the client with keyboard focus and carries the
    /// serial of input it got while focused.
    fn input_token_valid(&self, data: &XdgActivationTokenData) -> bool {
        let Some((serial, wl_seat)) = &data.serial else { return false };
        if Seat::<Self>::from_resource(wl_seat).as_ref() != Some(&self.seat) {
            return false;
        }
        let Some(keyboard) = self.seat.get_keyboard() else { return false };
        let client_of = |s: &WlSurface| self.dh.get_client(s.id()).ok().map(|c| c.id());
        let Some(focused) = keyboard.current_focus().and_then(|s| client_of(&s)) else { return false };
        if data.client_id.as_ref() != Some(&focused) {
            return false;
        }
        // The click that focused a window is older than its keyboard enter,
        // but newer than the pointer entering it.
        let pointer = self.seat.get_pointer();
        let hovered = pointer.as_ref().and_then(|p| p.current_focus()).and_then(|s| client_of(&s)) == Some(focused);
        let pointer_enter = pointer.and_then(|p| p.last_enter()).filter(|_| hovered);
        serial_recent(*serial, [keyboard.last_enter(), pointer_enter])
    }
}

impl NovaState {
    /// The token is asked for by the program whose tray icon was clicked a
    /// moment ago: it is raising its window because the user asked.
    fn tray_clicked_client(&self, data: &XdgActivationTokenData) -> bool {
        let Some(client) = data.client_id.clone() else { return false };
        let Ok(creds) = self.dh.backend_handle().get_client_credentials(client) else { return false };
        self.tray.clicked_lately(creds.pid as u32, CLIENT_TOKEN_TTL)
    }
}

fn token_fresh(age: Duration, launched: bool) -> bool {
    age < if launched { LAUNCH_TOKEN_TTL } else { CLIENT_TOKEN_TTL }
}

/// The serial is no older than one of the enter events that began the
/// client's current focus.
fn serial_recent(serial: Serial, enters: impl IntoIterator<Item = Option<Serial>>) -> bool {
    enters.into_iter().flatten().any(|enter| serial.is_no_older_than(&enter))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_expire() {
        assert!(token_fresh(Duration::from_secs(2), false));
        assert!(!token_fresh(Duration::from_secs(11), false), "a click long ago does not raise a window now");
        assert!(token_fresh(Duration::from_secs(20), true), "a launched app may start slowly");
        assert!(!token_fresh(Duration::from_secs(31), true));
    }

    #[test]
    fn serials_from_before_the_focus_do_not_count() {
        let s = Serial::from;
        // A key press after the keyboard entered the window.
        assert!(serial_recent(s(12), [Some(s(10)), None]));
        assert!(serial_recent(s(10), [Some(s(10)), None]), "the enter itself counts");
        // Input from before the client was focused.
        assert!(!serial_recent(s(9), [Some(s(10)), None]));
        // The click that focused the window: older than the keyboard enter, newer than the pointer's.
        assert!(serial_recent(s(9), [Some(s(10)), Some(s(5))]));
        // No focus at all.
        assert!(!serial_recent(s(9), [None, None]));
        // Serials wrap around.
        assert!(serial_recent(s(3), [Some(s(u32::MAX - 2)), None]));
    }
}
