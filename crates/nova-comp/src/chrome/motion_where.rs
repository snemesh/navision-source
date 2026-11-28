// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the shell's moving parts show: the outputs whose scene a motion
//! changes ([`Where`]), so that a toast sliding over the dock or a plate
//! moving in Settings builds the scene of that monitor again, not of all
//! of them. Each place here is the one the scene puts that part on
//! ([`crate::render::scene_elements`]); with one output it is that one.

use crate::{frame::clock::Where, state::NovaState};
use nova_core::{OutputId, WindowId};

impl NovaState {
    /// The outputs `pick` takes; every one when there is only one.
    fn heads_where(&self, pick: impl Fn(&crate::windows::wm::Head) -> bool) -> Where {
        let single = self.wm.heads().len() <= 1;
        Where::On(self.wm.heads().iter().filter(|h| single || pick(h)).map(|h| h.id).collect())
    }

    /// Where the dock is, and its toasts and bouncing icons.
    pub fn dock_where(&self) -> Where {
        self.heads_where(|h| h.dock)
    }

    /// Where the panels are (Settings, «Программы», the control centre,
    /// the command bar): the output they were opened on.
    pub fn panel_where(&self) -> Where {
        self.heads_where(|h| self.shell.panel_output() == Some(h.id))
    }

    /// Where the user works: the orb and the indicator of a key.
    pub fn active_where(&self) -> Where {
        let active = self.wm.desktop().active_output();
        self.heads_where(|h| h.id == active)
    }

    /// The outputs that draw any of `windows`.
    pub fn windows_where(&self, windows: impl IntoIterator<Item = WindowId>) -> Where {
        let mut outputs: Vec<OutputId> = Vec::new();
        for id in windows {
            for o in crate::render::outputs_drawing(self, id).unwrap_or_default() {
                if !outputs.contains(&o) {
                    outputs.push(o);
                }
            }
        }
        Where::On(outputs)
    }

    /// These outputs, each once.
    pub fn outputs_where(&self, outputs: impl IntoIterator<Item = OutputId>) -> Where {
        let mut list: Vec<OutputId> = Vec::new();
        for o in outputs {
            if !list.contains(&o) {
                list.push(o);
            }
        }
        Where::On(list)
    }

    /// The outputs whose top bar shows: not those a focused fullscreen
    /// window covers.
    pub fn bar_where(&self) -> Where {
        let placements = self.wm.desktop().placements();
        let covered = |h: &crate::windows::wm::Head| {
            let focus = self.wm.desktop().output(h.id).and_then(|o| o.focus());
            placements.iter().any(|p| p.fullscreen && (p.focused || focus == Some(p.id)) && self.wm.desktop().window(p.id).is_some_and(|w| w.output == h.id))
        };
        Where::On(self.wm.heads().iter().filter(|h| !covered(h)).map(|h| h.id).collect())
    }
}
