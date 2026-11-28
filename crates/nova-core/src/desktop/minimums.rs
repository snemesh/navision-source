// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Windows' own minimum sizes (`xdg_toplevel.set_min_size`): a client that
//! cannot be drawn smaller (Settings' sidebar and page side by side) says
//! so, and no frame NovaOS chooses for it goes below that — its tile takes
//! the room from its neighbours ([`crate::layout::fit_minimums`]), and a
//! floating frame set by the user, an agent or a smaller screen stops there.

use super::{Desktop, Effect, Slot, Window, WindowId};
use crate::layout::{aside_frame, settle, LayoutConfig, Tiles};
use crate::Rect;

/// The smallest frame NovaOS gives `w` where the size is its choice: the
/// layout's minimum for every window, or the client's own when larger.
pub(super) fn floor_of(w: &Window, cfg: &LayoutConfig) -> (f32, f32) {
    (cfg.min_size.0.max(w.min_size.0), cfg.min_size.1.max(w.min_size.1))
}

/// `frame` no larger than the work area of `cfg` and inside it, but never
/// smaller than `min`: a client that cannot be drawn in the work area
/// keeps its minimum and its top left corner in the area (xdg-shell lets
/// the compositor choose a size, not one below the client's minimum).
pub fn fit_into(frame: Rect, cfg: &LayoutConfig, min: (f32, f32)) -> Rect {
    let a = cfg.work_area;
    let (w, h) = cfg.fit_size(frame.w, frame.h);
    let (w, h) = (w.max(min.0), h.max(min.1));
    let x = frame.x.clamp(a.x, (a.x + a.w - w).max(a.x));
    let y = frame.y.clamp(a.y, (a.y + a.h - h).max(a.y));
    Rect::new(x, y, w, h)
}

impl Desktop {
    /// The smallest frame `id` is given where the size is NovaOS's choice
    /// (a frame set by the user, an agent or `nova-ctl move`, a resize
    /// with the pointer, a screen that got smaller); `(0, 0)` for no window.
    pub fn min_frame(&self, id: WindowId) -> (f32, f32) {
        self.windows.get(&id).map_or((0.0, 0.0), |w| floor_of(w, self.cfg_of(w)))
    }

    /// The frames of `slot`'s tiles, in tile order: its layout's, each
    /// grown to its window's minimum where the neighbours have room; a tile
    /// aside floats at its minimum in the middle of the work area.
    pub(super) fn tile_frames(&self, slot: Slot) -> Vec<Rect> {
        let cfg = &self.outputs[slot.0].cfg;
        let ws = self.ws(slot);
        let mins = self.tile_mins(slot);
        let flags: Vec<bool> = ws.tiles().iter().map(|id| ws.aside().contains(id)).collect();
        let t = Tiles { layout: ws.tiling.layout, params: &ws.tiling.params, cfg, mins: &mins };
        t.frames(&flags).into_iter().zip(&mins).map(|(f, &min)| f.unwrap_or_else(|| aside_frame(cfg, min))).collect()
    }

    /// The minimums of `slot`'s tiles' windows, in tile order.
    fn tile_mins(&self, slot: Slot) -> Vec<(f32, f32)> {
        self.ws(slot).tiles().iter().map(|id| self.windows.get(id).map_or((0.0, 0.0), |w| w.min_size)).collect()
    }

    /// Whether `id` floats over the tiles of its workspace because it does
    /// not fit one at its minimum.
    pub fn is_aside(&self, id: WindowId) -> bool {
        self.slot_of(id).is_some_and(|slot| self.ws(slot).aside().contains(&id))
    }

    /// `slot`'s windows in the order they are drawn: the stack, but the
    /// windows aside over the other tiles — and the focused one over all,
    /// so a tile clicked comes up to be worked in.
    pub(super) fn drawing_order(&self, slot: Slot) -> Vec<WindowId> {
        let ws = self.ws(slot);
        let focus = ws.focus().filter(|f| ws.stack().contains(f));
        let rest = ws.stack().iter().copied().filter(|id| Some(*id) != focus);
        let (aside, tiles): (Vec<WindowId>, Vec<WindowId>) = rest.partition(|id| ws.aside().contains(id));
        tiles.into_iter().chain(aside).chain(focus).collect()
    }

    /// After every change: on each tiled workspace the tiles that cannot
    /// have their minimum go aside, and those aside come back where there
    /// is room ([`settle`]). Effects for the workspaces that changed: their
    /// frames, and [`Effect::WentAside`] for each window that went.
    pub(super) fn settle_aside(&mut self) -> Vec<Effect> {
        let mut fx = Vec::new();
        for o in 0..self.outputs.len() {
            for w in 0..self.outputs[o].workspaces.len() {
                let slot = (o, w);
                let ws = self.ws(slot);
                if !ws.tiled {
                    if !ws.aside().is_empty() {
                        self.ws_mut(slot).set_aside(&[]);
                    }
                    continue;
                }
                let mins = self.tile_mins(slot);
                let was: Vec<bool> = ws.tiles().iter().map(|id| ws.aside().contains(id)).collect();
                let focus = ws.focus().and_then(|f| ws.tile_index(f));
                let cfg = self.outputs[o].cfg;
                let now = settle(&Tiles { layout: ws.tiling.layout, params: &ws.tiling.params, cfg: &cfg, mins: &mins }, &was, focus);
                if now == was {
                    continue;
                }
                let went: Vec<WindowId> = ws.tiles().iter().zip(now.iter().zip(&was)).filter(|(_, (n, w))| **n && !**w).map(|(id, _)| *id).collect();
                self.ws_mut(slot).set_aside(&now);
                fx.extend(self.configure_workspace(slot));
                fx.extend(went.into_iter().map(Effect::WentAside));
                fx.push(Effect::Redraw);
            }
        }
        fx
    }

    /// The client of `id` cannot be drawn smaller than `size` (its frame
    /// included): the tiles of its workspace are laid out again.
    pub(super) fn set_min_size(&mut self, id: WindowId, size: (f32, f32)) -> Vec<Effect> {
        let size = (size.0.max(0.0), size.1.max(0.0));
        let Some(w) = self.windows.get_mut(&id) else { return Vec::new() };
        if w.min_size == size {
            return Vec::new();
        }
        w.min_size = size;
        let Some(slot) = self.slot_of(id) else { return Vec::new() };
        if !self.ws(slot).tiled || self.ws(slot).tile_index(id).is_none() {
            return Vec::new();
        }
        let mut fx = self.reflow(slot);
        fx.push(Effect::Redraw);
        fx
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{desktop, frame};
    use super::super::Command;
    use super::*;

    #[test]
    fn a_tile_grows_to_its_windows_minimum_and_its_neighbour_gives() {
        let mut d = desktop();
        let ids: Vec<WindowId> = (0..3).map(|_| d.open("a", "x", None).0).collect();
        d.apply(Command::SetLayout("centered".into()));
        let before: Vec<Rect> = ids.iter().map(|&id| frame(&d, id)).collect();
        let fx = d.apply(Command::SetMinSize { id: ids[1], size: (before[1].w + 200.0, 300.0) });
        assert!(fx.iter().any(|e| matches!(e, Effect::Configure { id, .. } if *id == ids[1])), "{fx:?}");
        let after: Vec<Rect> = ids.iter().map(|&id| frame(&d, id)).collect();
        assert!((after[1].w - (before[1].w + 200.0)).abs() < 0.01, "{after:?}");
        assert!(after[0].w < before[0].w, "the master gave the room: {after:?}");
        assert!(d.apply(Command::SetMinSize { id: ids[1], size: (before[1].w + 200.0, 300.0) }).is_empty(), "the same minimum changes nothing");
    }

    /// A floating window whose client says it cannot be drawn under 760×520.
    fn with_minimum() -> (Desktop, WindowId) {
        let mut d = desktop();
        let (id, _) = d.open("Диски", "nova-disks", Some((900.0, 600.0)));
        d.apply(Command::SetMinSize { id, size: (760.0, 520.0) });
        (d, id)
    }

    #[test]
    fn a_frame_set_by_the_user_or_an_agent_stops_at_the_clients_minimum() {
        let (mut d, id) = with_minimum();
        assert_eq!(d.min_frame(id), (760.0, 520.0));
        let fx = d.apply(Command::ResizeTo { id, frame: Rect::new(100.0, 100.0, 380.0, 300.0) });
        assert_eq!(frame(&d, id), Rect::new(100.0, 100.0, 760.0, 520.0));
        assert!(fx.contains(&Effect::Configure { id, size: (760.0, 520.0) }), "{fx:?}");
        // One side below, the other as asked.
        d.apply(Command::ResizeTo { id, frame: Rect::new(100.0, 100.0, 1200.0, 300.0) });
        assert_eq!(frame(&d, id), Rect::new(100.0, 100.0, 1200.0, 520.0));
        // The client's own request is held to it too.
        d.apply(Command::RequestFrame { id, frame: Rect::new(100.0, 100.0, 10.0, 10.0) });
        assert_eq!(frame(&d, id), Rect::new(100.0, 100.0, 760.0, 520.0));
        // A window that asked for nothing has the layout's minimum.
        let (b, _) = d.open("b", "b", None);
        assert_eq!(d.min_frame(b), (320.0, 200.0));
        assert_eq!(d.min_frame(WindowId(99)), (0.0, 0.0));
    }

    #[test]
    fn a_frame_fitted_into_the_screen_keeps_the_clients_minimum() {
        let (mut d, id) = with_minimum();
        // Put back off the bottom right, smaller than the client can be.
        d.apply(Command::PlaceFloating { id, frame: Rect::new(1700.0, 900.0, 400.0, 200.0) });
        assert_eq!(frame(&d, id), Rect::new(1908.0 - 760.0, 984.0 - 520.0, 760.0, 520.0), "inside the work area at its minimum");
        assert_eq!(d.fitted(id, d.active_output(), Rect::new(0.0, 0.0, 10.0, 10.0)), Some(Rect::new(12.0, 50.0, 760.0, 520.0)));
        // A screen smaller than the minimum: the work area gives way, the minimum does not.
        d.apply(Command::SetScreen { output: d.active_output(), screen: Rect::new(0.0, 0.0, 640.0, 480.0) });
        let f = frame(&d, id);
        assert_eq!((f.w, f.h), (760.0, 520.0), "{f:?}");
        assert_eq!((f.x, f.y), (12.0, 50.0), "its top left corner stays in the work area: {f:?}");
    }

    #[test]
    fn a_tile_with_no_room_for_its_minimum_floats_over_the_others_until_there_is() {
        let mut d = desktop();
        let ids: Vec<WindowId> = (0..3).map(|_| d.open("a", "x", None).0).collect();
        d.apply(Command::ToggleTiling);
        // The first window asks for more than the others can give it.
        d.apply(Command::Focus(ids[2]));
        let fx = d.apply(Command::SetMinSize { id: ids[0], size: (1500.0, 600.0) });
        assert!(fx.contains(&Effect::WentAside(ids[0])), "{fx:?}");
        assert!(d.is_aside(ids[0]) && !d.is_aside(ids[1]));
        assert_eq!(frame(&d, ids[0]), Rect::new(12.0 + (1896.0 - 1500.0) / 2.0, 50.0 + (934.0 - 600.0) / 2.0, 1500.0, 600.0), "at its minimum in the middle");
        let (b, c) = (frame(&d, ids[1]), frame(&d, ids[2]));
        assert!((b.w + c.w + 10.0 - 1896.0).abs() < 0.01, "the other two share the width: {b:?} {c:?}");
        let order = |d: &Desktop| d.placements().iter().map(|p| p.id).collect::<Vec<_>>();
        assert_eq!(order(&d), [ids[1], ids[0], ids[2]], "over the other tiles, under the focused one");
        d.apply(Command::Focus(ids[1]));
        assert_eq!(order(&d), [ids[2], ids[0], ids[1]], "a tile clicked comes up over it");
        // The focus moving changes nothing.
        let before: Vec<Rect> = ids.iter().map(|&id| frame(&d, id)).collect();
        for &id in &ids {
            d.apply(Command::Focus(id));
            assert_eq!(ids.iter().map(|&id| frame(&d, id)).collect::<Vec<_>>(), before, "no jump on focus");
        }
        // A tile closed: room, and it is back in its place, first.
        let fx = d.closed(ids[2]);
        assert!(!d.is_aside(ids[0]), "{fx:?}");
        let (a, b) = (frame(&d, ids[0]), frame(&d, ids[1]));
        assert!(a.x < b.x && a.w >= 1500.0 - 0.5, "{a:?} {b:?}");
        // Floating again, nothing is aside.
        d.apply(Command::SetMinSize { id: ids[1], size: (1500.0, 600.0) });
        assert!(d.is_aside(ids[0]) != d.is_aside(ids[1]), "one of the two goes");
        d.apply(Command::ToggleTiling);
        assert!(!d.is_aside(ids[0]) && !d.is_aside(ids[1]));
    }

    #[test]
    fn a_floating_window_keeps_its_frame() {
        let mut d = desktop();
        let (id, _) = d.open("a", "x", None);
        let before = frame(&d, id);
        assert!(d.apply(Command::SetMinSize { id, size: (before.w + 100.0, 0.0) }).is_empty());
        assert_eq!(frame(&d, id), before, "floating: the client's own size is left to it");
    }
}
