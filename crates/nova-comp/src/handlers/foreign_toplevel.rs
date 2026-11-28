// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Taskbars and window switchers of other programs: the windows NovaOS has
//! open on every desktop, with their titles, app ids and states.
//!
//! - ext-foreign-toplevel-list-v1 (Smithay's) only lists them;
//! - zwlr_foreign_toplevel_management_v1 also lets the program activate,
//!   close, maximize, minimize and fullscreen them, as `nova_core::Command`s.
//!
//! Both follow the domain the way the control socket's events do: after
//! every dispatch the windows are compared with what the lists were last
//! told, so nothing that changes a window has to know about them. A window
//! is listed once its app committed its first state (it has its title and
//! app id by then); the built-in windows are listed from the start.
//!
//! While the session is locked the lists stand still — windows that close
//! still go, nothing new is told — and their requests are refused, as the
//! control socket refuses its own (`ipc/locked.rs`).

use super::privilege::privileged;
use crate::{state::NovaState, windows::activate::activate};
use nova_core::{Command, Desktop, OutputId, WindowId, WindowState};
use smithay::{
    reexports::{
        wayland_protocols_wlr::foreign_toplevel::v1::server::{
            zwlr_foreign_toplevel_handle_v1::{self, ZwlrForeignToplevelHandleV1},
            zwlr_foreign_toplevel_manager_v1::{self, ZwlrForeignToplevelManagerV1},
        },
        wayland_server::{
            backend::{ClientId, GlobalId},
            Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
        },
    },
    wayland::foreign_toplevel_list::{ForeignToplevelHandle, ForeignToplevelListHandler, ForeignToplevelListState},
};
use std::collections::BTreeMap;

/// Version of zwlr_foreign_toplevel_manager_v1 offered (3: parent events,
/// which NovaOS never sends, as its windows have no parents).
const WLR_VERSION: u32 = 3;

/// A window as the lists show it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shown {
    pub title: String,
    pub app_id: String,
    pub states: States,
    /// The output whose workspace holds it (`output_enter` of wlr).
    pub output: Option<OutputId>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct States {
    pub maximized: bool,
    /// In the dock.
    pub minimized: bool,
    pub fullscreen: bool,
    /// The focused window of the desktop on screen.
    pub activated: bool,
}

impl States {
    /// The wlr protocol's `state` array: one native-endian u32 per state.
    pub fn wire(&self) -> Vec<u8> {
        use zwlr_foreign_toplevel_handle_v1::State;
        let on = [(self.maximized, State::Maximized), (self.minimized, State::Minimized), (self.activated, State::Activated), (self.fullscreen, State::Fullscreen)];
        on.iter().filter(|(set, _)| *set).flat_map(|(_, s)| (*s as u32).to_ne_bytes()).collect()
    }
}

/// The states of a domain window.
pub fn states(d: &Desktop, id: WindowId) -> States {
    let w = d.window(id);
    States {
        maximized: w.is_some_and(|w| w.state == WindowState::Maximized),
        minimized: d.minimized(id),
        fullscreen: w.is_some_and(|w| w.state == WindowState::Fullscreen),
        activated: d.focused() == Some(id) && w.is_some_and(|w| w.workspace == d.active_workspace()),
    }
}

/// The command that makes a window maximized (or not), if it is not so
/// already. While fullscreen, this decides what it returns to.
pub fn maximize(d: &Desktop, id: WindowId, want: bool) -> Option<Command> {
    let w = d.window(id)?;
    let is = w.state == WindowState::Maximized || (w.state == WindowState::Fullscreen && w.restore == WindowState::Maximized);
    (is != want).then_some(Command::ToggleMaximize(id))
}

/// The command that makes a window fullscreen (or not), if it is not so already.
pub fn fullscreen(d: &Desktop, id: WindowId, want: bool) -> Option<Command> {
    let w = d.window(id)?;
    ((w.state == WindowState::Fullscreen) != want).then_some(Command::ToggleFullscreen(id))
}

/// One listed window: its handle in each list and what they were told.
struct Entry {
    ext: ForeignToplevelHandle,
    wlr: Vec<ZwlrForeignToplevelHandleV1>,
    shown: Shown,
}

pub struct Toplevels {
    pub ext: ForeignToplevelListState,
    _wlr_global: GlobalId,
    /// wlr managers that have not stopped.
    managers: Vec<ZwlrForeignToplevelManagerV1>,
    listed: BTreeMap<WindowId, Entry>,
}

impl Toplevels {
    pub fn new(dh: &DisplayHandle) -> Self {
        Self {
            ext: ForeignToplevelListState::new_with_filter::<NovaState>(dh, privileged),
            _wlr_global: dh.create_global::<NovaState, ZwlrForeignToplevelManagerV1, _>(WLR_VERSION, ()),
            managers: Vec::new(),
            listed: BTreeMap::new(),
        }
    }
}

impl NovaState {
    /// Bring the lists up to the domain's windows. Runs after every
    /// dispatch; allocates nothing while nothing changed.
    pub fn refresh_toplevels(&mut self) {
        let d = self.wm.desktop();
        let mut gone: Vec<WindowId> = self.protocols.toplevels.listed.keys().filter(|id| d.window(**id).is_none()).copied().collect();
        for id in gone.drain(..) {
            if let Some(entry) = self.protocols.toplevels.listed.remove(&id) {
                self.protocols.toplevels.ext.remove_toplevel(&entry.ext);
                for handle in &entry.wlr {
                    handle.closed();
                }
            }
        }
        // Under the lock no new window nor title gets out: the lists catch
        // up on unlock.
        if self.lock.hides_desktop() {
            return;
        }
        let output_of = |id: Option<OutputId>| id.and_then(|id| self.wm.head(id)).map(|h| h.output.clone());
        for id in d.all_windows() {
            let Some(w) = d.window(id) else { continue };
            let now = states(d, id);
            if let Some(entry) = self.protocols.toplevels.listed.get_mut(&id) {
                let title = entry.shown.title != w.title;
                let app_id = entry.shown.app_id != w.app_id;
                let state = entry.shown.states != now;
                let moved = entry.shown.output != Some(w.output);
                if !(title || app_id || state || moved) {
                    continue;
                }
                if moved {
                    // A taskbar on each monitor lists the windows of its own.
                    let (from, to) = (output_of(entry.shown.output), output_of(Some(w.output)));
                    entry.shown.output = Some(w.output);
                    entry.wlr.retain(|h| h.is_alive());
                    for handle in &entry.wlr {
                        let Some(client) = handle.client() else { continue };
                        for wl_output in from.iter().flat_map(|o| o.client_outputs(&client)) {
                            handle.output_leave(&wl_output);
                        }
                        for wl_output in to.iter().flat_map(|o| o.client_outputs(&client)) {
                            handle.output_enter(&wl_output);
                        }
                    }
                }
                if title {
                    entry.shown.title.clone_from(&w.title);
                    entry.ext.send_title(&w.title);
                }
                if app_id {
                    entry.shown.app_id.clone_from(&w.app_id);
                    entry.ext.send_app_id(&w.app_id);
                }
                entry.shown.states = now;
                // The ext list has no states to tell.
                if title || app_id {
                    entry.ext.send_done();
                }
                entry.wlr.retain(|h| h.is_alive());
                for handle in &entry.wlr {
                    if title {
                        handle.title(w.title.clone());
                    }
                    if app_id {
                        handle.app_id(w.app_id.clone());
                    }
                    if state {
                        handle.state(now.wire());
                    }
                    handle.done();
                }
                continue;
            }
            if !self.toplevel_ready(id) {
                continue;
            }
            let shown = Shown { title: w.title.clone(), app_id: w.app_id.clone(), states: now, output: Some(w.output) };
            let ext = self.protocols.toplevels.ext.new_toplevel::<NovaState>(&shown.title, &shown.app_id);
            // Window capture finds the window by its handle (`capture::toplevel_window`).
            ext.user_data().insert_if_missing(|| id);
            let mut entry = Entry { ext, wlr: Vec::new(), shown };
            let output = output_of(Some(w.output));
            for manager in &self.protocols.toplevels.managers {
                if let Some(handle) = announce(&self.dh, manager, id, &entry.shown, output.as_ref()) {
                    entry.wlr.push(handle);
                }
            }
            self.protocols.toplevels.listed.insert(id, entry);
        }
    }

    /// A window's identifier in ext-foreign-toplevel-list: what the
    /// screen-sharing portal names it by (`Window: …` of its chooser).
    pub fn toplevel_identifier(&self, id: WindowId) -> Option<String> {
        self.protocols.toplevels.listed.get(&id).map(|e| e.ext.identifier())
    }

    /// An app's window has committed its first state; X11 windows are
    /// ready once mapped (when they join).
    fn toplevel_ready(&self, id: WindowId) -> bool {
        match self.wm.window(id) {
            Some(w) => w.toplevel().map_or(w.is_x11(), crate::windows::wm::initial_configure_sent),
            None => false,
        }
    }

    fn toplevel_request(&mut self, id: WindowId, request: zwlr_foreign_toplevel_handle_v1::Request) {
        use zwlr_foreign_toplevel_handle_v1::Request;
        if self.lock.hides_desktop() {
            tracing::debug!(?id, ?request, "foreign toplevel: request refused while locked");
            return;
        }
        let d = self.wm.desktop();
        let cmds: Vec<Command> = match request {
            Request::Activate { .. } => activate(d, id),
            Request::Close => vec![Command::Close(id)],
            Request::SetMaximized => maximize(d, id, true).into_iter().collect(),
            Request::UnsetMaximized => maximize(d, id, false).into_iter().collect(),
            Request::SetFullscreen { .. } => fullscreen(d, id, true).into_iter().collect(),
            Request::UnsetFullscreen => fullscreen(d, id, false).into_iter().collect(),
            Request::SetMinimized => vec![Command::Minimize(id)],
            // Shown again where it was, focused, as macOS taskbars do.
            Request::UnsetMinimized if d.minimized(id) => activate(d, id),
            // Where a taskbar button is changes nothing.
            _ => Vec::new(),
        };
        for cmd in cmds {
            self.exec(cmd);
        }
    }
}

/// Tell one wlr manager about a window: a new handle with everything known.
fn announce(
    dh: &DisplayHandle,
    manager: &ZwlrForeignToplevelManagerV1,
    id: WindowId,
    shown: &Shown,
    output: Option<&smithay::output::Output>,
) -> Option<ZwlrForeignToplevelHandleV1> {
    let client = manager.client()?;
    let handle = client.create_resource::<ZwlrForeignToplevelHandleV1, WindowId, NovaState>(dh, manager.version(), id).ok()?;
    manager.toplevel(&handle);
    handle.title(shown.title.clone());
    handle.app_id(shown.app_id.clone());
    // The output whose workspace holds the window.
    if let Some(output) = output {
        for wl_output in output.client_outputs(&client) {
            handle.output_enter(&wl_output);
        }
    }
    handle.state(shown.states.wire());
    handle.done();
    Some(handle)
}

impl ForeignToplevelListHandler for NovaState {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState {
        &mut self.protocols.toplevels.ext
    }
}
smithay::delegate_foreign_toplevel_list!(NovaState);

impl GlobalDispatch<ZwlrForeignToplevelManagerV1, ()> for NovaState {
    fn bind(
        state: &mut Self,
        dh: &DisplayHandle,
        _client: &Client,
        resource: New<ZwlrForeignToplevelManagerV1>,
        _data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let manager = data_init.init(resource, ());
        for (id, entry) in state.protocols.toplevels.listed.iter_mut() {
            let output = entry.shown.output.and_then(|o| state.wm.head(o)).map(|h| h.output.clone());
            if let Some(handle) = announce(dh, &manager, *id, &entry.shown, output.as_ref()) {
                entry.wlr.push(handle);
            }
        }
        state.protocols.toplevels.managers.push(manager);
    }

    fn can_view(client: Client, _: &()) -> bool {
        privileged(&client)
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for NovaState {
    fn request(
        state: &mut Self,
        _client: &Client,
        manager: &ZwlrForeignToplevelManagerV1,
        request: zwlr_foreign_toplevel_manager_v1::Request,
        _data: &(),
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        if let zwlr_foreign_toplevel_manager_v1::Request::Stop = request {
            state.protocols.toplevels.managers.retain(|m| m != manager);
            manager.finished();
        }
    }

    fn destroyed(state: &mut Self, _client: ClientId, manager: &ZwlrForeignToplevelManagerV1, _data: &()) {
        state.protocols.toplevels.managers.retain(|m| m != manager);
    }
}

impl Dispatch<ZwlrForeignToplevelHandleV1, WindowId> for NovaState {
    fn request(
        state: &mut Self,
        _client: &Client,
        _handle: &ZwlrForeignToplevelHandleV1,
        request: zwlr_foreign_toplevel_handle_v1::Request,
        id: &WindowId,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        state.toplevel_request(*id, request);
    }

    fn destroyed(state: &mut Self, _client: ClientId, handle: &ZwlrForeignToplevelHandleV1, id: &WindowId) {
        if let Some(entry) = state.protocols.toplevels.listed.get_mut(id) {
            entry.wlr.retain(|h| h != handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_core::{LayoutConfig, Rect};

    fn desktop() -> Desktop {
        let cfg = LayoutConfig {
            work_area: Rect::new(12.0, 56.0, 1896.0, 934.0),
            screen: Rect::new(0.0, 0.0, 1920.0, 1080.0),
            gap: 12.0,
            min_size: (320.0, 200.0),
        };
        Desktop::new(cfg, 3)
    }

    #[test]
    fn states_go_out_as_the_protocol_lists_them() {
        assert!(States::default().wire().is_empty());
        let all = States { maximized: true, minimized: true, fullscreen: true, activated: true };
        let words: Vec<u32> = all.wire().chunks(4).map(|c| u32::from_ne_bytes(c.try_into().unwrap())).collect();
        assert_eq!(words, [0, 1, 2, 3], "maximized, minimized, activated, fullscreen");
    }

    #[test]
    fn a_window_on_another_desktop_is_activated_there() {
        let mut d = desktop();
        let (a, _) = d.open("a", "foot", Some((600.0, 400.0)));
        let (b, _) = d.open("b", "foot", Some((600.0, 400.0)));
        assert!(states(&d, b).activated && !states(&d, a).activated);
        assert_eq!(activate(&d, a), [Command::Focus(a)]);
        d.apply(Command::MoveToWorkspace { id: a, workspace: 2 });
        assert_eq!(activate(&d, a), [Command::SwitchWorkspace(2), Command::Focus(a)]);
        assert!(activate(&d, WindowId(99)).is_empty());
    }

    #[test]
    fn maximize_and_fullscreen_requests_only_toggle_what_differs() {
        let mut d = desktop();
        let (a, _) = d.open("a", "foot", Some((600.0, 400.0)));
        assert_eq!(maximize(&d, a, false), None);
        assert_eq!(maximize(&d, a, true), Some(Command::ToggleMaximize(a)));
        d.apply(Command::ToggleMaximize(a));
        assert!(states(&d, a).maximized);
        assert_eq!(maximize(&d, a, true), None);
        assert_eq!(fullscreen(&d, a, true), Some(Command::ToggleFullscreen(a)));
        d.apply(Command::ToggleFullscreen(a));
        let s = states(&d, a);
        assert!(s.fullscreen && !s.maximized);
        assert_eq!(maximize(&d, a, true), None, "it returns to maximized");
        assert_eq!(fullscreen(&d, a, false), Some(Command::ToggleFullscreen(a)));
    }

    #[test]
    fn a_minimized_window_says_so_and_activating_brings_it_back() {
        let mut d = desktop();
        let (a, _) = d.open("a", "foot", Some((600.0, 400.0)));
        d.apply(Command::Minimize(a));
        let s = states(&d, a);
        assert!(s.minimized && !s.activated);
        assert_eq!(activate(&d, a), [Command::Focus(a)]);
        d.apply(Command::Focus(a));
        assert!(!states(&d, a).minimized && states(&d, a).activated);
    }
}
