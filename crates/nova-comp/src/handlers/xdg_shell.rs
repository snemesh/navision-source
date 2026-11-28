// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use crate::frame::clock::Redraw;
use crate::{state::NovaState, windows::wm::WindowManager};
use nova_core::{Command, WindowId, WindowState};
use nova_shell_ui::Edge;
use smithay::{
    delegate_xdg_shell,
    desktop::{find_popup_root_surface, get_popup_toplevel_coords, PopupKeyboardGrab, PopupKind, PopupManager, PopupPointerGrab, PopupUngrabStrategy, Window},
    input::{pointer::Focus, Seat},
    output::Output,
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel,
        wayland_server::{
            protocol::{wl_output, wl_seat, wl_surface::WlSurface},
            Resource,
        },
    },
    utils::Serial,
    wayland::{
        compositor::with_states,
        shell::xdg::{Configure, PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState, XdgToplevelSurfaceData},
    },
};

impl XdgShellHandler for NovaState {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.protocols.xdg_shell
    }

    fn ack_configure(&mut self, surface: WlSurface, _: Configure) {
        self.configure_answered(&surface);
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        let wl_surface = surface.wl_surface().clone();
        let testing = self.testing_surface(&wl_surface);
        let workspace = if testing { self.testing_workspace() } else { self.wm.desktop().active_workspace() };
        let window = Window::new_wayland_window(surface);
        // On a tiled desktop the others glide aside for it.
        self.gliding(|s| {
            let (id, mut fx) = s.wm.desktop_mut().open_on_workspace("", "", None, workspace);
            // A client draws its own frame until it binds xdg-decoration
            // (handlers/decoration.rs), usually before its first commit; one
            // that binds later is configured again with room for our title bar.
            fx.extend(s.wm.desktop_mut().apply(Command::SetDecorated { id, decorated: false }));
            if testing { s.mark_testing_window(id); }
            s.wm.track(id, window);
            s.wm.name_surface(wl_surface, id);
            s.run_effects(fx);
        });
        if workspace == self.wm.desktop().active_workspace() && self.settings.autotile() && !self.wm.desktop().is_tiled() {
            self.exec(Command::ToggleTiling);
        }
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        let Some(id) = self.wm.window_id(surface.wl_surface()) else { return };
        self.forget_testing_window(id);
        self.window_closing(id);
        self.pins_window_closed(id);
        self.wm.set_strip(id, None);
        self.wm.sizes_mut().forget(id);
        self.wm.untrack(id);
        self.claude_desks.closed(id, crate::session::claude_desks::runs_claude);
        self.layout_closed(id);
        crate::settings_page::accounts::window_closed(self);
        // On a tiled desktop the others glide into its room.
        self.gliding(|s| {
            let fx = s.wm.desktop_mut().closed(id);
            s.run_effects(fx);
        });
    }

    fn title_changed(&mut self, surface: ToplevelSurface) {
        let Some(id) = self.wm.window_id(surface.wl_surface()) else { return };
        let title = toplevel_attr(&surface, |d| d.title.clone()).flatten().unwrap_or_default();
        let fx = self.wm.desktop_mut().apply(Command::SetTitle { id, title });
        self.run_effects(fx);
        self.media_title(id);
    }

    /// A dialog names its window (`set_parent`, or xdg-foreign's
    /// `set_parent_of` for one of another client): it goes over it.
    fn parent_changed(&mut self, surface: ToplevelSurface) {
        let Some(id) = self.wm.window_id(surface.wl_surface()) else { return };
        let parent = surface.parent().and_then(|p| self.wm.window_id(&p));
        self.exec(Command::SetParent { id, parent });
    }

    fn app_id_changed(&mut self, surface: ToplevelSurface) {
        self.frame.redraw(Redraw::Windows);
        let Some(id) = self.wm.window_id(surface.wl_surface()) else { return };
        let app_id = self.sync_app_id(id, &surface);
        tracing::debug!(app_id, "app id changed");
        // The journal names a client cut off by its window's app id (`programs::wire`).
        if let Some(client) = surface.wl_surface().client() {
            if let Some(data) = client.get_data::<crate::state::ClientState>() {
                data.wire.named(&app_id);
            }
        }
        if nova_apps::launched_by("claude", &app_id) {
            self.claude_window(id, &surface);
        } else {
            // A window that came back after a restart goes back to its place.
            self.layout_window(id, &surface);
            // A terminal asked for as a tab joins its window.
            self.tab_window_named(id);
        }
        self.place_testing_window(id);
        self.pins_window_opened(id);
        // «Мониторинг» on a desktop of its own after the others.
        if crate::windows::own_desk::wants(&app_id) {
            self.exec(Command::OwnDesk(id));
        }
        // Whatever opened, a password window on the screen stays in front.
        self.password_window_in_front();
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        self.set_maximized(&surface, true);
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        self.set_maximized(&surface, false);
    }

    /// The app's own «—» (Chrome, GTK and other windows that draw their frame).
    fn minimize_request(&mut self, surface: ToplevelSurface) {
        if let Some(id) = self.wm.window_id(surface.wl_surface()) {
            self.exec(Command::Minimize(id));
        }
    }

    fn fullscreen_request(&mut self, surface: ToplevelSurface, output: Option<wl_output::WlOutput>) {
        // A client may name the monitor to cover: the window goes there first.
        let wanted = output.as_ref().and_then(Output::from_resource).and_then(|o| self.wm.head_of(&o).map(|h| h.id));
        if let (Some(id), Some(output)) = (self.wm.window_id(surface.wl_surface()), wanted) {
            self.exec(Command::MoveToOutput { id, output });
        }
        self.set_fullscreen(&surface, true);
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        self.set_fullscreen(&surface, false);
    }

    fn new_popup(&mut self, surface: PopupSurface, _positioner: PositionerState) {
        if !self.unconstrain_layer_popup(&surface) {
            self.wm.unconstrain_popup(&surface);
        }
        if let Err(err) = self.protocols.popups.track_popup(PopupKind::Xdg(surface)) {
            tracing::warn!(?err, "cannot track popup");
        }
    }

    fn reposition_request(&mut self, surface: PopupSurface, positioner: PositionerState, token: u32) {
        surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
            state.positioner = positioner;
        });
        if !self.unconstrain_layer_popup(&surface) {
            self.wm.unconstrain_popup(&surface);
        }
        surface.send_repositioned(token);
    }

    /// A client-side decorated window is dragged by its own header bar.
    fn move_request(&mut self, surface: ToplevelSurface, _seat: wl_seat::WlSeat, serial: Serial) {
        let Some(id) = self.wm.grabbable(&surface) else { return };
        let Some(start) = self.client_grab_start(surface.wl_surface(), serial) else { return };
        self.begin_move(id, start, serial);
    }

    /// ... and resized by its own edges (usually in its shadow).
    fn resize_request(
        &mut self,
        surface: ToplevelSurface,
        _seat: wl_seat::WlSeat,
        serial: Serial,
        edges: xdg_toplevel::ResizeEdge,
    ) {
        let (Some(id), Some(edge)) = (self.wm.grabbable(&surface), resize_edge(edges)) else { return };
        let Some(start) = self.client_grab_start(surface.wl_surface(), serial) else { return };
        self.begin_resize(id, edge, start, serial);
    }

    /// A menu takes the pointer and keyboard until it is dismissed: keys go
    /// to the topmost popup, and a click outside the menus closes them all
    /// (xdg_popup.popup_done), as on every other desktop.
    fn grab(&mut self, surface: PopupSurface, seat: wl_seat::WlSeat, serial: Serial) {
        let Some(seat) = Seat::<NovaState>::from_resource(&seat) else { return };
        let popup = PopupKind::Xdg(surface);
        let Ok(root) = find_popup_root_surface(&popup) else { return };
        // While locked only the lock surface may take input.
        if self.lock.hides_desktop() {
            let _ = PopupManager::dismiss_popup(&root, &popup);
            return;
        }
        // Only the client the user is working with may grab: Smithay checks
        // no serial, so a client in the background could otherwise take the
        // keyboard with a popup and a made-up one.
        let keyboard = seat.get_keyboard().and_then(|k| k.current_focus()).and_then(|s| s.client());
        let pointer = seat.get_pointer().and_then(|p| p.current_focus()).and_then(|s| s.client());
        if !root.client().is_some_and(|owner| may_grab(&owner, keyboard.as_ref(), pointer.as_ref())) {
            tracing::debug!("popup grab refused: its client has neither the keyboard nor the pointer");
            let _ = PopupManager::dismiss_popup(&root, &popup);
            return;
        }
        let Ok(mut grab) = self.protocols.popups.grab_popup(root, popup, &seat, serial) else { return };
        // Over another grab, it must extend that one (a submenu).
        let held = grab.previous_serial().unwrap_or(serial);
        // Both are asked before either is given: a grab turned down for the
        // pointer (another grab holds it — a button still down) must not
        // leave the keyboard's behind. That one lasts while the client keeps
        // its dismissed popup and hears no change of focus, a locker's
        // included: the keys typed to unlock went to the client.
        let (keyboard, pointer) = (seat.get_keyboard(), seat.get_pointer());
        let pointer_held = grab.previous_serial().unwrap_or_else(|| grab.serial());
        let taken = keyboard.as_ref().is_some_and(|k| k.is_grabbed() && !(k.has_grab(serial) || k.has_grab(held)))
            || pointer.as_ref().is_some_and(|p| p.is_grabbed() && !(p.has_grab(serial) || p.has_grab(pointer_held)));
        if taken {
            grab.ungrab(PopupUngrabStrategy::All);
            return;
        }
        if let Some(keyboard) = keyboard {
            keyboard.set_focus(self, grab.current_grab(), serial);
            keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
        }
        if let Some(pointer) = pointer {
            pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
        }
    }
}
delegate_xdg_shell!(NovaState);

/// A popup of `owner`'s may grab the keyboard and pointer only while that
/// client has the keyboard (a menu opened by a key) or the pointer (one
/// opened by a click, also on a panel that never takes the keyboard).
fn may_grab<C: PartialEq>(owner: &C, keyboard: Option<&C>, pointer: Option<&C>) -> bool {
    keyboard == Some(owner) || pointer == Some(owner)
}

/// Our frame edge for an xdg-shell resize edge.
fn resize_edge(edges: xdg_toplevel::ResizeEdge) -> Option<Edge> {
    use xdg_toplevel::ResizeEdge as R;
    Some(match edges {
        R::Top => Edge::Top,
        R::Bottom => Edge::Bottom,
        R::Left => Edge::Left,
        R::Right => Edge::Right,
        R::TopLeft => Edge::TopLeft,
        R::TopRight => Edge::TopRight,
        R::BottomLeft => Edge::BottomLeft,
        R::BottomRight => Edge::BottomRight,
        _ => return None,
    })
}

fn toplevel_attr<T>(surface: &ToplevelSurface, f: impl FnOnce(&smithay::wayland::shell::xdg::XdgToplevelSurfaceRoleAttributes) -> T) -> Option<T> {
    with_states(surface.wl_surface(), |states| {
        states.data_map.get::<XdgToplevelSurfaceData>().map(|d| f(&d.lock().unwrap()))
    })
}

impl NovaState {
    /// Copy the client's app id into the domain, which the frame, the dock
    /// and the terminal checks read without locking the toplevel's state.
    /// Returns the id.
    pub fn sync_app_id(&mut self, id: WindowId, surface: &ToplevelSurface) -> String {
        let app_id = toplevel_attr(surface, |d| d.app_id.clone()).flatten().unwrap_or_default();
        let fx = self.wm.desktop_mut().apply(Command::SetAppId { id, app_id: app_id.clone() });
        self.run_effects(fx);
        app_id
    }

    fn set_maximized(&mut self, surface: &ToplevelSurface, want: bool) {
        let Some(id) = self.wm.window_id(surface.wl_surface()) else { return };
        // While fullscreen, this decides what the window returns to.
        let is = self.wm.desktop().window(id).is_some_and(|w| {
            w.state == WindowState::Maximized || (w.state == WindowState::Fullscreen && w.restore == WindowState::Maximized)
        });
        self.set_state(surface, is != want, Command::ToggleMaximize(id));
    }

    fn set_fullscreen(&mut self, surface: &ToplevelSurface, want: bool) {
        let Some(id) = self.wm.window_id(surface.wl_surface()) else { return };
        let is = self.wm.desktop().window(id).is_some_and(|w| w.state == WindowState::Fullscreen);
        self.set_state(surface, is != want, Command::ToggleFullscreen(id));
    }

    fn set_state(&mut self, surface: &ToplevelSurface, toggle: bool, cmd: Command) {
        if toggle {
            self.exec(cmd);
        } else {
            // The protocol requires a configure in reply even when nothing
            // changes (after the window's first answer, `wm::answer`).
            crate::windows::wm::send_pending(surface);
        }
    }
}

impl WindowManager {
    /// The window a client asked to move or resize, unless it is fullscreen
    /// and has nowhere to go.
    fn grabbable(&self, surface: &ToplevelSurface) -> Option<nova_core::WindowId> {
        let id = self.window_id(surface.wl_surface())?;
        let fullscreen = self.desktop().window(id).is_some_and(|w| w.state == WindowState::Fullscreen);
        (!fullscreen).then_some(id)
    }

    /// Keep popups (menus, tooltips) inside the output of their window.
    fn unconstrain_popup(&self, popup: &PopupSurface) {
        let Ok(root) = find_popup_root_surface(&PopupKind::Xdg(popup.clone())) else { return };
        let Some(id) = self.window_id(&root) else { return };
        let Some(window) = self.window(id) else { return };
        let output = self.desktop().window(id).and_then(|w| self.head(w.output)).map(|h| &h.output);
        let (Some(output), Some(window_geo)) = (output, self.space().element_geometry(window)) else {
            return;
        };
        let Some(mut target) = self.space().output_geometry(output) else { return };
        target.loc -= get_popup_toplevel_coords(&PopupKind::Xdg(popup.clone()));
        target.loc -= window_geo.loc;
        popup.with_pending_state(|state| {
            state.geometry = state.positioner.get_unconstrained_geometry(target);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_resize_edges_map_to_frame_edges() {
        assert_eq!(resize_edge(xdg_toplevel::ResizeEdge::Top), Some(Edge::Top));
        assert_eq!(resize_edge(xdg_toplevel::ResizeEdge::BottomRight), Some(Edge::BottomRight));
        assert_eq!(resize_edge(xdg_toplevel::ResizeEdge::None), None);
    }

    #[test]
    fn only_the_client_in_use_grabs_with_a_popup() {
        let (app, panel, background) = (1, 2, 3);
        assert!(may_grab(&app, Some(&app), None), "a menu opened from the keyboard");
        assert!(may_grab(&panel, Some(&app), Some(&panel)), "a panel menu opened by a click");
        assert!(!may_grab(&background, Some(&app), Some(&panel)), "a client in the background");
        assert!(!may_grab(&background, None, None));
    }
}
