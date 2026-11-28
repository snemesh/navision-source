// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The windows' motion with nothing of the compositor in it: windows
//! coming in, closed ones going ([`Transitions`]), those a layout moves
//! gliding ([`Glides`]), those it gives another size morphing ([`Morphs`])
//! and frames lighting up by focus, stepped on whatever clock drives it.
//! What a morph and a closed window are drawn as is the caller's: `P` is
//! the picture a morph crossfades, `C` what stays of a closed window. The
//! compositor drives it from Wayland's events (`nova-comp/src/windows/motion`);
//! a Remote Navision client drives the same on its own clock: while asked
//! ([`Poses::record`]), each motion that starts is kept a while as a
//! [`Start`], for the client to start the same ([`Poses::starts`]).

mod glide;
pub mod minimize;
mod morph;
pub mod tab_reveal;
mod transitions;

pub use morph::Shot;
pub use transitions::{Origin, Pose};

use glide::Glides;
use morph::Morphs;
use crate::desks::Look;
use nova_core::{OutputId, Rect, WindowId};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use transitions::Transitions;

/// How long a start is kept: past the longest motion it starts (a glide
/// or a morph settles in well under a second), with room for the round
/// trip of a slow link. A client that hears of it later than that draws
/// the window where it is.
const START_KEPT: Duration = Duration::from_secs(2);

/// How many starts are kept at most, whatever their age: more than a busy
/// second of windows opening, closing and tiling.
const STARTS: usize = 256;

/// The smallest a window being resized grows down to where the app's own
/// least size is not known (a Remote Navision client resizing it before
/// the server does; the server holds the app's own).
pub const MIN_FRAME: (f32, f32) = (240.0, 120.0);

/// A motion that started, as another side starts the same.
#[derive(Debug, Clone, PartialEq)]
pub enum Start {
    /// Window `id` showed its first content, where someone sees it or not;
    /// `from` the Dock icon it came out of.
    Mapped { id: WindowId, shown: bool, from: Option<Origin> },
    /// Window `id` went.
    Closed(WindowId),
    /// Window `id` morphs from `from` (where it was drawn) to `to`.
    Morph { id: WindowId, from: Rect, to: Rect },
    /// A layout moved windows: each glides from its frame `before`.
    Relaid { before: Vec<(WindowId, Rect)> },
    /// Tab `to` joined behind `from`, the tab shown, and its drop flies
    /// ([`crate::tab_drops`]).
    TabDrop { from: WindowId, to: WindowId },
    /// The new tab `to` is shown: its terminal drew under its drop.
    TabShown(WindowId),
    /// Monitor `output` went from desktop `from` to `to`: its strip heads
    /// there on `look`'s spring ([`crate::desks`]).
    Desk { output: OutputId, from: usize, to: usize, look: Look },
    /// Monitor `output` was asked for a desktop past its end at `at`: its
    /// strip gives `toward_right` (or left) and comes back.
    DeskBump { output: OutputId, at: usize, toward_right: bool },
    /// Window `id` was minimized: it flies into its Dock icon at `icon`
    /// ([`minimize`]).
    Minimized { id: WindowId, icon: Rect },
    /// Minimized window `id` is shown again: it flies out of its Dock
    /// icon at `icon`.
    Restored { id: WindowId, icon: Rect },
    /// The new tab `id`'s screen opens in a circle over the tab before
    /// ([`tab_reveal`]), from when it started.
    TabReveal { id: WindowId },
}

pub struct Poses<P, C> {
    transitions: Transitions,
    glides: Glides,
    morphs: Morphs<P>,
    /// The closed windows still going, bottom to top, each with its key.
    closed: Vec<(u64, C)>,
    next: u64,
    last: Option<Instant>,
    /// The motions started lately, each with its serial and when; none
    /// while nobody asks.
    starts: Option<VecDeque<(u64, Instant, Start)>>,
    /// The serial of the last start.
    serial: u64,
}

impl<P, C> Default for Poses<P, C> {
    fn default() -> Self {
        Self {
            transitions: Transitions::default(),
            glides: Glides::default(),
            morphs: Morphs::default(),
            closed: Vec::new(),
            next: 0,
            last: None,
            starts: None,
            serial: 0,
        }
    }
}

/// What a step did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stepped {
    /// Something still moves.
    pub moving: bool,
    /// Focus came to rest in it: frames it lit and dimmed are as they stay.
    pub lit: bool,
}

impl<P, C> Poses<P, C> {
    /// Let go of every picture: the morphs of resized windows end and the
    /// closed windows still going are gone (a compositor whose renderer
    /// was made anew after a GPU reset). Serials and the rest go on.
    pub fn let_go_pictures(&mut self) {
        self.morphs.forget(|_| false);
        self.closed.clear();
    }

    /// Keep the motions that start a while ([`Self::starts`]), or stop.
    pub fn record(&mut self, on: bool) {
        match (on, self.starts.is_some()) {
            (true, false) => self.starts = Some(VecDeque::new()),
            (false, true) => self.starts = None,
            _ => {}
        }
    }

    /// The motions that started within [`START_KEPT`] of `now`, oldest
    /// first, each with its serial (they only grow): another side starts
    /// each it has not started yet.
    pub fn starts(&self, now: Instant) -> impl Iterator<Item = (u64, &Start)> {
        self.timed_starts(now).map(|(n, _, s)| (n, s))
    }

    /// [`Self::starts`], each with when it started: another side times one
    /// from there (how long ago it started when told).
    pub fn timed_starts(&self, now: Instant) -> impl Iterator<Item = (u64, Instant, &Start)> {
        self.starts.iter().flatten().filter(move |(_, at, _)| now.saturating_duration_since(*at) < START_KEPT).map(|(n, at, s)| (*n, *at, s))
    }

    /// A motion its owner times started (a tab's drop): kept for another
    /// side, as the ones started here are.
    pub fn note(&mut self, start: Start) {
        self.started(start);
    }

    fn started(&mut self, start: Start) {
        let Some(starts) = &mut self.starts else { return };
        let now = Instant::now();
        while starts.front().is_some_and(|(_, at, _)| now.saturating_duration_since(*at) >= START_KEPT) || starts.len() >= STARTS {
            starts.pop_front();
        }
        self.serial += 1;
        starts.push_back((self.serial, now, start));
    }

    /// How window `id` is drawn.
    pub fn pose(&self, id: WindowId) -> Pose {
        // A window flying out of its dock icon may glide too (a layout made room).
        let come = self.transitions.pose(id);
        let (gx, gy) = self.glides.offset(id);
        Pose { shift: (come.shift.0 + gx, come.shift.1 + gy), ..come }
    }

    /// Whether window `id` has shown content where someone sees it or not.
    pub fn knows(&self, id: WindowId) -> bool {
        self.transitions.knows(id)
    }

    /// Windows move or change: come in, go, glide, light up or dim.
    pub fn moving(&self) -> bool {
        !self.transitions.is_still() || !self.glides.is_still() || !self.morphs.is_still() || !self.closed.is_empty()
    }

    /// A window comes in, morphs, or a closed one goes: how big, where and
    /// how opaque a window is drawn changes.
    pub fn posing(&self) -> bool {
        self.transitions.posing() || !self.morphs.is_still() || !self.closed.is_empty()
    }

    /// A frame lights up or goes dim by focus.
    pub fn lighting(&self) -> bool {
        self.transitions.lighting()
    }

    /// How lit window `id`'s frame is by focus, 0 to 1; `focused` is where it goes.
    pub fn lit(&self, id: WindowId, focused: bool) -> f32 {
        self.transitions.lit(id, focused)
    }

    /// The closed windows still going, bottom to top, each posed.
    pub fn closed(&self) -> impl Iterator<Item = (&C, Pose)> {
        self.closed.iter().filter_map(|(key, c)| Some((c, self.transitions.going(*key)?)))
    }

    /// The closed windows still going, whatever their pose.
    pub fn closing(&self) -> impl Iterator<Item = &C> {
        self.closed.iter().map(|(_, c)| c)
    }

    /// The frame window `id` is drawn at while it morphs to a new size.
    pub fn morphing(&self, id: WindowId) -> Option<Rect> {
        self.morphs.frame(id)
    }

    /// The pictures morphing window `id` is drawn as with its frame drawn
    /// at `frame`, bottom first, each where it goes and how opaque.
    pub fn morph_pictures(&self, id: WindowId, frame: Rect) -> Vec<(&P, Rect, f32)> {
        self.morphs.layers(id, frame)
    }

    /// Whether window `id` morphs, or waits for its app to draw its new size.
    pub fn morphs(&self, id: WindowId) -> bool {
        self.morphs.has(id)
    }

    /// The morphing windows whose apps have not drawn their new sizes,
    /// each with the frame it goes to.
    pub fn waiting(&self) -> Vec<(WindowId, Rect)> {
        self.morphs.waiting()
    }

    /// Where window `id`, its frame at `frame`, is drawn now.
    pub fn drawn_frame(&self, id: WindowId, frame: Rect) -> Rect {
        self.morphs.frame(id).unwrap_or_else(|| {
            let (dx, dy) = self.glides.offset(id);
            Rect::new(frame.x + dx, frame.y + dy, frame.w, frame.h)
        })
    }

    /// Where the morphs are: the frames they span.
    pub fn morph_areas(&self) -> impl Iterator<Item = Rect> + '_ {
        self.morphs.areas()
    }

    /// Each gliding window's shift, with those coming in or lighting up,
    /// unshifted.
    pub fn shifts(&self) -> impl Iterator<Item = (WindowId, (f32, f32))> + '_ {
        self.glides.gliding().chain(self.transitions.touched().map(|id| (id, (0.0, 0.0))))
    }

    /// Window `id` showed its first content, where someone sees it
    /// (`shown`) or not, out of `from` (its Dock icon) or in place;
    /// whether it comes in.
    pub fn mapped(&mut self, id: WindowId, shown: bool, from: Option<Origin>, motion: bool) -> bool {
        self.started(Start::Mapped { id, shown, from });
        self.transitions.mapped(id, shown, from, motion)
    }

    /// Window `id` goes, `what` staying of it while it does.
    pub fn close(&mut self, id: WindowId, what: C, motion: bool) {
        self.morphs.stop(id);
        self.next += 1;
        self.transitions.close(self.next, id, motion);
        self.closed.push((self.next, what));
        self.started(Start::Closed(id));
    }

    /// Window `id` morphs from `from` to `to`, drawn first as `old`;
    /// whether it does.
    pub fn morph(&mut self, id: WindowId, from: Rect, to: Rect, old: Option<Shot<P>>, motion: bool) -> bool {
        let started = self.morphs.start(id, from, to, old, motion);
        if started {
            self.glides.stop(id);
            self.started(Start::Morph { id, from, to });
        }
        started
    }

    /// Window `id`'s app drew its new size, now `new`.
    pub fn arrived(&mut self, id: WindowId, new: Shot<P>, motion: bool) {
        self.morphs.arrived(id, new, motion);
    }

    /// A layout moved windows from `before` to `after`: those that do
    /// not morph glide. Whether any does.
    pub fn relaid(&mut self, before: &[(WindowId, Rect)], after: &[(WindowId, Rect)], motion: bool) -> bool {
        let m = &self.morphs;
        let still = |list: &[(WindowId, Rect)]| -> Vec<(WindowId, Rect)> { list.iter().copied().filter(|(id, _)| !m.has(*id)).collect() };
        let (before, after) = (still(before), still(after));
        let glides = self.glides.relaid(&before, &after, motion);
        if glides {
            self.started(Start::Relaid { before });
        }
        glides
    }

    /// Whether a window going from `from` to `to` changes its size.
    pub fn resized(from: Rect, to: Rect) -> bool {
        morph::resized(from, to)
    }

    /// Forget the windows `alive` no longer knows.
    pub fn forget(&mut self, alive: impl Fn(WindowId) -> bool) {
        self.transitions.forget(&alive);
        self.glides.forget(&alive);
        self.morphs.forget(&alive);
    }

    /// Focus is on `focused`; a tab shown in its frame's place
    /// (`same_frame(was, now)`) takes the frame's light as it is.
    pub fn focus(&mut self, focused: Option<WindowId>, same_frame: impl Fn(WindowId, WindowId) -> bool, motion: bool) {
        self.transitions.pass_light(focused, same_frame);
        self.transitions.focus(focused, motion);
    }

    /// Focus was on `focused` before this side saw the windows (a client
    /// that just came): the frames are lit as they stay, nothing fades.
    pub fn focus_found(&mut self, focused: Option<WindowId>) {
        self.transitions.focus_found(focused);
    }

    /// Move to `now`; `None` when nothing moved and nothing will.
    pub fn step(&mut self, now: Instant) -> Option<Stepped> {
        if !self.moving() {
            self.last = None;
            return None;
        }
        let dt = nova_anim::clock::since(self.last, now);
        self.last = Some(now);
        let lighting = self.transitions.lighting();
        let moving = self.transitions.step(dt) | self.glides.step(dt) | self.morphs.step(dt);
        let t = &self.transitions;
        self.closed.retain(|(key, _)| t.going(*key).is_some());
        Some(Stepped { moving, lit: lighting && !self.transitions.lighting() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn min_frame_is_the_smallest_window_the_client_resized_to() {
        // `nova-remote-client/src/local/windows.rs` held a window being
        // resized at no less than this before the number was shared.
        assert_eq!(MIN_FRAME, (240.0, 120.0));
        let (w, h): (f32, f32) = MIN_FRAME;
        assert!(w > h, "wider than tall, as a window's least frame is");
    }

    #[test]
    fn a_window_comes_goes_and_rests_on_any_clock() {
        let mut p: Poses<(), &str> = Poses::default();
        let id = WindowId(1);
        assert!(p.mapped(id, true, None, true), "it comes in");
        assert!(p.pose(id).scale < 1.0 && p.moving());
        let t0 = Instant::now();
        let mut t = t0;
        while p.step(t).is_some_and(|s| s.moving) {
            t += Duration::from_millis(8);
            assert!(t - t0 < Duration::from_secs(3), "it comes to rest");
        }
        assert_eq!(p.pose(id), Pose::REST);
        p.close(id, "picture", true);
        assert_eq!(p.closing().count(), 1);
        assert!(p.closed().next().is_some_and(|(c, pose)| *c == "picture" && pose.alpha > 0.0));
        while p.step(t).is_some() {
            t += Duration::from_millis(8);
            assert!(t - t0 < Duration::from_secs(6), "it goes");
        }
        assert_eq!(p.closing().count(), 0, "gone once faded");
        assert!(!p.moving());
    }

    #[test]
    fn a_window_from_the_dock_is_drawn_out_at_its_icon() {
        let mut p: Poses<(), ()> = Poses::default();
        let id = WindowId(1);
        let from = Origin { scale: 0.1, shift: (-16.0, 524.0) };
        p.mapped(id, true, Some(from), true);
        assert_eq!(p.pose(id).shift, from.shift, "the window starts where the icon is, not at its place");
    }

    #[test]
    fn what_starts_is_kept_only_while_asked_and_starts_the_same_elsewhere() {
        let mut here: Poses<(), ()> = Poses::default();
        let (a, b) = (WindowId(1), WindowId(2));
        here.mapped(a, true, None, true);
        assert_eq!(here.starts(Instant::now()).count(), 0, "nobody asked");
        here.record(true);
        here.mapped(b, true, None, true);
        let before = [(a, Rect::new(0.0, 0.0, 400.0, 300.0)), (b, Rect::new(400.0, 0.0, 400.0, 300.0))];
        let after = [(a, Rect::new(400.0, 0.0, 400.0, 300.0)), (b, Rect::new(0.0, 0.0, 400.0, 300.0))];
        assert!(here.relaid(&before, &after, true));
        here.close(a, (), true);
        let now = Instant::now();
        let starts: Vec<(u64, Start)> = here.starts(now).map(|(n, s)| (n, s.clone())).collect();
        assert_eq!(starts.iter().map(|(n, _)| *n).collect::<Vec<_>>(), [1, 2, 3], "numbered as they came");
        assert_eq!(here.starts(now + START_KEPT).count(), 0, "kept a while only");
        // Another side started the same, on the frames it had.
        let mut there: Poses<(), ()> = Poses::default();
        there.mapped(a, true, None, true);
        for (_, start) in starts {
            match start {
                Start::Mapped { id, shown, from } => _ = there.mapped(id, shown, from, true),
                Start::Relaid { before } => _ = there.relaid(&before, &after, true),
                Start::Closed(id) => there.close(id, (), true),
                _ => unreachable!(),
            }
        }
        assert_eq!(there.pose(b), here.pose(b), "the same pose, before either moved on");
        assert_eq!(there.closing().count(), here.closing().count());
        for _ in 0..STARTS + 5 {
            here.close(b, (), true);
        }
        assert_eq!(here.starts(Instant::now()).count(), STARTS, "no more than this, however many came");
        here.record(false);
        here.close(b, (), true);
        assert_eq!(here.starts(Instant::now()).count(), 0);
    }

    #[test]
    fn a_morphing_window_does_not_glide() {
        let mut p: Poses<(), ()> = Poses::default();
        let id = WindowId(1);
        let (from, to) = (Rect::new(0.0, 0.0, 400.0, 300.0), Rect::new(0.0, 0.0, 800.0, 600.0));
        assert!(Poses::<(), ()>::resized(from, to));
        assert!(!p.morph(id, from, to, None, true), "nothing to draw it as");
        let old = Shot { picture: (), frame: (400.0, 300.0), margins: [0.0; 4] };
        assert!(p.morph(id, from, to, Some(old), true));
        assert!(!p.relaid(&[(id, from)], &[(id, Rect::new(50.0, 0.0, 800.0, 600.0))], true), "it morphs, it does not glide");
        assert!(p.morphs(id) && p.morphing(id).is_some());
    }
}
