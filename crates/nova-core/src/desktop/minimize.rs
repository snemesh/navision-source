// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Minimizing: a window leaves the screen for the dock and comes back when
//! it is focused again (a dock click, a taskbar, an agent). It keeps its
//! workspace, its state and its floating frame meanwhile; its dialogs go
//! and come back with it, and minimizing a dialog minimizes its window.

use super::{Desktop, Effect, OutputId, WindowId};

impl Desktop {
    /// Hide `id`: it is no longer drawn and takes no tile; the focus goes
    /// to the next window. Nothing for a window minimized already.
    pub(super) fn minimize(&mut self, id: WindowId) -> Vec<Effect> {
        let id = self.root(id);
        let Some(slot) = self.slot_of(id) else { return Vec::new() };
        if self.ws(slot).hidden().contains(&id) {
            return Vec::new();
        }
        // Where it was drawn, for the adapter to fly it from there.
        let shown = slot.1 == self.outputs[slot.0].active;
        let from = shown.then(|| self.slot_placements(slot).into_iter().find(|p| p.id == id)).flatten();
        let before = self.focused();
        self.ws_mut(slot).hide(id);
        let mut fx = self.reflow(slot);
        if self.focused() != before {
            fx.push(Effect::FocusChanged(self.focused()));
        }
        if let Some(from) = from {
            fx.push(Effect::Minimized { id, from });
        }
        fx.push(Effect::Redraw);
        fx
    }

    /// Whether `id` is minimized (a dialog: its window).
    pub fn minimized(&self, id: WindowId) -> bool {
        let id = self.root(id);
        self.slot_of(id).is_some_and(|slot| self.ws(slot).hidden().contains(&id))
    }

    /// The minimized windows of the workspace `output` shows, the latest last.
    pub fn minimized_on(&self, output: OutputId) -> Vec<WindowId> {
        self.index(output).map(|i| self.ws((i, self.outputs[i].active)).hidden().to_vec()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{desktop, frame};
    use super::super::{Command, WindowState};
    use super::*;
    use crate::layout::tile;

    #[test]
    fn moving_a_minimized_window_keeps_it_hidden_and_leaves_the_focus() {
        let mut d = desktop();
        let screen = d.config().screen;
        let area = d.config().work_area;
        let (left, _) = d.add_output("left", screen, area);
        let (right, _) = d.add_output("right", crate::Rect { x: screen.w, ..screen }, crate::Rect { x: screen.w + area.x, ..area });
        let (a, _) = d.open("a", "a", None);
        let (b, _) = d.open("b", "b", None);
        d.apply(Command::Minimize(b));

        let workspace_fx = d.apply(Command::MoveToWorkspace { id: b, workspace: 1 });
        assert!(d.minimized(b));
        assert!(d.minimized_on(left).is_empty());
        assert!(!workspace_fx.iter().any(|e| matches!(e, Effect::FocusChanged(_))), "{workspace_fx:?}");

        let output_fx = d.apply(Command::MoveToOutput { id: b, output: right });
        assert!(d.minimized(b));
        assert_eq!(d.minimized_on(right), [b]);
        assert!(d.output_placements(right).is_empty());
        assert_eq!(d.focused(), Some(a));
        assert!(!output_fx.iter().any(|e| matches!(e, Effect::FocusChanged(_))), "{output_fx:?}");

        let restore_fx = d.apply(Command::Focus(b));
        assert!(restore_fx.contains(&Effect::Restored(b)));
        assert_eq!(d.focused(), Some(b));
    }

    #[test]
    fn a_minimized_window_is_not_drawn_and_gives_up_the_focus() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", Some((600.0, 400.0)));
        let (b, _) = d.open("b", "b", Some((600.0, 400.0)));
        let was = frame(&d, b);
        let fx = d.apply(Command::Minimize(b));
        assert!(fx.contains(&Effect::FocusChanged(Some(a))), "{fx:?}");
        let from = fx.iter().find_map(|e| match e {
            Effect::Minimized { id, from } if *id == b => Some(*from),
            _ => None,
        });
        assert_eq!(from.map(|p| p.frame), Some(was), "the adapter learns where it was");
        assert_eq!(d.placements().iter().map(|p| p.id).collect::<Vec<_>>(), [a]);
        assert!(d.minimized(b) && !d.minimized(a));
        assert_eq!(d.minimized_on(d.active_output()), [b]);
        assert!(d.apply(Command::Minimize(b)).is_empty(), "minimized once");
        assert_eq!(d.all_windows().collect::<Vec<_>>(), [a, b], "still listed");
        assert_eq!(d.frame(b), Some(was), "its frame waits for it");
    }

    #[test]
    fn focusing_a_minimized_window_brings_it_back_as_it_was() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", None);
        d.apply(Command::ToggleMaximize(a));
        d.apply(Command::Minimize(a));
        assert_eq!(d.focused(), None);
        let fx = d.apply(Command::Focus(a));
        assert!(fx.contains(&Effect::Restored(a)) && fx.contains(&Effect::FocusChanged(Some(a))), "{fx:?}");
        assert!(!d.minimized(a));
        assert_eq!(d.window(a).unwrap().state, WindowState::Maximized);
        assert_eq!(frame(&d, a), d.config().work_area);
        assert!(d.apply(Command::Focus(a)).is_empty(), "shown and focused: nothing more");
    }

    #[test]
    fn tiles_close_up_while_a_window_is_minimized_and_open_again_for_it() {
        let mut d = desktop();
        let ids: Vec<_> = (0..3).map(|i| d.open(&i.to_string(), "x", None).0).collect();
        d.apply(Command::ToggleTiling);
        let fx = d.apply(Command::Minimize(ids[0]));
        let two = tile(d.config(), 2);
        assert!(fx.contains(&Effect::Configure { id: ids[1], size: (two[0].w, two[0].h) }), "{fx:?}");
        assert_eq!((frame(&d, ids[1]), frame(&d, ids[2])), (two[0], two[1]));
        d.apply(Command::Minimize(ids[1]));
        d.apply(Command::Minimize(ids[2]));
        assert!(d.is_tiled(), "all minimized: the desktop stays tiled for them");
        let fx = d.apply(Command::Focus(ids[0]));
        let one = tile(d.config(), 1)[0];
        assert!(fx.contains(&Effect::Configure { id: ids[0], size: (one.w, one.h) }), "the whole desktop is its tile: {fx:?}");
        assert_eq!(frame(&d, ids[0]), one);
    }

    #[test]
    fn a_window_on_a_desktop_not_shown_minimizes_without_a_flight() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", None);
        d.apply(Command::SwitchWorkspace(1));
        let fx = d.apply(Command::Minimize(a));
        assert!(!fx.iter().any(|e| matches!(e, Effect::Minimized { .. } | Effect::FocusChanged(_))), "{fx:?}");
        assert!(d.minimized(a) && d.minimized_on(d.active_output()).is_empty());
        assert!(d.apply(Command::Focus(a)).is_empty(), "focus stays with the desktop shown");
        d.apply(Command::SwitchWorkspace(0));
        assert_eq!(d.focused(), None, "nothing to focus there but the minimized window");
        assert!(d.apply(Command::Focus(a)).contains(&Effect::Restored(a)));
    }

    #[test]
    fn a_window_goes_into_the_dock_with_its_dialog_and_comes_back_with_it() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", Some((800.0, 600.0)));
        let (dialog, _) = d.open("save", "a", Some((300.0, 200.0)));
        d.apply(Command::SetParent { id: dialog, parent: Some(a) });
        // The dialog's «—» minimizes its window.
        let fx = d.apply(Command::Minimize(dialog));
        assert!(fx.iter().any(|e| matches!(e, Effect::Minimized { id, .. } if *id == a)), "{fx:?}");
        assert!(d.placements().is_empty(), "neither is drawn");
        assert!(d.minimized(a) && d.minimized(dialog));
        assert_eq!(d.all_windows().collect::<Vec<_>>(), [a, dialog], "both still listed");
        let fx = d.apply(Command::Focus(dialog));
        assert!(fx.contains(&Effect::Restored(a)), "{fx:?}");
        assert_eq!(d.placements().iter().map(|p| p.id).collect::<Vec<_>>(), [a, dialog]);
        assert_eq!(d.focused(), Some(dialog), "the dialog gets the keyboard back");
    }

    #[test]
    fn closing_a_minimized_window_forgets_it() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", None);
        let (b, _) = d.open("b", "b", None);
        d.apply(Command::Minimize(a));
        d.closed(a);
        assert!(!d.minimized(a) && d.all_windows().collect::<Vec<_>>() == [b]);
        assert_eq!(d.focused(), Some(b));
    }

    #[test]
    fn minimized_windows_follow_an_unplugged_monitor() {
        let mut d = desktop();
        let (left, _) = d.add_output("A", crate::Rect::new(0.0, 0.0, 1920.0, 1080.0), crate::Rect::new(0.0, 40.0, 1920.0, 1000.0));
        let (right, _) = d.add_output("B", crate::Rect::new(1920.0, 0.0, 1920.0, 1080.0), crate::Rect::new(1920.0, 40.0, 1920.0, 1000.0));
        d.apply(Command::FocusOutput(right));
        let (a, _) = d.open("a", "a", None);
        d.apply(Command::Minimize(a));
        d.remove_output(right);
        assert_eq!(d.window(a).unwrap().output, left);
        assert!(d.minimized(a));
        assert!(d.window(a).unwrap().floating.x < 1920.0, "moved onto the output left");
    }
}
