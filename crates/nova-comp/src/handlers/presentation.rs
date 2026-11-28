// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! wp_presentation (presentation-time): clients learn when their frame
//! actually reached the screen, which video players and browsers use to
//! pace frames and keep audio in sync.
//!
//! On a monitor the time is the kernel's vblank stamp of the page flip that
//! showed the frame (`backend::udev`). Headless and nested backends have no
//! vblank of their own; they report the frame as shown once it is drawn.

use crate::{
    frame::clock::{
        client_time::ClientTime,
        heed::{Heed, Moment},
    },
    frame::profile::Heard,
    handlers::Protocols,
    state::NovaState,
};
use smithay::{
    backend::{drm::DrmEventMetadata, drm::DrmEventTime, renderer::element::RenderElementStates},
    delegate_presentation,
    desktop::{
        layer_map_for_output,
        utils::{
            send_frames_surface_tree, surface_presentation_feedback_flags_from_states, take_presentation_feedback_surface_tree,
            OutputPresentationFeedback,
        },
    },
    input::pointer::CursorImageStatus,
    output::Output,
    reexports::{wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind, wayland_server::protocol::wl_surface::WlSurface},
    utils::Monotonic,
    wayland::{
        compositor::{with_states, with_surface_tree_downward, SurfaceAttributes, TraversalAction},
        presentation::Refresh,
        seat::WaylandFocus,
    },
};
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

delegate_presentation!(NovaState);

impl NovaState {
    /// The presentation feedback of every surface drawn in the frame just
    /// rendered on `output`: the windows on it and its layer surfaces, or
    /// its lock surface alone while locked; `states` tells which surfaces
    /// went to the screen directly.
    pub fn presentation_feedback(&self, output: &Output, states: &RenderElementStates) -> OutputPresentationFeedback {
        let mut feedback = OutputPresentationFeedback::new(output);
        let on = |_: &_, _: &_| Some(output.clone());
        let flags = |surface: &_, _: &_| surface_presentation_feedback_flags_from_states(surface, states);
        if let Some(surface) = self.lock.surface_on(output) {
            take_presentation_feedback_surface_tree(surface, &mut feedback, on, flags);
        }
        if self.lock.hides_desktop() {
            return feedback;
        }
        for window in self.wm.windows_on(output) {
            window.take_presentation_feedback(&mut feedback, on, flags);
        }
        for layer in layer_map_for_output(output).layers() {
            layer.take_presentation_feedback(&mut feedback, on, flags);
        }
        feedback
    }

    /// Frame callbacks after a frame on `output`: the surfaces on it may
    /// draw their next one. A window on two outputs hears from both; one
    /// on none (a hidden workspace) waits. While locked only the locker
    /// draws; windows wait. Every waiting surface hears: for backends
    /// that know no vblank ahead, and frames that flipped nothing.
    pub fn send_frames(&mut self, output: &Output, time: Duration) {
        self.send_frames_at(output, time, Moment::Estimated);
    }

    /// Frame callbacks at `moment` on a monitor that draws late: windows
    /// and layer surfaces hear on the vblank, or right after the late draw
    /// when they were too slow for it ([`Heed`]); the locker, the pointer
    /// and a drag icon on the vblank. What the slow ones did (`NOVA_PROFILE`).
    /// The sizes that waited for a frame go out with them ([`crate::windows::resize`]).
    pub fn send_frames_at(&mut self, output: &Output, time: Duration, moment: Moment) -> Heard {
        let (heard, _) = self.frames_at(output, time, moment, None);
        self.send_due_sizes();
        heard
    }

    /// Early callbacks for a late draw at `draw`, at `now`: each fast
    /// surface hears once its own lead before the draw has come
    /// ([`ClientTime::due`]); when the next of those still to hear is due.
    pub fn send_early_frames(&mut self, output: &Output, time: Duration, draw: Instant, now: Instant) -> (Heard, Option<Instant>) {
        let heard = self.frames_at(output, time, Moment::Early, Some((draw, now)));
        self.send_due_sizes();
        heard
    }

    fn frames_at(&self, output: &Output, time: Duration, moment: Moment, early: Option<(Instant, Instant)>) -> (Heard, Option<Instant>) {
        let mut heard = Heard::default();
        let mut next = None;
        let on = |_: &_, _: &_| Some(output.clone());
        // The locker, a client's pointer and a drag icon hear on the vblank
        // (settled or not), and on a frame that flipped nothing.
        let always = matches!(moment, Moment::Vblank | Moment::Settle | Moment::Estimated);
        if let Some(surface) = self.lock.surface_on(output).filter(|_| always) {
            send_frames_surface_tree(surface, output, time, Some(Duration::ZERO), on);
        }
        if self.lock.hides_desktop() {
            return (heard, next);
        }
        // A window covered on this output hears nothing from it, not even
        // on a frame that flipped nothing ([`crate::frame::occlusion`]) —
        // unless it is cast or recorded itself: there it is seen, and it
        // must go on drawing ([`crate::screen::capture::Capture::watches`]).
        for window in self.wm.windows_on(output).filter(|w| crate::xwayland::hears_frames(w)) {
            let watched = |s: &WlSurface| self.wm.window_id(s).is_some_and(|id| self.capture.watches(id));
            if window.wl_surface().is_some_and(|s| crate::frame::occlusion::covered_on(&s, output) && !watched(&s)) {
                heard.held += u32::from(window.wl_surface().is_some_and(|s| waits(&s)));
                continue;
            }
            // A remote client has not shown its last commit yet, or does not
            // show it at all (`backend/remote/`): it draws when it has.
            if window.wl_surface().is_some_and(|s| self.backend.as_ref().is_some_and(|b| b.holds_frames(&s))) {
                continue;
            }
            if window.wl_surface().is_none_or(|s| hears(&s, moment, &mut heard, early, &mut next)) {
                window.send_frame(output, time, Some(Duration::ZERO), on);
            }
        }
        for layer in layer_map_for_output(output).layers() {
            // A desktop widget under windows draws for nobody (`frame::layer_cover`).
            if crate::frame::occlusion::covered_on(layer.wl_surface(), output) {
                heard.held += u32::from(waits(layer.wl_surface()));
                continue;
            }
            // Held for a remote client as a window is (`backend/remote/`).
            if self.backend.as_ref().is_some_and(|b| b.holds_frames(layer.wl_surface())) {
                continue;
            }
            if hears(layer.wl_surface(), moment, &mut heard, early, &mut next) {
                layer.send_frame(output, time, Some(Duration::ZERO), on);
            }
        }
        if !always {
            return (heard, next);
        }
        // The pointer a client draws itself, and a drag icon: they animate
        // like any surface (a callback goes once, so the other outputs'
        // frames add nothing).
        if let CursorImageStatus::Surface(surface) = self.input.cursor_status() {
            send_frames_surface_tree(surface, output, time, Some(Duration::ZERO), on);
        }
        if let Some(icon) = self.input.dnd_icon() {
            send_frames_surface_tree(icon.surface(), output, time, Some(Duration::ZERO), on);
        }
        (heard, next)
    }
}

/// Whether the window or layer surface `root` hears its callbacks at
/// `moment`, counted in `heard`. One that waits for none still gets the
/// call: its popups may. `early`: the late draw and now, for early
/// callbacks — one not yet due ([`ClientTime::due`]) waits, and `next`
/// says when the soonest of those is.
fn hears(root: &WlSurface, moment: Moment, heard: &mut Heard, early: Option<(Instant, Instant)>, next: &mut Option<Instant>) -> bool {
    let waits = waits(root);
    with_states(root, |states| {
        let heed = states.data_map.get_or_insert(Cell::<Heed>::default);
        let client = states.data_map.get_or_insert(Cell::<ClientTime>::default);
        let mut h = heed.get();
        if let Some((draw, now)) = early {
            let due = client.get().due(draw);
            if due > now {
                // Taken or not yet: a draw before its due may take it (a
                // frame sooner than planned), and nothing else would call it
                // this period (live 2026-10-28: every other frame lost).
                if h.may_hear_early(waits) {
                    *next = Some(next.map_or(due, |n: Instant| n.min(due)));
                }
                return !waits;
            }
        }
        let was = h.slow();
        let hears = h.hears(moment, waits);
        heed.set(h);
        // What it takes from a callback to its commit ([`client_committed`]).
        if hears && !matches!(moment, Moment::Drawn { .. }) {
            let mut c = client.get();
            c.heard(Instant::now());
            client.set(c);
        }
        heard.turned_slow += u32::from(!was && h.slow());
        heard.turned_fast += u32::from(was && !h.slow());
        heard.after_draw += u32::from(hears && matches!(moment, Moment::Drawn { .. }));
        hears || !waits
    })
}

/// The window or layer surface `root` committed at `at`: its time from the
/// callback it heard, for its early callbacks ([`ClientTime`]).
pub(crate) fn client_committed(root: &WlSurface, at: Instant) {
    with_states(root, |states| {
        if let Some(client) = states.data_map.get::<Cell<ClientTime>>() {
            let mut c = client.get();
            c.committed(at);
            client.set(c);
        }
    });
}

/// A surface of the tree committed a frame request since its last callback.
fn waits(root: &WlSurface) -> bool {
    let any = Cell::new(false);
    with_surface_tree_downward(
        root,
        (),
        |_, _, _| TraversalAction::DoChildren(()),
        |_, states, _| {
            if !states.cached_state.get::<SurfaceAttributes>().current().frame_callbacks.is_empty() {
                any.set(true);
            }
        },
        |_, _, _| !any.get(),
    );
    any.get()
}

impl Protocols {
    /// Backends without a vblank: the frame counts as shown now.
    pub fn present_now(&self, mut feedback: OutputPresentationFeedback, refresh: Duration, seq: u64) {
        feedback.presented(self.clock.now(), Refresh::fixed(refresh), seq, Kind::empty());
    }

    /// The page flip of a frame completed: its feedback goes out with the
    /// vblank stamp the kernel gave. `variable`: the monitor runs variable
    /// refresh, and `refresh` is its fastest period.
    pub fn present_vblank(&self, mut feedback: OutputPresentationFeedback, meta: Option<&DrmEventMetadata>, refresh: Duration, variable: bool) {
        let stamp = meta.and_then(|m| match m.time {
            DrmEventTime::Monotonic(t) => Some(t),
            DrmEventTime::Realtime(_) => None,
        });
        let now: Duration = self.clock.now().into();
        let (time, flags) = vblank_time(stamp.and_then(|t| crate::frame::clock::pace::trusted_stamp(t, now)), now);
        let seq = meta.map_or(0, |m| m.sequence as u64);
        let refresh = if variable { Refresh::variable(refresh) } else { Refresh::fixed(refresh) };
        feedback.presented::<_, Monotonic>(time, refresh, seq, flags);
    }
}

/// When a frame reached the screen and how exact that is: a monotonic vblank
/// stamp is the hardware's own completion time; without one, the time the
/// event arrived is the best guess.
fn vblank_time(stamp: Option<Duration>, now: Duration) -> (Duration, Kind) {
    match stamp {
        Some(t) => (t, Kind::Vsync | Kind::HwClock | Kind::HwCompletion),
        None => (now, Kind::Vsync),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vblank_stamp_is_preferred() {
        let now = Duration::from_secs(100);
        let stamp = Duration::from_millis(99_990);
        assert_eq!(vblank_time(Some(stamp), now), (stamp, Kind::Vsync | Kind::HwClock | Kind::HwCompletion));
        assert_eq!(vblank_time(None, now), (now, Kind::Vsync), "no stamp (or a realtime one): the arrival time, not a hardware clock");
    }
}
