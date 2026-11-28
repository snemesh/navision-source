// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! X11 windows (from Xwayland, see `crate::xwayland`) in NovaOS's window
//! management.
//!
//! - A normal X11 window joins the domain as an xdg toplevel does: a
//!   desktop, focus, tiling, maximize, fullscreen, closing (WM_DELETE_WINDOW),
//!   and NovaOS's frame unless `_MOTIF_WM_HINTS` asks for no decorations
//!   (then it draws its own, like a client-side decorated Wayland window).
//!   Its class becomes the app id (dock, `nova-ctl windows`), its name the
//!   title. The X11 window is kept exactly where the domain draws it: X11
//!   apps place their menus from where they think they are.
//!   One that names another (WM_TRANSIENT_FOR) is a dialog of it, kept
//!   over it as a Wayland dialog is.
//! - Override-redirect windows (menus, tooltips, drag icons) and windows
//!   typed as menus, tooltips, notifications or splash screens stay out of
//!   the domain: they are drawn where they put themselves, above the window
//!   they belong to.
//! - Clipboard and primary selection go both ways through Smithay's XWM.

use crate::frame::clock::Redraw;
use crate::{windows::decor::{self, Decor}, state::NovaState, windows::wm::WindowManager};
use nova_core::{Command, Rect, WindowId, WindowState};
use nova_shell_ui::Edge;
use smithay::{
    delegate_xwayland_shell,
    desktop::{space::RenderZindex, Window},
    input::pointer::GrabStartData,
    reexports::wayland_server::{protocol::wl_surface::WlSurface, Resource},
    utils::{Logical, Rectangle, SERIAL_COUNTER},
    wayland::{
        selection::{
            data_device::{
                clear_data_device_selection, current_data_device_selection_userdata, request_data_device_client_selection,
                set_data_device_selection,
            },
            primary_selection::{
                clear_primary_selection, current_primary_selection_userdata, request_primary_client_selection, set_primary_selection,
            },
            SelectionTarget,
        },
        xwayland_shell::{XWaylandShellHandler, XWaylandShellState},
    },
    xwayland::{
        xwm::{Reorder, ResizeEdge, WmWindowProperty, WmWindowType, XwmId},
        X11Surface, X11Wm, XwmHandler,
    },
};
use std::os::fd::OwnedFd;

impl XwmHandler for NovaState {
    fn xwm_state(&mut self, xwm: XwmId) -> &mut X11Wm {
        self.xwayland.wm(xwm).expect("X11 events come from a window manager that was started")
    }

    fn new_window(&mut self, _xwm: XwmId, window: X11Surface) {
        trace_x11("new", &window);
        self.x11_window_created(&window);
    }

    fn new_override_redirect_window(&mut self, _xwm: XwmId, window: X11Surface) {
        trace_x11("new override-redirect", &window);
        self.x11_window_created(&window);
    }

    fn map_window_request(&mut self, _xwm: XwmId, window: X11Surface) {
        trace_x11("map request", &window);
        if let Err(err) = window.set_mapped(true) {
            tracing::warn!(%err, "cannot map an X11 window");
            return;
        }
        if unmanaged_type(window.window_type()) {
            self.map_unmanaged(window);
        } else {
            self.wait_first_paint(&window);
            self.manage_x11(window);
        }
    }

    fn mapped_override_redirect_window(&mut self, _xwm: XwmId, window: X11Surface) {
        trace_x11("mapped override-redirect", &window);
        self.map_unmanaged(window);
    }

    fn unmapped_window(&mut self, _xwm: XwmId, window: X11Surface) {
        trace_x11("unmapped", &window);
        self.forget_x11(&window);
    }

    fn destroyed_window(&mut self, _xwm: XwmId, window: X11Surface) {
        trace_x11("destroyed", &window);
        self.forget_x11(&window);
        self.x11_window_destroyed(window.window_id());
    }

    /// Floating windows go where they ask; the layout's windows stay. What
    /// is not ours to place (not mapped yet, menus) gets what it asks.
    fn configure_request(
        &mut self,
        _xwm: XwmId,
        window: X11Surface,
        x: Option<i32>,
        y: Option<i32>,
        w: Option<u32>,
        h: Option<u32>,
        _reorder: Option<Reorder>,
    ) {
        tracing::debug!(window = window.window_id(), ?x, ?y, ?w, ?h, managed = self.wm.x11_window(&window).is_some(), "X11 configure request");
        let Some(id) = self.wm.x11_window(&window) else {
            let mut geo = window.geometry();
            geo.loc = (x.unwrap_or(geo.loc.x), y.unwrap_or(geo.loc.y)).into();
            geo.size = (w.map_or(geo.size.w, |w| w as i32), h.map_or(geo.size.h, |h| h as i32)).into();
            if let Err(err) = window.configure(geo) {
                tracing::debug!(%err, "cannot configure an X11 window");
            }
            return;
        };
        let (Some(win), Some(frame)) = (self.wm.desktop().window(id), self.wm.desktop().frame(id)) else { return };
        let now = x11_content(frame, win.framed());
        let origin = (x.unwrap_or(now.loc.x) as f32, y.unwrap_or(now.loc.y) as f32);
        let size = (w.map_or(now.size.w, |w| w as i32), h.map_or(now.size.h, |h| h as i32));
        let frame = decor::frame_around(origin, size, Decor::of(win.framed(), false));
        self.exec(Command::RequestFrame { id, frame });
    }

    /// Override-redirect windows move themselves; managed ones only go
    /// where they are put.
    fn configure_notify(&mut self, _xwm: XwmId, window: X11Surface, geometry: Rectangle<i32, Logical>, _above: Option<u32>) {
        tracing::trace!(window = window.window_id(), ?geometry, "X11 configure notify");
        let Some(w) = self.wm.unmanaged_window(&window) else { return };
        self.wm.place_unmanaged(w, geometry.loc);
        self.frame.redraw(Redraw::Windows);
    }

    fn property_notify(&mut self, _xwm: XwmId, window: X11Surface, property: WmWindowProperty) {
        tracing::debug!(window = window.window_id(), ?property, "X11 property");
        let Some(id) = self.wm.x11_window(&window) else { return };
        let cmd = match property {
            WmWindowProperty::Title => Command::SetTitle { id, title: window.title() },
            WmWindowProperty::Class => Command::SetAppId { id, app_id: x11_app_id(&window.instance(), &window.class()) },
            // Smithay's `is_decorated`: the window decorates itself.
            WmWindowProperty::MotifHints => Command::SetDecorated { id, decorated: !window.is_decorated() },
            // A dialog of another window, or one of its own again.
            WmWindowProperty::TransientFor => Command::SetParent { id, parent: self.x11_transient_parent(&window) },
            _ => return,
        };
        let titled = matches!(cmd, Command::SetTitle { .. });
        self.exec(cmd);
        if titled {
            self.media_title(id);
        }
    }

    fn maximize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.set_x11_state(&window, WindowState::Maximized, true);
    }

    fn unmaximize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.set_x11_state(&window, WindowState::Maximized, false);
    }

    /// An X11 app iconifies itself (`WM_CHANGE_STATE` or `_NET_WM_STATE_HIDDEN`).
    fn minimize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Some(id) = self.wm.x11_window(&window) {
            self.exec(Command::Minimize(id));
        }
    }

    fn unminimize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Some(id) = self.wm.x11_window(&window).filter(|&id| self.wm.desktop().minimized(id)) {
            self.activate_window(id);
        }
    }

    fn fullscreen_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.set_x11_state(&window, WindowState::Fullscreen, true);
    }

    fn unfullscreen_request(&mut self, _xwm: XwmId, window: X11Surface) {
        self.set_x11_state(&window, WindowState::Fullscreen, false);
    }

    /// A window that draws its own frame is resized by its edges…
    fn resize_request(&mut self, _xwm: XwmId, window: X11Surface, _button: u32, edge: ResizeEdge) {
        let (Some(id), Some(start)) = (self.wm.x11_window(&window), self.x11_grab_start(&window)) else { return };
        self.begin_resize(id, resize_edge(edge), start, SERIAL_COUNTER.next_serial());
    }

    /// … and moved by its own title bar.
    fn move_request(&mut self, _xwm: XwmId, window: X11Surface, _button: u32) {
        let (Some(id), Some(start)) = (self.wm.x11_window(&window), self.x11_grab_start(&window)) else { return };
        self.begin_move(id, start, SERIAL_COUNTER.next_serial());
    }

    /// Only the X11 app the user works in reads the clipboard, as with
    /// Wayland apps.
    fn allow_selection_access(&mut self, _xwm: XwmId, _selection: SelectionTarget) -> bool {
        let focus = self.seat.get_keyboard().and_then(|k| k.current_focus());
        focus.and_then(|s| s.client()).is_some_and(|c| self.xwayland.is_client(&c))
    }

    /// An X11 app pastes what a Wayland app copied.
    fn send_selection(&mut self, _xwm: XwmId, selection: SelectionTarget, mime_type: String, fd: OwnedFd) {
        let sent = match selection {
            SelectionTarget::Clipboard => request_data_device_client_selection(&self.seat, mime_type, fd).map_err(|e| e.to_string()),
            SelectionTarget::Primary => request_primary_client_selection(&self.seat, mime_type, fd).map_err(|e| e.to_string()),
        };
        if let Err(err) = sent {
            tracing::warn!(err, ?selection, "an X11 app cannot read the selection");
        }
    }

    /// An X11 app copied: Wayland apps are offered it, on its behalf.
    fn new_selection(&mut self, _xwm: XwmId, selection: SelectionTarget, mime_types: Vec<String>) {
        self.xwayland.remember_selection(selection, None);
        let proxy = self.xwayland.proxy();
        match selection {
            SelectionTarget::Clipboard => set_data_device_selection(&self.dh, &self.seat, mime_types, proxy),
            SelectionTarget::Primary => set_primary_selection(&self.dh, &self.seat, mime_types, proxy),
        }
    }

    fn cleared_selection(&mut self, _xwm: XwmId, selection: SelectionTarget) {
        match selection {
            SelectionTarget::Clipboard => {
                let ours = current_data_device_selection_userdata(&self.seat).is_some_and(|d| self.xwayland.is_proxy(&d));
                if ours {
                    clear_data_device_selection(&self.dh, &self.seat);
                }
            }
            SelectionTarget::Primary => {
                let ours = current_primary_selection_userdata(&self.seat).is_some_and(|d| self.xwayland.is_proxy(&d));
                if ours {
                    clear_primary_selection(&self.dh, &self.seat);
                }
            }
        }
    }

    fn disconnected(&mut self, xwm: XwmId) {
        // An Xwayland stopped before reports its end late, maybe while the
        // next one is starting.
        if self.xwayland.running_wm().is_some_and(|wm| wm.id() == xwm) {
            self.xwayland_exited();
        }
        self.xwayland.wm_disconnected(xwm);
    }
}

impl XWaylandShellHandler for NovaState {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        &mut self.protocols.xwayland_shell
    }

    /// The X11 window's content arrived: it can be found under the pointer
    /// and given keyboard focus now.
    fn surface_associated(&mut self, _xwm: XwmId, surface: WlSurface, window: X11Surface) {
        if let Some(id) = self.wm.x11_window(&window) {
            self.wm.name_surface(surface, id);
            if self.wm.desktop().focused() == Some(id) {
                self.apply_focus(Some(id));
            }
        }
        self.frame.redraw(Redraw::Windows);
    }
}
delegate_xwayland_shell!(NovaState);

impl NovaState {
    fn manage_x11(&mut self, window: X11Surface) {
        if self.wm.x11_window(&window).is_some() {
            return;
        }
        let framed = !window.is_decorated();
        let geo = window.geometry();
        let size = decor::frame_size((geo.size.w, geo.size.h), Decor::of(framed, false));
        let app_id = x11_app_id(&window.instance(), &window.class());
        let parent = self.x11_transient_parent(&window);
        // On a tiled desktop the others glide aside for it.
        let id = self.gliding(|s| {
            let (id, mut fx) = s.wm.desktop_mut().open(&window.title(), &app_id, Some(size));
            if !framed {
                fx.extend(s.wm.desktop_mut().apply(Command::SetDecorated { id, decorated: false }));
            }
            tracing::info!(id = id.0, app_id, framed, "X11 window");
            if let Some(surface) = window.wl_surface() {
                s.wm.name_surface(surface, id);
            }
            s.wm.track(id, Window::new_x11_window(window));
            s.run_effects(fx);
            id
        });
        if parent.is_some() {
            self.exec(Command::SetParent { id, parent });
        }
        if self.settings.autotile() && !self.wm.desktop().is_tiled() {
            self.exec(Command::ToggleTiling);
        }
    }

    /// A window outside the domain, drawn where it put itself.
    fn map_unmanaged(&mut self, window: X11Surface) {
        if self.wm.unmanaged_window(&window).is_some() {
            return;
        }
        let parent = self.x11_parent(&window);
        let w = Window::new_x11_window(window.clone());
        // Above every window for the pointer, as it is drawn above its own.
        w.override_z_index(RenderZindex::Overlay as u8);
        self.wm.add_unmanaged(w, parent, window.geometry().loc);
        self.frame.redraw(Redraw::Windows);
    }

    /// An X11 window was unmapped or destroyed.
    fn forget_x11(&mut self, window: &X11Surface) {
        if self.wm.remove_unmanaged(|w| same_x11(w, window)) {
            self.frame.redraw(Redraw::Windows);
            return;
        }
        if let Some(id) = self.wm.x11_window(window) {
            self.close_x11(id);
        }
    }

    fn close_x11(&mut self, id: WindowId) {
        self.window_closing(id);
        self.pins_window_closed(id);
        self.wm.untrack(id);
        self.gliding(|s| {
            let fx = s.wm.desktop_mut().closed(id);
            s.run_effects(fx);
        });
    }

    /// Xwayland is gone: so are its windows. Returns how many there were.
    pub fn forget_x11_windows(&mut self) -> usize {
        self.wm.clear_unmanaged();
        let ids: Vec<WindowId> = self.wm.windows().filter(|(_, w)| w.is_x11()).map(|(id, _)| id).collect();
        for &id in &ids {
            self.close_x11(id);
        }
        self.frame.redraw(Redraw::Windows);
        ids.len()
    }

    /// The window an override-redirect window belongs to: the one it says
    /// (WM_TRANSIENT_FOR), else the topmost X11 window on screen it
    /// overlaps, else the topmost X11 window.
    fn x11_parent(&self, window: &X11Surface) -> Option<WindowId> {
        if let Some(id) = self.x11_transient_parent(window) {
            return Some(id);
        }
        let geo = window.geometry();
        let on_screen: Vec<(WindowId, Rectangle<i32, Logical>)> = self
            .wm
            .desktop()
            .placements()
            .iter()
            .rev()
            .filter_map(|p| Some((p.id, self.wm.window(p.id)?.x11_surface()?.geometry())))
            .collect();
        on_screen.iter().find(|(_, g)| g.overlaps(geo)).or(on_screen.first()).map(|(id, _)| *id)
    }

    /// The managed window an X11 window says it belongs to (WM_TRANSIENT_FOR).
    fn x11_transient_parent(&self, window: &X11Surface) -> Option<WindowId> {
        let parent = window.is_transient_for()?;
        let found = self.wm.windows().find(|(_, w)| w.x11_surface().is_some_and(|x| x.window_id() == parent || x.mapped_window_id() == Some(parent)));
        found.map(|(id, _)| id)
    }

    fn set_x11_state(&mut self, window: &X11Surface, state: WindowState, want: bool) {
        let Some(id) = self.wm.x11_window(window) else { return };
        let Some(win) = self.wm.desktop().window(id) else { return };
        let is = match state {
            // While fullscreen, this decides what the window returns to.
            WindowState::Maximized => {
                win.state == WindowState::Maximized || (win.state == WindowState::Fullscreen && win.restore == WindowState::Maximized)
            }
            _ => win.state == state,
        };
        if is == want {
            // The app expects its state back even when nothing changes.
            if let Some(x11) = self.wm.window(id).and_then(|w| w.x11_surface()) {
                self.wm.configure_x11(id, x11);
            }
        } else if state == WindowState::Maximized {
            self.exec(Command::ToggleMaximize(id));
        } else {
            self.exec(Command::ToggleFullscreen(id));
        }
    }

    /// The press an X11 app may turn into a move or resize: still held,
    /// and on that app's windows.
    fn x11_grab_start(&self, window: &X11Surface) -> Option<GrabStartData<NovaState>> {
        let pointer = self.seat.get_pointer()?;
        let start = pointer.grab_start_data()?;
        let surface = window.wl_surface()?;
        let pressed_on_it = start.focus.as_ref().is_some_and(|(s, _)| s.id().same_client_as(&surface.id()));
        pressed_on_it.then_some(start)
    }

    /// A Wayland app copied (or its selection went away): X11 apps are
    /// offered it, now and by every Xwayland started later.
    pub fn x11_offer_selection(&mut self, target: SelectionTarget, mime_types: Option<Vec<String>>) {
        self.xwayland.remember_selection(target, mime_types.clone());
        if let Some(wm) = self.xwayland.running_wm() {
            if let Err(err) = wm.new_selection(target, mime_types) {
                tracing::warn!(%err, ?target, "cannot offer the selection to X11 apps");
            }
        }
    }

    /// A Wayland app pastes what an X11 app copied.
    pub fn x11_send_selection(&mut self, target: SelectionTarget, mime_type: String, fd: OwnedFd) {
        let handle = self.loop_handle.clone();
        if let Some(wm) = self.xwayland.running_wm() {
            if let Err(err) = wm.send_selection(target, mime_type, fd, handle) {
                tracing::warn!(%err, ?target, "cannot read the selection of an X11 app");
            }
        }
    }
}

impl WindowManager {
    /// The domain's window for an X11 window.
    pub fn x11_window(&self, window: &X11Surface) -> Option<WindowId> {
        self.windows().find(|(_, w)| same_x11(w, window)).map(|(id, _)| id)
    }

    fn unmanaged_window(&self, window: &X11Surface) -> Option<Window> {
        self.unmanaged().iter().find(|(w, _)| same_x11(w, window)).map(|(w, _)| w.clone())
    }

    /// Put an X11 window where the domain has it: content position and
    /// size, maximized and fullscreen.
    pub fn configure_x11(&self, id: WindowId, x11: &X11Surface) {
        let (Some(win), Some(frame)) = (self.desktop().window(id), self.desktop().frame(id)) else { return };
        place_x11(x11, win, frame);
    }

    /// Windows on screen move without a configure from the domain (a drag
    /// is a redraw): their X11 windows follow.
    pub fn place_x11_windows(&self, placements: &[nova_core::Placement]) {
        for p in placements {
            let (Some(x11), Some(win)) = (self.window(p.id).and_then(|w| w.x11_surface()), self.desktop().window(p.id)) else {
                continue;
            };
            place_x11(x11, win, p.frame);
        }
    }
}

fn place_x11(x11: &X11Surface, win: &nova_core::Window, frame: Rect) {
    let rect = x11_content(frame, win.framed());
    if x11.geometry() != rect {
        if let Err(err) = x11.configure(rect) {
            tracing::debug!(%err, "cannot configure an X11 window");
        }
    }
    // Both only talk to the X server when the state changes.
    let _ = x11.set_maximized(win.state == WindowState::Maximized);
    let _ = x11.set_fullscreen(win.state == WindowState::Fullscreen);
}

/// Where the client content of `frame` is, as X11 sees it.
/// X11 apps never take the title strip.
fn x11_content(frame: Rect, framed: bool) -> Rectangle<i32, Logical> {
    let decor = Decor::of(framed, false);
    let (x, y) = decor::content_origin(frame, decor);
    let (w, h) = decor::client_size((frame.w, frame.h), decor);
    Rectangle::new((x.round() as i32, y.round() as i32).into(), (w, h).into())
}

/// What an X11 window is, at debug level: enough to follow an app's
/// windows through a log (`RUST_LOG=nova_comp::handlers::xwayland=debug`).
fn trace_x11(what: &str, window: &X11Surface) {
    tracing::debug!(
        window = window.window_id(),
        or = window.is_override_redirect(),
        kind = ?window.window_type(),
        decorated = window.is_decorated(),
        transient = ?window.is_transient_for(),
        geometry = ?window.geometry(),
        class = %window.class(),
        title = %window.title(),
        "X11 {what}"
    );
}

fn same_x11(w: &Window, window: &X11Surface) -> bool {
    // Not `==`: that says false for a window already destroyed.
    w.x11_surface().is_some_and(|x| x.window_id() == window.window_id())
}

/// Windows that are not managed though not override-redirect: menus,
/// tooltips and the like that some toolkits map as normal windows.
fn unmanaged_type(kind: Option<WmWindowType>) -> bool {
    use WmWindowType as T;
    matches!(kind, Some(T::DropdownMenu | T::PopupMenu | T::Menu | T::Tooltip | T::Notification | T::Splash))
}

/// An X11 window's app id from its WM_CLASS: the class, unless the
/// instance is the same name in other case — that one (`google-chrome`
/// for `Google-chrome`, `xterm` for `XTerm`) is what Wayland apps and
/// desktop files call themselves; Firefox's instance `Navigator` is not.
/// Chrome adds its profile directory to the instance: ` (/path)`.
pub fn x11_app_id(instance: &str, class: &str) -> String {
    let instance = instance.split(" (").next().unwrap_or(instance);
    if class.is_empty() || (!instance.is_empty() && instance.eq_ignore_ascii_case(class)) {
        instance.to_owned()
    } else {
        class.to_owned()
    }
}

/// Our frame edge for an X11 resize edge.
fn resize_edge(edge: ResizeEdge) -> Edge {
    match edge {
        ResizeEdge::Top => Edge::Top,
        ResizeEdge::Bottom => Edge::Bottom,
        ResizeEdge::Left => Edge::Left,
        ResizeEdge::Right => Edge::Right,
        ResizeEdge::TopLeft => Edge::TopLeft,
        ResizeEdge::TopRight => Edge::TopRight,
        ResizeEdge::BottomLeft => Edge::BottomLeft,
        ResizeEdge::BottomRight => Edge::BottomRight,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x11_app_ids_match_desktop_names() {
        assert_eq!(x11_app_id("google-chrome", "Google-chrome"), "google-chrome");
        assert_eq!(x11_app_id("google-chrome (/tmp/profile)", "Google-chrome"), "google-chrome");
        assert_eq!(x11_app_id("xterm", "XTerm"), "xterm");
        assert_eq!(x11_app_id("Navigator", "firefox"), "firefox");
        assert_eq!(x11_app_id("sun-awt-X11-XFramePeer", "jetbrains-idea"), "jetbrains-idea");
        assert_eq!(x11_app_id("xeyes", ""), "xeyes");
        assert_eq!(x11_app_id("", ""), "");
    }

    #[test]
    fn content_sits_under_our_title_bar() {
        let frame = Rect::new(100.0, 50.0, 800.0, 644.0);
        assert_eq!(x11_content(frame, true), Rectangle::new((100, 94).into(), (800, 600).into()));
        assert_eq!(x11_content(frame, false), Rectangle::new((100, 50).into(), (800, 644).into()));
    }

    #[test]
    fn menus_and_tooltips_stay_out_of_the_domain() {
        assert!(unmanaged_type(Some(WmWindowType::PopupMenu)));
        assert!(unmanaged_type(Some(WmWindowType::Tooltip)));
        assert!(!unmanaged_type(Some(WmWindowType::Dialog)));
        assert!(!unmanaged_type(None), "untyped windows are normal ones");
        assert_eq!(resize_edge(ResizeEdge::BottomRight), Edge::BottomRight);
    }
}
