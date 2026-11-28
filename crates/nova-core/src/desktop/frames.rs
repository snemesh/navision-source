// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The frame of one window: maximize and fullscreen, and the moves,
//! resizes and requests that change where a floating window is.

use super::minimums::{fit_into, floor_of};
use super::{Desktop, Effect, Slot, WindowId, WindowState};
use crate::Rect;

impl Desktop {
    pub(super) fn toggle_maximize(&mut self, id: WindowId) -> Vec<Effect> {
        let Some(w) = self.windows.get_mut(&id) else { return Vec::new() };
        match w.state {
            WindowState::Floating => w.state = WindowState::Maximized,
            WindowState::Maximized => w.state = WindowState::Floating,
            // A fullscreen window stays fullscreen and comes back maximized
            // (or not) when it leaves.
            WindowState::Fullscreen => {
                w.restore = if w.restore == WindowState::Maximized { WindowState::Floating } else { WindowState::Maximized };
            }
        }
        let mut fx = self.configure(id);
        fx.push(Effect::Redraw);
        fx
    }

    pub(super) fn toggle_fullscreen(&mut self, id: WindowId) -> Vec<Effect> {
        let Some(w) = self.windows.get_mut(&id) else { return Vec::new() };
        if w.state == WindowState::Fullscreen {
            w.state = w.restore;
        } else {
            w.restore = w.state;
            w.state = WindowState::Fullscreen;
        }
        let mut fx = self.configure(id);
        fx.push(Effect::Redraw);
        fx
    }

    /// Keep current on-screen frames as floating geometry and leave tiling,
    /// so windows stay where they are when the user grabs one.
    pub(super) fn release_tiling(&mut self, slot: Slot) {
        if !self.ws(slot).tiled {
            return;
        }
        let frames = self.tile_frames(slot);
        for (id, frame) in self.ws(slot).tiles().to_vec().into_iter().zip(frames) {
            if let Some(w) = self.windows.get_mut(&id) {
                w.floating = frame;
            }
        }
        self.ws_mut(slot).tiled = false;
    }

    /// The highest a title bar may go at `x`: below the top bar of the
    /// highest output spanning `x` (of the window's own output `own` when
    /// none does), so the window can always be grabbed again.
    fn title_floor(&self, x: f32, own: usize) -> f32 {
        self.outputs
            .iter()
            .filter(|o| x >= o.cfg.screen.x && x < o.cfg.screen.x + o.cfg.screen.w)
            .min_by(|a, b| a.cfg.screen.y.total_cmp(&b.cfg.screen.y))
            .unwrap_or(&self.outputs[own])
            .cfg
            .work_area
            .y
    }

    pub(super) fn move_by(&mut self, id: WindowId, dx: f32, dy: f32) -> Vec<Effect> {
        let Some(win) = self.windows.get(&id) else { return Vec::new() };
        // A fullscreen window has no place to move to.
        if win.state == WindowState::Fullscreen {
            return Vec::new();
        }
        let Some(slot) = self.slot_of(id) else { return Vec::new() };
        self.release_tiling(slot);
        let mut fx = Vec::new();
        let w = self.windows.get_mut(&id).expect("checked above");
        if w.state == WindowState::Maximized {
            w.state = WindowState::Floating;
            fx.push(Effect::Configure { id, size: (w.floating.w, w.floating.h) });
        }
        w.floating.x += dx;
        let f = w.floating;
        let top = self.title_floor(f.x + f.w / 2.0, slot.0);
        let w = self.windows.get_mut(&id).expect("checked above");
        // The title bar must stay below the top bar so the window can be grabbed again.
        w.floating.y = (w.floating.y + dy).max(top);
        let f = w.floating;
        // Its middle went onto another output: the window goes with it.
        let to = self.output_at((f.x + f.w / 2.0) as f64, (f.y + f.h / 2.0) as f64).and_then(|o| self.index(o));
        if let Some(to) = to.filter(|&to| to != slot.0) {
            let before = self.focused();
            let target = (to, self.outputs[to].active);
            self.release_tiling(target);
            self.windows.get_mut(&id).expect("checked above").home = None;
            self.relink(id, slot, target, true);
            // A window without the keyboard can still take the focus of the
            // output the user works on.
            if self.focused() != before {
                fx.push(Effect::FocusChanged(self.focused()));
            }
        }
        fx.push(Effect::Redraw);
        fx
    }

    pub(super) fn resize_to(&mut self, id: WindowId, frame: Rect) -> Vec<Effect> {
        let Some(win) = self.windows.get(&id) else { return Vec::new() };
        if win.state == WindowState::Fullscreen {
            return Vec::new();
        }
        let cfg = *self.cfg_of(win);
        let (mw, mh) = floor_of(win, &cfg);
        let Some(slot) = self.slot_of(id) else { return Vec::new() };
        self.release_tiling(slot);
        let w = self.windows.get_mut(&id).expect("checked above");
        w.state = WindowState::Floating;
        // A top edge stopped by the top bar takes the height it could not
        // have with it: the bottom edge stays where it is.
        let y = frame.y.max(cfg.work_area.y);
        let h = (frame.y + frame.h - y).max(mh);
        w.floating = Rect::new(frame.x, y, frame.w.max(mw), h);
        let size = (w.floating.w, w.floating.h);
        vec![Effect::Configure { id, size }, Effect::Redraw]
    }

    /// [`super::Command::PlaceFloating`]: the floating frame fitted into
    /// the work area of the window's output; told to the client only when
    /// that is the frame it shows now.
    pub(super) fn place_floating(&mut self, id: WindowId, frame: Rect) -> Vec<Effect> {
        let Some(win) = self.windows.get(&id) else { return Vec::new() };
        let cfg = self.cfg_of(win);
        let fitted = fit_into(frame, cfg, floor_of(win, cfg));
        if win.floating == fitted {
            return Vec::new();
        }
        let shown = self.frame_of_any(id);
        self.windows.get_mut(&id).expect("checked above").floating = fitted;
        if self.frame_of_any(id) == shown {
            return Vec::new();
        }
        let mut fx = self.configure(id);
        fx.push(Effect::Redraw);
        fx
    }

    /// Where `frame` would float for `id` on output `output`
    /// ([`super::Command::PlaceFloating`]): fitted into its work area, no
    /// smaller than the window's minimum. None for an output or a window
    /// that is not there.
    pub fn fitted(&self, id: WindowId, output: super::OutputId, frame: Rect) -> Option<Rect> {
        let (o, w) = (self.output(output)?, self.windows.get(&id)?);
        Some(fit_into(frame, o.config(), floor_of(w, o.config())))
    }

    pub(super) fn content_resized(&mut self, id: WindowId, (w, h): (f32, f32)) -> Vec<Effect> {
        let Some(slot) = self.slot_of(id) else { return Vec::new() };
        let tiled = self.ws(slot).tiled;
        if self.windows[&id].state != WindowState::Floating || tiled {
            return Vec::new();
        }
        let area = self.outputs[slot.0].cfg.work_area;
        let f = &mut self.windows.get_mut(&id).expect("checked above").floating;
        if (f.w - w).abs() < 0.5 && (f.h - h).abs() < 0.5 {
            return Vec::new();
        }
        *f = kept_inside(*f, (w, h), area);
        vec![Effect::Redraw]
    }

    pub(super) fn request_frame(&mut self, id: WindowId, frame: Rect) -> Vec<Effect> {
        let Some(slot) = self.slot_of(id) else { return Vec::new() };
        let tiled = self.ws(slot).tiled;
        if self.windows[&id].state == WindowState::Floating && !tiled {
            let cfg = &self.outputs[slot.0].cfg;
            // The client's choice: no smaller than its own minimum, but the
            // layout's is for frames NovaOS chooses. An X11 app held above
            // the size it asked for asks again, and again (Wine).
            let (mw, mh) = self.windows[&id].min_size;
            let top = cfg.work_area.y;
            let w = self.windows.get_mut(&id).expect("checked above");
            // As for a move by the user, the title bar stays below the top bar.
            w.floating = Rect::new(frame.x, frame.y.max(top), frame.w.max(mw), frame.h.max(mh));
        }
        // Granted or not, the client hears the frame it has now.
        let mut fx = self.configure(id);
        fx.push(Effect::Redraw);
        fx
    }
}

/// `frame` with the size its client chose, `(w, h)`: a window that was in
/// `area` stays in it, moved back from the right and bottom edges as far
/// as it fits (#1615: a terminal fitted into a smaller screen answered a
/// few cells wider). One the user left hanging over an edge stays there.
fn kept_inside(frame: Rect, (w, h): (f32, f32), area: Rect) -> Rect {
    const SLACK: f32 = 0.5;
    let axis = |at: f32, old: f32, new: f32, lo: f32, room: f32| {
        let inside = at >= lo - SLACK && at + old <= lo + room + SLACK;
        if inside && at + new > lo + room { (lo + room - new).max(lo) } else { at }
    };
    Rect::new(axis(frame.x, frame.w, w, area.x, area.w), axis(frame.y, frame.h, h, area.y, area.h), w, h)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{desktop, frame};
    use super::super::Command;
    use super::*;

    #[test]
    fn a_floating_frame_put_back_is_fitted_into_the_work_area() {
        let mut d = desktop();
        let (a, _) = d.open("A", "a", Some((800.0, 500.0)));
        // Off the bottom right and taller than the work area (12, 50, 1896 × 934).
        let fx = d.apply(Command::PlaceFloating { id: a, frame: Rect::new(1700.0, 900.0, 900.0, 2000.0) });
        assert_eq!(frame(&d, a), Rect::new(1008.0, 50.0, 900.0, 934.0));
        assert!(fx.contains(&Effect::Configure { id: a, size: (900.0, 934.0) }));
        assert!(d.apply(Command::PlaceFloating { id: a, frame: Rect::new(1700.0, 900.0, 900.0, 2000.0) }).is_empty(), "nothing once it is there");
    }

    #[test]
    fn a_window_fitted_into_a_smaller_screen_stays_in_it_when_its_client_answers_wider() {
        let mut d = desktop();
        let (a, _) = d.open("Терминал", "terminal", Some((1100.0, 576.0)));
        let output = d.active_output();
        d.apply(Command::PlaceFloating { id: a, frame: Rect::new(700.0, 172.0, 1100.0, 576.0) });
        // 250 %: the screen of the domain's tests (work area 12, 50, 1896 × 934) is 1536 × 864.
        d.apply(Command::SetScreen { output, screen: Rect::new(0.0, 0.0, 1536.0, 864.0) });
        let area = Rect::new(12.0, 50.0, 1512.0, 718.0);
        let fitted = frame(&d, a);
        assert!(fitted.x + fitted.w <= area.x + area.w, "fitted first: {fitted:?}");
        // The terminal keeps its columns: a few cells wider than it was told.
        d.apply(Command::ContentResized { id: a, frame: (fitted.w + 14.0, fitted.h) });
        let f = frame(&d, a);
        assert_eq!((f.w, f.h), (fitted.w + 14.0, fitted.h), "the client's size");
        assert_eq!((f.x + f.w, f.y), (area.x + area.w, fitted.y), "moved back to the right edge, not down");
        // Taller than the bottom of the area: moved up.
        d.apply(Command::ContentResized { id: a, frame: (f.w, 700.0) });
        let f = frame(&d, a);
        assert_eq!(f.y + f.h, area.y + area.h);
        // Wider than the area: its left edge stays at the area's.
        d.apply(Command::ContentResized { id: a, frame: (1600.0, 700.0) });
        assert_eq!(frame(&d, a).x, area.x);
    }

    #[test]
    fn a_window_left_over_an_edge_stays_there_when_its_client_resizes() {
        let mut d = desktop();
        let (a, _) = d.open("A", "a", Some((800.0, 500.0)));
        let start = frame(&d, a);
        // The user moves it half off the right edge.
        d.apply(Command::MoveBy { id: a, dx: 1908.0 - 400.0 - start.x, dy: 0.0 });
        let x = frame(&d, a).x;
        d.apply(Command::ContentResized { id: a, frame: (820.0, 500.0) });
        assert_eq!(frame(&d, a).x, x, "where the user put it");
    }

    #[test]
    fn a_tiled_desktop_stays_tiled_and_the_frame_waits_for_floating() {
        let mut d = desktop();
        let (a, _) = d.open("A", "a", None);
        let (_b, _) = d.open("B", "b", None);
        d.apply(Command::ToggleTiling);
        let tile = frame(&d, a);
        let fx = d.apply(Command::PlaceFloating { id: a, frame: Rect::new(100.0, 100.0, 600.0, 400.0) });
        assert!(d.is_tiled(), "the tiles stay");
        assert_eq!(frame(&d, a), tile, "the tile keeps its place");
        assert!(fx.is_empty(), "nothing to tell the client: {fx:?}");
        d.apply(Command::ToggleTiling);
        assert_eq!(frame(&d, a), Rect::new(100.0, 100.0, 600.0, 400.0), "it floats where it was put");
    }
}
