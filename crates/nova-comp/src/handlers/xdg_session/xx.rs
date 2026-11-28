// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The draft name of the protocol, `xx_session_manager_v1`: the one Chrome
//! 156 (behind `--enable-features=WaylandSessionManagement`), Electron on
//! Chromium 152 and GTK 4.22 bind. The same sessions as the final name's;
//! what differs is on the wire: a toplevel leaves its session by its own
//! handle's `remove` (the final name has `xdg_session_v1.remove_toplevel`),
//! nothing renames it, and `restored` names the toplevel.

use super::{get, named, Answer, Refused, Session, SessionData, Toplevel, ToplevelData, VERSION};
use crate::state::NovaState;
use nova_xdg_session::xx::server::{
    xx_session_manager_v1::{self, XxSessionManagerV1},
    xx_session_v1::{self, XxSessionV1},
    xx_toplevel_session_v1::{self, XxToplevelSessionV1},
};
use smithay::reexports::wayland_server::{
    backend::{ClientId, GlobalId},
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};

pub fn global(dh: &DisplayHandle) -> GlobalId {
    dh.create_global::<NovaState, XxSessionManagerV1, _>(VERSION, ())
}

impl GlobalDispatch<XxSessionManagerV1, ()> for NovaState {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, manager: New<XxSessionManagerV1>, _: &(), data_init: &mut DataInit<'_, Self>) {
        data_init.init(manager, ());
    }
}

impl Dispatch<XxSessionManagerV1, ()> for NovaState {
    fn request(state: &mut Self, client: &Client, manager: &XxSessionManagerV1, request: xx_session_manager_v1::Request, _: &(), _: &DisplayHandle, data_init: &mut DataInit<'_, Self>) {
        // The draft has no error for an unknown reason: every reason is
        // served alike (the place of the window by its name).
        let xx_session_manager_v1::Request::GetSession { id, session: asked, .. } = request else { return };
        let session = data_init.init(id, SessionData::default());
        match get(state, client, Session::Xx(session.clone()), session.data::<SessionData>(), asked) {
            Answer::InUse => manager.post_error(xx_session_manager_v1::Error::InUse, "the session is in use by this client"),
            Answer::Restored => session.restored(),
            Answer::Created(new) => session.created(new),
        }
    }
}

impl Dispatch<XxSessionV1, SessionData> for NovaState {
    fn request(state: &mut Self, _: &Client, session: &XxSessionV1, request: xx_session_v1::Request, data: &SessionData, _: &DisplayHandle, data_init: &mut DataInit<'_, Self>) {
        let id = data.id();
        if id.is_empty() {
            return;
        }
        let (handle, toplevel, name, restore) = match request {
            xx_session_v1::Request::Destroy => return state.session_ended(&id, &Session::Xx(session.clone())),
            xx_session_v1::Request::Remove => return state.session_remove(&id),
            xx_session_v1::Request::AddToplevel { id: handle, toplevel, name } => (handle, toplevel, name, false),
            xx_session_v1::Request::RestoreToplevel { id: handle, toplevel, name } => (handle, toplevel, name, true),
            _ => return,
        };
        let handle = data_init.init(handle, ToplevelData::new(&id, &name));
        let refused = named(state, &id, &toplevel, name, restore.then(|| Toplevel::Xx(handle, toplevel.clone())));
        let err = match refused {
            Ok(()) => return,
            Err(Refused::AlreadyMapped) => (xx_session_v1::Error::AlreadyMapped, "restore_toplevel after the toplevel's first commit"),
            // The draft has no `already_added`: a second name for one
            // toplevel is a name in use.
            Err(Refused::NameInUse | Refused::AlreadyAdded) => (xx_session_v1::Error::NameInUse, "name_in_use"),
        };
        session.post_error(err.0, err.1);
    }

    fn destroyed(state: &mut Self, _: ClientId, session: &XxSessionV1, data: &SessionData) {
        let id = data.id();
        if !id.is_empty() {
            state.session_ended(&id, &Session::Xx(session.clone()));
        }
    }
}

impl Dispatch<XxToplevelSessionV1, ToplevelData> for NovaState {
    fn request(state: &mut Self, _: &Client, _: &XxToplevelSessionV1, request: xx_toplevel_session_v1::Request, data: &ToplevelData, _: &DisplayHandle, _: &mut DataInit<'_, Self>) {
        // `destroy` leaves the window to NovaOS as it is; `remove` forgets
        // its name.
        if let xx_toplevel_session_v1::Request::Remove = request {
            state.session_forget(&data.session, &data.name());
        }
    }
}
