// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! wl_data_device_manager: the clipboard and drag and drop of Wayland apps.
//! smithay does the protocol; this adds the clipboard for a data device made
//! by the app that already has the keyboard.
//!
//! smithay sends the selection to an app only when the keyboard focus comes
//! to it. NovaOS focuses a window as soon as it is created, before toolkits
//! that set up their data device from the seat's capabilities (nova-app:
//! Files, Разметка, Помощник; smithay-clipboard) have made one, so without
//! this their new windows saw an empty clipboard until focused again.
//! wlroots and mutter send the selection to a new device the same way.

use crate::state::NovaState;
use smithay::{
    input::Seat,
    reexports::wayland_server::{
        backend::ClientId,
        delegate_dispatch, delegate_global_dispatch,
        protocol::{
            wl_data_device::WlDataDevice,
            wl_surface::WlSurface,
            wl_data_device_manager::{self, WlDataDeviceManager},
            wl_data_source::WlDataSource,
        },
        Client, DataInit, Dispatch, DisplayHandle, Resource,
    },
    wayland::selection::data_device::{set_data_device_focus, ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, DataDeviceUserData, DataSourceUserData},
};

impl DataDeviceHandler for NovaState {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.protocols.data_device
    }
}
/// A Wayland app's drag: its icon goes with the pointer until the drop.
impl ClientDndGrabHandler for NovaState {
    fn started(&mut self, _source: Option<WlDataSource>, icon: Option<WlSurface>, _seat: Seat<Self>) {
        self.input.set_dnd_icon(icon.map(crate::pointer::dnd_icon::DndIcon::new));
        self.frame.move_cursor();
    }

    fn dropped(&mut self, _target: Option<WlSurface>, _validated: bool, _seat: Seat<Self>) {
        if self.input.set_dnd_icon(None).is_some() {
            self.frame.move_cursor();
        }
    }
}
// ServerDndGrabHandler: the screenshot thumbnail dragged into apps (`shot::drag`).

// What `delegate_data_device!` does, except for the manager, below.
delegate_global_dispatch!(NovaState: [WlDataDeviceManager: ()] => DataDeviceState);
delegate_dispatch!(NovaState: [WlDataDevice: DataDeviceUserData] => DataDeviceState);
delegate_dispatch!(NovaState: [WlDataSource: DataSourceUserData] => DataDeviceState);

impl Dispatch<WlDataDeviceManager, ()> for NovaState {
    fn request(state: &mut Self, client: &Client, manager: &WlDataDeviceManager, request: wl_data_device_manager::Request, data: &(), dh: &DisplayHandle, init: &mut DataInit<'_, Self>) {
        let device = matches!(request, wl_data_device_manager::Request::GetDataDevice { .. });
        <DataDeviceState as Dispatch<WlDataDeviceManager, (), Self>>::request(state, client, manager, request, data, dh, init);
        if device && state.has_keyboard(client) {
            state.resend_clipboard();
        }
    }

    fn destroyed(state: &mut Self, client: ClientId, manager: &WlDataDeviceManager, data: &()) {
        <DataDeviceState as Dispatch<WlDataDeviceManager, (), Self>>::destroyed(state, client, manager, data);
    }
}

impl NovaState {
    /// Whether `client` has the keyboard focus.
    fn has_keyboard(&self, client: &Client) -> bool {
        self.seat.get_keyboard().and_then(|k| k.current_focus()).and_then(|surface| surface.client()).is_some_and(|c| c == *client)
    }

    /// Send the clipboard again to the app with the keyboard, its newest
    /// data device included. smithay sends it when the focus moves, so move
    /// the clipboard's focus away and back.
    fn resend_clipboard(&mut self) {
        let focused = self.seat.get_keyboard().and_then(|k| k.current_focus()).and_then(|surface| surface.client());
        set_data_device_focus(&self.dh, &self.seat, None);
        set_data_device_focus(&self.dh, &self.seat, focused);
    }
}
