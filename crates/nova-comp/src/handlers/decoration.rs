// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! xdg-decoration: who draws a window's frame. A client that binds it gets
//! NovaOS's frame, unless it asks to draw its own: Claude Desktop and other
//! Electron apps with a title bar of their own, foot with
//! `csd.preferred=client`. NovaOS's strip over such a bar would be a second
//! title bar. Clients that never bind it (GTK4, many games) draw their own
//! frame too.

use crate::state::NovaState;
use nova_core::Command;
use smithay::{
    delegate_xdg_decoration,
    reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode,
    wayland::shell::xdg::{decoration::XdgDecorationHandler, ToplevelSurface},
};

/// The mode NovaOS answers a client's wish with: the client's own frame when
/// it asks for one, else NovaOS's.
fn answer(asked: Option<Mode>) -> Mode {
    match asked {
        Some(Mode::ClientSide) => Mode::ClientSide,
        _ => Mode::ServerSide,
    }
}

impl NovaState {
    fn decorate(&mut self, toplevel: &ToplevelSurface, asked: Option<Mode>) {
        let mode = answer(asked);
        if let Some(id) = self.wm.window_id(toplevel.wl_surface()) {
            tracing::debug!(id = id.0, ?asked, ?mode, "window decoration");
            // The content moves under our title bar, or out from under it:
            // the client gets a new size.
            let fx = self.wm.desktop_mut().apply(Command::SetDecorated { id, decorated: mode == Mode::ServerSide });
            self.run_effects(fx);
        }
        toplevel.with_pending_state(|s| s.decoration_mode = Some(mode));
        crate::windows::wm::send_pending(toplevel);
    }
}

impl XdgDecorationHandler for NovaState {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        self.decorate(&toplevel, None);
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, mode: Mode) {
        self.decorate(&toplevel, Some(mode));
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        self.decorate(&toplevel, None);
    }
}
delegate_xdg_decoration!(NovaState);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_that_draws_its_own_title_bar_gets_no_second_one() {
        assert_eq!(answer(Some(Mode::ClientSide)), Mode::ClientSide);
        assert_eq!(answer(Some(Mode::ServerSide)), Mode::ServerSide);
        assert_eq!(answer(None), Mode::ServerSide, "left to NovaOS: its own frame");
    }
}
