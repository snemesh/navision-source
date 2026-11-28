// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The cursor moved at once, outside the frames (the choice taken for good
//! in stage 6; `docs/FRAME-PACING.md` 5n): a pointer that only moved sets the cursor plane's
//! position with the legacy cursor ioctl, which the kernel applies without
//! a commit of its own (amdgpu's async cursor update) and the monitor shows
//! at its next scanout — the newest position, however many motions came
//! since the last flip. In atomic KMS a frame of its own shows the first
//! motion after a vblank a period later, or one drawn late the newest but a
//! budget plus, for the oldest, a period. Mutter does this (MR !4249, «call
//! drmModeMoveCursor ASAP in response to input events, even with atomic»).
//!
//! Frames leave the plane alone ([`held_at`]): while only the pointer's
//! position changed, a frame draws its element where Smithay last placed
//! the plane, Smithay finds the plane unchanged and — patched
//! (`vendor/smithay/NOVAOS-PATCH.md`) — keeps it out of the commit, so the
//! cursor stays where the ioctl put it, also while that frame is queued.
//! Unpatched, Smithay 0.7 sent the plane's whole state with every commit
//! and put it back on each frame (live 2026-10-28: jumping back and forth,
//! `docs/FRAME-PACING.md` 5h). A frame that does carry the plane (a new
//! look, the first after the plane was off) keeps the ioctl away until its
//! vblank: the kernel would wait for that commit, and its commit would put
//! the plane back.
//!
//! Only for a plane the last frame put the pointer on, without the agent's
//! halo in the picture under it, on a monitor not turned, and not onto a
//! window the last frame put on an overlay plane ([`super::scanout::PointerOverPlanes`]). The ioctls are a
//! worker's ([`super::cursor_thread`]): the kernel may make one wait, the
//! main thread never does.

use super::{cursor_thread::CursorThread, draw, pace, Head};
use crate::{frame::profile::CursorKept as Kept, state::NovaState};
use smithay::{
    backend::renderer::{element::Element, gles::GlesRenderer},
    utils::{Logical, Point, Scale, Transform},
};
use std::time::Instant;

/// What a move of the cursor outside a frame depends on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Ask {
    /// A queued frame's commit carries the cursor plane ([`carries`]).
    pub in_flight: bool,
    /// The cursor only moved (its look is the same).
    pub moved_only: bool,
    /// The last frame put the pointer on the cursor plane.
    pub on_plane: bool,
    /// The agent's halo is drawn under the pointer.
    pub halo: bool,
    /// The monitor is not turned (the plane's position is the element's).
    pub upright: bool,
    /// The pointer is over a window the last frame put on an overlay plane.
    pub over_plane: bool,
}

/// Why the cursor stays in the frames now (`NOVA_PROFILE`), the first
/// reason in this order; `None`: it may move outside them.
pub(super) fn kept(a: Ask) -> Option<Kept> {
    match () {
        _ if a.in_flight => Some(Kept::Queued),
        _ if !a.moved_only => Some(Kept::Look),
        _ if !a.on_plane => Some(Kept::Picture),
        _ if a.halo => Some(Kept::Halo),
        _ if !a.upright => Some(Kept::Turned),
        _ if a.over_plane => Some(Kept::Plane),
        _ => None,
    }
}

fn ask(head: &Head, state: &NovaState) -> Ask {
    Ask {
        in_flight: head.cursor_in_flight,
        moved_only: !head.frame.cursor_look,
        on_plane: head.cursor_on_plane,
        halo: crate::agent::hands::halo::shown(state),
        upright: head.output.current_transform() == Transform::Normal,
        over_plane: head.pointer_planes.over_plane(super::draw::hotspot(head, state)),
    }
}

/// A pointer that moved on `head` moves the plane now if it may ([`kept`]),
/// before the head's frame is planned, queued flip or not: true when done,
/// and the frame owes the cursor nothing more.
pub(super) fn aside(mover: &mut CursorThread, renderer: &mut GlesRenderer, head: &mut Head, state: &mut NovaState) -> bool {
    if !head.frame.cursor {
        return false;
    }
    let ask = ask(head, state);
    if let Some(why) = kept(ask) {
        if let Some(stats) = state.frame.profile_mut() {
            stats.pace_mut().cursor_kept(why);
        }
        return false;
    }
    if !place(mover, renderer, head, state) {
        return false;
    }
    let now = Instant::now();
    let motions = head.frame.cursor_moved_aside();
    if let Some(stats) = state.frame.profile_mut() {
        stats.pace_mut().cursor_aside();
        if let Some(m) = motions {
            // Shown at the next scanout: the next vblank, as far as it is foreseen.
            let shown = pace::next_vblank(head.frame.last_vblank.unwrap_or(now), head.frame.interval, now);
            stats.input_mut().shown(m.first, m.last, shown);
        }
    }
    true
}

/// Where a frame drawn now on `head` puts the pointer: `Some` where Smithay
/// last placed the plane, while the plane is moved outside the frames and
/// only the position changed; `None`: where the pointer is.
pub(super) fn held_at(mover: &CursorThread, head: &Head, state: &NovaState) -> Option<Point<f64, Logical>> {
    let a = ask(head, state);
    (mover.working() && a.on_plane && a.moved_only && !a.halo && a.upright && !a.over_plane).then_some(head.cursor_placed?)
}

/// A frame was queued on `head` with the pointer drawn at `at` (desktop
/// px), on the plane or not, its look new or not: whether its commit
/// carries the plane, and where Smithay holds it from now.
pub(super) fn queued(head: &mut Head, at: Point<f64, Logical>, on_plane: bool, new_look: bool) {
    head.cursor_in_flight = carries(head.cursor_placed, at, on_plane, new_look);
    head.cursor_placed = on_plane.then_some(at);
}

/// The vblank of `head`'s queued frame: its commit is done.
pub(super) fn landed(head: &mut Head) {
    head.cursor_in_flight = false;
}

/// Whether a frame with the pointer drawn at `at`, on the plane or not, its
/// look new or not, carries the plane in its commit, Smithay having placed
/// it at `placed` before: patched Smithay keeps an unchanged plane out of
/// it (its `skip`: `!render && !reposition`).
fn carries(placed: Option<Point<f64, Logical>>, at: Point<f64, Logical>, on_plane: bool, new_look: bool) -> bool {
    on_plane && (new_look || placed != Some(at))
}

/// Send the plane where the pointer element of `head` is now; false when
/// there is none or the worker is not to be had (the frame does it then).
fn place(mover: &mut CursorThread, renderer: &mut GlesRenderer, head: &mut Head, state: &NovaState) -> bool {
    let elements = draw::cursor_on(renderer, head, state);
    let Some(pointer) = elements.first() else { return false };
    let at = pointer.location(Scale::from(head.scale));
    mover.send(head.crtc, (at.x, at.y), head.busy(), draw::variable(head))
}

#[cfg(test)]
mod tests {
    use super::{carries, kept, Ask, Kept};
    use smithay::utils::{Logical, Point};

    /// The cursor plane's place over time as a pointer goes right a pixel a
    /// millisecond: a frame is queued every 8 ms and lands 3 ms later; every
    /// fifth one comes with a new look (drawn where the pointer is). Between
    /// frames the plane moves outside them whenever [`kept`] lets it; a
    /// frame draws the pointer where it is, or held where Smithay put it.
    /// `whole_state`: the commit carries the plane however it is (Smithay
    /// 0.7 as published); else only when [`carries`] says (patched).
    fn plane_track(whole_state: bool) -> Vec<f64> {
        let mut track = vec![0.0];
        let mut placed: Option<Point<f64, Logical>> = Some((0.0, 0.0).into());
        let mut queued: Option<(i32, Point<f64, Logical>, bool)> = None;
        let mut in_flight = false;
        for t in 1..400 {
            let x = |t: i32| Point::<f64, Logical>::from((t as f64, 0.0));
            if let Some((_, at, carried)) = queued.filter(|&(due, ..)| due == t) {
                if carried || whole_state {
                    track.push(at.x);
                }
                (queued, in_flight) = (None, false);
            }
            if t % 8 == 0 && queued.is_none() {
                let look = t % 40 == 0;
                let at = if look { x(t) } else { placed.unwrap() };
                in_flight = carries(placed, at, true, look);
                placed = Some(at);
                queued = Some((t + 3, at, in_flight));
            }
            let ask = Ask { in_flight, moved_only: true, on_plane: true, halo: false, upright: true, over_plane: false };
            if kept(ask).is_none() {
                track.push(x(t).x);
            }
        }
        track
    }

    #[test]
    fn the_plane_only_ever_goes_forward() {
        let goes_back = |t: &[f64]| t.windows(2).any(|w| w[1] < w[0]);
        let patched = plane_track(false);
        assert!(!goes_back(&patched), "{patched:?}");
        assert!(patched.contains(&399.0), "it follows the pointer to the end");
        assert!(goes_back(&plane_track(true)), "the whole state with every commit puts it back (the bug of 2026-10-28)");
    }

    #[test]
    fn a_frame_leaves_the_plane_where_it_stands_unless_it_must_move_or_redraw_it() {
        let (here, there) = (Point::<f64, Logical>::from((10.0, 20.0)), Point::from((11.0, 20.0)));
        assert!(!carries(Some(here), here, true, false), "held where Smithay put it: out of the commit");
        assert!(carries(Some(here), there, true, false), "drawn elsewhere: repositioned in the commit");
        assert!(carries(Some(here), here, true, true), "a new look: its buffer is in the commit");
        assert!(carries(None, here, true, false), "the first frame on the plane");
        assert!(!carries(Some(here), there, false, true), "off the plane: drawn into the picture");
    }

    fn may(a: Ask) -> bool {
        kept(a).is_none()
    }

    #[test]
    fn moves_alone_only_when_no_commit_carries_the_plane() {
        let free = Ask { in_flight: false, moved_only: true, on_plane: true, halo: false, upright: true, over_plane: false };
        assert!(may(free));
        assert!(!may(Ask { in_flight: true, ..free }), "a queued commit with the plane would put it back");
        assert!(!may(Ask { moved_only: false, ..free }), "a new look is the plane's buffer");
        assert!(!may(Ask { on_plane: false, ..free }), "drawn into the picture");
        assert!(!may(Ask { halo: true, ..free }), "the halo is in the picture");
        assert!(!may(Ask { upright: false, ..free }), "a turned monitor");
        assert!(!may(Ask { over_plane: true, ..free }), "onto a window on an overlay plane, where the display may not show it");
        assert_eq!(kept(Ask { in_flight: true, halo: true, ..free }), Some(Kept::Queued), "the first reason");
    }
}
