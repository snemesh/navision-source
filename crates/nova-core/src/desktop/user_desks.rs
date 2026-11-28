// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's desktops by their number: the desktops of their own
//! ([`super::own_desk`]) are not counted among them and always stay after
//! them, so «the fifth desktop» (the agent's, chosen in Settings) is the
//! same desktop whether «Мониторинг» is open on a desktop of its own or not.

use super::{Desktop, Effect};
use crate::workspace::Workspace;

impl Desktop {
    /// Index of the user's desktop number `n` (from 0) — desktops made for a
    /// window not counted — if there are that many.
    pub fn user_workspace(&self, n: usize) -> Option<usize> {
        let o = &self.outputs[0];
        (0..o.workspaces.len()).filter(|&k| !self.made_for_window(k)).nth(n)
    }

    /// At least `n` user desktops (1 to 20): missing ones are added after the
    /// user's and before the desktops of their own, none shown.
    pub(super) fn ensure_user_workspaces(&mut self, n: usize) -> Vec<Effect> {
        let n = n.clamp(1, 20);
        let have = (0..self.workspace_count()).filter(|&k| !self.made_for_window(k)).count();
        if have >= n {
            return Vec::new();
        }
        let at = (0..self.workspace_count()).find(|&k| self.made_for_window(k)).unwrap_or(self.workspace_count());
        let shown = self.outputs[self.active].active;
        // In order, each after the one before: desktop `k` takes what the
        // settings keep for `k`.
        for k in 0..n - have {
            self.insert_workspace(at + k);
        }
        let mut fx = vec![Effect::DesksChanged(self.workspace_count())];
        let now = self.outputs[self.active].active;
        if now != shown {
            // The same desktop shows; only its number moved.
            fx.push(Effect::WorkspaceChanged(now));
        }
        fx.push(Effect::Redraw);
        fx
    }

    /// Desktop `k` was made for a window on some output.
    fn made_for_window(&self, k: usize) -> bool {
        self.outputs.iter().any(|o| o.workspaces.get(k).is_some_and(|ws| ws.owner.is_some()))
    }

    /// An empty desktop at `at` on every output, tiling as the settings
    /// keep for that index ([`Desktop::preset_tiling`]); the ones from `at`
    /// on move down one, and every number that points at them follows.
    fn insert_workspace(&mut self, at: usize) {
        let moved = |i: usize| if i >= at { i + 1 } else { i };
        let tiling = self.presets.get(at).copied().unwrap_or_default();
        for o in &mut self.outputs {
            let mut ws = Workspace::default();
            ws.tiling = tiling;
            o.workspaces.insert(at, ws);
            o.active = moved(o.active);
            for ws in &mut o.workspaces {
                ws.back = ws.back.map(moved);
            }
        }
        for w in self.windows.values_mut() {
            w.workspace = moved(w.workspace);
            if let Some(h) = &mut w.home {
                h.workspace = moved(h.workspace);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{desktop, frame};
    use super::super::Command;
    use super::*;

    /// The agent's desktop as the compositor asks for it: the user's `n`-th.
    fn agent_desk(d: &mut Desktop, n: usize) -> usize {
        d.apply(Command::EnsureWorkspaces(n));
        d.user_workspace(n - 1).expect("there are n user desktops")
    }

    #[test]
    fn the_agents_desktop_is_never_the_monitors_and_keeps_its_place() {
        // P2 №4 of the review 23.11: four desktops, «Мониторинг» on its own
        // fifth, the agent's desktop is the fifth.
        let mut d = desktop();
        d.apply(Command::EnsureWorkspaces(4));
        let (user, _) = d.open("work", "editor", None);
        let (monitor, _) = d.open("Мониторинг", "nova-monitor", None);
        d.apply(Command::OwnDesk(monitor));
        let monitors = d.window(monitor).unwrap().workspace;
        assert_eq!(monitors, 4);

        let k = agent_desk(&mut d, 5);
        assert_ne!(k, d.window(monitor).unwrap().workspace, "not the monitor's desktop");
        assert!(d.own_desks(d.active_output()).iter().all(|&(own, _)| own != k));
        assert_eq!(d.workspace_count(), 6, "one added for the agent");
        assert_eq!(d.window(monitor).unwrap().workspace, 5, "the monitor's stays last");
        assert_eq!(d.active_workspace(), 5, "the monitor still shows");
        assert_eq!(frame(&d, monitor), d.config().screen, "still over all of it");
        let (agent, _) = d.open_on_workspace("agent", "nova-agent-desk", None, k);
        assert_eq!(d.active_workspace(), 5);

        d.closed(monitor);
        assert_eq!(d.workspace_count(), 5, "the monitor's desktop went");
        assert_eq!(d.window(agent).unwrap().workspace, k, "the agent's window kept its desktop");
        assert_eq!(agent_desk(&mut d, 5), k, "and it is still the agent's");
        assert_eq!(d.window(user).unwrap().workspace, 0);
    }

    #[test]
    fn opening_the_monitor_later_leaves_the_agents_desktop_alone() {
        let mut d = desktop();
        d.apply(Command::EnsureWorkspaces(4));
        let k = agent_desk(&mut d, 5);
        let (agent, _) = d.open_on_workspace("agent", "nova-agent-desk", None, k);
        let (monitor, _) = d.open("Мониторинг", "nova-monitor", None);
        d.apply(Command::OwnDesk(monitor));
        assert_eq!(agent_desk(&mut d, 5), k);
        assert_eq!(d.workspace_count(), 6, "nothing added");
        d.closed(monitor);
        assert_eq!(d.window(agent).unwrap().workspace, k);
        assert_eq!(agent_desk(&mut d, 5), k);
    }

    #[test]
    fn desktops_added_before_its_own_carry_its_way_back() {
        let mut d = desktop();
        d.apply(Command::EnsureWorkspaces(4));
        d.apply(Command::SwitchWorkspace(2));
        let (monitor, _) = d.open("Мониторинг", "nova-monitor", None);
        d.apply(Command::OwnDesk(monitor));
        let fx = d.apply(Command::EnsureWorkspaces(6));
        assert!(fx.contains(&Effect::DesksChanged(7)) && fx.contains(&Effect::WorkspaceChanged(6)), "{fx:?}");
        assert_eq!(d.user_workspace(5), Some(5));
        assert_eq!(d.user_workspace(6), None);
        d.closed(monitor);
        assert_eq!(d.active_workspace(), 2, "back to the desktop it was opened from");
    }

    #[test]
    fn enough_user_desktops_add_nothing() {
        let mut d = desktop();
        d.apply(Command::EnsureWorkspaces(5));
        let (monitor, _) = d.open("Мониторинг", "nova-monitor", None);
        d.apply(Command::OwnDesk(monitor));
        assert!(d.apply(Command::EnsureWorkspaces(5)).is_empty());
        assert_eq!(d.user_workspace(4), Some(4));
    }

    #[test]
    fn a_desktop_added_later_takes_the_tiling_settings_keep_for_it() {
        use crate::layout::{Params, Tiling};
        let mut d = desktop();
        let grid = Tiling::named("grid", Params::default()).unwrap();
        d.preset_tiling(vec![Tiling::default(), Tiling::default(), Tiling::default(), Tiling::default(), grid]);
        let (monitor, _) = d.open("Мониторинг", "nova-monitor", None);
        d.apply(Command::OwnDesk(monitor));
        d.apply(Command::EnsureWorkspaces(5));
        assert_eq!(d.user_workspace(4), Some(4));
        assert_eq!(d.outputs()[0].tiling(4).layout.id(), "grid", "the kept layout of desktop 5");
        assert_eq!(d.outputs()[0].tiling(3).layout.id(), Tiling::default().layout.id());
        d.apply(Command::EnsureWorkspaces(7));
        assert_eq!(d.outputs()[0].tiling(6).layout.id(), Tiling::default().layout.id(), "none kept: the default");
    }
}
