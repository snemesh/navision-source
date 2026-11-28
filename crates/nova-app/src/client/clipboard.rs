// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The clipboard: text or files the app copies ([`Offer`]), given away
//! through the [`outbox`], and pastes of text, pictures or files, read from
//! a thread ([`super::receive`]). Its data sources share their events with
//! drags out ([`super::drag`]).

use super::{receive::Target, Client};
use crate::transfer::{self, offer::Offer};
use nova_outbox as outbox;
use smithay_client_toolkit::{
    data_device_manager::{data_source::DataSourceHandler, WritePipe},
    reexports::client::{
        protocol::{wl_data_device_manager::DndAction, wl_data_source::WlDataSource},
        Connection, QueueHandle,
    },
};

impl Client {
    /// Make `offer` the clipboard, under every mime type it goes by.
    pub(super) fn copy(&mut self, offer: Offer) {
        let (Some(manager), Some(device)) = (&self.data_manager, &self.data_device) else {
            tracing::warn!("no clipboard");
            return;
        };
        let source = manager.create_copy_paste_source(&self.qh, offer.mimes());
        source.set_selection(device, self.serial);
        self.clipboard = Some((source, offer));
    }

    /// Read the clipboard: its text only, or (`rich`) the best of what it
    /// holds. The read runs in a thread; the result comes back to
    /// [`Client::deliver`].
    pub(super) fn paste(&mut self, rich: bool) {
        let Some(offer) = self.data_device.as_ref().and_then(|d| d.data().selection_offer()) else { return };
        let Some((kind, mime)) = offer.with_mime_types(|have| transfer::pick(have, rich)) else { return };
        match offer.receive(mime.clone()) {
            Ok(pipe) => self.receive(pipe, kind, mime, if rich { Target::Any } else { Target::Text }),
            Err(err) => tracing::warn!(%err, "cannot read the clipboard"),
        }
    }
}

impl DataSourceHandler for Client {
    fn accept_mime(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: Option<String>) {}

    fn send_request(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &WlDataSource, mime: String, fd: WritePipe) {
        let Some(fd) = self.send_drag(source, &mime, fd) else { return };
        let Some((s, offer)) = &self.clipboard else { return };
        if s.inner() != source {
            return;
        }
        // A type never offered: the pipe closes with nothing in it.
        let Some(bytes) = offer.bytes(&mime) else { return };
        // A copy can be larger than the pipe holds, and its reader may be
        // this very window or a program that never reads: the outbox writes
        // it, and the window never waits for it.
        outbox::send(fd.into(), "clipboard", move || Ok(Box::new(bytes) as outbox::Bytes));
    }

    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &WlDataSource) {
        self.drag_ended(source, false);
        if self.clipboard.as_ref().is_some_and(|(s, _)| s.inner() == source) {
            self.clipboard = None;
        }
    }

    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}
    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &WlDataSource) {
        self.drag_ended(source, true);
    }
    fn action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: DndAction) {}
}
