// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How a workspace is tiled: tiling it and floating it again, its layout
//! and the numbers the layout reads, the master tile, and the border
//! between tiles dragged by the user. The layouts themselves are
//! [`crate::layout`]'s; here they meet the workspaces.

use super::{Desktop, Effect, Output, Slot, WindowId, WindowState};
use crate::layout::{self, Adjust, Tiling};
use crate::workspace::Workspace;
use crate::Rect;

impl Output {
    /// How `workspace` tiles; it keeps its layout while it floats.
    pub fn tiling(&self, workspace: usize) -> Tiling {
        self.workspaces.get(workspace).map(|ws| ws.tiling).unwrap_or_default()
    }
}

impl Desktop {
    /// How the workspace the active output shows tiles.
    pub fn tiling(&self) -> Tiling {
        self.ws(self.shown()).tiling
    }

    /// Workspace `i` of every output takes `presets[i]`, and so do the
    /// workspaces of outputs that come later: the tilings settings keep.
    /// Workspaces past the list keep theirs.
    pub fn preset_tiling(&mut self, presets: Vec<Tiling>) -> Vec<Effect> {
        let mut fx = Vec::new();
        for o in 0..self.outputs.len() {
            for (i, t) in presets.iter().enumerate() {
                let Some(ws) = self.outputs[o].workspaces.get_mut(i) else { continue };
                if ws.tiling != *t {
                    ws.tiling = *t;
                    fx.extend(self.reflow((o, i)));
                }
            }
        }
        self.presets = presets;
        if !fx.is_empty() {
            fx.push(Effect::Redraw);
        }
        fx
    }

    /// Workspace `workspace` of every output tiles as `t` from now on, and
    /// so does that workspace of outputs that come (Settings → Стол и Док
    /// sets it there for a desktop, not only on the monitor it shows). A
    /// floating workspace keeps floating and takes the layout when tiled.
    /// Settings hear of it; nothing when there is no such workspace.
    pub fn retile(&mut self, workspace: usize, t: Tiling) -> Vec<Effect> {
        if workspace >= self.workspace_count() {
            return Vec::new();
        }
        let t = Tiling { params: t.params.clamped(), ..t };
        let mut fx = Vec::new();
        for o in 0..self.outputs.len() {
            let Some(ws) = self.outputs[o].workspaces.get_mut(workspace) else { continue };
            if ws.tiling != t {
                ws.tiling = t;
                fx.extend(self.reflow((o, workspace)));
            }
        }
        if !fx.is_empty() {
            fx.push(Effect::Redraw);
        }
        fx.push(self.remember((self.active, workspace)));
        fx
    }

    /// `n` workspaces for an output that comes, with the preset tilings.
    pub(super) fn fresh_workspaces(&self, n: usize) -> Vec<Workspace> {
        (0..n)
            .map(|i| {
                let mut ws = Workspace::default();
                ws.tiling = self.presets.get(i).copied().unwrap_or_default();
                ws
            })
            .collect()
    }

    pub(super) fn toggle_tiling(&mut self) -> Vec<Effect> {
        let slot = self.shown();
        let ws = self.ws_mut(slot);
        if ws.is_empty() {
            return Vec::new();
        }
        if !ws.tiled {
            return self.tile(slot);
        }
        ws.tiled = false;
        let mut fx = self.configure_workspace(slot);
        fx.push(Effect::Redraw);
        fx
    }

    /// `slot` is tiled: its maximized windows become tiles, fullscreen
    /// ones stay and come back as tiles.
    fn tile(&mut self, slot: Slot) -> Vec<Effect> {
        let ws = self.ws_mut(slot);
        ws.tiled = true;
        for id in ws.stack().to_vec() {
            let Some(w) = self.windows.get_mut(&id) else { continue };
            if w.state == WindowState::Fullscreen {
                w.restore = WindowState::Floating;
            } else {
                w.state = WindowState::Floating;
            }
        }
        let mut fx = self.configure_workspace(slot);
        fx.push(Effect::Redraw);
        fx
    }

    pub(super) fn set_layout(&mut self, id: &str) -> Vec<Effect> {
        let Some(layout) = layout::by_id(id) else { return Vec::new() };
        let slot = self.shown();
        let ws = self.ws_mut(slot);
        let changed = ws.tiling.layout.id() != layout.id();
        ws.tiling.layout = layout;
        let mut fx = if !ws.tiled && !ws.is_empty() {
            self.tile(slot)
        } else if changed {
            let mut fx = self.reflow(slot);
            fx.push(Effect::Redraw);
            fx
        } else {
            Vec::new()
        };
        if changed {
            fx.push(self.remember(slot));
        }
        fx
    }

    pub(super) fn cycle_layout(&mut self) -> Vec<Effect> {
        let slot = self.shown();
        let ws = self.ws(slot);
        if !ws.tiled && !ws.is_empty() {
            return self.tile(slot);
        }
        let next = ws.tiling.next().id();
        self.set_layout(next)
    }

    pub(super) fn adjust_layout(&mut self, a: Adjust) -> Vec<Effect> {
        let slot = self.shown();
        let t = &mut self.ws_mut(slot).tiling;
        if !t.layout.reads().takes(a) || !t.params.adjust(a) {
            return Vec::new();
        }
        let mut fx = self.reflow(slot);
        fx.extend([self.remember(slot), Effect::Redraw]);
        fx
    }

    pub(super) fn swap_master(&mut self, id: WindowId) -> Vec<Effect> {
        let Some(slot) = self.slot_of(id) else { return Vec::new() };
        let ws = self.ws_mut(slot);
        if !ws.tiled || !ws.promote(id) {
            return Vec::new();
        }
        let mut fx = self.configure_workspace(slot);
        fx.push(Effect::Redraw);
        fx
    }

    /// The layout follows the drag where it has a border there; elsewhere
    /// the workspace floats and the window takes the frame.
    pub(super) fn resize_tile(&mut self, id: WindowId, frame: Rect) -> Vec<Effect> {
        let Some(slot) = self.slot_of(id) else { return Vec::new() };
        let ws = self.ws(slot);
        let floating = self.windows.get(&id).is_some_and(|w| w.state == WindowState::Floating);
        if let Some(i) = ws.tile_index(id).filter(|_| ws.tiled && floating) {
            // The first motions of a drag move nothing yet: no reason to float.
            // The drag starts from the frame the tile is shown in, grown to
            // its window's minimum, not from the bare layout's.
            let now = self.tile_frames(slot)[i];
            let still = |a: f32, b: f32| (a - b).abs() < 0.5;
            if still(now.x, frame.x) && still(now.y, frame.y) && still(now.x + now.w, frame.x + frame.w) && still(now.y + now.h, frame.y + frame.h) {
                return Vec::new();
            }
            let mut t = ws.tiling;
            if t.layout.resize(&self.outputs[slot.0].cfg, &mut t.params, ws.len(), i, frame) {
                if t == ws.tiling {
                    return Vec::new();
                }
                self.ws_mut(slot).tiling = t;
                let mut fx = self.configure_workspace(slot);
                fx.extend([self.remember(slot), Effect::Redraw]);
                return fx;
            }
        }
        self.resize_to(id, frame)
    }

    /// `slot`'s tiling is what its workspace index starts with from now on,
    /// on outputs that come too; settings hear of it.
    fn remember(&mut self, slot: Slot) -> Effect {
        let t = self.ws(slot).tiling;
        if self.presets.len() <= slot.1 {
            self.presets.resize(slot.1 + 1, Tiling::default());
        }
        self.presets[slot.1] = t;
        Effect::TilingChanged { output: self.outputs[slot.0].id, workspace: slot.1 }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{desktop, frame};
    use super::super::Command;
    use super::*;
    use crate::layout::{by_id, tile, Params, LAYOUTS};

    fn three(d: &mut Desktop) -> Vec<WindowId> {
        (0..3).map(|i| d.open(&i.to_string(), "x", None).0).collect()
    }

    fn frames(d: &Desktop, ids: &[WindowId]) -> Vec<Rect> {
        ids.iter().map(|id| frame(d, *id)).collect()
    }

    #[test]
    fn nobody_choosing_tiles_in_columns_as_before() {
        let mut d = desktop();
        let ids = three(&mut d);
        d.apply(Command::ToggleTiling);
        assert_eq!(d.tiling().layout.id(), "columns");
        assert_eq!(frames(&d, &ids), tile(d.config(), 3));
    }

    #[test]
    fn choosing_a_layout_tiles_the_shown_desktop_with_it() {
        let mut d = desktop();
        let ids = three(&mut d);
        let fx = d.apply(Command::SetLayout("master".into()));
        assert!(d.is_tiled());
        let want = by_id("master").unwrap().arrange(d.config(), &Params::default(), 3);
        assert_eq!(frames(&d, &ids), want);
        assert!(fx.contains(&Effect::Configure { id: ids[0], size: (want[0].w, want[0].h) }), "{fx:?}");
        assert!(fx.contains(&Effect::TilingChanged { output: d.active_output(), workspace: 0 }));
        assert!(d.apply(Command::SetLayout("master".into())).is_empty(), "the same again changes nothing");
        assert!(d.apply(Command::SetLayout("nonsense".into())).is_empty());
        d.apply(Command::SwitchWorkspace(1));
        assert_eq!(d.tiling().layout.id(), "columns", "every desktop has its own");
    }

    #[test]
    fn floating_keeps_the_layout_for_the_next_time() {
        let mut d = desktop();
        three(&mut d);
        d.apply(Command::SetLayout("grid".into()));
        d.apply(Command::ToggleTiling);
        assert!(!d.is_tiled());
        d.apply(Command::ToggleTiling);
        assert_eq!(d.tiling().layout.id(), "grid");
    }

    #[test]
    fn cycling_tiles_first_then_goes_through_every_layout() {
        let mut d = desktop();
        three(&mut d);
        d.apply(Command::CycleLayout);
        assert!(d.is_tiled() && d.tiling().layout.id() == "columns", "a floating desktop tiles with its layout");
        for l in &LAYOUTS[1..] {
            d.apply(Command::CycleLayout);
            assert_eq!(d.tiling().layout.id(), l.id());
        }
        d.apply(Command::CycleLayout);
        assert_eq!(d.tiling().layout.id(), "columns");
    }

    #[test]
    fn adjusting_reflows_and_a_layout_refuses_what_it_does_not_read() {
        let mut d = desktop();
        let ids = three(&mut d);
        d.apply(Command::ToggleTiling);
        assert!(d.apply(Command::AdjustLayout(Adjust::Masters(1))).is_empty(), "columns have no master");
        d.apply(Command::SetLayout("master".into()));
        let before = frame(&d, ids[0]);
        let fx = d.apply(Command::AdjustLayout(Adjust::Ratio(0.1)));
        assert!(frame(&d, ids[0]).w > before.w, "the master grows");
        assert!(fx.contains(&Effect::TilingChanged { output: d.active_output(), workspace: 0 }));
        d.apply(Command::AdjustLayout(Adjust::Masters(1)));
        assert_eq!(d.tiling().params.masters, 2);
        assert_eq!(frame(&d, ids[0]).x, frame(&d, ids[1]).x, "two masters share a column");
    }

    #[test]
    fn swapping_with_the_master_reorders_the_tiles_only() {
        let mut d = desktop();
        let ids = three(&mut d);
        d.apply(Command::SetLayout("master".into()));
        let tiles = frames(&d, &ids);
        assert!(!d.apply(Command::SwapMaster(ids[2])).is_empty());
        assert_eq!(frame(&d, ids[2]), tiles[0]);
        assert_eq!(frame(&d, ids[0]), tiles[1]);
        assert_eq!(d.focused(), Some(ids[2]), "focus stays");
        d.apply(Command::ToggleTiling);
        assert!(d.apply(Command::SwapMaster(ids[0])).is_empty(), "nothing to swap on a floating desktop");
    }

    #[test]
    fn dragging_a_border_moves_it_and_the_desktop_stays_tiled() {
        let mut d = desktop();
        let ids = three(&mut d);
        d.apply(Command::SetLayout("master".into()));
        let m = frame(&d, ids[0]);
        d.apply(Command::ResizeTile { id: ids[0], frame: Rect { w: m.w + 100.0, ..m } });
        assert!(d.is_tiled());
        assert!((frame(&d, ids[0]).w - m.w - 100.0).abs() < 0.01);
        assert!((frame(&d, ids[1]).x - (m.x + m.w + 110.0)).abs() < 0.01, "the stack gives way");
        let s = frame(&d, ids[1]);
        d.apply(Command::ResizeTile { id: ids[1], frame: Rect { h: s.h + 50.0, ..s } });
        assert!(!d.is_tiled(), "no border between stacked tiles: it floats");
        assert_eq!(frame(&d, ids[1]).h, s.h + 50.0);
    }

    #[test]
    fn a_drag_that_has_not_moved_yet_keeps_the_tiles() {
        let mut d = desktop();
        let ids = three(&mut d);
        d.apply(Command::ToggleTiling);
        let f = frame(&d, ids[0]);
        assert!(d.apply(Command::ResizeTile { id: ids[0], frame: Rect { w: f.w + 0.3, ..f } }).is_empty());
        assert!(d.is_tiled(), "even columns, which have no border to drag");
    }

    #[test]
    fn a_drag_that_has_not_moved_keeps_a_tile_grown_to_its_minimum() {
        let mut d = desktop();
        let ids = three(&mut d);
        d.apply(Command::ToggleTiling);
        d.apply(Command::SetMinSize { id: ids[0], size: (1000.0, 0.0) });
        let f = frame(&d, ids[0]);
        assert!(f.w >= 999.0, "shown grown to its minimum: {f:?}");
        assert!(d.apply(Command::ResizeTile { id: ids[0], frame: f }).is_empty());
        assert!(d.is_tiled(), "a drag still in the shown frame floated the desktop");
    }

    #[test]
    fn a_drag_that_has_not_moved_keeps_the_masters_border_by_a_grown_tile() {
        let mut d = desktop();
        let ids = three(&mut d);
        d.apply(Command::SetLayout("master".into()));
        d.apply(Command::SetMinSize { id: ids[1], size: (1100.0, 0.0) });
        let ratio = d.tiling().params.ratio;
        let before = frames(&d, &ids);
        d.apply(Command::ResizeTile { id: ids[1], frame: before[1] });
        assert_eq!(d.tiling().params.ratio, ratio, "the border moved on a drag of 0 px");
        assert_eq!(frames(&d, &ids), before);
    }

    #[test]
    fn columns_float_on_a_drag_as_before() {
        let mut d = desktop();
        let ids = three(&mut d);
        d.apply(Command::ToggleTiling);
        let f = frame(&d, ids[0]);
        d.apply(Command::ResizeTile { id: ids[0], frame: Rect { w: f.w + 40.0, ..f } });
        assert!(!d.is_tiled());
        assert_eq!(frame(&d, ids[0]).w, f.w + 40.0);
    }

    #[test]
    fn presets_reach_every_output_and_the_ones_that_come() {
        let mut d = desktop();
        let grid = Tiling::named("grid", Params::default()).unwrap();
        let master = Tiling::named("master", Params { masters: 2, ratio: 0.6 }).unwrap();
        d.preset_tiling(vec![grid, master]);
        assert_eq!(d.tiling(), grid);
        let (second, _) = d.add_output("HDMI-A-2", Rect::new(1920.0, 0.0, 1920.0, 1080.0), Rect::new(1932.0, 50.0, 1896.0, 1018.0));
        let o = d.output(second).unwrap();
        assert_eq!((o.tiling(0), o.tiling(1), o.tiling(2)), (grid, master, Tiling::default()));
        d.apply(Command::SwitchWorkspace(2));
        d.apply(Command::SetLayout("spiral".into()));
        let (third, _) = d.add_output("DP-3", Rect::new(3840.0, 0.0, 1920.0, 1080.0), Rect::new(3852.0, 50.0, 1896.0, 1018.0));
        assert_eq!(d.output(third).unwrap().tiling(2).layout.id(), "spiral", "a choice is remembered for outputs to come");
    }

    #[test]
    fn a_preset_reflows_a_tiled_desktop() {
        let mut d = desktop();
        let ids = three(&mut d);
        d.apply(Command::ToggleTiling);
        let mono = Tiling::named("monocle", Params::default()).unwrap();
        assert!(!d.preset_tiling(vec![mono]).is_empty());
        assert!(ids.iter().all(|id| frame(&d, *id) == d.config().work_area));
    }

    #[test]
    fn retile_sets_one_desktop_on_every_output_and_is_remembered() {
        let mut d = desktop();
        let ids = three(&mut d);
        d.apply(Command::ToggleTiling);
        let t = Tiling::named("grid", Params { masters: 2, ratio: 0.95 }).unwrap();
        let fx = d.retile(0, t);
        assert_eq!(d.tiling().layout.id(), "grid");
        assert_eq!(d.tiling().params.ratio, 0.9, "kept within its range");
        assert!(fx.contains(&Effect::TilingChanged { output: d.active_output(), workspace: 0 }));
        assert!(fx.iter().any(|e| matches!(e, Effect::Configure { id, .. } if ids.contains(id))), "the tiles move");
        let fx = d.retile(1, Tiling::named("monocle", Params::default()).unwrap());
        assert_eq!(d.outputs()[0].tiling(1).layout.id(), "monocle");
        assert!(!fx.iter().any(|e| matches!(e, Effect::Configure { .. })), "an empty desktop has nothing to move");
        assert!(d.retile(99, t).is_empty());
    }
}
