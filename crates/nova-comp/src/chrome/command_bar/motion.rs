// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The command bar's motion on the frame clock: where it grows from (the
//! top bar's centre pill as last drawn), the height it has to follow from
//! when its rows or Nova's answer change it (the shape as last drawn), and
//! a tick that steps [`nova_shell_ui::CommandMotion`] while anything moves and lets a bar
//! that ended go. With less motion it dissolves in and out in place.

use crate::frame::clock::Redraw;
use super::*;
use crate::frame::clock::Motion;
use nova_anim::RectF;
use nova_shell_ui::{CommandLive, Prim};
use nova_remote_protocol::scene::local::Part;
use std::time::Instant;

impl NovaState {
    /// A plate of the scene last drawn on the panels' output.
    fn command_plate(&self, name: &str) -> Option<RectF> {
        let output = self.shell.panel_output().unwrap_or_else(|| self.wm.desktop().active_output());
        self.shell.scene(output)?.prims.iter().find_map(|p| match p {
            Prim::Plate { id, rect, .. } if id == name => Some(*rect),
            _ => None,
        })
    }

    /// A bar opening now: out of the centre pill, or from `from`, where a
    /// bar on its way out is (it turns back at its speed); dissolving in
    /// place with less motion.
    pub(super) fn command_live(&self, from: Option<nova_anim::Animated>) -> CommandLive {
        // A Remote Navision client that draws it moves it on its own clock.
        if self.client_draws(Part::Command) {
            return CommandLive::rest(self.command_pill());
        }
        CommandLive::opening(self.command_pill(), from, self.settings.motion())
    }

    /// The top bar's centre pill as last drawn: where the bar grows from.
    pub(crate) fn command_pill(&self) -> RectF {
        let output = self.shell.panel_output().unwrap_or_else(|| self.wm.desktop().active_output());
        let screen = self.wm.screen(output);
        // No bar drawn yet: a pill-sized start in the middle of the top.
        self.command_plate("bar-center").unwrap_or(RectF::new(screen.w / 2.0 - 140.0, 8.0, 280.0, 34.0))
    }

    /// After dispatch: the bar and one on its way out move on, a frame per
    /// vblank while they do; one that ended and faded is let go.
    pub fn command_tick(&mut self, now: Instant) {
        let drawn = self.command_plate("cmd").map(|r| r.h);
        let client_draws = self.client_draws(Part::Command);
        let bar = self.shell.command_mut();
        let mut moving = false;
        for b in [bar.open.as_mut(), bar.closing.as_mut()].into_iter().flatten() {
            moving |= b.live.tick(now, b.selected, drawn);
        }
        if bar.closing.as_ref().is_some_and(|b| b.live.finished() || client_draws) {
            bar.closing = None;
            self.frame.redraw(Redraw::CommandBar);
        }
        let at = self.panel_where();
        self.frame.animate_on(Motion::CommandBar, at, moving);
    }
}
