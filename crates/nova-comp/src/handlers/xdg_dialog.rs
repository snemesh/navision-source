// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! xdg-dialog v1: a client tells whether a dialog of its is modal (GTK 4 and
//! libadwaita do). A modal dialog keeps the keyboard from its parent
//! ([`nova_core::Command::SetModal`]). Dialogs of clients that never use the
//! protocol are taken as modal; one that does is not modal until it says so,
//! as the protocol has it: Smithay reports only changes, so the request that
//! makes the dialog object is read here before Smithay handles it.

use crate::state::NovaState;
use nova_core::Command;
use smithay::{
    reexports::{
        wayland_protocols::xdg::dialog::v1::server::{
            xdg_dialog_v1::XdgDialogV1,
            xdg_wm_dialog_v1::{self, XdgWmDialogV1},
        },
        wayland_server::{delegate_dispatch, delegate_global_dispatch, Client, DataInit, Dispatch, DisplayHandle},
    },
    wayland::shell::xdg::{
        dialog::{XdgDialogHandler, XdgDialogState},
        ToplevelSurface, XdgShellHandler,
    },
};

impl XdgDialogHandler for NovaState {
    fn modal_changed(&mut self, toplevel: ToplevelSurface, is_modal: bool) {
        let Some(id) = self.wm.window_id(toplevel.wl_surface()) else { return };
        self.exec(Command::SetModal { id, modal: is_modal });
    }
}

impl Dispatch<XdgWmDialogV1, ()> for NovaState {
    fn request(state: &mut Self, client: &Client, resource: &XdgWmDialogV1, request: xdg_wm_dialog_v1::Request, data: &(), dh: &DisplayHandle, init: &mut DataInit<'_, Self>) {
        let toplevel = match &request {
            xdg_wm_dialog_v1::Request::GetXdgDialog { toplevel, .. } => Some(toplevel.clone()),
            _ => None,
        };
        <XdgDialogState as Dispatch<XdgWmDialogV1, (), Self>>::request(state, client, resource, request, data, dh, init);
        let Some(toplevel) = toplevel.and_then(|t| state.xdg_shell_state().get_toplevel(&t)) else { return };
        if let Some(id) = state.wm.window_id(toplevel.wl_surface()) {
            state.exec(Command::SetModal { id, modal: false });
        }
    }
}

delegate_global_dispatch!(NovaState: [XdgWmDialogV1: ()] => XdgDialogState);
delegate_dispatch!(NovaState: [XdgDialogV1: ToplevelSurface] => XdgDialogState);
