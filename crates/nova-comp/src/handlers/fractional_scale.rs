// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! wp_fractional_scale_v1: tells clients the exact scale of the output (1.5,
//! 1.25…), so they render at that size and hand a matching buffer over a
//! viewport instead of rendering at 2× and being scaled down blurry.
//! wl_output only knows whole numbers.
//!
//! A surface prefers the scale of the output it belongs to: a window's is
//! the output whose workspace holds it, a layer surface's the one it was
//! placed on. It is sent when a client asks, and again whenever the window
//! lands on an output of another scale or an output's scale changes.

use crate::state::NovaState;
use smithay::{
    delegate_fractional_scale,
    desktop::{layer_map_for_output, WindowSurfaceType},
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    wayland::{
        compositor::with_states,
        fractional_scale::{with_fractional_scale, FractionalScaleHandler},
    },
};

impl FractionalScaleHandler for NovaState {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        let scale = self.surface_scale(&surface);
        with_states(&surface, |states| with_fractional_scale(states, |s| s.set_preferred_scale(scale)));
    }
}
delegate_fractional_scale!(NovaState);

impl NovaState {
    /// The scale of the output a surface belongs to; the active output's
    /// for one that belongs to none yet.
    fn surface_scale(&self, surface: &WlSurface) -> f64 {
        let root = self.protocols.surface_root(surface);
        if let Some(id) = self.wm.window_id(&root) {
            return self.wm.window_scale(id);
        }
        for head in self.wm.heads() {
            if layer_map_for_output(&head.output).layer_for_surface(&root, WindowSurfaceType::ALL).is_some() {
                return head.output.current_scale().fractional_scale();
            }
        }
        self.wm.output_scale(self.wm.desktop().active_output())
    }
}
