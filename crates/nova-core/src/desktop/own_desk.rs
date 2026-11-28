// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A desktop of its own for one window, as macOS gives a full-screen app a
//! space of its own: added after the others ([`Command::OwnDesk`]), shown,
//! the window over the whole screen — the top bar stays over it, and the
//! adapter hides the dock there as with «Автоскрытие», so the window lays
//! itself out under them — and taken away again once nothing is on it:
//! the desktops after it move up one. «Мониторинг» lives on one.
//!
//! Every output gets the desktop, so that they keep as many as each other;
//! the window's own output holds it.

use super::{Desktop, Effect, OutputId, Window, WindowId};
use crate::workspace::Workspace;

#[cfg(doc)]
use super::Command;

impl Desktop {
    /// Window `id` on a new desktop of its own after the others, shown and
    /// focused. Nothing when it is already on one, or is a dialog.
    pub(super) fn own_desk(&mut self, id: WindowId) -> Vec<Effect> {
        let Some(from) = self.slot_of(id) else { return Vec::new() };
        // A dialog goes where its window goes.
        if self.ws(from).owner.is_some() || self.windows[&id].parent.is_some() {
            return Vec::new();
        }
        for o in &mut self.outputs {
            let mut ws = Workspace::default();
            ws.owner = Some(id);
            o.workspaces.push(ws);
        }
        let to = self.workspace_count() - 1;
        let mut fx = vec![Effect::DesksChanged(self.workspace_count())];
        fx.extend(self.move_to_workspace(id, to));
        self.active = from.0;
        fx.extend(self.switch_workspace(to));
        fx.extend(self.focus(id));
        fx.extend(self.configure(id));
        fx
    }

    /// Whether `w` is the window a desktop of its own was made for, and is on it.
    pub(super) fn owns_desk(&self, w: &Window) -> bool {
        let o = self.index(w.output);
        o.is_some_and(|o| self.outputs[o].workspaces.get(w.workspace).is_some_and(|ws| ws.owner == Some(w.id)))
    }

    /// Whether `output` shows a desktop of its own now (the adapter hides the dock there).
    pub fn shows_own_desk(&self, output: OutputId) -> bool {
        self.output(output).is_some_and(|o| o.workspaces[o.active].owner.is_some())
    }

    /// The desktops of `output` made for a window, and that window.
    pub fn own_desks(&self, output: OutputId) -> Vec<(usize, WindowId)> {
        let Some(o) = self.output(output) else { return Vec::new() };
        o.workspaces.iter().enumerate().filter_map(|(k, ws)| Some((k, ws.owner?))).collect()
    }

    /// Desktops of their own that nothing is on any more go, the ones after
    /// them moving up; an output that showed one shows the one it was
    /// switched to from ([`Workspace::back`]), else the one before it.
    pub(super) fn drop_own_desks(&mut self) -> Vec<Effect> {
        let mut fx = Vec::new();
        while let Some(k) = (0..self.workspace_count()).rev().find(|&k| self.vacant(k)) {
            let shown = self.outputs[self.active].active;
            for o in &mut self.outputs {
                let gone = o.workspaces.remove(k);
                let back = gone.back.filter(|&b| b != k);
                o.active = match back {
                    Some(b) if o.active == k => shifted(b, k),
                    _ => shifted(o.active, k),
                };
                for ws in &mut o.workspaces {
                    ws.back = ws.back.map(|b| shifted(b, k));
                }
            }
            for w in self.windows.values_mut() {
                w.workspace = shifted(w.workspace, k);
                if let Some(h) = &mut w.home {
                    h.workspace = shifted(h.workspace, k);
                }
            }
            fx.push(Effect::DesksChanged(self.workspace_count()));
            let now = self.outputs[self.active].active;
            if now != shown || k == shown {
                fx.extend([Effect::WorkspaceChanged(now), Effect::FocusChanged(self.focused())]);
            }
            fx.push(Effect::Redraw);
        }
        fx
    }

    /// Desktop `k` was made for a window and holds nothing on any output.
    fn vacant(&self, k: usize) -> bool {
        let made = self.outputs.iter().any(|o| o.workspaces.get(k).is_some_and(|ws| ws.owner.is_some()));
        made && self.outputs.iter().all(|o| o.workspaces.get(k).is_none_or(|ws| ws.windows().next().is_none()))
    }
}

/// Index `i` once desktop `gone` is taken out: the ones after it move up,
/// and one that showed it shows the one before.
fn shifted(i: usize, gone: usize) -> usize {
    if i >= gone && i > 0 {
        i - 1
    } else {
        i
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{desktop, frame};
    use super::super::Command;
    use super::*;

    #[test]
    fn a_window_gets_a_desktop_of_its_own_after_the_others() {
        let mut d = desktop();
        let n = d.workspace_count();
        let (other, _) = d.open("terminal", "foot", None);
        let (id, _) = d.open("Мониторинг", "nova-monitor", None);
        let fx = d.apply(Command::OwnDesk(id));
        assert_eq!(d.workspace_count(), n + 1);
        assert_eq!(d.active_workspace(), n, "shown");
        assert_eq!(d.focused(), Some(id));
        assert!(fx.contains(&Effect::DesksChanged(n + 1)));
        assert!(d.stack(0).contains(&other) && !d.stack(0).contains(&id));
        assert_eq!(frame(&d, id), d.config().screen, "over all of it");
        assert!(d.shows_own_desk(d.active_output()));
        assert_eq!(d.own_desks(d.active_output()), [(n, id)]);
        assert!(d.apply(Command::OwnDesk(id)).is_empty(), "once");
    }

    #[test]
    fn the_desktop_goes_with_its_window() {
        let mut d = desktop();
        let n = d.workspace_count();
        let (id, _) = d.open("Мониторинг", "nova-monitor", None);
        d.apply(Command::OwnDesk(id));
        let fx = d.closed(id);
        assert_eq!(d.workspace_count(), n);
        assert_eq!(d.active_workspace(), 0, "the one it was opened from shows");
        assert!(fx.contains(&Effect::DesksChanged(n)) && fx.contains(&Effect::WorkspaceChanged(0)));
        assert!(!d.shows_own_desk(d.active_output()));
    }

    #[test]
    fn closing_it_goes_back_to_the_desktop_it_was_opened_from() {
        // #692: opened from desk 1, closed — desk 3 (the one before it) showed.
        let mut d = desktop();
        let n = d.workspace_count();
        assert!(n > 2, "more desktops than one before it");
        let (id, _) = d.open("Мониторинг", "nova-monitor", None);
        d.apply(Command::OwnDesk(id));
        let fx = d.closed(id);
        assert_eq!(d.active_workspace(), 0, "the user's desktop");
        assert!(fx.contains(&Effect::WorkspaceChanged(0)), "{fx:?}");
        // Switched to it from another desktop later: back to that one.
        let (id, _) = d.open("Мониторинг", "nova-monitor", None);
        d.apply(Command::OwnDesk(id));
        d.apply(Command::SwitchWorkspace(1));
        d.apply(Command::SwitchWorkspace(n));
        d.closed(id);
        assert_eq!(d.active_workspace(), 1);
    }

    #[test]
    fn a_desktop_in_the_middle_goes_and_the_ones_after_move_up() {
        let mut d = desktop();
        let n = d.workspace_count();
        let (a, _) = d.open("a", "a", None);
        d.apply(Command::OwnDesk(a));
        d.apply(Command::SwitchWorkspace(0));
        let (b, _) = d.open("b", "b", None);
        d.apply(Command::OwnDesk(b));
        assert_eq!(d.workspace_count(), n + 2);
        d.closed(a);
        assert_eq!(d.workspace_count(), n + 1);
        assert_eq!(d.window(b).map(|w| w.workspace), Some(n), "moved up");
        assert_eq!(d.active_workspace(), n, "still showing b's");
        assert_eq!(frame(&d, b), d.config().screen);
    }
}
