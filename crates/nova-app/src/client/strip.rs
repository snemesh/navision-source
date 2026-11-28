// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The title strip of NovaOS's frame, taken by an app whose toolbar is its
//! title bar ([`crate::Config::strip`], nova-frame-v1): the body runs under
//! the strip and the compositor keeps the frame's glass, its —, □ and ×
//! controls, the resize band and the shadow. The app hears where the
//! controls are ([`crate::Look::strip`]); a press on the strip where it
//! draws nothing ([`crate::App::moves_window`]) moves the window, and a
//! double click there maximizes it or gives it its size back. The same
//! manager tells the app how much of the look the GPU carries ([`listen`]).

use super::Client;
use crate::{Config, Strip};
use nova_frame_protocol::client::{
    nova_frame_manager_v1::{self, NovaFrameManagerV1},
    nova_frame_v1::{self, NovaFrameV1},
};
use smithay_client_toolkit::reexports::client::{
    globals::GlobalList, protocol::wl_surface::WlSurface, Connection, Dispatch, QueueHandle,
};

/// Ask for the title strip of `surface`'s frame, when the app wants it and
/// the compositor has the protocol: the frame object to keep.
/// `height` is the strip's in the window's px (the app's, zoomed).
pub(super) fn take(globals: &GlobalList, qh: &QueueHandle<Client>, config: &Config, height: Option<u32>, surface: &WlSurface) -> Option<NovaFrameV1> {
    // Another app's dialog draws all of its window.
    let height = height.filter(|_| config.parent.is_none())?;
    let manager = super::bind::<NovaFrameManagerV1>(globals, qh)?;
    let frame = manager.get_frame(surface, qh, ());
    frame.set_strip(height);
    manager.destroy();
    Some(frame)
}

impl Client {
    /// A press of the left button at `pos` (the app's px): whether it moved or maximized
    /// the window, being on the strip where the app draws nothing.
    pub(super) fn strip_press(&mut self, pos: (f32, f32), clicks: u32, serial: u32) -> bool {
        let Some(strip) = self.app_strip() else { return false };
        if pos.1 < 0.0 || pos.1 >= strip.height || !self.app.moves_window(pos) {
            return false;
        }
        let (Some(window), Some(seat)) = (&self.window, &self.seat) else { return false };
        if clicks == 2 {
            if self.maximized {
                window.unset_maximized();
            } else {
                window.set_maximized();
            }
        } else {
            window.move_(seat, serial);
        }
        true
    }
}

/// Hear how much of the look the GPU carries (`quality`, version 2 of the
/// manager): glass goes plain with the compositor's. The manager stays
/// bound for as long as the connection lives; an older compositor has no
/// such event and the look stays as it is.
pub(super) fn listen(globals: &GlobalList, qh: &QueueHandle<Client>) {
    let _ = globals.bind::<NovaFrameManagerV1, Client, ()>(qh, QUALITY..=QUALITY, ());
}

/// The manager's version that tells the look's level.
const QUALITY: u32 = 2;

impl Dispatch<NovaFrameManagerV1, ()> for Client {
    fn event(client: &mut Self, _: &NovaFrameManagerV1, event: nova_frame_manager_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let nova_frame_manager_v1::Event::Quality { level } = event {
            if client.looks.heard_quality(level) {
                tracing::info!(level, plain = client.looks.plain_glass(), "the compositor's look level");
                client.dirty = true;
            }
        }
    }
}

impl Dispatch<NovaFrameV1, ()> for Client {
    fn event(client: &mut Self, _: &NovaFrameV1, event: nova_frame_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let nova_frame_v1::Event::Controls { width } = event {
            let Some(height) = client.config.strip else { return };
            client.strip = Some(Strip { height: client.strip_height(height) as f32, controls: width as f32 });
            client.dirty = true;
        }
    }
}
