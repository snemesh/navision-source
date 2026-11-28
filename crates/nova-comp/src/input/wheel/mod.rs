// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The wheel to the client under the pointer: a notch of a mouse wheel
//! glides over the frames of the next ~150 ms for apps whose own code jumps
//! a whole notch in one frame (GTK 3/4, foot, Qt Widgets), as macOS's
//! scroll views glide a line scroll; everything else goes at once.
//!
//! The pieces go out at each vblank ([`NovaState::wheel_tick`], woken by
//! [`NovaState::wheel_next`] only while a glide has something left) and
//! move nothing of the compositor's own scene: the app's commits are the
//! frames. Which windows glide is [`rules`], the arithmetic [`glide`];
//! the reasons and the other ways looked at are in `docs/FOREIGN-APPS.md`.

pub mod glide;
pub mod rules;

use crate::state::NovaState;
use glide::{Glide, Piece};
use smithay::{
    backend::input::{Axis, AxisRelativeDirection, AxisSource},
    input::pointer::AxisFrame,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point},
};
use std::time::Instant;

const AXES: [Axis; 2] = [Axis::Horizontal, Axis::Vertical];

/// One event of a scrolling device, as it goes to clients: natural
/// scrolling and the user's speed already applied.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelEvent {
    pub source: AxisSource,
    /// Milliseconds on the device's clock.
    pub time: u32,
    /// Per axis (horizontal, vertical): the distance…
    pub value: [f64; 2],
    /// …and the notches in 120ths, where the device counts them.
    pub v120: [Option<i32>; 2],
    /// Fingers lifted on that axis: kinetic scrolling may start.
    pub stop: [bool; 2],
    /// Natural scrolling flipped the sign.
    pub inverted: bool,
}

/// A glide in progress, and the surface it goes to.
#[derive(Debug, Default)]
pub struct Wheel {
    glide: Option<(WlSurface, Glide, bool)>,
    /// When its last piece went: the loop wakes for clients' commits too,
    /// and a piece a millisecond after the last would be a crumb.
    sent: Option<Instant>,
}

impl Wheel {
    pub fn moving(&self) -> bool {
        self.glide.is_some()
    }
}

impl NovaState {
    /// A scrolling device's event, to the client under the pointer.
    pub(crate) fn wheel(&mut self, e: WheelEvent) {
        if self.shot_holds_hover(self.input.pointer_pos()) {
            return;
        }
        self.scroll_sound(&e);
        let Some(pointer) = self.seat.get_pointer() else { return };
        let focus = pointer.current_focus();
        let notches = e.v120.map(|n| n.unwrap_or(0));
        let glides = e.source == AxisSource::Wheel
            && notches != [0, 0]
            && self.settings.motion()
            && focus.as_ref().is_some_and(|f| self.wheel_glides(f));
        // What glides to another surface, or alongside something that does
        // not, is sent now, so the order and the sum stay.
        if self.input.wheel.glide.as_ref().is_some_and(|(s, ..)| !glides || Some(s) != focus.as_ref()) {
            self.wheel_finish();
        }
        let (Some(focus), true) = (focus, glides) else {
            send(self, &e);
            return;
        };
        let now = Instant::now();
        let (_, glide, inverted) = self.input.wheel.glide.get_or_insert_with(|| (focus, Glide::new(now, e.time), e.inverted));
        *inverted = e.inverted;
        glide.add(e.value, notches, now, e.time);
        let piece = glide.step(now);
        let inverted = *inverted;
        if let Some(piece) = piece {
            send_piece(self, &piece, inverted);
            self.input.wheel.sent = Some(now);
        }
        self.wheel_settle();
    }

    /// The next piece of a glide, for the frame shown at `at`.
    pub(crate) fn wheel_tick(&mut self, at: Instant) {
        let interval = self.frame.interval_where(|id| self.pointer_on(id));
        let Some((surface, glide, inverted)) = &mut self.input.wheel.glide else { return };
        // The pointer went elsewhere by itself (the window closed, a grab):
        // the rest is not for whatever is under it now.
        if self.seat.get_pointer().and_then(|p| p.current_focus()).as_ref() != Some(surface) {
            self.input.wheel.glide = None;
            return;
        }
        // A piece a frame: a wake between vblanks sends nothing.
        if self.input.wheel.sent.is_some_and(|sent| at < sent + interval / 2) {
            return;
        }
        let (piece, inverted) = (glide.step(at), *inverted);
        if let Some(piece) = piece {
            send_piece(self, &piece, inverted);
            self.input.wheel.sent = Some(at);
        }
        self.wheel_settle();
    }

    /// The next vblank while a glide has something left; nothing at rest.
    /// Of the monitor under the pointer, in its own phase: the glide goes
    /// to the window there (#1628: the primary's, on a monitor of another rate).
    pub(crate) fn wheel_next(&self, now: Instant) -> Option<Instant> {
        self.input.wheel.moving().then(|| self.frame.next_vblank_where(|id| self.pointer_on(id), now))
    }

    /// The pointer is on monitor `id`.
    fn pointer_on(&self, id: nova_core::OutputId) -> bool {
        let p = self.input.pointer_pos();
        nova_core::area::contains(self.wm.screen(id), p.x as f32, p.y as f32)
    }

    /// The pointer is about to move to `pos`: if that leaves the surface a
    /// glide goes to, the rest goes there first, while it still has the
    /// pointer.
    pub(crate) fn wheel_before_motion(&mut self, pos: Point<f64, Logical>) {
        let Some((surface, ..)) = &self.input.wheel.glide else { return };
        let under = self.wm.surface_under(pos).map(|(s, _)| root(&s));
        if under.as_ref() != Some(&root(surface)) {
            self.wheel_finish();
        }
    }

    /// Everything left of a glide, now, to its surface if it still has the pointer.
    fn wheel_finish(&mut self) {
        let Some((surface, mut glide, inverted)) = self.input.wheel.glide.take() else { return };
        if self.seat.get_pointer().and_then(|p| p.current_focus()).as_ref() != Some(&surface) {
            return;
        }
        if let Some(piece) = glide.finish(Instant::now()) {
            send_piece(self, &piece, inverted);
        }
    }

    /// A glide with nothing left is over.
    fn wheel_settle(&mut self) {
        if self.input.wheel.glide.as_ref().is_some_and(|(_, g, _)| !g.moving()) {
            self.input.wheel.glide = None;
        }
    }

    /// Whether a notch over `focus` glides ([`rules`]): its window is found
    /// by its toplevel, or, for a popup, by the window under the pointer.
    fn wheel_glides(&self, focus: &WlSurface) -> bool {
        let id = self.wm.window_id(&root(focus)).or_else(|| self.wm.window_under(self.input.pointer_pos));
        rules::glides(id.map(|id| rules::Target {
            app_id: self.wm.app_id(id),
            x11: self.wm.window(id).is_some_and(|w| w.x11_surface().is_some()),
            fullscreen: self.wm.desktop().window(id).is_some_and(|w| w.state == nova_core::WindowState::Fullscreen),
        }))
    }
}

/// The surface `s` is a subsurface of, all the way up.
fn root(s: &WlSurface) -> WlSurface {
    let mut s = s.clone();
    while let Some(parent) = smithay::wayland::compositor::get_parent(&s) {
        s = parent;
    }
    s
}

/// `e` to the pointer's client as it came.
fn send(state: &mut NovaState, e: &WheelEvent) {
    let mut frame = AxisFrame::new(e.time).source(e.source);
    for (i, axis) in AXES.into_iter().enumerate() {
        let value = e.value[i];
        if value != 0.0 {
            frame = frame.value(axis, value);
            if let Some(n) = e.v120[i] {
                frame = frame.v120(axis, n);
            }
            if e.inverted {
                frame = frame.relative_direction(axis, AxisRelativeDirection::Inverted);
            }
        }
        if e.stop[i] {
            frame = frame.stop(axis);
        }
    }
    deliver(state, frame);
}

/// A piece of a glide to the pointer's client, as a wheel sends it.
fn send_piece(state: &mut NovaState, piece: &Piece, inverted: bool) {
    let mut frame = AxisFrame::new(piece.time).source(AxisSource::Wheel);
    for (lane, axis) in piece.lanes.into_iter().zip(AXES) {
        let Some((value, n)) = lane else { continue };
        frame = frame.value(axis, value);
        if n != 0 {
            frame = frame.v120(axis, n);
        }
        if inverted {
            frame = frame.relative_direction(axis, AxisRelativeDirection::Inverted);
        }
    }
    deliver(state, frame);
}

fn deliver(state: &mut NovaState, frame: AxisFrame) {
    if let Some(pointer) = state.seat.get_pointer() {
        pointer.axis(state, frame);
        pointer.frame(state);
    }
}
