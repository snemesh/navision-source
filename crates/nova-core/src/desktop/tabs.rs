// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Tabs: windows that share one frame and are shown one at a time, as the
//! tabs of a terminal. The tab shown is an ordinary window on its
//! workspace; the tabs behind it are on no workspace's stack, take no tile
//! and are not drawn, and follow it wherever it goes — its output, its
//! desktop, its frame and state ([`Desktop::settle_tabs`]). Showing
//! another tab puts that window in the shown one's place: the same
//! place in the stack, the same tile, the focus if it had it.
//!
//! A tab that closes hands its frame to the tab next to it; one that
//! leaves ([`Command::DetachTab`]) floats as a window of its own. A window
//! left alone is a plain window again.

use super::{Desktop, Effect, WindowId, WindowState};
#[cfg(doc)]
use super::Command;
use crate::desktop::minimums::{fit_into, floor_of};
use crate::Rect;

/// How far a tab that leaves without a place steps from its window.
const STEP: f32 = 32.0;

/// The windows of one frame, in the order of their tabs, and the one shown.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Tabs {
    ids: Vec<WindowId>,
    shown: WindowId,
}

impl Desktop {
    /// The tabs of `id`'s window in order and the one shown; none for a
    /// window without tabs.
    pub fn tabs(&self, id: WindowId) -> Option<(&[WindowId], WindowId)> {
        self.group_of(id).map(|g| (self.tabs[g].ids.as_slice(), self.tabs[g].shown))
    }

    /// `id` is a tab behind another one: not drawn now.
    pub fn tab_behind(&self, id: WindowId) -> bool {
        self.group_of(id).is_some_and(|g| self.tabs[g].shown != id)
    }

    fn group_of(&self, id: WindowId) -> Option<usize> {
        self.tabs.iter().position(|t| t.ids.contains(&id))
    }

    /// `id`, then the tabs behind it when it is the one shown.
    pub(super) fn with_tabs(&self, id: WindowId) -> Vec<WindowId> {
        match self.group_of(id) {
            Some(g) if self.tabs[g].shown == id => {
                let t = &self.tabs[g];
                std::iter::once(id).chain(t.ids.iter().copied().filter(|w| *w != id)).collect()
            }
            _ => vec![id],
        }
    }

    /// What the user does to a tab behind its window's frame is done to
    /// the frame: the window shown. Showing it, closing it, its title and
    /// its own wishes stay its own; the size it drew is not news (it drew
    /// for the frame it will have). None: nothing to do.
    pub(super) fn to_front_tab(&self, cmd: super::Command) -> Option<super::Command> {
        use super::Command as C;
        let front = |id: WindowId| match self.group_of(id) {
            Some(g) => self.tabs[g].shown,
            None => id,
        };
        Some(match cmd {
            C::ContentResized { id, .. } if front(id) != id => return None,
            C::Minimize(id) => C::Minimize(front(id)),
            C::ToggleMaximize(id) => C::ToggleMaximize(front(id)),
            C::ToggleFullscreen(id) => C::ToggleFullscreen(front(id)),
            C::MoveBy { id, dx, dy } => C::MoveBy { id: front(id), dx, dy },
            C::ResizeTo { id, frame } => C::ResizeTo { id: front(id), frame },
            C::PlaceFloating { id, frame } => C::PlaceFloating { id: front(id), frame },
            C::SwapMaster(id) => C::SwapMaster(front(id)),
            C::ResizeTile { id, frame } => C::ResizeTile { id: front(id), frame },
            C::MoveToWorkspace { id, workspace } => C::MoveToWorkspace { id: front(id), workspace },
            C::MoveToOutput { id, output } => C::MoveToOutput { id: front(id), output },
            C::RequestFrame { id, frame } => C::RequestFrame { id: front(id), frame },
            other => other,
        })
    }

    /// `show`: `id` is shown; otherwise it takes the frame behind the tab
    /// shown, which keeps it and the focus.
    pub(super) fn join_tabs(&mut self, id: WindowId, into: WindowId, show: bool) -> Vec<Effect> {
        let into = self.root(into);
        let joinable = |d: &Self, w: WindowId| d.windows.get(&w).is_some_and(|w| w.parent.is_none());
        if id == into || !joinable(self, id) || !joinable(self, into) || self.group_of(id).is_some_and(|g| self.tabs[g].ids.contains(&into)) {
            return Vec::new();
        }
        let before = self.focused();
        let mut fx = self.leave_tabs(id);
        // Off its own desktop; the tiles there close up.
        if let Some(from) = self.slot_of(id) {
            if self.ws(from).windows().any(|w| w == id) {
                self.ws_mut(from).remove(id);
                fx.extend(self.reflow(from));
            }
        }
        let g = match self.group_of(into) {
            Some(g) => g,
            None => {
                self.tabs.push(Tabs { ids: vec![into], shown: into });
                self.tabs.len() - 1
            }
        };
        self.tabs[g].ids.push(id);
        let shown = self.tabs[g].shown;
        fx.extend(self.show_tab(g, id));
        if show {
            return self.raised_and_focused(id, before, fx);
        }
        // Shown for a moment, it took the frame's place, size and state;
        // the tab shown before takes them back, and the frame's size goes
        // to `id` as to every tab behind ([`Self::settle_tabs`]).
        fx.extend(self.show_tab(g, shown));
        self.raised_and_focused(shown, before, fx)
    }

    pub(super) fn select_tab(&mut self, id: WindowId) -> Vec<Effect> {
        let Some(g) = self.group_of(id) else { return Vec::new() };
        let before = self.focused();
        let fx = if self.tabs[g].shown == id { Vec::new() } else { self.show_tab(g, id) };
        self.raised_and_focused(id, before, fx)
    }

    pub(super) fn detach_tab(&mut self, id: WindowId, frame: Option<Rect>) -> Vec<Effect> {
        let Some(g) = self.group_of(id) else { return Vec::new() };
        let shown = self.tabs[g].shown;
        let Some(slot) = self.slot_of(shown) else { return Vec::new() };
        let Some(from) = self.frame_of_any(shown) else { return Vec::new() };
        let before = self.focused();
        let mut fx = self.leave_tabs(id);
        let Some(w) = self.windows.get(&id) else { return fx };
        let cfg = *self.cfg_of(w);
        let at = frame.unwrap_or(Rect::new(from.x + STEP, from.y + STEP, from.w, from.h));
        let floating = fit_into(at, &cfg, floor_of(w, &cfg));
        let w = self.windows.get_mut(&id).expect("looked up above");
        w.floating = floating;
        (w.state, w.restore) = (WindowState::Floating, WindowState::Floating);
        self.ws_mut(slot).push(id);
        fx.extend(if self.ws(slot).tiled { self.configure_workspace(slot) } else { self.configure(id) });
        self.raised_and_focused(id, before, fx)
    }

    pub(super) fn move_tab(&mut self, id: WindowId, index: usize) -> Vec<Effect> {
        let Some(g) = self.group_of(id) else { return Vec::new() };
        let ids = &mut self.tabs[g].ids;
        let from = ids.iter().position(|w| *w == id).expect("its group holds it");
        let to = index.min(ids.len() - 1);
        if from == to {
            return Vec::new();
        }
        let w = ids.remove(from);
        ids.insert(to, w);
        vec![Effect::Redraw]
    }

    /// A window closes: as a tab shown, it hands its place to the next tab
    /// first. What that takes, nothing for a window without tabs.
    pub(super) fn tab_closed(&mut self, id: WindowId) -> Vec<Effect> {
        if self.group_of(id).is_none() {
            return Vec::new();
        }
        let before = self.focused();
        let mut fx = self.leave_tabs(id);
        if self.focused() != before {
            fx.push(Effect::FocusChanged(self.focused()));
        }
        fx
    }

    /// The tabs behind each window go where it went and take its frame and
    /// state; each size it is told, they are told too, so a tab shown later
    /// has drawn for its frame already.
    pub(super) fn settle_tabs(&mut self, fx: &mut Vec<Effect>) {
        for g in 0..self.tabs.len() {
            let shown = self.tabs[g].shown;
            let Some(w) = self.windows.get(&shown) else { continue };
            let (output, workspace, floating, state, restore) = (w.output, w.workspace, w.floating, w.state, w.restore);
            let size = fx.iter().find_map(|e| match e {
                Effect::Configure { id, size } if *id == shown => Some(*size),
                _ => None,
            });
            for i in 0..self.tabs[g].ids.len() {
                let id = self.tabs[g].ids[i];
                if id == shown {
                    continue;
                }
                if let Some(w) = self.windows.get_mut(&id) {
                    (w.output, w.workspace, w.floating, w.state, w.restore) = (output, workspace, floating, state, restore);
                }
                if let Some(size) = size {
                    fx.push(Effect::Configure { id, size });
                }
            }
        }
    }

    /// `id` leaves its tabs: as the one shown, the tab after it (or before
    /// it, for the last) takes its place. A window left alone is a plain
    /// one again. `id` is then on no workspace, unless it had no tabs.
    pub(super) fn leave_tabs(&mut self, id: WindowId) -> Vec<Effect> {
        let Some(g) = self.group_of(id) else { return Vec::new() };
        let mut fx = Vec::new();
        if self.tabs[g].shown == id {
            let ids = &self.tabs[g].ids;
            let i = ids.iter().position(|w| *w == id).expect("its group holds it");
            let next = ids.get(i + 1).or(i.checked_sub(1).and_then(|p| ids.get(p))).copied();
            if let Some(next) = next {
                fx = self.show_tab(g, next);
            }
        }
        self.tabs[g].ids.retain(|w| *w != id);
        if self.tabs[g].ids.len() < 2 {
            self.tabs.remove(g);
        }
        fx
    }

    /// Tab `id` of group `g` takes the place of the one shown: its frame,
    /// state and desktop, its place in the stack and the tiles, its focus.
    fn show_tab(&mut self, g: usize, id: WindowId) -> Vec<Effect> {
        let old = self.tabs[g].shown;
        let Some(slot) = self.slot_of(old) else { return Vec::new() };
        let Some(o) = self.windows.get(&old) else { return Vec::new() };
        let (output, workspace, floating, state, restore) = (o.output, o.workspace, o.floating, o.state, o.restore);
        if let Some(w) = self.windows.get_mut(&id) {
            (w.output, w.workspace, w.floating, w.state, w.restore) = (output, workspace, floating, state, restore);
        }
        self.ws_mut(slot).replace(old, id);
        self.tabs[g].shown = id;
        let mut fx = self.configure(id);
        fx.push(Effect::Redraw);
        fx
    }

    /// `id` raised and focused, the focus change said once.
    fn raised_and_focused(&mut self, id: WindowId, before: Option<WindowId>, mut fx: Vec<Effect>) -> Vec<Effect> {
        fx.retain(|e| !matches!(e, Effect::FocusChanged(_)));
        fx.extend(self.focus(id).into_iter().filter(|e| !matches!(e, Effect::FocusChanged(_))));
        if self.focused() != before {
            fx.push(Effect::FocusChanged(self.focused()));
        }
        if !fx.is_empty() && !fx.contains(&Effect::Redraw) {
            fx.push(Effect::Redraw);
        }
        fx
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{desktop, frame};
    use super::super::Command;
    use super::*;

    /// Two terminals, the second a tab of the first.
    fn two_tabs() -> (Desktop, WindowId, WindowId) {
        let mut d = desktop();
        let (a, _) = d.open("a", "foot", Some((800.0, 500.0)));
        let (b, _) = d.open("b", "foot", None);
        d.apply(Command::JoinTabs { id: b, into: a });
        (d, a, b)
    }

    #[test]
    fn a_tab_joined_behind_takes_the_frame_but_not_the_focus() {
        let mut d = desktop();
        let (a, _) = d.open("a", "foot", Some((800.0, 500.0)));
        let (b, _) = d.open("b", "foot", None);
        let fx = d.apply(Command::JoinTabsBehind { id: b, into: a });
        assert_eq!(d.tabs(a), Some((&[a, b][..], a)), "the last tab, behind");
        assert_eq!(drawn(&d), vec![a], "only the one shown is drawn");
        assert_eq!(d.focused(), Some(a));
        let size = fx.iter().rev().find_map(|e| match e {
            Effect::Configure { id, size } if *id == b => Some(*size),
            _ => None,
        });
        let a_size = fx.iter().rev().find_map(|e| match e {
            Effect::Configure { id, size } if *id == a => Some(*size),
            _ => None,
        });
        assert!(size.is_some() && size == a_size, "it is told the frame's size: {fx:?}");
        d.apply(Command::SelectTab(b));
        assert_eq!((drawn(&d), d.focused()), (vec![b], Some(b)), "shown once it has drawn");
    }

    fn drawn(d: &Desktop) -> Vec<WindowId> {
        d.placements().iter().map(|p| p.id).collect()
    }

    #[test]
    fn a_new_tab_takes_the_frame_and_the_focus_and_hides_the_one_before() {
        let mut d = desktop();
        let (a, _) = d.open("a", "foot", Some((800.0, 500.0)));
        let was = frame(&d, a);
        let (b, _) = d.open("b", "foot", None);
        let fx = d.apply(Command::JoinTabs { id: b, into: a });
        assert!(fx.contains(&Effect::Configure { id: b, size: (was.w, was.h) }), "{fx:?}");
        assert!(fx.contains(&Effect::FocusChanged(Some(b))) || d.focused() == Some(b), "{fx:?}");
        assert_eq!(d.focused(), Some(b));
        assert_eq!(drawn(&d), [b], "one frame on the screen");
        assert_eq!(frame(&d, b), was);
        assert_eq!(d.tabs(a), Some((&[a, b][..], b)));
        assert!(d.tab_behind(a) && !d.tab_behind(b));
        assert_eq!(d.all_windows().collect::<Vec<_>>(), [b, a], "both still windows of the desktop");
    }

    #[test]
    fn selecting_a_tab_swaps_it_in_and_focuses_it() {
        let (mut d, a, b) = two_tabs();
        let fx = d.apply(Command::SelectTab(a));
        assert!(fx.contains(&Effect::FocusChanged(Some(a))), "{fx:?}");
        assert_eq!(drawn(&d), [a]);
        assert!(d.tab_behind(b));
        assert!(d.apply(Command::SelectTab(a)).is_empty(), "shown and focused already");
        d.apply(Command::Focus(b));
        assert_eq!((drawn(&d), d.focused()), (vec![b], Some(b)), "focusing a tab behind shows it");
    }

    #[test]
    fn the_tabs_behind_follow_the_frame() {
        let (mut d, a, b) = two_tabs();
        let fx = d.apply(Command::ResizeTo { id: b, frame: Rect::new(100.0, 100.0, 900.0, 600.0) });
        assert!(fx.contains(&Effect::Configure { id: a, size: (900.0, 600.0) }), "the tab behind draws for it too: {fx:?}");
        d.apply(Command::MoveBy { id: a, dx: 40.0, dy: 0.0 });
        assert_eq!(frame(&d, b).x, 140.0, "moving a tab behind moves the frame");
        d.apply(Command::ToggleMaximize(b));
        d.apply(Command::SelectTab(a));
        assert_eq!(frame(&d, a), d.config().work_area, "a maximized frame stays maximized");
        d.apply(Command::MoveToWorkspace { id: a, workspace: 2 });
        assert!(drawn(&d).is_empty());
        assert_eq!((d.window(a).unwrap().workspace, d.window(b).unwrap().workspace), (2, 2));
    }

    #[test]
    fn a_tab_that_closes_hands_its_frame_to_the_next() {
        let mut d = desktop();
        let (a, _) = d.open("a", "foot", None);
        let (b, _) = d.open("b", "foot", None);
        let (c, _) = d.open("c", "foot", None);
        d.apply(Command::JoinTabs { id: b, into: a });
        d.apply(Command::JoinTabs { id: c, into: a });
        d.apply(Command::SelectTab(b));
        let fx = d.closed(b);
        assert!(fx.contains(&Effect::FocusChanged(Some(c))), "the tab after it: {fx:?}");
        assert_eq!(drawn(&d), [c]);
        d.closed(a);
        assert_eq!(d.tabs(c), None, "left alone: a plain window");
        assert_eq!(drawn(&d), [c]);
        d.closed(c);
        assert!(drawn(&d).is_empty() && d.all_windows().next().is_none());
    }

    #[test]
    fn a_tab_behind_closes_without_a_change_on_the_screen() {
        let (mut d, a, b) = two_tabs();
        let fx = d.closed(a);
        assert!(!fx.iter().any(|e| matches!(e, Effect::FocusChanged(_))), "{fx:?}");
        assert_eq!((drawn(&d), d.tabs(b)), (vec![b], None));
    }

    #[test]
    fn a_detached_tab_is_a_window_of_its_own() {
        let (mut d, a, b) = two_tabs();
        let at = Rect::new(300.0, 300.0, 800.0, 500.0);
        let fx = d.apply(Command::DetachTab { id: b, frame: Some(at) });
        assert!(fx.contains(&Effect::FocusChanged(Some(b))) || d.focused() == Some(b), "{fx:?}");
        assert_eq!(drawn(&d), [a, b], "two frames, the one that left on top");
        assert_eq!(frame(&d, b), at);
        assert_eq!((d.tabs(a), d.tabs(b)), (None, None));
        assert_eq!(d.focused(), Some(b));
        // And back: dropped on the other's tab bar.
        d.apply(Command::JoinTabs { id: a, into: b });
        assert_eq!((drawn(&d), d.tabs(b)), (vec![a], Some((&[b, a][..], a))));
    }

    #[test]
    fn a_tab_behind_leaves_beside_the_frame() {
        let (mut d, a, b) = two_tabs();
        let f = frame(&d, b);
        d.apply(Command::DetachTab { id: a, frame: None });
        assert_eq!(frame(&d, a), Rect::new(f.x + STEP, f.y + STEP, f.w, f.h));
        assert_eq!(drawn(&d), [b, a]);
    }

    #[test]
    fn tabs_keep_the_tile_of_their_frame() {
        let mut d = desktop();
        let (a, _) = d.open("a", "foot", None);
        let (x, _) = d.open("x", "files", None);
        d.apply(Command::ToggleTiling);
        let tile = frame(&d, a);
        let (b, _) = d.open("b", "foot", None);
        d.apply(Command::JoinTabs { id: b, into: a });
        assert_eq!(frame(&d, b), tile, "the new tab took the frame's tile, the tiles closed up again");
        assert_eq!(drawn(&d).len(), 2);
        d.apply(Command::DetachTab { id: b, frame: None });
        assert_eq!(drawn(&d).len(), 3, "a tile of its own");
        assert!(d.is_tiled() && frame(&d, x) != frame(&d, b));
    }

    #[test]
    fn tabs_move_along_the_bar() {
        let mut d = desktop();
        let ids: Vec<_> = (0..3).map(|i| d.open(&i.to_string(), "foot", None).0).collect();
        d.apply(Command::JoinTabs { id: ids[1], into: ids[0] });
        d.apply(Command::JoinTabs { id: ids[2], into: ids[0] });
        d.apply(Command::MoveTab { id: ids[2], index: 0 });
        assert_eq!(d.tabs(ids[0]).unwrap().0, [ids[2], ids[0], ids[1]]);
        assert!(d.apply(Command::MoveTab { id: ids[2], index: 0 }).is_empty());
    }

    #[test]
    fn a_window_does_not_join_itself_or_a_dialog() {
        let (mut d, a, b) = two_tabs();
        assert!(d.apply(Command::JoinTabs { id: a, into: b }).is_empty(), "the same frame");
        let (c, _) = d.open("c", "dialog", None);
        d.apply(Command::SetParent { id: c, parent: Some(b) });
        assert!(d.apply(Command::JoinTabs { id: c, into: b }).is_empty());
    }

    #[test]
    fn a_minimized_frame_comes_back_with_the_tab_chosen() {
        let (mut d, a, b) = two_tabs();
        d.apply(Command::Minimize(b));
        assert!(drawn(&d).is_empty());
        d.apply(Command::Focus(a));
        assert_eq!((drawn(&d), d.focused()), (vec![a], Some(a)));
    }
}
