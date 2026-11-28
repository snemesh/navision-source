// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The light round the Помощник's window while an agent works
//! ([`nova_shell_ui::Spark`]) on the frame clock: how it moves is
//! `nova_shell_live::spark`. Frames run for it only while it shows: an
//! agent at work, a Помощник window on screen, the desktop not locked,
//! motion not reduced (by the person or a GPU that cannot keep up,
//! [`crate::frame::quality`]), and no Remote Navision client drawing the windows
//! (it runs the light on its own clock). Waiting for the user's answer is
//! not work: the light rests.

use crate::{frame::clock::Motion, state::NovaState};
use nova_apps::DockEntry;
use nova_remote_protocol::scene::local::Part;
use nova_shell_ui::Spark;
use std::time::Instant;

impl NovaState {
    /// After dispatch: the light runs while an agent works and a Помощник
    /// window shows.
    pub fn spark_tick(&mut self, now: Instant) {
        // A GPU that cannot keep up holds it still ([`crate::frame::quality`]).
        let moves = self.settings.motion() && self.frame.quality().level().moves();
        let on = moves && self.spark_works() && self.brain_shown() && !self.client_draws(Part::Windows);
        let moving = self.spark.tick(on, now);
        let brains: Vec<_> = self.wm.desktop().placements().iter().filter(|p| wears_spark(self.wm.app_id(p.id))).map(|p| p.id).collect();
        let at = self.windows_where(brains);
        self.frame.animate_on(Motion::Spark, at, moving);
    }

    /// The light round the window of `app_id`, if it has one.
    pub fn spark_for(&self, app_id: &str) -> Option<Spark> {
        let light = self.spark.light().filter(|_| wears_spark(app_id))?;
        Some(Spark { at: light.at, glow: light.glow })
    }

    /// The light is wanted: an agent works and the desktop is not locked away.
    pub fn spark_works(&self) -> bool {
        self.shell.agents().working() && !self.lock.hides_desktop()
    }

    /// A Помощник window is on a desktop shown.
    fn brain_shown(&self) -> bool {
        self.wm.desktop().placements().iter().any(|p| wears_spark(self.wm.app_id(p.id)))
    }
}

/// Windows of `app_id` wear the light: the Помощник's.
pub fn wears_spark(app_id: &str) -> bool {
    DockEntry::of(app_id) == Some(DockEntry::Brain)
}
