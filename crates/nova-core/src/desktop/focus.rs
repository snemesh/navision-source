// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which window has the keyboard and where windows live among the
//! workspaces of their output: focus and workspace switches.

use super::{Desktop, Effect, Slot, WindowId};

impl Desktop {
    /// A minimized window comes back on top of its workspace, its dialogs with it.
    pub(super) fn focus(&mut self, id: WindowId) -> Vec<Effect> {
        if self.tab_behind(id) {
            return self.select_tab(id);
        }
        let Some(slot) = self.slot_of(id) else { return Vec::new() };
        if slot.1 != self.outputs[slot.0].active {
            return Vec::new();
        }
        let before = self.focused();
        let switched = slot.0 != self.active;
        // A window comes up with its dialogs ([`super::dialogs`]).
        let root = self.root(id);
        let lifted = self.lift(id);
        self.active = slot.0;
        let ws = self.ws_mut(slot);
        if ws.show(root) {
            // On a tiled workspace it takes the last tile again.
            let mut fx = self.reflow(slot);
            let now = self.focused();
            if before != now {
                fx.push(Effect::FocusChanged(now));
            }
            fx.extend([Effect::Restored(root), Effect::Redraw]);
            return fx;
        }
        let raised = ws.top() != Some(root);
        let changed = ws.focus() != Some(root);
        if !raised && !changed && !switched && !lifted {
            return Vec::new();
        }
        // Tiles keep their places: nothing is resized.
        ws.raise(root);
        let mut fx = Vec::new();
        let now = self.focused();
        if before != now {
            fx.push(Effect::FocusChanged(now));
        }
        fx.push(Effect::Redraw);
        fx
    }

    /// The bottom window of the shown workspace comes up: Alt+Tab.
    pub(super) fn focus_next(&mut self) -> Vec<Effect> {
        let ws = self.ws(self.shown());
        match ws.bottom() {
            Some(bottom) if ws.len() > 1 => self.focus(bottom),
            _ => Vec::new(),
        }
    }

    /// Take a window off workspace `from` onto `to`. A shown window goes
    /// on top and takes the focus there; a minimized window stays hidden.
    /// With `follow`, a window with the keyboard keeps it: its new output
    /// becomes the active one.
    pub(super) fn relink(&mut self, id: WindowId, from: Slot, to: Slot, follow: bool) {
        let had_keyboard = self.focused() == Some(id);
        let minimized = self.ws(from).hidden().contains(&id);
        self.ws_mut(from).remove(id);
        let target = self.ws_mut(to);
        if minimized {
            target.push_minimized(id);
        } else {
            target.push(id);
        }
        let output = self.outputs[to.0].id;
        let w = self.windows.get_mut(&id).expect("relinked windows exist");
        w.output = output;
        w.workspace = to.1;
        if had_keyboard && follow {
            self.active = to.0;
        }
    }

    pub(super) fn switch_workspace(&mut self, i: usize) -> Vec<Effect> {
        let o = &mut self.outputs[self.active];
        if i >= o.workspaces.len() || i == o.active {
            return Vec::new();
        }
        if o.workspaces[i].owner.is_some() {
            o.workspaces[i].back = Some(o.active);
        }
        o.active = i;
        vec![Effect::WorkspaceChanged(i), Effect::FocusChanged(o.workspaces[i].focus()), Effect::Redraw]
    }

    /// As when it closes, the window leaves its workspace tiled as it
    /// was: the tiles left close the gap. A tiled workspace it comes to
    /// gives it a tile.
    pub(super) fn move_to_workspace(&mut self, id: WindowId, target: usize) -> Vec<Effect> {
        let Some(from) = self.slot_of(id) else { return Vec::new() };
        if target >= self.workspace_count() || target == from.1 {
            return Vec::new();
        }
        let before = self.focused();
        let to = (from.0, target);
        self.relink(id, from, to, false);
        let mut fx = self.arrived(id, from, to);
        if self.focused() != before {
            fx.push(Effect::FocusChanged(self.focused()));
        }
        fx.push(Effect::Redraw);
        fx
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{desktop, frame};
    use super::super::Command;
    use super::*;
    use crate::layout::tile;

    #[test]
    fn a_window_sent_away_leaves_its_workspace_tiled() {
        let mut d = desktop();
        let ids: Vec<_> = (0..3).map(|i| d.open(&i.to_string(), "x", None).0).collect();
        d.apply(Command::ToggleTiling);
        let fx = d.apply(Command::MoveToWorkspace { id: ids[1], workspace: 1 });
        assert!(d.is_tiled(), "the others stay tiles");
        let two = tile(d.config(), 2);
        assert_eq!((frame(&d, ids[0]), frame(&d, ids[2])), (two[0], two[1]), "and close the gap");
        assert!(fx.contains(&Effect::Configure { id: ids[2], size: (two[1].w, two[1].h) }), "{fx:?}");
        // The last one gone, the workspace floats again for the next window.
        d.apply(Command::MoveToWorkspace { id: ids[0], workspace: 1 });
        d.apply(Command::MoveToWorkspace { id: ids[2], workspace: 1 });
        assert!(!d.is_tiled());
    }

    #[test]
    fn a_window_sent_to_a_tiled_workspace_gets_a_tile() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", None);
        d.apply(Command::SwitchWorkspace(1));
        let (b, _) = d.open("b", "b", None);
        d.apply(Command::ToggleTiling);
        d.apply(Command::SwitchWorkspace(0));
        let fx = d.apply(Command::MoveToWorkspace { id: a, workspace: 1 });
        let two = tile(d.config(), 2);
        assert!(fx.contains(&Effect::Configure { id: b, size: (two[0].w, two[0].h) }), "{fx:?}");
        assert!(fx.contains(&Effect::Configure { id: a, size: (two[1].w, two[1].h) }), "{fx:?}");
    }
}
