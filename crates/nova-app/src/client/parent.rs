// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A window that is another app's dialog: the handle that app exported
//! with xdg-foreign v2 is imported, and the window is made its child, so
//! the compositor keeps it over that window (and darkens the window under
//! it). When the other window goes away the dialog closes as if its close
//! button was pressed.

use super::Client;
use smithay_client_toolkit::reexports::{
    client::{globals::GlobalList, protocol::wl_surface::WlSurface, Connection, Dispatch, Proxy, QueueHandle},
    protocols::xdg::foreign::zv2::client::{
        zxdg_imported_v2::{self, ZxdgImportedV2},
        zxdg_importer_v2::ZxdgImporterV2,
    },
};

/// Import `handle` and make `surface`'s toplevel its child; None when the
/// compositor has no xdg-foreign (the window is then one of its own).
pub(super) fn adopt(globals: &GlobalList, qh: &QueueHandle<Client>, handle: &str, surface: &WlSurface) -> Option<ZxdgImportedV2> {
    let importer = globals.bind::<ZxdgImporterV2, Client, ()>(qh, 1..=1, ()).ok()?;
    let imported = importer.import_toplevel(handle.to_owned(), qh, ());
    imported.set_parent_of(surface);
    // The importer is only needed to import.
    importer.destroy();
    Some(imported)
}

impl Dispatch<ZxdgImporterV2, ()> for Client {
    fn event(_: &mut Self, _: &ZxdgImporterV2, _: <ZxdgImporterV2 as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ZxdgImportedV2, ()> for Client {
    fn event(c: &mut Self, _: &ZxdgImportedV2, event: zxdg_imported_v2::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let zxdg_imported_v2::Event::Destroyed = event {
            tracing::info!("the window this one is a dialog of went away");
            c.wants_close = true;
        }
    }
}
