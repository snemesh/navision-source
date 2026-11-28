// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The control centre's motion on the frame clock: where it grows from (the
//! top bar's right pill as last drawn) and to (its panel), and a tick that
//! steps [`ControlMotion`] while anything moves, and lets the control centre
//! go once it has closed. With less motion it dissolves in and out in place.

use crate::frame::clock::Redraw;
use super::*;
use crate::frame::clock::Motion;
use nova_anim::RectF;
use nova_shell_ui::{control_rect, control_targets, sheet_rect, ControlLayout, ControlLive, Prim};
use nova_remote_protocol::scene::local::Part;
use std::time::Instant;

impl NovaState {
    /// The output the control centre is on, in its own coordinates: the right
    /// pill as last drawn there, and the panel's place.
    pub(crate) fn control_rects(&self) -> (RectF, RectF) {
        let output = self.shell.panel_output().unwrap_or_else(|| self.wm.desktop().active_output());
        let screen = self.wm.screen(output);
        let zone = self.wm.head(output).map_or(screen, |h| h.zone);
        let zone = RectF::new(zone.x - screen.x, zone.y - screen.y, zone.w, zone.h);
        let panel = control_rect(zone, &self.shell.theme().shell);
        let pill = self
            .shell
            .scene(output)
            .and_then(|s| s.prims.iter().find_map(|p| match p {
                Prim::Plate { id, rect, .. } if id == "bar-right" => Some(*rect),
                _ => None,
            }))
            // No bar drawn yet: a pill-sized start at the panel's top right.
            .unwrap_or(RectF::new(panel.x + panel.w - 240.0, panel.y - 44.0, 240.0, 34.0));
        (pill, panel)
    }

    /// A control centre opening now: out of the pill, or dissolving in
    /// place with less motion.
    pub(super) fn control_opening(&self) -> ControlLive {
        let (pill, panel) = self.control_rects();
        // A Remote Navision client that draws it moves it on its own clock.
        if self.client_draws(Part::Control) {
            return ControlLive::rest(panel);
        }
        ControlLive::opening(pill, panel, self.settings.motion())
    }

    /// Where the sheet of `kind` grows from (its tile) and to.
    pub(super) fn sheet_rects(&self, kind: ControlSheet) -> (RectF, RectF) {
        let (_, panel) = self.control_rects();
        let tile = ControlLayout::new(panel).tile(kind.tile());
        let system = self.system_view().into_owned();
        let to = self.control_view(&system).map_or(tile, |v| sheet_rect(panel, kind, &v));
        (tile, to)
    }

    /// After dispatch: the control centre moves on, a frame per vblank while
    /// it does; a closed one that has faded away is let go. Said every tick,
    /// also with no control centre: one let go mid-motion moves no more, and
    /// the clock stops waking for it (#769).
    pub fn control_tick(&mut self, now: Instant) {
        let moving = self.control_step(now);
        let at = self.panel_where();
        self.frame.animate_on(Motion::Control, at, moving);
    }

    /// Step the control centre, if there is one; whether it still moves.
    fn control_step(&mut self, now: Instant) -> bool {
        if self.shell.control().is_none() {
            return false;
        }
        let (_, panel) = self.control_rects();
        let system = self.system_view();
        // The ring heads for its tile or control; a sheet follows its rows.
        let targets = self.control_view(&system).map(|v| control_targets(panel, &v));
        drop(system);
        let Some(targets) = targets else { return false };
        let client_draws = self.client_draws(Part::Control);
        let Some(control) = self.shell.control_mut().as_mut() else { return false };
        let moving = control.live.tick(now, targets);
        if control.live.gone() || (!control.live.is_open() && client_draws) {
            *self.shell.control_mut() = None;
            self.frame.redraw(Redraw::Control);
            return false;
        }
        moving
    }
}
