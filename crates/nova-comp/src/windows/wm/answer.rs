// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A toplevel hears nothing more from NovaOS between its first configure and
//! its answer to it (`xdg_surface.ack_configure`): what changes meanwhile —
//! focus, decoration, a size, a state — waits in the pending state and goes
//! out right after that answer.
//!
//! xdg-shell allows a second configure there, but Chrome 156 with session
//! management (`--enable-features=WaylandSessionManagement`,
//! `scripts/nova-browser`) names its window in the session on every
//! configure until its first ack, and the second time stops itself on
//! `CHECK(restore_id)` (`WaylandToplevelWindow::UpdateSessionStateIfNeeded`).
//! Chrome acks only once it has drawn for the configure, so anything NovaOS
//! told its new window meanwhile killed the browser before that window showed.

use super::WindowManager;
use crate::state::NovaState;
use nova_core::WindowId;
use smithay::{
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    wayland::{
        compositor::with_states,
        shell::xdg::{ToplevelSurface, XdgToplevelSurfaceData},
    },
};

/// Whether `t` may hear a configure now: its first one went out and it
/// answered (any configure). Before its first, the first commit sends it.
pub fn answered(t: &ToplevelSurface) -> bool {
    with_states(t.wl_surface(), |states| {
        states.data_map.get::<XdgToplevelSurfaceData>().is_some_and(|d| {
            let d = d.lock().unwrap();
            d.initial_configure_sent && d.configured
        })
    })
}

/// Whether `t` has not answered a configure that went out to it yet: what
/// it draws for it is on its way.
fn awaits_answer(t: &ToplevelSurface) -> bool {
    with_states(t.wl_surface(), |states| {
        states.data_map.get::<XdgToplevelSurfaceData>().is_some_and(|d| !d.lock().unwrap().pending_configures().is_empty())
    })
}

impl WindowManager {
    /// A window on screen that has not answered a configure yet (focus,
    /// a size, a state): the screen is not settled until it draws for it
    /// (`nova-ctl settle`). A slow client on a busy machine answers well
    /// after NovaOS's own frames for the change. Only shown windows: one
    /// out of sight may wait for frames it gets only when it shows.
    /// Window `id` is on screen and has yet to draw for a configure.
    pub fn awaits_answer(&self, id: WindowId) -> bool {
        self.synced.iter().any(|&(s, _)| s == id) && self.windows.get(&id).and_then(|w| w.toplevel()).is_some_and(awaits_answer)
    }

    /// An xdg acknowledgement can precede the surface commit applying it.
    /// A screenshot gesture must wait for both, including a queued resize.
    pub(crate) fn committed_for_input(&self, id: WindowId) -> bool {
        let Some(w) = self.window(id) else { return false };
        if !crate::xwayland::drawn(w) || self.sizes().unsynced(id).is_some() {
            return false;
        }
        w.toplevel().is_none_or(|t| with_states(t.wl_surface(), |states| {
            states.data_map.get::<XdgToplevelSurfaceData>().is_some_and(|d| {
                let d = d.lock().unwrap();
                d.current_serial.is_some() && d.current_serial == d.configure_serial && d.pending_configures().is_empty()
            })
        }))
    }

    pub fn shown_awaiting_answer(&self) -> Option<WindowId> {
        self.synced.iter().map(|&(id, _)| id).find(|id| self.windows.get(id).and_then(|w| w.toplevel()).is_some_and(awaits_answer))
    }
}

/// Send `t` what is pending for it, unless that waits for its first answer.
pub fn send_pending(t: &ToplevelSurface) {
    if answered(t) {
        t.send_pending_configure();
    }
}

impl NovaState {
    /// `surface` answered a configure: if it is a toplevel with changes held
    /// for that answer, they go out now — its size through
    /// [`crate::windows::wm::WindowManager::reconfigure`], which remembers what it asked, and the
    /// rest (focus, decoration) as they are pending.
    pub fn configure_answered(&mut self, surface: &WlSurface) {
        let Some(id) = self.wm.window_id(surface) else { return };
        let Some(toplevel) = self.wm.window(id).and_then(|w| w.toplevel()).cloned() else { return };
        if !toplevel.has_pending_changes() {
            return;
        }
        tracing::debug!(id = id.0, "configure held for the first answer goes out");
        self.wm.reconfigure(id);
        toplevel.send_pending_configure();
    }
}
