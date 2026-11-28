// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! xdg-session-management-v1 (staging, `nova-xdg-session`): the protocol's
//! objects. A client gets a session (`created` with a new id, `restored`
//! with one NovaOS knows), names its toplevels in it, and asks for a named
//! one back before its first commit; what a session holds is the layout
//! snapshot's (`crate::session::layout_snapshot::sessions`).
//!
//! The protocol has two names on the wire, each an adapter here over the
//! same sessions: `xdg_session_manager_v1` (wayland-protocols 1.48, this
//! file) and the draft `xx_session_manager_v1` ([`xx`]), which is what
//! Chrome 156 and GTK 4.22 bind (docs/adr/0004-foreign-windows-survive-restart.md).
//! [`Session`] and [`Toplevel`] are a client's objects of either name.

mod xx;

use crate::{state::NovaState, windows::wm::initial_configure_sent};
use nova_xdg_session::{
    server::{
        xdg_session_manager_v1::{self, XdgSessionManagerV1},
        xdg_session_v1::{self, XdgSessionV1},
        xdg_toplevel_session_v1::{self, XdgToplevelSessionV1},
    },
    xx::server::{xx_session_v1::XxSessionV1, xx_toplevel_session_v1::XxToplevelSessionV1},
};
use smithay::reexports::{
    wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel,
    wayland_server::{
        backend::{ClientId, GlobalId},
        Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
    },
};
use std::sync::Mutex;

const VERSION: u32 = 1;

/// Both names of the protocol's manager.
pub fn globals(dh: &DisplayHandle) -> [GlobalId; 2] {
    [dh.create_global::<NovaState, XdgSessionManagerV1, _>(VERSION, ()), xx::global(dh)]
}

/// A client's session object, of either name of the protocol.
#[derive(Debug, Clone, PartialEq)]
pub enum Session {
    Xdg(XdgSessionV1),
    Xx(XxSessionV1),
}

impl Session {
    /// Another client took the session over.
    pub fn replaced(&self) {
        match self {
            Self::Xdg(s) => s.replaced(),
            Self::Xx(s) => s.replaced(),
        }
    }
}

/// A toplevel's handle in a session, of either name; the draft's
/// `restored` names the toplevel.
#[derive(Debug)]
pub enum Toplevel {
    Xdg(XdgToplevelSessionV1),
    Xx(XxToplevelSessionV1, XdgToplevel),
}

impl Toplevel {
    /// The toplevel's first configure puts it where its name was.
    pub fn restored(&self) {
        match self {
            Self::Xdg(t) => t.restored(),
            Self::Xx(t, toplevel) => t.restored(toplevel),
        }
    }
}

/// A session object's id, known once NovaOS has looked it up; empty for
/// one refused.
#[derive(Default)]
pub struct SessionData {
    id: Mutex<String>,
}

impl SessionData {
    fn id(&self) -> String {
        self.id.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// A toplevel's handle in a session: the session and its current name.
pub struct ToplevelData {
    session: String,
    name: Mutex<String>,
}

impl ToplevelData {
    fn new(session: &str, name: &str) -> Self {
        Self { session: session.to_owned(), name: Mutex::new(name.to_owned()) }
    }

    fn name(&self) -> String {
        self.name.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// What `get_session` came to, for the adapter to tell its client.
enum Answer {
    Restored,
    Created(String),
    InUse,
}

/// `client` asks for session `asked` (none or empty: a new one) as `session`;
/// `data` learns the id it got.
fn get(state: &mut NovaState, client: &Client, session: Session, data: Option<&SessionData>, asked: Option<String>) -> Answer {
    use crate::session::layout_snapshot::sessions::Got;
    let asked = asked.filter(|s| !s.is_empty());
    let got = state.session_get(client.id(), session, asked.clone());
    let Some(data) = data else { return Answer::InUse };
    let mut slot = data.id.lock().unwrap_or_else(|e| e.into_inner());
    match got {
        Got::InUse => Answer::InUse,
        Got::Restored => {
            *slot = asked.unwrap_or_default();
            Answer::Restored
        }
        Got::Created(new) => {
            *slot = new.clone();
            Answer::Created(new)
        }
    }
}

/// Why naming a toplevel was refused: the adapter's protocol error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refused {
    AlreadyMapped,
    NameInUse,
    AlreadyAdded,
}

/// `toplevel` is `name` in session `id`; with `restore`, it asks for its
/// place back, which only a toplevel not mapped yet may.
fn named(state: &mut NovaState, id: &str, toplevel: &XdgToplevel, name: String, restore: Option<Toplevel>) -> Result<(), Refused> {
    let Some(surface) = state.protocols.xdg_shell.get_toplevel(toplevel) else { return Ok(()) };
    let Some(window) = state.wm.window_id(surface.wl_surface()) else { return Ok(()) };
    if restore.is_some() && initial_configure_sent(&surface) {
        return Err(Refused::AlreadyMapped);
    }
    state.session_toplevel(id, window, name, restore).map_err(|why| if why == "name_in_use" { Refused::NameInUse } else { Refused::AlreadyAdded })
}

impl GlobalDispatch<XdgSessionManagerV1, ()> for NovaState {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, manager: New<XdgSessionManagerV1>, _: &(), data_init: &mut DataInit<'_, Self>) {
        data_init.init(manager, ());
    }
}

impl Dispatch<XdgSessionManagerV1, ()> for NovaState {
    fn request(state: &mut Self, client: &Client, manager: &XdgSessionManagerV1, request: xdg_session_manager_v1::Request, _: &(), _: &DisplayHandle, data_init: &mut DataInit<'_, Self>) {
        let xdg_session_manager_v1::Request::GetSession { id, reason, session_id } = request else { return };
        if reason.into_result().is_err() {
            manager.post_error(xdg_session_manager_v1::Error::InvalidReason, "unknown reason");
            return;
        }
        let session = data_init.init(id, SessionData::default());
        match get(state, client, Session::Xdg(session.clone()), session.data::<SessionData>(), session_id) {
            Answer::InUse => manager.post_error(xdg_session_manager_v1::Error::InUse, "the session is in use by this client"),
            Answer::Restored => session.restored(),
            Answer::Created(new) => session.created(new),
        }
    }
}

impl Dispatch<XdgSessionV1, SessionData> for NovaState {
    fn request(state: &mut Self, _: &Client, session: &XdgSessionV1, request: xdg_session_v1::Request, data: &SessionData, _: &DisplayHandle, data_init: &mut DataInit<'_, Self>) {
        let id = data.id();
        if id.is_empty() {
            return;
        }
        let (handle, toplevel, name, restore) = match request {
            xdg_session_v1::Request::Destroy => return state.session_ended(&id, &Session::Xdg(session.clone())),
            xdg_session_v1::Request::Remove => return state.session_remove(&id),
            xdg_session_v1::Request::RemoveToplevel { name } => return state.session_forget(&id, &name),
            xdg_session_v1::Request::AddToplevel { id: handle, toplevel, name } => (handle, toplevel, name, false),
            xdg_session_v1::Request::RestoreToplevel { id: handle, toplevel, name } => (handle, toplevel, name, true),
            _ => return,
        };
        let handle = data_init.init(handle, ToplevelData::new(&id, &name));
        let refused = named(state, &id, &toplevel, name, restore.then(|| Toplevel::Xdg(handle)));
        let err = match refused {
            Ok(()) => return,
            Err(Refused::AlreadyMapped) => (xdg_session_v1::Error::AlreadyMapped, "restore_toplevel after the toplevel's first commit"),
            Err(Refused::NameInUse) => (xdg_session_v1::Error::NameInUse, "name_in_use"),
            Err(Refused::AlreadyAdded) => (xdg_session_v1::Error::AlreadyAdded, "already_added"),
        };
        session.post_error(err.0, err.1);
    }

    fn destroyed(state: &mut Self, _: ClientId, session: &XdgSessionV1, data: &SessionData) {
        let id = data.id();
        if !id.is_empty() {
            state.session_ended(&id, &Session::Xdg(session.clone()));
        }
    }
}

impl Dispatch<XdgToplevelSessionV1, ToplevelData> for NovaState {
    fn request(state: &mut Self, _: &Client, handle: &XdgToplevelSessionV1, request: xdg_toplevel_session_v1::Request, data: &ToplevelData, _: &DisplayHandle, _: &mut DataInit<'_, Self>) {
        if let xdg_toplevel_session_v1::Request::Rename { name } = request {
            let mut current = data.name.lock().unwrap_or_else(|e| e.into_inner());
            match state.session_rename(&data.session, &current, name.clone()) {
                Ok(()) => *current = name,
                Err(why) => handle.post_error(xdg_session_v1::Error::NameInUse, why),
            }
        }
    }
}
