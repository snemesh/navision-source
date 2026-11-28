// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What [`WindowManager`] lends its neighbours: the domain, the outputs and
//! the client windows with their surfaces. A window is tracked here once
//! the domain opened it and dropped together with its place in the space,
//! so the maps and the space never disagree about which windows exist.

use super::{Head, WindowManager};
use nova_core::{Desktop, WindowId};
use smithay::{
    desktop::{Space, Window},
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point},
};

impl WindowManager {
    /// The domain: outputs, desktops, windows and their places.
    pub fn desktop(&self) -> &Desktop {
        &self.desktop
    }

    /// The domain, to change through its commands (`Desktop::apply`); the
    /// effects they return are carried out by [`crate::state::NovaState::run_effects`].
    pub fn desktop_mut(&mut self) -> &mut Desktop {
        &mut self.desktop
    }

    /// Every output a backend made; the first is the primary one.
    pub fn heads(&self) -> &[Head] {
        &self.heads
    }

    /// The sizes asked of windows that have not drawn them yet ([`crate::windows::resize`]).
    pub fn sizes(&self) -> &crate::windows::resize::WindowSizes {
        &self.sizes
    }

    pub fn sizes_mut(&mut self) -> &mut crate::windows::resize::WindowSizes {
        &mut self.sizes
    }

    /// Client windows where they are drawn, for hit testing and frame callbacks.
    pub fn space(&self) -> &Space<Window> {
        &self.space
    }

    /// The windows drawn on `output`: those overlapping it. With one
    /// output, every window shown. The frame callbacks and presentation
    /// feedback of a frame go to them, and the planes of a monitor take
    /// them (`backend/udev/scanout`).
    pub fn windows_on<'a>(&'a self, output: &'a smithay::output::Output) -> impl Iterator<Item = &'a Window> + 'a {
        let single = self.heads.len() <= 1;
        let geo = self.space.output_geometry(output);
        self.space.elements().filter(move |w| single || geo.zip(self.space.element_bbox(w)).is_some_and(|(o, b)| o.overlaps(b)))
    }

    /// A fullscreen window shows on `output` (its shown desktop's): a
    /// game, a video, an X11 app as much as a Wayland one — what variable
    /// refresh follows (`outputs/vrr.rs`).
    pub fn fullscreen_on(&self, output: nova_core::OutputId) -> bool {
        self.desktop().output_placements(output).iter().any(|p| p.fullscreen)
    }

    /// The client window of domain window `id`.
    pub fn window(&self, id: WindowId) -> Option<&Window> {
        self.windows.get(&id)
    }

    /// Every client window with its domain id, in no order.
    pub fn windows(&self) -> impl Iterator<Item = (WindowId, &Window)> {
        self.windows.iter().map(|(id, w)| (*id, w))
    }

    /// The domain opened `id` for a client's `window`.
    pub fn track(&mut self, id: WindowId, window: Window) {
        self.windows.insert(id, window);
    }

    /// `surface` is the toplevel of window `id` (an X11 window gets it once
    /// its content arrives).
    pub fn name_surface(&mut self, surface: WlSurface, id: WindowId) {
        self.surfaces.insert(surface, id);
    }

    /// Window `id` is gone: its surfaces, the window and its place in the space.
    pub fn untrack(&mut self, id: WindowId) {
        self.surfaces.retain(|_, w| *w != id);
        if let Some(w) = self.windows.remove(&id) {
            self.space.unmap_elem(&w);
        }
    }

    /// X11 windows outside the domain (menus, tooltips, drag icons), bottom
    /// to top, each with the window it is drawn above (`None`: above everything).
    pub fn unmanaged(&self) -> &[(Window, Option<WindowId>)] {
        &self.unmanaged
    }

    /// An unmanaged window shows `at` (it is put on top when new).
    pub fn place_unmanaged(&mut self, window: Window, at: Point<i32, Logical>) {
        self.space.map_element(window, at, false);
    }

    /// A new unmanaged window above `parent`, shown `at`.
    pub fn add_unmanaged(&mut self, window: Window, parent: Option<WindowId>, at: Point<i32, Logical>) {
        self.space.map_element(window.clone(), at, false);
        self.unmanaged.push((window, parent));
    }

    /// The first unmanaged window `is` picks goes. Returns whether one did.
    pub fn remove_unmanaged(&mut self, is: impl Fn(&Window) -> bool) -> bool {
        let Some(i) = self.unmanaged.iter().position(|(w, _)| is(w)) else { return false };
        let (w, _) = self.unmanaged.remove(i);
        self.space.unmap_elem(&w);
        true
    }

    /// Xwayland is gone: so are the windows outside the domain.
    pub fn clear_unmanaged(&mut self) {
        for (w, _) in std::mem::take(&mut self.unmanaged) {
            self.space.unmap_elem(&w);
        }
    }

    /// Every window that is not on an output of the scale it was last told
    /// hears its output's scale (a surface without a fractional-scale
    /// object keeps it for later).
    pub fn update_fractional_scale(&mut self) {
        let ids: Vec<_> = self.windows.keys().copied().collect();
        for id in ids {
            let scale = self.window_scale(id);
            if self.scales.get(&id) == Some(&scale) {
                continue;
            }
            self.scales.insert(id, scale);
            self.windows[&id].with_surfaces(|_, states| smithay::wayland::fractional_scale::with_fractional_scale(states, |s| s.set_preferred_scale(scale)));
        }
        self.scales.retain(|id, _| self.windows.contains_key(id));
    }
}
