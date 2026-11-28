// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window as a drop target: which drags it takes (what the app accepts,
//! copied, never moved), hover feedback for the app, and reading the drop.
//! The window's own drag ([`super::drag`]) is always taken and never read:
//! the app knows what it dragged.

use super::{receive::Target, Client};
use crate::{
    drag::offer::MIMES,
    transfer::{self, PasteKind},
    DragOver,
};
use smithay_client_toolkit::{
    data_device_manager::{
        data_device::DataDeviceHandler,
        data_offer::{DataOfferHandler, DragOffer},
    },
    reexports::client::{
        protocol::{wl_data_device::WlDataDevice, wl_data_device_manager::DndAction, wl_surface::WlSurface},
        Connection, QueueHandle,
    },
};

impl Client {
    fn drag_offer(&self) -> Option<DragOffer> {
        self.data_device.as_ref().and_then(|d| d.data().drag_offer())
    }

    /// What a drop of `offer` would bring, if the app takes it.
    fn wanted(&self, offer: &DragOffer) -> Option<(PasteKind, String)> {
        if self.dragging_own() {
            return Some((PasteKind::Files, OWN_DROP.to_string()));
        }
        offer.with_mime_types(|have| transfer::pick(have, true)).filter(|(kind, _)| self.app.accepts_drop(*kind))
    }
}

/// The type the window accepts for its own drag. It must be one the drag
/// offers ([`MIMES`]): the compositor counts an accept of any other type as
/// none, and a drop no type was accepted for is cancelled.
const OWN_DROP: &str = MIMES[0];

/// A drop that ended in an action is finished; `finish` is only for those.
pub(super) fn finish(offer: &DragOffer) {
    if offer.selected_action == DndAction::Copy || offer.selected_action == DndAction::Move {
        offer.finish();
    }
}

/// Tell the source what a drop would take: `mime` copied, or nothing.
fn answer(offer: &DragOffer, mime: Option<String>) {
    let action = if mime.is_some() { DndAction::Copy } else { DndAction::empty() };
    offer.accept_mime_type(offer.serial, mime);
    // Copy only: a file manager deletes the originals after a move.
    offer.set_actions(action, action);
}

impl DataDeviceHandler for Client {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, x: f64, y: f64, surface: &WlSurface) {
        self.drag = None;
        let Some(offer) = self.drag_offer() else { return };
        let wanted = self.wanted(&offer).filter(|_| self.surface() == Some(surface));
        answer(&offer, wanted.as_ref().map(|(_, mime)| mime.clone()));
        if let Some((kind, mime)) = wanted {
            self.drag = Some((kind, mime));
            let pos = self.to_app((x as f32, y as f32));
            self.call(|app, cx| app.drag_over(cx, DragOver::Enter { pos, kind }));
        }
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        if self.drag.take().is_some() {
            self.call(|app, cx| app.drag_over(cx, DragOver::Leave));
        }
    }

    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, x: f64, y: f64) {
        if self.drag.is_some() {
            let pos = self.to_app((x as f32, y as f32));
            self.call(|app, cx| app.drag_over(cx, DragOver::Motion { pos }));
        }
    }

    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}

    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        let Some((kind, mime)) = self.drag.take() else { return };
        self.call(|app, cx| app.drag_over(cx, DragOver::Leave));
        let Some(offer) = self.drag_offer() else { return };
        let pos = self.to_app((offer.x as f32, offer.y as f32));
        if self.dragging_own() {
            finish(&offer);
            offer.destroy();
            return self.own_drop(pos);
        }
        match offer.receive(mime.clone()) {
            Ok(pipe) => self.receive(pipe, kind, mime, Target::Drop { pos, offer }),
            Err(err) => {
                tracing::warn!(%err, "cannot read the drop");
                offer.destroy();
            }
        }
    }
}

impl DataOfferHandler for Client {
    /// The source changed what it allows: answer again.
    fn source_actions(&mut self, _: &Connection, _: &QueueHandle<Self>, offer: &mut DragOffer, _: DndAction) {
        if !offer.left {
            answer(offer, self.drag.as_ref().map(|(_, mime)| mime.clone()));
        }
    }

    fn selected_action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: DndAction) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_own_drag_is_accepted_as_a_type_it_offers() {
        assert!(MIMES.contains(&OWN_DROP), "{OWN_DROP} is not among {MIMES:?}: a drop on the window itself would be cancelled");
        assert_eq!(transfer::pick(&[OWN_DROP.to_string()], true).map(|(kind, _)| kind), Some(PasteKind::Files));
    }
}
