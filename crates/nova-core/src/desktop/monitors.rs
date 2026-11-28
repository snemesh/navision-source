// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Monitors coming, going and moving, and windows going from one to
//! another: the windows of an unplugged output wait on another one and
//! go home when it is back.

use super::{Desktop, Effect, Home, Output, OutputId, Slot, WindowId};
use super::minimums::{fit_into, floor_of};
use crate::layout::LayoutConfig;
use crate::Rect;

impl Desktop {
    /// A monitor appeared at `screen`, `work_area` of it free for windows.
    /// The output assumed before any backend made one becomes it; the
    /// windows that had to leave an output of this name come back to it.
    pub fn add_output(&mut self, name: &str, screen: Rect, work_area: Rect) -> (OutputId, Vec<Effect>) {
        let before = self.focused();
        let index = if self.outputs.len() == 1 && self.outputs[0].name.is_empty() {
            let o = &mut self.outputs[0];
            o.name = name.to_owned();
            o.cfg.screen = screen;
            o.cfg.work_area = work_area;
            0
        } else {
            let id = OutputId(self.next_output);
            self.next_output += 1;
            let cfg = LayoutConfig { screen, work_area, ..self.outputs[0].cfg };
            let mut workspaces = self.fresh_workspaces(self.workspace_count());
            // A desktop of a window's own is one on every output ([`super::own_desk`]).
            for (ws, known) in workspaces.iter_mut().zip(&self.outputs[0].workspaces) {
                ws.owner = known.owner;
            }
            self.outputs.push(Output { id, name: name.to_owned(), cfg, workspaces, active: 0 });
            self.outputs.len() - 1
        };
        let mut fx = self.homecoming(index);
        fx.extend(self.configure_output(index));
        if self.focused() != before {
            fx.insert(0, Effect::FocusChanged(self.focused()));
        }
        (self.outputs[index].id, self.settle(fx))
    }

    /// Windows whose output went away and was named like this one go back
    /// to their workspace and place on it. Returns what the workspaces they
    /// left need: their tiles close the gaps.
    fn homecoming(&mut self, index: usize) -> Vec<Effect> {
        let name = self.outputs[index].name.clone();
        let stacked: Vec<WindowId> = self
            .all_windows()
            .filter(|id| self.windows[id].home.as_ref().is_some_and(|h| h.output == name))
            .collect();
        // They take their tiles in the order they had them, and are then
        // stacked as they were (the one on top has the focus).
        let mut coming = stacked.clone();
        coming.sort_by_key(|id| self.slot_of(*id).map(|slot| (slot, self.ws(slot).tile_index(*id))));
        let cfg = self.outputs[index].cfg;
        let mut left: Vec<Slot> = Vec::new();
        for id in coming {
            let Some(from) = self.slot_of(id) else { continue };
            let w = self.windows.get_mut(&id).expect("listed above");
            let home = w.home.take().expect("listed above");
            let to = (index, home.workspace.min(self.outputs[index].workspaces.len() - 1));
            // Its workspace is tiled as it was when the output went away.
            if let Some(tiling) = home.tiling {
                let ws = self.ws_mut(to);
                (ws.tiled, ws.tiling) = (true, tiling);
            }
            let w = self.windows.get_mut(&id).expect("listed above");
            let min = floor_of(w, &cfg);
            w.floating = fit_into(Rect::new(cfg.screen.x + home.floating.x, cfg.screen.y + home.floating.y, home.floating.w, home.floating.h), &cfg, min);
            // The user stays on the output they work on.
            self.relink(id, from, to, false);
            if !left.contains(&from) {
                left.push(from);
            }
        }
        for id in stacked {
            if let Some(slot) = self.slot_of(id) {
                self.ws_mut(slot).raise(id);
            }
        }
        left.into_iter().flat_map(|slot| self.reflow(slot)).collect()
    }

    /// A monitor went away. Its windows go to the same workspaces of the
    /// active output (another one when it was the active one), placed as
    /// they were in its work area as far as they fit, and remember where
    /// they came from. The last output stays, nameless, with its windows
    /// as they are, for the next monitor to take over.
    pub fn remove_output(&mut self, id: OutputId) -> Vec<Effect> {
        let Some(gone) = self.index(id) else { return Vec::new() };
        if self.outputs.len() == 1 {
            self.outputs[0].name.clear();
            return Vec::new();
        }
        let before = self.focused();
        let to = if self.active != gone { self.active } else if gone == 0 { 1 } else { 0 };
        let (name, from_cfg, to_cfg) = (self.outputs[gone].name.clone(), self.outputs[gone].cfg, self.outputs[to].cfg);
        let to_id = self.outputs[to].id;
        for i in 0..self.workspace_count() {
            let ws = std::mem::take(&mut self.outputs[gone].workspaces[i]);
            let tiling = ws.tiled.then_some(ws.tiling);
            for wid in ws.windows() {
                let w = self.windows.get_mut(&wid).expect("every stacked window exists");
                // Evacuated twice, it still wants its first output.
                let s = from_cfg.screen;
                let floating = Rect::new(w.floating.x - s.x, w.floating.y - s.y, w.floating.w, w.floating.h);
                w.home.get_or_insert_with(|| Home { output: name.clone(), workspace: i, floating, tiling });
                w.floating = relocate(w.floating, &from_cfg, &to_cfg, floor_of(w, &to_cfg));
                w.output = to_id;
                w.workspace = i;
            }
            self.outputs[to].workspaces[i].absorb(ws);
        }
        let active = if self.active == gone { to_id } else { self.outputs[self.active].id };
        self.outputs.remove(gone);
        self.active = self.index(active).expect("the active output stays");
        let mut fx = Vec::new();
        if self.focused() != before {
            fx.push(Effect::FocusChanged(self.focused()));
        }
        fx.extend(self.configure_output(self.index(to_id).expect("kept")));
        self.settle(fx)
    }

    pub(super) fn focus_output(&mut self, output: OutputId) -> Vec<Effect> {
        let Some(i) = self.index(output) else { return Vec::new() };
        if i == self.active {
            return Vec::new();
        }
        let before = self.focused();
        self.active = i;
        let mut fx = Vec::new();
        if self.focused() != before {
            fx.push(Effect::FocusChanged(self.focused()));
        }
        fx.push(Effect::Redraw);
        fx
    }

    /// As [`Self::move_to_workspace`]: the tiles it leaves close the gap,
    /// and a tiled workspace it comes to gives it a tile.
    pub(super) fn move_to_output(&mut self, id: WindowId, output: OutputId) -> Vec<Effect> {
        let (Some(from), Some(to)) = (self.slot_of(id), self.index(output)) else { return Vec::new() };
        if from.0 == to {
            return Vec::new();
        }
        let before = self.focused();
        let target = (to, self.outputs[to].active);
        let (from_cfg, to_cfg) = (self.outputs[from.0].cfg, self.outputs[to].cfg);
        let w = self.windows.get_mut(&id).expect("checked above");
        w.floating = relocate(w.floating, &from_cfg, &to_cfg, floor_of(w, &to_cfg));
        w.home = None;
        self.relink(id, from, target, true);
        let mut fx = Vec::new();
        if self.focused() != before {
            fx.push(Effect::FocusChanged(self.focused()));
        }
        fx.extend(self.arrived(id, from, target));
        fx.push(Effect::Redraw);
        fx
    }

    pub(super) fn set_work_area(&mut self, output: OutputId, area: Rect) -> Vec<Effect> {
        let Some(i) = self.index(output) else { return Vec::new() };
        self.outputs[i].cfg.work_area = area;
        self.configure_output(i)
    }

    /// The output moved or changed size. Its floating windows move with
    /// its top left corner, so a monitor placed elsewhere keeps them; on a
    /// screen that got smaller (another mode, another scale) they are made
    /// to fit its work area, so none is left off it or larger than it.
    /// The work area keeps its insets from the screen's edges until the
    /// shell says otherwise ([`Self::set_work_area`]).
    pub(super) fn set_screen(&mut self, output: OutputId, screen: Rect) -> Vec<Effect> {
        let Some(i) = self.index(output) else { return Vec::new() };
        let cfg = &mut self.outputs[i].cfg;
        let (old, area) = (cfg.screen, cfg.work_area);
        let (dx, dy) = (screen.x - old.x, screen.y - old.y);
        let shrank = screen.w < old.w || screen.h < old.h;
        cfg.screen = screen;
        cfg.work_area = Rect::new(
            screen.x + (area.x - old.x),
            screen.y + (area.y - old.y),
            (screen.w - (old.w - area.w)).max(1.0),
            (screen.h - (old.h - area.h)).max(1.0),
        );
        let cfg = *cfg;
        for w in self.windows.values_mut().filter(|w| w.output == output) {
            w.floating.x += dx;
            w.floating.y += dy;
            if shrank {
                w.floating = fit_into(w.floating, &cfg, floor_of(w, &cfg));
            }
        }
        self.configure_output(i)
    }
}

/// `frame` moved from one output's work area to the same place in
/// another's, made to fit it no smaller than `min`.
fn relocate(frame: Rect, from: &LayoutConfig, to: &LayoutConfig, min: (f32, f32)) -> Rect {
    let (a, b) = (from.work_area, to.work_area);
    fit_into(Rect::new(b.x + frame.x - a.x, b.y + frame.y - a.y, frame.w, frame.h), to, min)
}


// Several outputs: the first is the 1920×1080 one of the domain's tests,
// as a backend names it; the second is a 1280×1024 monitor to its right.
#[cfg(test)]
mod tests {
    use super::super::tests::{desktop, frame};
    use super::super::Command;
    use super::*;
    use crate::layout::tile;

    const LEFT: Rect = Rect::new(0.0, 0.0, 1920.0, 1080.0);
    const RIGHT: Rect = Rect::new(1920.0, 0.0, 1280.0, 1024.0);

    fn area(screen: Rect) -> Rect {
        Rect::new(screen.x + 12.0, screen.y + 50.0, screen.w - 24.0, screen.h - 146.0)
    }

    fn two_outputs() -> (Desktop, OutputId, OutputId) {
        let mut d = desktop();
        let (left, fx) = d.add_output("HDMI-A-1", LEFT, area(LEFT));
        assert_eq!(left, OutputId(0), "the first monitor is the output assumed so far");
        assert!(!fx.iter().any(|e| matches!(e, Effect::FocusChanged(_))));
        let (right, _) = d.add_output("DP-1", RIGHT, area(RIGHT));
        (d, left, right)
    }

    #[test]
    fn the_first_monitor_takes_over_the_assumed_output() {
        let mut d = desktop();
        let (a, _) = d.open("a", "a", None);
        let (id, fx) = d.add_output("HDMI-A-1", Rect::new(0.0, 0.0, 1280.0, 800.0), Rect::new(12.0, 50.0, 1256.0, 654.0));
        assert_eq!(d.outputs().len(), 1);
        assert_eq!(d.output(id).unwrap().name, "HDMI-A-1");
        assert_eq!(d.config().screen, Rect::new(0.0, 0.0, 1280.0, 800.0));
        assert_eq!(d.window(a).unwrap().output, id);
        assert_eq!(fx.last(), Some(&Effect::Redraw));
    }

    #[test]
    fn each_output_shows_its_own_workspace_and_new_windows_open_on_the_active_one() {
        let (mut d, left, right) = two_outputs();
        let (a, _) = d.open("a", "a", Some((600.0, 400.0)));
        assert_eq!(d.window(a).unwrap().output, left);
        let fx = d.apply(Command::FocusOutput(right));
        assert_eq!(fx, vec![Effect::FocusChanged(None), Effect::Redraw], "nothing to focus on the empty monitor");
        assert!(d.apply(Command::FocusOutput(right)).is_empty());
        let (b, _) = d.open("b", "b", Some((600.0, 400.0)));
        let f = frame(&d, b);
        assert!(RIGHT.x <= f.x && f.x + f.w <= RIGHT.x + RIGHT.w, "centered on the right monitor: {f:?}");
        // Switching desktops on the right monitor leaves the left one as it is.
        d.apply(Command::SwitchWorkspace(2));
        assert_eq!(d.output(right).unwrap().active_workspace(), 2);
        assert_eq!(d.output(left).unwrap().active_workspace(), 0);
        let shown: Vec<_> = d.placements().iter().map(|p| p.id).collect();
        assert_eq!(shown, [a], "b is on the hidden workspace of the right monitor");
        d.apply(Command::SwitchWorkspace(0));
        let p = d.placements();
        assert_eq!(p.iter().map(|p| p.id).collect::<Vec<_>>(), [a, b], "the active output's windows come last");
        assert!(!p[0].focused && p[1].focused, "one window has the keyboard");
        assert_eq!(d.output_placements(left).len(), 1);
        // Back to the left monitor: the keyboard goes to its window.
        assert_eq!(d.apply(Command::FocusOutput(left)), vec![Effect::FocusChanged(Some(a)), Effect::Redraw]);
        assert_eq!(d.output(right).unwrap().focus(), Some(b), "the right monitor keeps its focus for later");
        assert_eq!(d.output_at(2000.0, 10.0), Some(right));
        assert_eq!(d.output_at(2000.0, 1050.0), None);
    }

    #[test]
    fn focusing_a_window_makes_its_output_active() {
        let (mut d, left, right) = two_outputs();
        let (a, _) = d.open("a", "a", None);
        d.apply(Command::FocusOutput(right));
        let (b, _) = d.open("b", "b", None);
        let fx = d.apply(Command::Focus(a));
        assert!(fx.contains(&Effect::FocusChanged(Some(a))));
        assert_eq!(d.active_output(), left);
        assert_eq!(d.focused(), Some(a));
        d.apply(Command::Focus(b));
        assert_eq!(d.active_output(), right);
    }

    #[test]
    fn maximize_fullscreen_and_tiling_use_the_windows_own_output() {
        let (mut d, left, right) = two_outputs();
        let (a, _) = d.open("a", "a", None);
        d.apply(Command::FocusOutput(right));
        let (b, _) = d.open("b", "b", None);
        let (c, _) = d.open("c", "c", None);
        let fx = d.apply(Command::ToggleMaximize(b));
        assert!(fx.contains(&Effect::Configure { id: b, size: (area(RIGHT).w, area(RIGHT).h) }));
        assert_eq!(frame(&d, b), area(RIGHT));
        d.apply(Command::ToggleFullscreen(c));
        assert_eq!(frame(&d, c), RIGHT);
        d.apply(Command::ToggleFullscreen(c));
        d.apply(Command::ToggleTiling);
        assert!(d.output(right).unwrap().tiled_on(0) && !d.output(left).unwrap().tiled_on(0));
        assert_eq!(frame(&d, c), tile(d.output(right).unwrap().config(), 2)[1]);
        assert!(frame(&d, a).w < 1920.0, "the left monitor's window floats as it was");
        // A new work area (another program's panel) reflows only its output.
        let fx = d.apply(Command::SetWorkArea { output: left, area: Rect::new(12.0, 80.0, 1896.0, 900.0) });
        assert!(fx.iter().all(|e| !matches!(e, Effect::Configure { id, .. } if *id != a)), "{fx:?}");
    }

    #[test]
    fn a_window_moves_to_another_output_at_the_same_place() {
        let (mut d, left, right) = two_outputs();
        let (a, _) = d.open("a", "a", Some((600.0, 400.0)));
        let (b, _) = d.open("b", "b", Some((2000.0, 400.0)));
        let before = frame(&d, a);
        let fx = d.apply(Command::MoveToOutput { id: a, output: right });
        assert!(!fx.iter().any(|e| matches!(e, Effect::FocusChanged(_))), "a was not focused: {fx:?}");
        let w = d.window(a).unwrap();
        assert_eq!((w.output, w.workspace), (right, 0));
        let after = frame(&d, a);
        assert_eq!((after.x - RIGHT.x, after.y, after.w), (before.x, before.y, 600.0));
        assert_eq!(d.output(right).unwrap().focus(), Some(a));
        // The focused window takes the keyboard along; too wide, it is made to fit.
        let fx = d.apply(Command::MoveToOutput { id: b, output: right });
        assert!(fx.contains(&Effect::Configure { id: b, size: (area(RIGHT).w, 400.0) }), "{fx:?}");
        assert_eq!(d.active_output(), right);
        assert_eq!(d.focused(), Some(b));
        assert!(d.output(left).unwrap().stack(0).is_empty());
        assert!(d.apply(Command::MoveToOutput { id: b, output: right }).is_empty());
        assert!(d.apply(Command::MoveToOutput { id: b, output: OutputId(9) }).is_empty());
        // Maximized, it takes the new output's work area.
        d.apply(Command::ToggleMaximize(b));
        d.apply(Command::MoveToOutput { id: b, output: left });
        assert_eq!(frame(&d, b), area(LEFT));
    }

    #[test]
    fn a_window_sent_to_another_output_keeps_both_tiled() {
        let (mut d, left, right) = two_outputs();
        let ids: Vec<_> = (0..3).map(|i| d.open(&i.to_string(), "x", None).0).collect();
        d.apply(Command::ToggleTiling);
        d.apply(Command::FocusOutput(right));
        let (r, _) = d.open("r", "r", None);
        d.apply(Command::ToggleTiling);
        let fx = d.apply(Command::MoveToOutput { id: ids[0], output: right });
        let (lc, rc) = (*d.output(left).unwrap().config(), *d.output(right).unwrap().config());
        assert!(d.output(left).unwrap().tiled_on(0) && d.output(right).unwrap().tiled_on(0));
        assert_eq!(d.frame(ids[1]), Some(tile(&lc, 2)[0]), "the tiles left close the gap");
        assert_eq!(d.frame(r), Some(tile(&rc, 2)[0]));
        assert_eq!(d.frame(ids[0]), Some(tile(&rc, 2)[1]), "it takes a tile there");
        for (id, f) in [(ids[2], tile(&lc, 2)[1]), (r, tile(&rc, 2)[0])] {
            assert!(fx.contains(&Effect::Configure { id, size: (f.w, f.h) }), "{fx:?}");
        }
    }

    #[test]
    fn dragging_a_window_across_the_edge_takes_it_to_the_other_output() {
        let (mut d, _left, right) = two_outputs();
        let (a, _) = d.open("a", "a", Some((600.0, 400.0)));
        let f = frame(&d, a);
        // Its middle stays on the left: it stays there, drawn over the edge.
        let dx = 1920.0 - (f.x + f.w / 2.0) - 1.0;
        d.apply(Command::MoveBy { id: a, dx, dy: 0.0 });
        assert_ne!(d.window(a).unwrap().output, right);
        d.apply(Command::MoveBy { id: a, dx: 2.0, dy: -5000.0 });
        let w = d.window(a).unwrap();
        assert_eq!(w.output, right, "its middle crossed");
        assert_eq!(d.active_output(), right, "the keyboard went along");
        assert_eq!(d.focused(), Some(a));
        assert_eq!(frame(&d, a).y, 50.0, "the title bar stays below the right monitor's top bar");
    }

    #[test]
    fn a_window_dragged_onto_the_active_output_tells_whom_the_keyboard_is_for() {
        let (mut d, left, right) = two_outputs();
        let (a, _) = d.open("a", "a", Some((600.0, 400.0)));
        d.apply(Command::FocusOutput(right));
        let (b, _) = d.open("b", "b", Some((600.0, 400.0)));
        d.apply(Command::FocusOutput(left));
        assert_eq!(d.focused(), Some(a));
        // b, without the keyboard, is moved onto the left monitor and comes up there.
        let fx = d.apply(Command::MoveBy { id: b, dx: -1500.0, dy: 0.0 });
        assert_eq!(d.window(b).unwrap().output, left);
        assert_eq!(d.focused(), Some(b));
        assert!(fx.contains(&Effect::FocusChanged(Some(b))), "{fx:?}");
    }

    #[test]
    fn a_vanished_outputs_windows_wait_on_another_and_come_back() {
        let (mut d, left, right) = two_outputs();
        let (a, _) = d.open("a", "a", Some((600.0, 400.0)));
        d.apply(Command::FocusOutput(right));
        d.apply(Command::SwitchWorkspace(1));
        let (b, _) = d.open("b", "b", Some((500.0, 300.0)));
        d.apply(Command::MoveBy { id: b, dx: 200.0, dy: 100.0 });
        let (c, _) = d.open("c", "c", None);
        d.apply(Command::ToggleMaximize(c));
        let b_before = d.frame(b).unwrap();
        let fx = d.remove_output(right);
        assert!(fx.contains(&Effect::FocusChanged(Some(a))), "the left monitor's window gets the keyboard: {fx:?}");
        assert!(fx.contains(&Effect::Configure { id: c, size: (area(LEFT).w, area(LEFT).h) }), "maximized on the left now");
        assert_eq!(d.outputs().len(), 1);
        assert_eq!(d.active_output(), left);
        for id in [b, c] {
            let w = d.window(id).unwrap();
            assert_eq!((w.output, w.workspace), (left, 1), "the same workspace on the remaining output");
        }
        let f = d.frame(b).unwrap();
        assert!(f.x + f.w <= 1920.0 && f.y >= 50.0, "inside the left work area: {f:?}");
        assert!(d.output(left).unwrap().stack(1).ends_with(&[b, c]));
        // The monitor comes back (with a new id): b and c go home.
        let (back, _) = d.add_output("DP-1", RIGHT, area(RIGHT));
        assert_ne!(back, right);
        let w = d.window(b).unwrap();
        assert_eq!((w.output, w.workspace), (back, 1));
        assert_eq!(d.frame(b).unwrap(), b_before, "at its old place");
        assert_eq!(d.frame(c).unwrap(), area(RIGHT));
        assert!(d.output(left).unwrap().stack(1).is_empty());
        assert_eq!(d.window(a).unwrap().output, left);
        assert_eq!(d.active_output(), left, "the user stays on the monitor they work on");
    }

    #[test]
    fn a_minimized_window_comes_home_without_being_restored() {
        let (mut d, left, right) = two_outputs();
        d.apply(Command::FocusOutput(right));
        d.apply(Command::SwitchWorkspace(1));
        let (shown, _) = d.open("shown", "shown", None);
        let (hidden, _) = d.open("hidden", "hidden", None);
        let before = d.frame(hidden).unwrap();
        d.apply(Command::Minimize(hidden));

        d.remove_output(right);
        d.apply(Command::SwitchWorkspace(1));
        assert_eq!(d.minimized_on(left), [hidden]);
        assert_eq!(d.focused(), Some(shown));

        let (right, _) = d.add_output("DP-1", RIGHT, area(RIGHT));
        assert_eq!(d.active_output(), left);
        d.apply(Command::FocusOutput(right));
        d.apply(Command::SwitchWorkspace(1));
        assert_eq!(d.minimized_on(right), [hidden], "the returning window must stay minimized");
        assert_eq!(d.focused(), Some(shown));
        assert_eq!(d.output(right).unwrap().stack(1), [shown]);
        assert_eq!(d.frame(hidden), Some(before));

        let fx = d.apply(Command::Focus(hidden));
        assert!(fx.contains(&Effect::Restored(hidden)), "{fx:?}");
        assert_eq!(d.focused(), Some(hidden));
        assert!(!d.minimized(hidden));
    }

    #[test]
    fn windows_going_home_leave_the_tiles_behind_closing_the_gap() {
        let (mut d, left, right) = two_outputs();
        let (a, _) = d.open("a", "a", None);
        d.apply(Command::FocusOutput(right));
        let (b, _) = d.open("b", "b", None);
        d.remove_output(right);
        d.apply(Command::ToggleTiling);
        assert_eq!(d.frame(a), Some(tile(d.config(), 2)[0]));
        let (_, fx) = d.add_output("DP-1", RIGHT, area(RIGHT));
        let one = d.output(left).unwrap().config().work_area;
        assert_eq!(d.frame(a), Some(one), "a fills the workspace alone");
        assert!(fx.contains(&Effect::Configure { id: a, size: (one.w, one.h) }), "and hears so: {fx:?}");
        assert_ne!(d.window(b).unwrap().output, left);
    }

    #[test]
    fn a_window_moved_away_by_hand_does_not_go_back() {
        let (mut d, left, right) = two_outputs();
        d.apply(Command::FocusOutput(right));
        let (b, _) = d.open("b", "b", None);
        d.remove_output(right);
        let (third, _) = d.add_output("HDMI-A-2", RIGHT, area(RIGHT));
        d.apply(Command::MoveToOutput { id: b, output: third });
        d.apply(Command::MoveToOutput { id: b, output: left });
        let far = Rect::new(3200.0, 0.0, 800.0, 600.0);
        d.add_output("DP-1", far, area(far));
        assert_eq!(d.window(b).unwrap().output, left);
    }

    #[test]
    fn the_last_output_keeps_its_windows_for_the_next_monitor() {
        let mut d = desktop();
        let (id, _) = d.add_output("HDMI-A-1", LEFT, area(LEFT));
        let (a, _) = d.open("a", "a", None);
        let f = frame(&d, a);
        assert!(d.remove_output(id).is_empty());
        assert_eq!(d.output(id).unwrap().name, "");
        let (again, _) = d.add_output("HDMI-A-2", LEFT, area(LEFT));
        assert_eq!(again, id);
        assert_eq!(frame(&d, a), f);
        assert_eq!(d.focused(), Some(a));
    }

    #[test]
    fn removing_an_inactive_output_keeps_the_keyboard_where_it_is() {
        let (mut d, left, right) = two_outputs();
        let (a, _) = d.open("a", "a", None);
        let fx = d.remove_output(right);
        assert!(!fx.iter().any(|e| matches!(e, Effect::FocusChanged(_))));
        assert_eq!((d.active_output(), d.focused()), (left, Some(a)));
        assert_eq!(d.all_windows().collect::<Vec<_>>(), [a]);
    }

    #[test]
    fn a_monitor_placed_elsewhere_takes_its_floating_windows_along() {
        let (mut d, left, right) = two_outputs();
        d.apply(Command::FocusOutput(right));
        let (b, _) = d.open("b", "b", Some((600.0, 400.0)));
        let before = d.frame(b).unwrap();
        // The right monitor goes to the left of the other one.
        let moved = Rect::new(-1280.0, 0.0, 1280.0, 1024.0);
        d.apply(Command::SetScreen { output: right, screen: moved });
        d.apply(Command::SetWorkArea { output: right, area: area(moved) });
        let after = d.frame(b).unwrap();
        assert_eq!((after.x - moved.x, after.y, after.w), (before.x - RIGHT.x, before.y, before.w));
        assert_eq!(d.output_at((after.x + 10.0) as f64, (after.y + 10.0) as f64), Some(right));
        // A larger mode in place moves nothing.
        d.apply(Command::SetScreen { output: right, screen: Rect::new(-1280.0, 0.0, 1600.0, 1200.0) });
        assert_eq!(d.frame(b), Some(after));
        assert_eq!(d.output(left).unwrap().screen(), LEFT);
    }

    #[test]
    fn a_smaller_screen_fits_its_floating_windows_into_it() {
        let (mut d, _left, right) = two_outputs();
        d.apply(Command::FocusOutput(right));
        let (b, _) = d.open("b", "b", Some((900.0, 700.0)));
        let (c, _) = d.open("c", "c", Some((400.0, 300.0)));
        d.apply(Command::ResizeTo { id: c, frame: Rect::new(RIGHT.x + 800.0, 600.0, 400.0, 300.0) });
        // Another mode: 1280×1024 becomes 1024×768 in place.
        let small = Rect::new(RIGHT.x, 0.0, 1024.0, 768.0);
        d.apply(Command::SetScreen { output: right, screen: small });
        let wa = area(small);
        assert_eq!(d.output(right).unwrap().config().work_area, wa, "the work area keeps its insets");
        for id in [b, c] {
            let f = d.frame(id).unwrap();
            assert!(f.x >= wa.x && f.y >= wa.y && f.x + f.w <= wa.x + wa.w + 0.01 && f.y + f.h <= wa.y + wa.h + 0.01, "{id:?} {f:?} in {wa:?}");
        }
        assert_eq!(d.frame(c).unwrap().w, 400.0, "a window that fits keeps its size, only moved in");
        assert!(d.frame(b).unwrap().h <= wa.h, "one taller than the area is cut to it");
        // The shell's work area agrees: nothing moves again.
        let fits = d.frame(b);
        d.apply(Command::SetWorkArea { output: right, area: wa });
        assert_eq!(d.frame(b), fits);
    }

    // Review-2 (w18): what the user had on a monitor that slept or was
    // replugged should be there again when it comes back.

    #[test]
    fn review2_an_own_desk_comes_back_with_its_monitor() {
        let (mut d, _left, right) = two_outputs();
        d.apply(Command::FocusOutput(right));
        let (mon, _) = d.open("Мониторинг", "nova-monitor", None);
        d.apply(Command::OwnDesk(mon));
        let k = d.workspace_count() - 1;
        assert_eq!(d.own_desks(right), [(k, mon)]);
        assert_eq!(d.frame(mon), Some(RIGHT), "over the whole right screen");
        d.remove_output(right);
        let (back, _) = d.add_output("DP-1", RIGHT, area(RIGHT));
        let w = d.window(mon).unwrap();
        assert_eq!((w.output, w.workspace), (back, k), "it went home to its desktop");
        assert_eq!(d.own_desks(back), [(k, mon)], "the desktop is its own there again");
        assert_eq!(d.frame(mon), Some(RIGHT), "over the whole screen again, as before the unplug");
    }

    #[test]
    fn review2_a_tiled_desk_comes_back_tiled_with_its_monitor() {
        let (mut d, _left, right) = two_outputs();
        d.apply(Command::FocusOutput(right));
        let (a, _) = d.open("a", "a", None);
        let (b, _) = d.open("b", "b", None);
        d.apply(Command::ToggleTiling);
        let rc = *d.output(right).unwrap().config();
        assert_eq!((d.frame(a), d.frame(b)), (Some(tile(&rc, 2)[0]), Some(tile(&rc, 2)[1])));
        // The first tile has the keyboard: it is on top, and still the first tile.
        d.apply(Command::Focus(a));
        d.remove_output(right);
        let (back, _) = d.add_output("DP-1", RIGHT, area(RIGHT));
        assert_eq!(d.window(a).unwrap().output, back);
        assert_eq!(d.output(back).unwrap().focus(), Some(a), "the window on top is on top again");
        assert!(d.output(back).unwrap().tiled_on(0), "the desktop was tiled before the monitor went away");
        assert_eq!((d.frame(a), d.frame(b)), (Some(tile(&rc, 2)[0]), Some(tile(&rc, 2)[1])), "the same tiles again");
    }
}
