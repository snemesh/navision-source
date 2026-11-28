// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What is under the pointer on the screen as last drawn: the app window
//! drawn here from its scene that a press or the wheel goes to, through
//! its hints, and the point in it; the fingers' gesture held by the window
//! it began over.

use super::{Live, ToNet};
use crate::input::Gesture;
use crate::scenes::Motions;
use nova_anim::RectF;
use nova_paint::Prim;
use nova_remote_client::apps;
use nova_remote_protocol::input::{Axis, Input, ScrollSource};
use nova_remote_protocol::scene::{LayerPlace, Place};
use nova_remote_protocol::surface;
use std::time::Instant;

/// Something on the screen as last drawn that takes the pointer over it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Hit {
    rect: RectF,
    /// The `Clip` it was drawn in.
    clip: Option<RectF>,
    /// A window's pixels: its surface and where they go; none for the
    /// screen's own (a plate, a picture, a program's layer surface).
    window: Option<(surface::SurfaceId, RectF)>,
}

impl Hit {
    fn under(&self, (x, y): (f32, f32)) -> bool {
        let inside = |r: RectF| nova_core::area::contains(r, x, y);
        inside(self.rect) && self.clip.is_none_or(inside)
    }
}

/// What takes the pointer in the screen's `prims`, top first: a plate, a
/// backdrop, a picture (none while its `Opacity` is 0), another program's
/// layer surface (`layers`), a window's pixels where `places` put them
/// (none unseen, at alpha 0); text, icons and shadows cover nothing.
/// `flights` among them (the windows flying into the Dock or out of it)
/// are pictures, drawn, never pressed.
pub(super) fn hits(prims: &[Prim], flights: &[Prim], places: &[Place], layers: &[LayerPlace]) -> Vec<Hit> {
    let skip = (!flights.is_empty()).then(|| (0..=prims.len().saturating_sub(flights.len())).rev().find(|&i| prims[i..].starts_with(flights))).flatten();
    let skip = skip.map(|i| i..i + flights.len());
    let (mut clip, mut seen) = (None, true);
    let mut hits = Vec::new();
    for (i, prim) in prims.iter().enumerate() {
        match prim {
            Prim::Clip(c) => clip = *c,
            Prim::Opacity(a) => seen = *a > 0.0,
            _ if skip.as_ref().is_some_and(|s| s.contains(&i)) => {}
            Prim::Plate { rect, .. } | Prim::Backdrop { rect, .. } | Prim::Bitmap { rect, .. } if seen => hits.push(Hit { rect: *rect, clip, window: None }),
            Prim::Content { window } => {
                let shown = places.iter().filter(|p| p.window == *window && p.alpha > 0.0);
                hits.extend(shown.map(|p| Hit { rect: p.rect, clip, window: Some((p.surface, p.rect)) }));
            }
            Prim::Layers(slot) => hits.extend(layers.iter().filter(|l| l.slot == *slot).map(|l| Hit { rect: l.rect, clip, window: None })),
            _ => {}
        }
    }
    hits.reverse();
    hits
}

/// `at` (the screen's logical points) in the points of a window of `size`
/// placed at `rect`: its place's scale (a window growing in, flying, in
/// «Обзор») taken out.
fn within(rect: RectF, size: (f32, f32), (x, y): (f32, f32)) -> Option<(f32, f32)> {
    (rect.w > 0.0 && rect.h > 0.0).then(|| ((x - rect.x) * size.0 / rect.w, (y - rect.y) * size.1 / rect.h))
}

impl Live {
    /// The wheel's or the trackpad's scroll ([`crate::input::Wheel::Scroll`]):
    /// over an app window drawn from its scene through its hints
    /// ([`nova_remote_client::Session::input`]), the rest to the server.
    /// True when the picture changes with it here: it is answered here, or
    /// a hint it started moves.
    pub fn wheel(&mut self, inputs: Vec<Input>, now: Instant) -> bool {
        let mut redraw = false;
        let mut lifted = false;
        for input in inputs {
            if let Input::Scroll { axis, amount, source, stop, .. } = input {
                lifted |= stop && source == ScrollSource::Finger;
                if let Some((id, pos)) = self.wheel_to(source) {
                    let by = match axis {
                        Axis::Vertical => (0.0, amount as f32),
                        Axis::Horizontal => (amount as f32, 0.0),
                    };
                    let route = self.hint(id, apps::Input::Wheel { pos, by, source, stop }, now);
                    // A hint the wheel started moves: the Mac's next frame,
                    // whoever takes the scroll.
                    redraw |= self.motions().moving(id, now);
                    if route == apps::Route::Own {
                        redraw = true;
                        continue;
                    }
                }
            }
            self.send(ToNet::Input(input));
        }
        // The fingers lifted (each axis says so): the next gesture finds its window.
        if lifted {
            self.gesture = None;
        }
        redraw
    }

    /// [`Live::wheel`], `gesture` what the fingers did
    /// ([`crate::input::Fingers::gesture`]): a gesture's start finds its
    /// window again; macOS's momentum goes into no hints: over a list the
    /// Mac scrolls itself it is dropped (the list coasts on its own),
    /// elsewhere it goes to the server, as before.
    pub fn wheel_of(&mut self, inputs: Vec<Input>, gesture: Gesture, now: Instant) -> bool {
        if gesture.began {
            self.gesture = None;
        }
        if !gesture.momentum {
            return self.wheel(inputs, now);
        }
        let scrolled = self.scene_under(self.at).is_some_and(|(id, pos)| self.session.scenes().window(id).is_some_and(|w| w.motion().scrolls(pos)));
        if !scrolled {
            for input in inputs {
                self.send(ToNet::Input(input));
            }
        }
        false
    }

    /// After a frame of the Mac at `now` (and before a press goes to the
    /// server): where the lists the Mac scrolled are, for the server
    /// (`Input::ScrollAt`, [`apps::Motion::scroll_at`]), and the frames
    /// drawn past what the apps laid out, for the pace.
    pub fn scrolled(&mut self, now: Instant) {
        for (surface, at) in self.session.scenes_mut().scroll_at(now) {
            let apps::At { key, offset, serial, frame } = at;
            self.send(ToNet::Input(Input::ScrollAt { surface, key, offset, serial, frame }));
        }
        let total = self.session.scenes().past_reach();
        self.pace.reach(total);
    }

    /// The app window drawn here from its scene that the wheel's scroll
    /// from `source` goes to, and the pointer in its points: the fingers'
    /// stay with the one they began over (or with the server) to their
    /// lift; a mouse's notch goes where the pointer is.
    fn wheel_to(&mut self, source: ScrollSource) -> Option<(surface::SurfaceId, (f32, f32))> {
        let under = self.scene_under(self.at);
        if source != ScrollSource::Finger {
            return under;
        }
        let id = (*self.gesture.get_or_insert(under.map(|(id, _)| id)))?;
        let pos = self.scene_point(id, self.at);
        if pos.is_none() {
            tracing::debug!(?id, "remote: the window the fingers scroll is no longer drawn here; the rest of the gesture goes to the server");
        }
        pos.map(|pos| (id, pos))
    }

    /// The person's input over app window `id`, through its hints.
    pub(super) fn hint(&mut self, id: surface::SurfaceId, input: apps::Input, now: Instant) -> apps::Route {
        #[cfg(test)]
        if let Some(hints) = self.hints.as_mut() {
            return hints.input(id, input, now);
        }
        let route = self.session.input(id, input, now);
        // What the lists moved goes to the server before the press does.
        if matches!(input, apps::Input::Press { .. }) {
            self.scrolled(now);
        }
        route
    }

    /// What moves the app windows' parts: their hints, as the session has them.
    pub(super) fn motions(&self) -> &dyn Motions {
        #[cfg(test)]
        if let Some(hints) = self.hints.as_deref() {
            return hints;
        }
        self.session.scenes()
    }

    /// The app window drawn here from its scene that is on top at `at` (the
    /// screen's logical points), and `at` in its logical points; none when
    /// something else is on top there (a part drawn here that takes the
    /// pointer, the dock drawn here, what the screen draws over the
    /// windows, a window that comes by its pixels), or nothing is.
    pub(super) fn scene_under(&self, (x, y): (f64, f64)) -> Option<(surface::SurfaceId, (f32, f32))> {
        let at = (x as f32, y as f32);
        if self.drawing.takes_pointer(at) || (self.own_dock() && self.dock.over(at)) {
            return None;
        }
        let top = self.hits.iter().find(|h| h.under(at))?;
        let (id, rect) = top.window?;
        let size = self.session.scenes().window(id)?.size;
        within(rect, size, at).map(|pos| (id, pos))
    }

    /// `at` (the screen's logical points) in app window `id`'s points, as
    /// the screen last placed it; none when it is not drawn here from its
    /// scene, or not placed.
    fn scene_point(&self, id: surface::SurfaceId, (x, y): (f64, f64)) -> Option<(f32, f32)> {
        let size = self.session.scenes().window(id)?.size;
        let (_, rect) = self.hits.iter().find_map(|h| h.window.filter(|(s, _)| *s == id))?;
        within(rect, size, (x as f32, y as f32))
    }
}
