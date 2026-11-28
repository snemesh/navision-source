// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! xdg_system_bell_v1: the terminal bell and "you cannot do that" beeps.
//! NovaOS has no sound theme yet, so the bell is only logged; the global
//! still matters, since without it apps fall back to their own beeping.

use crate::state::NovaState;
use smithay::{
    delegate_xdg_system_bell, reexports::wayland_server::protocol::wl_surface::WlSurface,
    wayland::xdg_system_bell::XdgSystemBellHandler,
};

impl XdgSystemBellHandler for NovaState {
    fn ring(&mut self, surface: Option<WlSurface>) {
        let window = surface.and_then(|s| self.wm.window_id(&super::root_surface(&s)));
        tracing::debug!(?window, "system bell");
    }
}
delegate_xdg_system_bell!(NovaState);
