// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A tab under the pointer: pressed, it is shown; dragged along its bar,
//! it moves among the tabs; dragged off the bar, it leaves as a window of
//! its own that follows the pointer, as a window moved by its title bar.
//! Let go on another terminal's title bar, a dragged window joins its tabs
//! ([`NovaState::tab_drop`]); a window moved by its title bar joins only a
//! window that shows tabs already, so moving windows over each other never
//! merges them by chance.

use crate::pointer::grabs::{passthrough, Slack, BTN_LEFT};
use crate::state::NovaState;
use nova_core::{Command, Rect, WindowId};
use nova_shell_ui::TITLEBAR_H;
use smithay::{
    input::pointer::{
        AxisFrame, ButtonEvent, Focus, GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent,
        GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent, GrabStartData,
        MotionEvent, PointerGrab, PointerInnerHandle, RelativeMotionEvent,
    },
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, Serial},
};

/// How far off its title bar the pointer takes a tab before it leaves as a
/// window of its own (logical px): a drag along the bar that wavers a
/// little stays a drag along the bar.
const TEAR: f64 = 24.0;

pub struct TabGrab {
    start: GrabStartData<NovaState>,
    id: WindowId,
    last: Point<f64, Logical>,
    /// Off the bar: the tab is a window of its own, moved as by its title bar.
    torn: bool,
    slack: Slack,
}

/// Whether `p` is off the title bar of `frame` by more than [`TEAR`].
fn off_bar(frame: Rect, p: Point<f64, Logical>) -> bool {
    let (x, y, w) = (frame.x as f64, frame.y as f64, frame.w as f64);
    p.y < y - TEAR || p.y > y + TITLEBAR_H as f64 + TEAR || p.x < x - TEAR || p.x > x + w + TEAR
}

/// The frame of a tab torn off a window at `frame`, held at `p`: as big as
/// the window, the pointer as far into its title bar as it was into the
/// window's when the drag began at `from`.
fn torn_frame(frame: Rect, from: Point<f64, Logical>, p: Point<f64, Logical>) -> Rect {
    let dx = (from.x - frame.x as f64).clamp(0.0, frame.w as f64);
    let dy = (from.y - frame.y as f64).clamp(0.0, TITLEBAR_H as f64);
    Rect::new((p.x - dx) as f32, (p.y - dy) as f32, frame.w, frame.h)
}

impl PointerGrab<NovaState> for TabGrab {
    fn motion(&mut self, data: &mut NovaState, handle: &mut PointerInnerHandle<'_, NovaState>, _focus: Option<(WlSurface, Point<f64, Logical>)>, event: &MotionEvent) {
        handle.motion(data, None, event);
        let p = event.location;
        let d = p - self.last;
        self.last = p;
        let Some(frame) = data.wm.desktop().frame(self.id) else { return };
        if self.torn {
            let (dx, dy) = self.slack.ask(d.x as f32, d.y as f32);
            data.exec(Command::MoveBy { id: self.id, dx, dy });
            let after = data.wm.desktop().frame(self.id);
            self.slack.settle((dx, dy), Some(frame), after, false);
            return;
        }
        let Some((ids, _)) = data.wm.desktop().tabs(self.id) else { return };
        if off_bar(frame, p) {
            self.torn = true;
            let at = torn_frame(frame, self.start.location, p);
            data.exec(Command::DetachTab { id: self.id, frame: Some(at) });
            return;
        }
        let shown = ids.iter().position(|&t| t == self.id).unwrap_or(0);
        let bar = nova_shell_ui::tab_bar_showing(data.shell.theme(), frame, ids.len(), shown);
        let to = bar.slot_at(p.x as f32);
        if ids.get(to) != Some(&self.id) {
            data.exec(Command::MoveTab { id: self.id, index: to });
        }
    }
    fn unset(&mut self, data: &mut NovaState) {
        if self.torn {
            data.tab_drop(self.id, self.last, true);
        }
    }
    passthrough!();
}

impl NovaState {
    /// Tab `id` was pressed: it is shown and follows the pointer until the
    /// button is let go.
    pub fn begin_tab_drag(&mut self, id: WindowId, start: GrabStartData<NovaState>, serial: Serial) {
        let Some(pointer) = self.seat.get_pointer() else { return };
        self.exec(Command::SelectTab(id));
        let last = self.input.pointer_pos();
        pointer.set_grab(self, TabGrab { start, id, last, torn: false, slack: Slack::default() }, serial, Focus::Clear);
    }

    /// Window `id` was let go at `at`: over the title bar of another
    /// window of the same app, it joins that window's tabs. `tab`: it was
    /// torn off a window just now, and joins one without tabs too.
    pub fn tab_drop(&mut self, id: WindowId, at: Point<f64, Logical>, tab: bool) {
        let d = self.wm.desktop();
        let app = nova_apps::base_app_id(self.wm.app_id(id));
        if !nova_apps::is_terminal(self.wm.app_id(id)) {
            return;
        }
        // The topmost window under the point; it counts only by its title bar.
        let under = d.placements().into_iter().rev().filter(|p| p.id != id && p.parent.is_none()).find(|p| {
            let f = p.frame;
            at.x >= f.x as f64 && at.x < (f.x + f.w) as f64 && at.y >= f.y as f64 && at.y < (f.y + f.h) as f64
        });
        let into = under.filter(|p| p.framed && at.y < (p.frame.y + TITLEBAR_H) as f64);
        let Some(into) = into.map(|p| p.id) else { return };
        if nova_apps::base_app_id(self.wm.app_id(into)) != app || !(tab || d.tabs(into).is_some()) {
            return;
        }
        self.exec(Command::JoinTabs { id, into });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f64, y: f64) -> Point<f64, Logical> {
        (x, y).into()
    }

    #[test]
    fn a_tab_leaves_only_well_off_its_bar() {
        let f = Rect::new(100.0, 100.0, 800.0, 500.0);
        assert!(!off_bar(f, at(500.0, 120.0)), "on the bar");
        assert!(!off_bar(f, at(500.0, 100.0 + TITLEBAR_H as f64 + 10.0)), "a waver below it");
        assert!(off_bar(f, at(500.0, 100.0 + TITLEBAR_H as f64 + TEAR + 1.0)), "down into the window");
        assert!(off_bar(f, at(50.0, 120.0)), "off its left end");
    }

    #[test]
    fn a_torn_tab_stays_under_the_pointer_where_it_was_held() {
        let f = Rect::new(100.0, 100.0, 800.0, 500.0);
        let t = torn_frame(f, at(160.0, 120.0), at(400.0, 400.0));
        assert_eq!(t, Rect::new(340.0, 380.0, 800.0, 500.0));
    }
}
