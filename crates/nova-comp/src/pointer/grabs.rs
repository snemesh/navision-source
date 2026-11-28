// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Interactive move and resize. Pointer motion becomes domain commands, so
//! all window rules (title bar stays reachable, minimum size, leaving tiling)
//! apply exactly as in the domain tests. They start from our frame, or from
//! a client that asked (xdg_toplevel move / resize) while its button is held.

use crate::state::NovaState;
use nova_core::{Command, Rect, WindowId};
use nova_shell_ui::Edge;
use smithay::{
    input::pointer::{
        AxisFrame, ButtonEvent, Focus, GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent,
        GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent, GrabStartData,
        MotionEvent, PointerGrab, PointerInnerHandle, RelativeMotionEvent,
    },
    reexports::wayland_server::{protocol::wl_surface::WlSurface, Resource},
    utils::{Logical, Point, Serial},
};

pub(crate) const BTN_LEFT: u32 = 0x110;

/// Delegating methods every grab shares: the grab only cares about motion
/// and the release of the left button (it says what `unset` does itself).
/// The using module imports the types it names.
macro_rules! passthrough {
    () => {
        fn relative_motion(
            &mut self,
            data: &mut NovaState,
            handle: &mut PointerInnerHandle<'_, NovaState>,
            focus: Option<(WlSurface, Point<f64, Logical>)>,
            event: &RelativeMotionEvent,
        ) {
            handle.relative_motion(data, focus, event);
        }
        fn button(&mut self, data: &mut NovaState, handle: &mut PointerInnerHandle<'_, NovaState>, event: &ButtonEvent) {
            handle.button(data, event);
            if !handle.current_pressed().contains(&BTN_LEFT) {
                handle.unset_grab(self, data, event.serial, event.time, true);
            }
        }
        fn axis(&mut self, data: &mut NovaState, handle: &mut PointerInnerHandle<'_, NovaState>, details: AxisFrame) {
            handle.axis(data, details)
        }
        fn frame(&mut self, data: &mut NovaState, handle: &mut PointerInnerHandle<'_, NovaState>) {
            handle.frame(data);
        }
        fn gesture_swipe_begin(&mut self, d: &mut NovaState, h: &mut PointerInnerHandle<'_, NovaState>, e: &GestureSwipeBeginEvent) {
            h.gesture_swipe_begin(d, e)
        }
        fn gesture_swipe_update(&mut self, d: &mut NovaState, h: &mut PointerInnerHandle<'_, NovaState>, e: &GestureSwipeUpdateEvent) {
            h.gesture_swipe_update(d, e)
        }
        fn gesture_swipe_end(&mut self, d: &mut NovaState, h: &mut PointerInnerHandle<'_, NovaState>, e: &GestureSwipeEndEvent) {
            h.gesture_swipe_end(d, e)
        }
        fn gesture_pinch_begin(&mut self, d: &mut NovaState, h: &mut PointerInnerHandle<'_, NovaState>, e: &GesturePinchBeginEvent) {
            h.gesture_pinch_begin(d, e)
        }
        fn gesture_pinch_update(&mut self, d: &mut NovaState, h: &mut PointerInnerHandle<'_, NovaState>, e: &GesturePinchUpdateEvent) {
            h.gesture_pinch_update(d, e)
        }
        fn gesture_pinch_end(&mut self, d: &mut NovaState, h: &mut PointerInnerHandle<'_, NovaState>, e: &GesturePinchEndEvent) {
            h.gesture_pinch_end(d, e)
        }
        fn gesture_hold_begin(&mut self, d: &mut NovaState, h: &mut PointerInnerHandle<'_, NovaState>, e: &GestureHoldBeginEvent) {
            h.gesture_hold_begin(d, e)
        }
        fn gesture_hold_end(&mut self, d: &mut NovaState, h: &mut PointerInnerHandle<'_, NovaState>, e: &GestureHoldEndEvent) {
            h.gesture_hold_end(d, e)
        }
        fn start_data(&self) -> &GrabStartData<NovaState> {
            &self.start
        }
    };
}
pub(crate) use passthrough;

pub struct MoveGrab {
    pub start: GrabStartData<NovaState>,
    pub id: WindowId,
    pub last: Point<f64, Logical>,
    pub slack: Slack,
    /// Where the window was when the move began: a window let go into the
    /// top bar's pins goes back there.
    pub from: Option<Rect>,
}

/// Pointer travel the window could not follow because a rule stopped it
/// (the title bar at the top bar). As on macOS, the window waits until the
/// pointer comes back to the spot it was grabbed by, so the pointer never
/// drags it from somewhere above or beside the title bar.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Slack {
    dx: f32,
    dy: f32,
}

impl Slack {
    /// The move to ask for after the pointer moved by `(dx, dy)`.
    pub fn ask(&self, dx: f32, dy: f32) -> (f32, f32) {
        (dx + self.dx, dy + self.dy)
    }

    /// Remember what of `asked` the window did not follow: it went from
    /// `before` to `after`. A window that jumped (a maximized one restoring)
    /// or disappeared starts afresh.
    pub fn settle(&mut self, asked: (f32, f32), before: Option<Rect>, after: Option<Rect>, jumped: bool) {
        *self = match (before, after) {
            (Some(b), Some(a)) if !jumped => Slack { dx: asked.0 - (a.x - b.x), dy: asked.1 - (a.y - b.y) },
            _ => Slack::default(),
        };
    }
}

impl PointerGrab<NovaState> for MoveGrab {
    fn motion(
        &mut self,
        data: &mut NovaState,
        handle: &mut PointerInnerHandle<'_, NovaState>,
        _focus: Option<(WlSurface, Point<f64, Logical>)>,
        event: &MotionEvent,
    ) {
        handle.motion(data, None, event);
        data.pins_drag(self.id, event.location);
        let d = event.location - self.last;
        self.last = event.location;
        let (dx, dy) = self.slack.ask(d.x as f32, d.y as f32);
        let before = data.wm.desktop().placements().into_iter().find(|p| p.id == self.id);
        data.exec(Command::MoveBy { id: self.id, dx, dy });
        let after = data.wm.desktop().placements().into_iter().find(|p| p.id == self.id).map(|p| p.frame);
        let jumped = before.is_some_and(|p| p.maximized);
        self.slack.settle((dx, dy), before.map(|p| p.frame), after, jumped);
    }
    fn unset(&mut self, data: &mut NovaState) {
        if !data.pins_drag_end(self.id) {
            // Let go on a terminal's tabs: one of them now.
            data.tab_drop(self.id, self.last, false);
            return;
        }
        let now = data.wm.desktop().placements().into_iter().find(|p| p.id == self.id).map(|p| p.frame);
        if let (Some(from), Some(now)) = (self.from, now) {
            data.exec(Command::MoveBy { id: self.id, dx: from.x - now.x, dy: from.y - now.y });
        }
    }
    passthrough!();
}

pub struct ResizeGrab {
    pub start: GrabStartData<NovaState>,
    pub id: WindowId,
    pub edge: Edge,
    pub initial: Rect,
    pub min: (f32, f32),
    /// How the window's desktop tiled as the drag began.
    pub tiling: Option<nova_core::Tiling>,
}

/// New frame for a drag of `(dx, dy)` from `edge`. The opposite edge stays put.
pub fn resized(initial: Rect, edge: Edge, dx: f32, dy: f32, min: (f32, f32)) -> Rect {
    let mut r = initial;
    let left = matches!(edge, Edge::Left | Edge::TopLeft | Edge::BottomLeft);
    let right = matches!(edge, Edge::Right | Edge::TopRight | Edge::BottomRight);
    let top = matches!(edge, Edge::Top | Edge::TopLeft | Edge::TopRight);
    let bottom = matches!(edge, Edge::Bottom | Edge::BottomLeft | Edge::BottomRight);
    if right {
        r.w = (initial.w + dx).max(min.0);
    }
    if left {
        r.w = (initial.w - dx).max(min.0);
        r.x = initial.x + initial.w - r.w;
    }
    if bottom {
        r.h = (initial.h + dy).max(min.1);
    }
    if top {
        r.h = (initial.h - dy).max(min.1);
        r.y = initial.y + initial.h - r.h;
    }
    r
}

impl PointerGrab<NovaState> for ResizeGrab {
    fn motion(
        &mut self,
        data: &mut NovaState,
        handle: &mut PointerInnerHandle<'_, NovaState>,
        _focus: Option<(WlSurface, Point<f64, Logical>)>,
        event: &MotionEvent,
    ) {
        handle.motion(data, None, event);
        let d = event.location - self.start.location;
        let frame = resized(self.initial, self.edge, d.x as f32, d.y as f32, self.min);
        // A tile's edge moves the layout's border where it has one.
        data.drag_tile(self.id, frame);
    }
    fn unset(&mut self, data: &mut NovaState) {
        data.resize_ended(self.id);
        data.tiling_drag_done(self.id, self.tiling);
    }
    passthrough!();
}

impl NovaState {
    /// Move `id` with the pointer until the button is released.
    pub fn begin_move(&mut self, id: WindowId, start: GrabStartData<NovaState>, serial: Serial) {
        let Some(pointer) = self.seat.get_pointer() else { return };
        let from = self.wm.desktop().placements().into_iter().find(|p| p.id == id).map(|p| p.frame);
        pointer.set_grab(self, MoveGrab { start, id, last: self.input.pointer_pos(), slack: Slack::default(), from }, serial, Focus::Clear);
    }

    /// Resize `id` from `edge` until the button is released. Returns `true`
    /// when the grab started.
    pub fn begin_resize(&mut self, id: WindowId, edge: Edge, start: GrabStartData<NovaState>, serial: Serial) -> bool {
        let Some(pointer) = self.seat.get_pointer() else { return false };
        let Some(initial) = self.wm.desktop().placements().into_iter().find(|p| p.id == id).map(|p| p.frame) else { return false };
        // The client's own minimum stops the edge, not only the layout's.
        let min = self.wm.desktop().min_frame(id);
        let tiling = self.tiling_of(id);
        self.resize_began(id, edge);
        pointer.set_grab(self, ResizeGrab { start, id, edge, initial, min, tiling }, serial, Focus::Clear);
        true
    }

    /// The press a client may turn into a move or resize: `serial` must be
    /// the press still held, and it must have gone to that client.
    pub fn client_grab_start(&self, surface: &WlSurface, serial: Serial) -> Option<GrabStartData<NovaState>> {
        let pointer = self.seat.get_pointer()?;
        if !pointer.has_grab(serial) {
            return None;
        }
        let start = pointer.grab_start_data()?;
        let pressed_on_client = start.focus.as_ref().is_some_and(|(s, _)| s.id().same_client_as(&surface.id()));
        pressed_on_client.then_some(start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: (f32, f32) = (320.0, 200.0);

    /// The window under a drag that stops its top at `floor`, the pointer
    /// going through `steps`: where the window ends up after each one.
    fn drag(floor: f32, steps: &[(f32, f32)]) -> Vec<(f32, f32)> {
        let mut win = Rect::new(100.0, 100.0, 800.0, 600.0);
        let mut slack = Slack::default();
        steps
            .iter()
            .map(|&(dx, dy)| {
                let asked = slack.ask(dx, dy);
                let before = win;
                win.x += asked.0;
                win.y = (win.y + asked.1).max(floor);
                slack.settle(asked, Some(before), Some(win), false);
                (win.x, win.y)
            })
            .collect()
    }

    #[test]
    fn window_waits_below_the_top_bar_until_the_pointer_comes_back() {
        // Up 30 to the bar, 70 more past it, then back down.
        let path = drag(50.0, &[(0.0, -30.0), (0.0, -70.0), (5.0, 40.0), (0.0, 20.0), (0.0, 30.0)]);
        assert_eq!(path, vec![(100.0, 70.0), (100.0, 50.0), (105.0, 50.0), (105.0, 60.0), (105.0, 90.0)]);
    }

    #[test]
    fn free_drag_follows_the_pointer() {
        assert_eq!(drag(0.0, &[(10.0, -20.0), (-5.0, 5.0)]), vec![(110.0, 80.0), (105.0, 85.0)]);
    }

    #[test]
    fn a_jump_forgets_the_slack() {
        let mut slack = Slack { dx: 0.0, dy: -40.0 };
        let r = Rect::new(0.0, 0.0, 10.0, 10.0);
        slack.settle((0.0, -40.0), Some(r), Some(r), true);
        assert_eq!(slack, Slack::default());
        slack = Slack { dx: 0.0, dy: -40.0 };
        slack.settle((0.0, -40.0), Some(r), None, false);
        assert_eq!(slack, Slack::default());
    }

    #[test]
    fn right_and_bottom_grow() {
        let r = resized(Rect::new(100.0, 100.0, 800.0, 600.0), Edge::BottomRight, 50.0, 30.0, MIN);
        assert_eq!(r, Rect::new(100.0, 100.0, 850.0, 630.0));
    }

    #[test]
    fn left_edge_keeps_right_edge_fixed_even_at_min_size() {
        let r = resized(Rect::new(100.0, 100.0, 800.0, 600.0), Edge::Left, 700.0, 0.0, MIN);
        assert_eq!(r.w, 320.0);
        assert_eq!(r.x + r.w, 900.0);
    }

    #[test]
    fn top_edge_moves_origin() {
        let r = resized(Rect::new(100.0, 100.0, 800.0, 600.0), Edge::Top, 0.0, -40.0, MIN);
        assert_eq!((r.y, r.h), (60.0, 640.0));
    }
}
