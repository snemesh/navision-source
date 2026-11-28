// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Dialogs: windows that belong to another window (`xdg_toplevel.set_parent`,
//! `WM_TRANSIENT_FOR`). A dialog is on no workspace's stack. It is drawn
//! right over its parent, centered on it (plus where the user moved it), and
//! goes wherever its parent goes: another workspace or output, a maximized or
//! tiled frame. A modal dialog keeps the keyboard: focusing its parent gives
//! the keyboard to the dialog.

use super::{Command, Desktop, Effect, Window, WindowId, WindowState};
use crate::Rect;

impl Desktop {
    /// Every dialog, bottom to top.
    pub fn dialogs(&self) -> impl Iterator<Item = &Window> + '_ {
        self.dialogs.iter().filter_map(|id| self.windows.get(id))
    }

    /// The window a dialog belongs to in the end, the one on a workspace;
    /// a window that is no dialog is its own.
    pub fn root(&self, mut id: WindowId) -> WindowId {
        // Parents never make a cycle (`set_parent`), so this ends.
        while let Some(parent) = self.windows.get(&id).and_then(|w| w.parent) {
            id = parent;
        }
        id
    }

    /// `root` and its dialogs, bottom to top: each dialog over its parent,
    /// its own dialogs over it.
    pub(super) fn family(&self, root: WindowId) -> Vec<WindowId> {
        let mut out = vec![root];
        if !self.dialogs.is_empty() {
            self.dialogs_over(root, &mut out);
        }
        out
    }

    fn dialogs_over(&self, parent: WindowId, out: &mut Vec<WindowId>) {
        for &d in &self.dialogs {
            if self.windows.get(&d).is_some_and(|w| w.parent == Some(parent)) {
                out.push(d);
                self.dialogs_over(d, out);
            }
        }
    }

    /// Who of `root`'s family has the keyboard: the one that had it last
    /// (the root itself unless a dialog was clicked), or the topmost modal
    /// dialog over it, all the way up.
    pub(super) fn keyboard_of(&self, root: WindowId) -> WindowId {
        let mut at = self.held.get(&root).copied().filter(|m| self.windows.contains_key(m) && self.root(*m) == root).unwrap_or(root);
        while let Some(&d) = self.dialogs.iter().rev().find(|d| self.windows.get(d).is_some_and(|w| w.parent == Some(at) && w.modal)) {
            at = d;
        }
        at
    }

    /// Window `id` was focused: within its family it has the keyboard now,
    /// and a dialog comes over its siblings, its parents over theirs. True
    /// when that changed anything.
    pub(super) fn lift(&mut self, id: WindowId) -> bool {
        let root = self.root(id);
        let held = if id == root { self.held.remove(&root).is_some() } else { self.held.insert(root, id) != Some(id) };
        let mut chain = Vec::new();
        let mut at = id;
        while let Some(parent) = self.windows.get(&at).and_then(|w| w.parent) {
            chain.push(at);
            at = parent;
        }
        if chain.is_empty() {
            return held;
        }
        let before = self.dialogs.clone();
        for &d in chain.iter().rev() {
            self.dialogs.retain(|x| *x != d);
            self.dialogs.push(d);
        }
        held || self.dialogs != before
    }

    /// Where a dialog is drawn: its own size, centered on its parent's frame
    /// and moved by the user's offset, inside the work area of its output.
    pub(super) fn dialog_frame(&self, id: WindowId) -> Option<Rect> {
        let w = self.windows.get(&id)?;
        let parent = self.frame_of_any(w.parent?)?;
        let area = self.cfg_of(w).work_area;
        let (fw, fh) = (w.floating.w.max(1.0), w.floating.h.max(1.0));
        let x = parent.x + (parent.w - fw) / 2.0 + w.offset.0;
        let y = parent.y + (parent.h - fh) / 2.0 + w.offset.1;
        Some(Rect::new(x.min(area.x + area.w - fw).max(area.x), y.min(area.y + area.h - fh).max(area.y), fw, fh))
    }

    /// Put a dialog at `frame`: its size, and its offset from the middle of
    /// its parent as far as the work area lets it go there.
    fn place_dialog(&mut self, id: WindowId, frame: Rect) {
        let Some(parent) = self.windows.get(&id).and_then(|w| w.parent).and_then(|p| self.frame_of_any(p)) else { return };
        let offset = |f: Rect| (f.x - (parent.x + (parent.w - f.w) / 2.0), f.y - (parent.y + (parent.h - f.h) / 2.0));
        let w = self.windows.get_mut(&id).expect("a dialog with a parent exists");
        w.floating = frame;
        w.offset = offset(frame);
        // Stopped by the edge, it stays where it is drawn.
        if let Some(drawn) = self.dialog_frame(id) {
            self.windows.get_mut(&id).expect("checked above").offset = offset(drawn);
        }
    }

    /// The commands that work differently on a dialog; `None` for the
    /// others and for windows that are no dialogs.
    pub(super) fn dialog_command(&mut self, cmd: &Command) -> Option<Vec<Effect>> {
        let id = match *cmd {
            Command::ToggleMaximize(id)
            | Command::ToggleFullscreen(id)
            | Command::MoveBy { id, .. }
            | Command::ResizeTo { id, .. }
            | Command::ContentResized { id, .. }
            | Command::RequestFrame { id, .. }
            | Command::MoveToWorkspace { id, .. }
            | Command::MoveToOutput { id, .. } => id,
            _ => return None,
        };
        self.windows.get(&id)?.parent?;
        let root = self.root(id);
        Some(match *cmd {
            // Its parent's place is its own: never maximized or fullscreen...
            Command::ToggleMaximize(_) | Command::ToggleFullscreen(_) => Vec::new(),
            // ... and it goes where its family goes.
            Command::MoveToWorkspace { workspace, .. } => self.run(Command::MoveToWorkspace { id: root, workspace }),
            Command::MoveToOutput { output, .. } => self.run(Command::MoveToOutput { id: root, output }),
            Command::MoveBy { dx, dy, .. } => {
                let f = self.dialog_frame(id)?;
                self.place_dialog(id, Rect::new(f.x + dx, f.y + dy, f.w, f.h));
                vec![Effect::Redraw]
            }
            Command::ResizeTo { frame, .. } => {
                let (mw, mh) = self.min_frame(id);
                let frame = Rect::new(frame.x, frame.y, frame.w.max(mw), frame.h.max(mh));
                self.place_dialog(id, frame);
                vec![Effect::Configure { id, size: (frame.w, frame.h) }, Effect::Redraw]
            }
            // A new size keeps it centered where it was.
            Command::ContentResized { frame: (w, h), .. } => {
                let f = &mut self.windows.get_mut(&id).expect("checked above").floating;
                if (f.w - w).abs() < 0.5 && (f.h - h).abs() < 0.5 {
                    return Some(Vec::new());
                }
                (f.w, f.h) = (w, h);
                vec![Effect::Redraw]
            }
            // A client may size its dialog; where it goes is ours.
            Command::RequestFrame { frame, .. } => {
                let f = &mut self.windows.get_mut(&id).expect("checked above").floating;
                (f.w, f.h) = (frame.w.max(1.0), frame.h.max(1.0));
                let mut fx = self.configure(id);
                fx.push(Effect::Redraw);
                fx
            }
            _ => unreachable!("matched above"),
        })
    }

    pub(super) fn set_parent(&mut self, id: WindowId, parent: Option<WindowId>) -> Vec<Effect> {
        let Some(w) = self.windows.get(&id) else { return Vec::new() };
        if w.parent == parent {
            return Vec::new();
        }
        // A parent must exist and be neither the window nor one of its dialogs.
        if parent.is_some_and(|p| !self.windows.contains_key(&p) || self.root_chain(p).contains(&id)) {
            return Vec::new();
        }
        let before = self.focused();
        let was_dialog = w.parent.is_some();
        let mut fx = Vec::new();
        match parent {
            Some(p) => {
                if !was_dialog {
                    // A dialog is no tab: it leaves its tabs first, as a tab
                    // that joins others does, and the tab next to it takes
                    // its place.
                    fx.extend(self.leave_tabs(id));
                    // Off its workspace: it is drawn with its parent now.
                    if let Some(slot) = self.slot_of(id).filter(|&slot| self.ws(slot).windows().any(|w| w == id)) {
                        self.ws_mut(slot).remove(id);
                        fx.extend(self.reflow(slot));
                    }
                    self.held.remove(&id);
                }
                let w = self.windows.get_mut(&id).expect("checked above");
                w.parent = Some(p);
                w.offset = (0.0, 0.0);
                (w.state, w.restore) = (WindowState::Floating, WindowState::Floating);
                self.dialogs.retain(|d| *d != id);
                self.dialogs.push(id);
                self.settle_slots();
                // A dialog that comes with the keyboard keeps it, as a new window does.
                if before == Some(id) {
                    let root = self.root(id);
                    if let Some(slot) = self.slot_of(root) {
                        self.ws_mut(slot).raise(root);
                    }
                    self.lift(id);
                }
            }
            None => {
                // A window of its own again, where it was drawn.
                let frame = self.dialog_frame(id).unwrap_or(w.floating);
                let slot = self.slot_of(self.root(id));
                self.dialogs.retain(|d| *d != id);
                self.held.retain(|_, m| *m != id);
                let w = self.windows.get_mut(&id).expect("checked above");
                w.parent = None;
                w.floating = frame;
                if let Some(slot) = slot {
                    self.ws_mut(slot).push(id);
                    fx.extend(self.reflow(slot));
                }
            }
        }
        fx.extend(self.configure(id));
        if self.focused() != before {
            fx.push(Effect::FocusChanged(self.focused()));
        }
        fx.push(Effect::Redraw);
        fx
    }

    pub(super) fn set_modal(&mut self, id: WindowId, modal: bool) -> Vec<Effect> {
        let before = self.focused();
        match self.windows.get_mut(&id) {
            Some(w) if w.modal != modal => w.modal = modal,
            _ => return Vec::new(),
        }
        let mut fx = Vec::new();
        if self.focused() != before {
            fx.push(Effect::FocusChanged(self.focused()));
        }
        fx.push(Effect::Redraw);
        fx
    }

    /// A dialog went away: its own dialogs go to its parent, and the
    /// keyboard it had goes back to the parent.
    pub(super) fn dialog_closed(&mut self, id: WindowId) -> Vec<Effect> {
        let before = self.focused();
        let root = self.root(id);
        let parent = self.windows.get(&id).and_then(|w| w.parent);
        for w in self.windows.values_mut() {
            if w.parent == Some(id) {
                w.parent = parent;
            }
        }
        self.windows.remove(&id);
        self.dialogs.retain(|d| *d != id);
        if self.held.get(&root) == Some(&id) {
            match parent.filter(|p| *p != root) {
                Some(p) => self.held.insert(root, p),
                None => self.held.remove(&root),
            };
        }
        let mut fx = Vec::new();
        if self.focused() != before {
            fx.push(Effect::FocusChanged(self.focused()));
        }
        fx.push(Effect::Redraw);
        fx
    }

    /// Window `id` is going away: its dialogs stay, windows of their own.
    pub(super) fn orphan_dialogs(&mut self, id: WindowId) -> Vec<Effect> {
        self.held.remove(&id);
        let orphans: Vec<WindowId> = self.dialogs.iter().copied().filter(|d| self.windows.get(d).is_some_and(|w| w.parent == Some(id))).collect();
        orphans.into_iter().flat_map(|d| self.set_parent(d, None)).collect()
    }

    /// `id` and the windows it is a dialog of, up to its root.
    fn root_chain(&self, mut id: WindowId) -> Vec<WindowId> {
        let mut chain = vec![id];
        while let Some(parent) = self.windows.get(&id).and_then(|w| w.parent) {
            chain.push(parent);
            id = parent;
        }
        chain
    }

    /// After every change: desktops of their own that nothing is on any
    /// more go, dialogs are on their root's workspace, and the keyboard the
    /// effects name goes to whom the family gives it.
    pub(super) fn settle(&mut self, mut fx: Vec<Effect>) -> Vec<Effect> {
        fx.extend(self.drop_own_desks());
        fx.extend(self.settle_aside());
        self.settle_tabs(&mut fx);
        if self.dialogs.is_empty() {
            return fx;
        }
        self.settle_slots();
        for e in &mut fx {
            if let Effect::FocusChanged(Some(id)) = e {
                *id = self.keyboard_of(self.root(*id));
            }
        }
        fx
    }

    fn settle_slots(&mut self) {
        for i in 0..self.dialogs.len() {
            let d = self.dialogs[i];
            let Some(root) = self.windows.get(&self.root(d)) else { continue };
            let (output, workspace) = (root.output, root.workspace);
            if let Some(w) = self.windows.get_mut(&d) {
                (w.output, w.workspace) = (output, workspace);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{desktop, frame};
    use super::*;

    /// A window and a dialog of it that has drawn at 400 × 200.
    fn with_dialog() -> (Desktop, WindowId, WindowId) {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", Some((1000.0, 700.0)));
        let (b, _) = d.open("b", "b", None);
        d.apply(Command::SetParent { id: b, parent: Some(a) });
        d.apply(Command::ContentResized { id: b, frame: (400.0, 200.0) });
        (d, a, b)
    }

    fn middle(r: Rect) -> (f32, f32) {
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    #[test]
    fn a_dialog_is_drawn_centered_right_over_its_parent() {
        let (d, a, b) = with_dialog();
        let ids: Vec<WindowId> = d.placements().iter().map(|p| p.id).collect();
        assert_eq!(ids, vec![a, b]);
        assert_eq!(middle(frame(&d, b)), middle(frame(&d, a)));
        assert_eq!(d.placements()[1].parent, Some(a));
        assert_eq!(d.stack(0), &[a], "the dialog is on no stack");
        assert_eq!(d.all_windows().collect::<Vec<_>>(), vec![a, b], "but it is a window of the desktop");
    }

    #[test]
    fn a_dialog_goes_with_its_parent() {
        let (mut d, a, b) = with_dialog();
        d.apply(Command::MoveBy { id: a, dx: -100.0, dy: 40.0 });
        assert_eq!(middle(frame(&d, b)), middle(frame(&d, a)));
        d.apply(Command::ToggleMaximize(a));
        assert_eq!(middle(frame(&d, b)), middle(d.config().work_area));
        d.apply(Command::MoveToWorkspace { id: b, workspace: 2 });
        assert_eq!((d.window(a).unwrap().workspace, d.window(b).unwrap().workspace), (2, 2), "moving the dialog moves its family");
        assert!(d.placements().is_empty());
    }

    #[test]
    fn a_dialog_is_neither_tiled_maximized_nor_fullscreen() {
        let (mut d, a, b) = with_dialog();
        let (c, _) = d.open("c", "c", None);
        d.apply(Command::ToggleTiling);
        assert_eq!(frame(&d, a).w, frame(&d, c).w, "two tiles; the dialog takes none");
        assert_eq!((frame(&d, b).w, frame(&d, b).h), (400.0, 200.0));
        assert!(d.apply(Command::ToggleMaximize(b)).is_empty());
        assert!(d.apply(Command::ToggleFullscreen(b)).is_empty());
    }

    #[test]
    fn a_modal_dialog_keeps_the_keyboard_from_its_parent() {
        let (mut d, a, b) = with_dialog();
        assert_eq!(d.focused(), Some(b), "a new dialog comes with the keyboard");
        let (c, _) = d.open("c", "c", None);
        let fx = d.apply(Command::Focus(a));
        assert_eq!(d.focused(), Some(b));
        assert!(fx.contains(&Effect::FocusChanged(Some(b))), "{fx:?}");
        let ids: Vec<WindowId> = d.placements().iter().map(|p| p.id).collect();
        assert_eq!(ids, vec![c, a, b], "the family comes up together");
        let fx = d.closed(b);
        assert!(fx.contains(&Effect::FocusChanged(Some(a))), "{fx:?}");
    }

    #[test]
    fn a_dialog_that_is_not_modal_lets_its_parent_have_the_keyboard() {
        let (mut d, a, b) = with_dialog();
        d.apply(Command::SetModal { id: b, modal: false });
        assert_eq!(d.focused(), Some(b));
        d.apply(Command::Focus(a));
        assert_eq!(d.focused(), Some(a));
        assert_eq!(d.placements().last().unwrap().id, b, "it stays over its parent");
        d.apply(Command::Focus(b));
        assert_eq!(d.focused(), Some(b));
    }

    #[test]
    fn a_dialog_of_a_dialog_goes_over_it_and_back_to_it() {
        let (mut d, a, b) = with_dialog();
        let (c, _) = d.open("c", "c", None);
        d.apply(Command::SetParent { id: c, parent: Some(b) });
        let ids: Vec<WindowId> = d.placements().iter().map(|p| p.id).collect();
        assert_eq!(ids, vec![a, b, c]);
        assert_eq!(d.focused(), Some(c));
        d.closed(c);
        assert_eq!(d.focused(), Some(b));
        assert!(d.apply(Command::SetParent { id: a, parent: Some(b) }).is_empty(), "no cycles");
    }

    #[test]
    fn a_dialog_moved_by_hand_keeps_its_place_on_the_parent() {
        let (mut d, a, b) = with_dialog();
        d.apply(Command::MoveBy { id: b, dx: 30.0, dy: -20.0 });
        let (ma, mb) = (middle(frame(&d, a)), middle(frame(&d, b)));
        assert_eq!((mb.0 - ma.0, mb.1 - ma.1), (30.0, -20.0));
        d.apply(Command::MoveBy { id: a, dx: 50.0, dy: 0.0 });
        let (ma, mb) = (middle(frame(&d, a)), middle(frame(&d, b)));
        assert_eq!((mb.0 - ma.0, mb.1 - ma.1), (30.0, -20.0));
        // It never leaves the work area, and comes back from the edge at once.
        d.apply(Command::MoveBy { id: b, dx: 0.0, dy: -5000.0 });
        assert_eq!(frame(&d, b).y, d.config().work_area.y);
        d.apply(Command::MoveBy { id: b, dx: 0.0, dy: 10.0 });
        assert_eq!(frame(&d, b).y, d.config().work_area.y + 10.0);
    }

    #[test]
    fn a_dialog_whose_parent_closes_stays_as_a_window() {
        let (mut d, a, b) = with_dialog();
        let at = frame(&d, b);
        d.closed(a);
        assert_eq!(d.window(b).unwrap().parent, None);
        assert_eq!(d.stack(0), &[b]);
        assert_eq!(frame(&d, b), at);
        assert_eq!(d.focused(), Some(b));
    }

    #[test]
    fn a_dialog_let_go_by_its_client_is_a_window_again() {
        let (mut d, a, b) = with_dialog();
        let at = frame(&d, b);
        d.apply(Command::SetParent { id: b, parent: None });
        assert_eq!(d.stack(0), &[a, b]);
        assert_eq!(frame(&d, b), at);
        assert!(d.dialogs().next().is_none());
    }

    #[test]
    fn a_tab_shown_made_a_dialog_leaves_its_tabs_and_the_tab_behind_takes_its_place() {
        let mut d = desktop();
        let (a, _) = d.open("a", "foot", None);
        let (b, _) = d.open("b", "foot", None);
        let (c, _) = d.open("c", "x", None);
        d.apply(Command::JoinTabs { id: b, into: a });
        d.apply(Command::SetParent { id: b, parent: Some(c) });
        assert!(d.all_windows().any(|w| w == a), "the tab behind is lost: {:?}", d.all_windows().collect::<Vec<_>>());
        assert!(d.placements().iter().any(|p| p.id == a), "the tab behind is drawn in its place");
        assert_eq!(d.tabs(a), None, "left alone, a plain window again");
        assert_eq!(d.window(b).unwrap().parent, Some(c));
    }

    #[test]
    fn a_tab_behind_made_a_dialog_leaves_its_tabs() {
        let mut d = desktop();
        let (a, _) = d.open("a", "foot", None);
        let (b, _) = d.open("b", "foot", None);
        let (c, _) = d.open("c", "foot", None);
        let (x, _) = d.open("x", "x", None);
        d.apply(Command::JoinTabs { id: b, into: a });
        d.apply(Command::JoinTabs { id: c, into: a });
        d.apply(Command::SetParent { id: b, parent: Some(x) });
        assert_eq!(d.tabs(a).map(|(ids, shown)| (ids.to_vec(), shown)), Some((vec![a, c], c)));
        assert!(d.dialogs().any(|w| w.id == b));
        d.apply(Command::SelectTab(a));
        assert!(d.placements().iter().any(|p| p.id == a));
    }

    #[test]
    fn a_dialog_of_a_dialog_under_another_window_takes_the_focus() {
        let mut d = desktop();
        d.open("chrome", "c", None);
        let (open_with, _) = d.open("open with", "p", None);
        let (error, _) = d.open("error", "p", None);
        d.apply(Command::SetParent { id: error, parent: Some(open_with) });
        let (claude, _) = d.open("claude", "cl", None);
        assert_eq!(d.focused(), Some(claude));
        d.apply(Command::Focus(error));
        assert_eq!(d.focused(), Some(error));
    }
}
