// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! zwp_pointer_constraints_v1: a game or 3D app locks the pointer in place
//! (it then only reads relative motion) or confines it to a region of its
//! window. A constraint takes hold once the pointer is inside it on the
//! focused window, and holds only while that window keeps keyboard focus, so
//! switching windows from the keyboard always frees the pointer; leaving the
//! surface ends it too (Smithay deactivates it on pointer leave).

use super::root_surface;
use crate::state::NovaState;
use smithay::{
    delegate_pointer_constraints,
    input::pointer::{PointerHandle, RelativeMotionEvent},
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point},
    wayland::{
        compositor::RegionAttributes,
        pointer_constraints::{with_pointer_constraint, PointerConstraint, PointerConstraintsHandler},
    },
};

impl PointerConstraintsHandler for NovaState {
    fn new_constraint(&mut self, _surface: &WlSurface, _pointer: &PointerHandle<Self>) {
        // Usually asked for on a click into the window: the pointer is there already.
        self.activate_pointer_constraint();
    }

    fn cursor_position_hint(&mut self, surface: &WlSurface, pointer: &PointerHandle<Self>, location: Point<f64, Logical>) {
        // The client draws its cursor here; once the lock ends, the pointer appears there.
        if !with_pointer_constraint(surface, pointer, |c| c.is_some_and(|c| c.is_active())) {
            return;
        }
        let Some((_, origin)) = self.wm.surface_under(self.input.pointer_pos()).filter(|(s, _)| s == surface) else { return };
        self.input.set_pointer_pos(origin + location);
        pointer.set_location(self.input.pointer_pos());
    }
}
delegate_pointer_constraints!(NovaState);

/// What holds the pointer during a motion.
enum Hold {
    Locked,
    Confined { surface: WlSurface, origin: Point<f64, Logical>, region: Option<RegionAttributes> },
}

impl NovaState {
    /// Relative motion from a mouse or touchpad: the client under the pointer
    /// gets the raw deltas if it asked for them (`relative_pointer`). Returns
    /// where the pointer goes, or `None` when a lock keeps it in place.
    pub fn relative_motion(&mut self, delta: Point<f64, Logical>, delta_unaccel: Point<f64, Logical>, utime: u64) -> Option<Point<f64, Logical>> {
        let target = self.wm.clamp_to_output(self.input.pointer_pos() + delta);
        let Some(pointer) = self.seat.get_pointer() else { return Some(target) };
        // The crosshair goes where it is moved; the window kept under it hears nothing.
        if self.shot_holds_hover(self.input.pointer_pos()) {
            return Some(target);
        }
        let hold = self.pointer_hold(&pointer);
        pointer.relative_motion(self, None, &RelativeMotionEvent { delta, delta_unaccel, utime });
        match hold {
            None => Some(target),
            Some(Hold::Locked) => {
                pointer.frame(self);
                None
            }
            Some(Hold::Confined { surface, origin, region }) => {
                let inside = |p: Point<f64, Logical>| {
                    region.as_ref().is_none_or(|r| r.contains((p - origin).to_i32_round()))
                        && self.wm.surface_under(p).is_some_and(|(s, _)| s == surface)
                };
                Some(confine(self.input.pointer_pos(), target, inside))
            }
        }
    }

    /// The active constraint of the surface the pointer is on, if it applies
    /// at the pointer. A window that lost keyboard focus lets the pointer go.
    fn pointer_hold(&mut self, pointer: &PointerHandle<Self>) -> Option<Hold> {
        let surface = pointer.current_focus()?;
        // The cheap check first: nearly always there is no constraint at all.
        if !with_pointer_constraint(&surface, pointer, |c| c.is_some_and(|c| c.is_active())) {
            return None;
        }
        let under = self.wm.surface_under(self.input.pointer_pos()).filter(|(s, _)| *s == surface);
        let (Some((_, origin)), true) = (under, self.has_keyboard_focus(&surface)) else {
            with_pointer_constraint(&surface, pointer, |c| c.map(|c| c.deactivate()));
            return None;
        };
        let at = (self.input.pointer_pos() - origin).to_i32_round();
        with_pointer_constraint(&surface, pointer, |c| {
            let c = c?;
            if !c.region().is_none_or(|r| r.contains(at)) {
                return None;
            }
            Some(match &*c {
                PointerConstraint::Locked(_) => Hold::Locked,
                PointerConstraint::Confined(confined) => Hold::Confined { surface: surface.clone(), origin, region: confined.region().cloned() },
            })
        })
    }

    /// The pointer is on a surface of the focused window inside the region of
    /// a constraint that waits: the constraint takes hold.
    pub fn activate_pointer_constraint(&mut self) {
        let Some(pointer) = self.seat.get_pointer() else { return };
        let Some(surface) = pointer.current_focus() else { return };
        if !with_pointer_constraint(&surface, &pointer, |c| c.is_some_and(|c| !c.is_active())) || !self.has_keyboard_focus(&surface) {
            return;
        }
        let Some((_, origin)) = self.wm.surface_under(self.input.pointer_pos()).filter(|(s, _)| *s == surface) else { return };
        let at = (self.input.pointer_pos() - origin).to_i32_round();
        with_pointer_constraint(&surface, &pointer, |c| {
            if let Some(c) = c.filter(|c| c.region().is_none_or(|r| r.contains(at))) {
                c.activate();
            }
        });
    }

    /// The surface belongs to the window with keyboard focus.
    fn has_keyboard_focus(&self, surface: &WlSurface) -> bool {
        let focus = self.seat.get_keyboard().and_then(|k| k.current_focus());
        focus.is_some_and(|f| f == root_surface(surface))
    }
}

/// Where a confined pointer moving `from` → `to` ends up: all the way if it
/// stays inside, else along whichever axis keeps it inside (sliding along
/// the edge it ran into), else nowhere.
fn confine(from: Point<f64, Logical>, to: Point<f64, Logical>, inside: impl Fn(Point<f64, Logical>) -> bool) -> Point<f64, Logical> {
    [to, (to.x, from.y).into(), (from.x, to.y).into()].into_iter().find(|p| inside(*p)).unwrap_or(from)
}

#[cfg(test)]
mod tests {
    use super::confine;

    #[test]
    fn confined_pointer_stays_inside_and_slides_along_edges() {
        // A 100×50 region at the origin.
        let inside = |p: smithay::utils::Point<f64, smithay::utils::Logical>| (0.0..100.0).contains(&p.x) && (0.0..50.0).contains(&p.y);
        let p = |x, y| (x, y).into();
        assert_eq!(confine(p(10.0, 10.0), p(20.0, 15.0), inside), p(20.0, 15.0), "free inside");
        assert_eq!(confine(p(95.0, 10.0), p(105.0, 20.0), inside), p(95.0, 20.0), "slides down the right edge");
        assert_eq!(confine(p(10.0, 45.0), p(20.0, 55.0), inside), p(20.0, 45.0), "slides along the bottom");
        assert_eq!(confine(p(95.0, 45.0), p(105.0, 55.0), inside), p(95.0, 45.0), "stuck in the corner");
    }
}
