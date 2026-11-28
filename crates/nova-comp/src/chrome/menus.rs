// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shell's menus and popovers coming in and going, on the frame clock:
//! one that opens grows out of its top middle from 96 % on the popover's
//! spring and fades in (`Role::POPOVER`); one that closes fades out as
//! the last scene drew it, shrinking a little (`Role::PANEL_CLOSE`).
//! With «Меньше движения» both only dissolve. The shell draws them so
//! ([`nova_shell_ui::Appear`]); while nothing comes or goes this is a look
//! at four flags and two empty lists.
//!
//! The springs are pure ([`nova_shell_live::menus::Menus`]), the same a
//! Remote Navision client runs when it draws the menus itself; here
//! [`NovaState::menus_tick`] only says which are open and where the last
//! scenes drew them.

use crate::{frame::clock::Motion, state::NovaState};
use nova_core::OutputId;
use nova_shell_ui::{Leaving, MenuKind, Scene};
use std::time::Instant;

/// The menus coming in and going, by the output each that closed was on.
pub type Menus = nova_shell_live::menus::Menus<OutputId>;

/// Each kind of menu, in the order they are looked at.
const KINDS: [MenuKind; 4] = [MenuKind::Pop, MenuKind::Power, MenuKind::Window, MenuKind::Tray];

impl NovaState {
    /// After dispatch: a menu that opened comes in, one that closed goes.
    pub fn menus_tick(&mut self, now: Instant) {
        let open: Vec<MenuKind> = KINDS.into_iter().filter(|&k| self.menu_open(k)).collect();
        // A Remote Navision client moves them itself; here they rest where its clicks land.
        if self.client_draws(nova_remote_protocol::scene::local::Part::Menus) {
            self.menus.rest(&open);
            return self.frame.animate(Motion::Menu, false);
        }
        let scenes = self.shell.scenes();
        let drawn = |kind| last_drawn(scenes, kind);
        let moving = self.menus.step(&open, drawn, now, self.settings.motion());
        self.frame.animate(Motion::Menu, moving);
    }

    fn menu_open(&self, kind: MenuKind) -> bool {
        match kind {
            MenuKind::Pop => self.shell.pop().is_some(),
            MenuKind::Power => self.shell.power().is_some(),
            MenuKind::Window => self.shell.window_menu().is_some(),
            MenuKind::Tray => self.tray.menu_open(),
        }
    }
}

/// Where the last scenes drew menu `kind`: its output and its prims.
fn last_drawn(scenes: &[(OutputId, Scene)], kind: MenuKind) -> Option<(OutputId, Leaving)> {
    scenes.iter().find_map(|(o, s)| s.menus.iter().find(|m| m.kind == kind).map(|m| (*o, m.leaving(s))))
}

