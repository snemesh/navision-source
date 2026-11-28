// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The toast over the dock on the compositor's side: [`Toast`]
//! (`nova_shell_live`, which Remote Navision's client steps too) kept in
//! the shell, moved on the frame clock, a frame per vblank while it slides
//! in and one when it goes.

use crate::frame::clock::Redraw;
use crate::{frame::clock::Motion, state::NovaState};
use nova_remote_protocol::scene::local::Part;
use nova_shell_live::Live;
pub use nova_shell_live::Toast;
use std::time::Instant;

impl NovaState {
    /// Show `text` over the dock, in place of the toast showing. A Remote
    /// Navision client that draws the toast slides it in itself: this
    /// side's is at rest at once, with no frames of its own.
    pub fn toast(&mut self, text: impl Into<String>) {
        let was = self.shell.toast_mut().take();
        let motion = self.settings.motion() && !self.client_draws(Part::Toast);
        *self.shell.toast_mut() = Some(Toast::new(text.into(), was, Instant::now(), motion));
        self.frame.redraw(Redraw::Toast);
    }

    /// After dispatch: a frame per vblank while the toast slides in, and
    /// one when it goes.
    pub fn toast_tick(&mut self, now: Instant) {
        let sliding = self.shell.toast_mut().as_mut().is_some_and(|t| t.step(now));
        if self.shell.toast().as_ref().is_some_and(|t| t.view(now).is_none()) {
            *self.shell.toast_mut() = None;
            self.frame.redraw(Redraw::Toast);
        }
        let at = self.dock_where();
        self.frame.animate_on(Motion::Toast, at, sliding);
    }

    /// When the toast goes, waking the loop.
    pub fn toast_next(&self) -> Option<Instant> {
        self.shell.toast().as_ref().map(Toast::ends)
    }
}
