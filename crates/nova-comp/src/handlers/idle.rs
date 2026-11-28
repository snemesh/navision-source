// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! ext_idle_notify_v1 and zwp_idle_inhibit_v1: idle daemons (screen locker,
//! dimming) learn when the user stopped touching keyboard and pointer, each
//! with its own timeout; a video player or a presentation keeps the session
//! awake with an inhibitor — but only while its window is on screen.

use super::root_surface;
use crate::state::NovaState;
use smithay::{
    delegate_idle_inhibit, delegate_idle_notify,
    desktop::find_popup_root_surface,
    reexports::wayland_server::{protocol::wl_surface::WlSurface, Resource},
    wayland::{
        idle_inhibit::IdleInhibitHandler,
        idle_notify::{IdleNotifierHandler, IdleNotifierState},
        seat::WaylandFocus,
    },
};

impl IdleNotifierHandler for NovaState {
    fn idle_notifier_state(&mut self) -> &mut IdleNotifierState<Self> {
        &mut self.protocols.idle_notifier
    }
}
delegate_idle_notify!(NovaState);

impl IdleInhibitHandler for NovaState {
    fn inhibit(&mut self, surface: WlSurface) {
        self.protocols.idle_inhibitors.insert(surface);
    }

    fn uninhibit(&mut self, surface: WlSurface) {
        self.protocols.idle_inhibitors.remove(&surface);
    }
}
delegate_idle_inhibit!(NovaState);

impl NovaState {
    /// Run once per loop iteration. Input since the last report restarts the
    /// idle timers once, however many events came (re-arming a timer per
    /// pointer event would be wasted work); inhibitors count only while
    /// their window is on the active desktop.
    pub fn refresh_idle(&mut self) {
        if self.input.last_input() > self.protocols.idle_reported {
            self.protocols.idle_reported = self.input.last_input();
            self.protocols.idle_notifier.notify_activity(&self.seat);
        }
        if self.protocols.idle_inhibitors.is_empty() {
            self.protocols.idle_notifier.set_is_inhibited(false);
            return;
        }
        self.protocols.idle_inhibitors.retain(|s| s.is_alive());
        let inhibited = self.protocols.idle_inhibitors.iter().any(|s| self.surface_shown(s));
        self.protocols.idle_notifier.set_is_inhibited(inhibited);
    }

    /// A shown window keeps the session awake (a video, a presentation):
    /// someone may be watching, though no key is pressed.
    pub fn idle_inhibited(&self) -> bool {
        self.protocols.idle_inhibitors.iter().any(|s| s.is_alive() && self.surface_shown(s))
    }

    /// The surface belongs to a window on the active desktop, or to one of its popups.
    fn surface_shown(&self, surface: &WlSurface) -> bool {
        let mut root = root_surface(surface);
        if let Some(popup) = self.protocols.popups.find_popup(&root) {
            match find_popup_root_surface(&popup) {
                Ok(toplevel) => root = toplevel,
                Err(_) => return false,
            }
        }
        // Any window surface, X11 ones from Xwayland included.
        self.wm.space().elements().any(|w| w.wl_surface().is_some_and(|s| *s == root))
    }
}
