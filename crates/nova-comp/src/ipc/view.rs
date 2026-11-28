// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the control socket's pure request handling ([`super::handle`])
//! sees of the compositor: the desktop, the outputs with their modes, the
//! shortcuts, the looks there are and what a window is made of.

use super::handle::{self, View};
use crate::state::NovaState;
use nova_core::{Desktop, WindowId};
use nova_ipc::OutputInfo;

impl View for NovaState {
    fn testing_window(&self, id: WindowId) -> bool {
        self.is_testing_window(id)
    }

    fn desktop(&self) -> &Desktop {
        self.wm.desktop()
    }

    fn shell_hits(&self) -> Vec<nova_ipc::ShellHit> {
        use nova_shell_ui::Action;
        let mut out = Vec::new();
        for (output, scene) in self.shell.scenes() {
            let s = self.wm.screen(*output);
            for h in &scene.hits {
                // Covers, not buttons: a window's own area, the layers, the clicks that close a panel.
                if matches!(h.action, Action::Noop | Action::Client(_) | Action::Layers(_)) || h.rect.w >= s.w && h.rect.h >= s.h {
                    continue;
                }
                let action = format!("{:?}", h.action);
                // What a person is told of it, when a click at its centre reaches it.
                let (cx, cy) = (h.rect.x + h.rect.w / 2.0, h.rect.y + h.rect.h / 2.0);
                let reached = scene.hits_at(cx, cy).find(|a| !matches!(a, Action::Layers(_))).is_some_and(|a| a == &h.action);
                let (role, label) = reached.then(|| nova_shell_ui::access::describe(scene, h.rect, &h.action)).flatten().map_or_else(Default::default, |(r, l)| (r.atspi().to_owned(), l));
                let checked = nova_shell_ui::access::checked(scene, h.rect);
                let (x, y) = (f64::from(h.rect.x + s.x), f64::from(h.rect.y + s.y));
                out.push(nova_ipc::ShellHit { x, y, w: f64::from(h.rect.w), h: f64::from(h.rect.h), action, role, label, checked });
            }
        }
        // The Settings app's, over its window, as the panel's were.
        out.extend(self.ipc_app_hits());
        out
    }

    fn app_id(&self, id: WindowId) -> String {
        self.wm.app_id(id).to_owned()
    }

    fn outputs(&self) -> Vec<OutputInfo> {
        let d = self.wm.desktop();
        let monitors = self.monitors();
        self.wm
            .heads()
            .iter()
            .filter_map(|h| {
                let o = d.output(h.id)?;
                let s = o.screen();
                let monitor = monitors.iter().find(|m| m.output == o.name);
                Some(OutputInfo {
                    name: o.name.clone(),
                    width: s.w,
                    height: s.h,
                    scale: h.output.current_scale().fractional_scale(),
                    refresh_mhz: h.output.current_mode().map_or(0, |m| m.refresh),
                    work_area: handle::frame(o.config().work_area),
                    x: s.x,
                    y: s.y,
                    active: h.id == d.active_output(),
                    workspace: o.active_workspace() + 1,
                    make: monitor.map(|m| m.identity.make.clone()).unwrap_or_default(),
                    model: monitor.map(|m| m.identity.model.clone()).unwrap_or_default(),
                    serial: monitor.map(|m| m.identity.serial.clone()).unwrap_or_default(),
                    modes: monitor.map_or_else(Vec::new, |m| {
                        m.modes
                            .iter()
                            .enumerate()
                            .map(|(i, mode)| nova_ipc::ModeInfo {
                                width: mode.size.0,
                                height: mode.size.1,
                                refresh_mhz: mode.refresh_mhz,
                                preferred: mode.preferred,
                                current: m.current == Some(i),
                            })
                            .collect()
                    }),
                    vrr: monitor.and_then(|m| match m.vrr {
                        crate::outputs::control::Vrr::Unsupported => None,
                        crate::outputs::control::Vrr::Off => Some(false),
                        crate::outputs::control::Vrr::On => Some(true),
                    }),
                    vrr_policy: monitor.filter(|m| m.vrr != crate::outputs::control::Vrr::Unsupported).map(|m| m.vrr_policy.name().to_owned()),
                    transform: crate::outputs::turn::name(h.output.current_transform()).to_owned(),
                })
            })
            .collect()
    }

    fn shortcuts(&self) -> Vec<nova_ipc::ShortcutInfo> {
        self.input.keymap().list()
    }

    fn shortcut_config(&self) -> &crate::keyboard::keymap::Config {
        self.settings.shortcuts()
    }
    fn wallpapers(&self) -> Vec<String> {
        self.shell.theme().wallpapers.iter().map(|w| w.id.clone()).collect()
    }
    fn accents(&self) -> Vec<String> {
        self.shell.base().accents.iter().map(|a| a.id.clone()).collect()
    }

    fn pid(&self, id: WindowId) -> Option<u32> {
        self.window_pid(id)
    }

    fn strip(&self, id: WindowId) -> bool {
        self.wm.strip(id).is_some()
    }

    /// Its surface has a buffer (an X11 window's once Xwayland gave it one).
    fn drawn(&self, id: WindowId) -> bool {
        use smithay::wayland::seat::WaylandFocus;
        self.wm.window(id).and_then(|w| w.wl_surface()).is_some_and(|s| crate::windows::layers::has_buffer(&s))
    }

    /// The surface tree's bounding box, from the window geometry's corner.
    fn surface(&self, id: WindowId) -> Option<nova_core::Rect> {
        let w = self.wm.window(id)?;
        let (bbox, geometry) = (w.bbox(), w.geometry());
        let at = bbox.loc - geometry.loc;
        Some(nova_core::Rect::new(at.x as f32, at.y as f32, bbox.size.w as f32, bbox.size.h as f32))
    }
}
