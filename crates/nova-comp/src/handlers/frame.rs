// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! nova-frame-v1: a NovaOS app takes the title strip of our frame, its
//! toolbar becoming the title bar as Finder's is (`nova-frame-protocol`).
//! Its content then runs under the strip and gets the whole frame; we keep
//! drawing the plate behind it, the —, □ and × controls over it (centred in
//! the strip's height, which the app chooses) and the resize band and
//! shadow around it. The app starts moves from the empty parts of the
//! strip itself (xdg_toplevel.move), and a double click there maximizes.
//!
//! The manager also tells each app how much of the look the GPU carries
//! (`quality`, version 2): the level the frames chose
//! ([`crate::frame::quality`]), so an app's glass goes plain with ours.
//! It comes from the compositor, never from the app's own renderer: under
//! Remote Navision the app draws on the CPU by design while the client's
//! GPU draws the picture, and the two must look alike.

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_frame_protocol::server::{
    nova_frame_manager_v1::{self, NovaFrameManagerV1},
    nova_frame_v1::{self, NovaFrameV1},
};
use smithay::reexports::wayland_server::{
    backend::GlobalId, protocol::wl_surface::WlSurface, Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};

const VERSION: u32 = 2;
/// The version that has the `quality` event.
const QUALITY: u32 = 2;
/// The strip heights an app may ask for, logical px: room for the
/// controls at the least, a toolbar of two rows at the most.
const STRIP: (u32, u32) = (32, 120);

/// The manager's global and the managers bound that hear the look's level.
#[derive(Debug)]
pub struct Frames {
    _global: GlobalId,
    told: Vec<NovaFrameManagerV1>,
}

impl Frames {
    /// Tell every app bound that the look is at `level` now.
    pub fn quality(&mut self, level: crate::frame::quality::Level) {
        self.told.retain(|m| m.is_alive());
        for manager in &self.told {
            manager.quality(level.wire());
        }
    }
}

pub fn global(dh: &DisplayHandle) -> Frames {
    Frames { _global: dh.create_global::<NovaState, NovaFrameManagerV1, _>(VERSION, ()), told: Vec::new() }
}

/// The height a request asks for, as we take it: 0 gives the strip back.
fn strip_height(asked: u32) -> Option<f32> {
    (asked > 0).then(|| asked.clamp(STRIP.0, STRIP.1) as f32)
}

impl GlobalDispatch<NovaFrameManagerV1, ()> for NovaState {
    fn bind(state: &mut Self, _: &DisplayHandle, _: &Client, manager: New<NovaFrameManagerV1>, _: &(), data_init: &mut DataInit<'_, Self>) {
        let manager = data_init.init(manager, ());
        if manager.version() >= QUALITY {
            manager.quality(state.frame.quality().level().wire());
            state.protocols.frames_mut().told.push(manager);
        }
    }
}

impl Dispatch<NovaFrameManagerV1, ()> for NovaState {
    fn request(_: &mut Self, _: &Client, _: &NovaFrameManagerV1, request: nova_frame_manager_v1::Request, _: &(), _: &DisplayHandle, data_init: &mut DataInit<'_, Self>) {
        match request {
            nova_frame_manager_v1::Request::GetFrame { id, surface } => {
                data_init.init(id, surface);
            }
            nova_frame_manager_v1::Request::Destroy => {}
            _ => {}
        }
    }
}

impl Dispatch<NovaFrameV1, WlSurface> for NovaState {
    fn request(state: &mut Self, _: &Client, frame: &NovaFrameV1, request: nova_frame_v1::Request, surface: &WlSurface, _: &DisplayHandle, _: &mut DataInit<'_, Self>) {
        match request {
            nova_frame_v1::Request::SetStrip { height } => {
                let strip = strip_height(height);
                if strip.is_some() {
                    frame.controls(nova_shell_ui::controls_width(state.shell.theme()).ceil() as u32);
                }
                state.take_strip(surface, strip);
            }
            nova_frame_v1::Request::Destroy => state.take_strip(surface, None),
            _ => {}
        }
    }
}

impl NovaState {
    /// A monitor's frame landed ([`crate::frame::quality::Regulator::landed`]):
    /// when the look's level changes, the scene is drawn again at it and
    /// the apps hear it.
    pub fn frame_landed(&mut self, landing: Option<crate::frame::clock::pace::Landing>, variable: bool) {
        let pinned = self.settings.look().glass.blur_in_vm == Some(true);
        if let Some(level) = self.frame.quality_mut().landed(landing, variable, pinned) {
            self.frame.redraw(Redraw::Look);
            self.protocols.frames_mut().quality(level);
        }
    }

    /// The client of the toplevel `surface` takes the title strip of our
    /// frame (`Some` height) or gives it back: its content moves to the
    /// frame's top or back under our title bar, and it hears its new size.
    fn take_strip(&mut self, surface: &WlSurface, strip: Option<f32>) {
        let Some(id) = self.wm.window_id(surface) else {
            tracing::debug!("a title strip asked for a surface that is no window");
            return;
        };
        tracing::debug!(id = id.0, ?strip, "title strip");
        if self.wm.set_strip(id, strip) && self.wm.desktop().window(id).is_some_and(|w| w.framed()) {
            self.wm.reconfigure(id);
            self.wm.sync_space();
        }
        self.frame.redraw(Redraw::Windows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strip_is_as_high_as_asked_within_reason() {
        assert_eq!(strip_height(0), None, "given back");
        assert_eq!(strip_height(52), Some(52.0));
        assert_eq!(strip_height(4), Some(32.0), "room for the controls");
        assert_eq!(strip_height(4000), Some(120.0));
    }
}
