// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Dialogs as NovaOS shows them: they grow and fade in over their parent,
//! and the parent darkens under the scrim while a modal one is over it
//! (`nova_shell_live::dialogs`), on the frame clock; while a Remote Navision
//! client draws the windows, it grows them in itself and ours are in at once. Where a dialog goes is the domain's
//! (`nova_core`'s dialogs); how it is drawn, `crate::render`.

pub use nova_shell_live::dialogs::Shown;

use crate::{frame::clock::Motion, state::NovaState};
use nova_remote_protocol::scene::local::Part;
use nova_shell_live::dialogs::DialogMotion;
use nova_core::WindowId;
use std::time::Instant;

#[derive(Default)]
pub struct Dialogs {
    motion: DialogMotion,
    last: Option<Instant>,
}

impl Dialogs {
    /// A dialog's scale about its middle and its opacity.
    pub fn pose(&self, id: WindowId) -> (f32, f32) {
        self.motion.pose(id)
    }

    /// How dark the scrim over window `id` is, 0 to 1.
    pub fn shade(&self, id: WindowId) -> f32 {
        self.motion.shade(id)
    }
}

impl NovaState {
    /// After dispatch: dialogs that drew their first frame on a desktop
    /// someone sees come in, the scrims follow. Without dialogs and with
    /// nothing fading this costs a look at an empty list.
    pub fn dialogs_tick(&mut self, now: Instant) {
        let shown: Vec<Shown> = self
            .wm
            .desktop()
            .dialogs()
            .filter(|w| self.wm.desktop().output(w.output).is_some_and(|o| o.active_workspace() == w.workspace))
            .filter(|w| self.wm.window(w.id).is_some_and(crate::xwayland::drawn))
            .filter_map(|w| Some(Shown { id: w.id, parent: w.parent?, modal: w.modal }))
            .collect();
        let d = &mut self.dialogs;
        if shown.is_empty() && d.motion.is_empty() {
            d.last = None;
            return;
        }
        let dt = nova_anim::clock::since(d.last, now);
        d.last = Some(now);
        let mut moving = d.motion.step(&shown, dt, self.settings.motion());
        if self.client_draws(Part::Windows) {
            // Its model changes once, not each frame of the growing.
            self.dialogs.motion.settle();
            moving = false;
        }
        self.frame.animate(Motion::Dialog, moving);
    }
}
