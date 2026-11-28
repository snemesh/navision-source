// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! wlr-layer-shell: panels, docks, launchers, notifications and wallpapers
//! of other programs ([`crate::windows::layers`] decides where they go and who gets
//! the input), and the popups they open.

use crate::state::NovaState;
use smithay::{
    delegate_layer_shell,
    desktop::{find_popup_root_surface, get_popup_toplevel_coords, layer_map_for_output, LayerSurface, PopupKind, WindowSurfaceType},
    output::Output,
    reexports::wayland_server::protocol::wl_output::WlOutput,
    wayland::shell::{
        wlr_layer::{Layer, LayerSurface as WlrLayerSurface, WlrLayerShellHandler, WlrLayerShellState},
        xdg::PopupSurface,
    },
};

impl WlrLayerShellHandler for NovaState {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.protocols.layer_shell
    }

    fn new_layer_surface(&mut self, surface: WlrLayerSurface, output: Option<WlOutput>, _layer: Layer, namespace: String) {
        let output = output.as_ref().and_then(Output::from_resource);
        self.add_layer(LayerSurface::new(surface, namespace), output);
    }

    fn new_popup(&mut self, _parent: WlrLayerSurface, popup: PopupSurface) {
        self.unconstrain_layer_popup(&popup);
    }

    fn layer_destroyed(&mut self, surface: WlrLayerSurface) {
        self.remove_layer(surface.wl_surface());
    }
}
delegate_layer_shell!(NovaState);

impl NovaState {
    /// Keep a layer surface's popup (a panel's menu) inside its output.
    /// Returns whether its parent is a layer surface.
    pub fn unconstrain_layer_popup(&self, popup: &PopupSurface) -> bool {
        let Ok(root) = find_popup_root_surface(&PopupKind::Xdg(popup.clone())) else { return false };
        let Some(head) = self.wm.heads().iter().find(|h| layer_map_for_output(&h.output).layer_for_surface(&root, WindowSurfaceType::TOPLEVEL).is_some()) else {
            return false;
        };
        let map = layer_map_for_output(&head.output);
        let Some(layer) = map.layer_for_surface(&root, WindowSurfaceType::TOPLEVEL) else { return false };
        let Some(origin) = crate::windows::layers::layer_origin(&map, layer) else { return true };
        let s = self.wm.screen(head.id);
        let mut target = smithay::utils::Rectangle::from_size((s.w.round() as i32, s.h.round() as i32).into());
        // Relative to the popup's parent: the layer surface or a popup of it.
        target.loc -= origin;
        target.loc -= get_popup_toplevel_coords(&PopupKind::Xdg(popup.clone()));
        popup.with_pending_state(|state| {
            state.geometry = state.positioner.get_unconstrained_geometry(target);
        });
        true
    }
}
