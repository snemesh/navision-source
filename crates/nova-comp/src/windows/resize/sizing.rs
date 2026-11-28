// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which size each window is asked for, and when: one new size in flight
//! per window, the newest of the sizes asked meanwhile waiting for its
//! answer, and the frame a window is drawn in until it answers. No Wayland
//! in here: a configure's serial is `S`, and whether a commit answers one
//! the caller says.
//!
//! As in niri (`Mapped::configure_intent`), a window that has not yet
//! committed the size it was asked for hears of no newer one: a mouse
//! reporting at 1000 Hz would otherwise bury a client in configures it
//! draws one after another, each a frame too late. What it is drawn in
//! follows what it committed, not what it was asked ([`shown`]).

use nova_core::{Rect, WindowId};
use nova_shell_ui::Edge;
use std::cell::Cell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Which sides of a window stay put while its size changes: the one
/// opposite the edge being dragged. A layout that changes the size keeps
/// the top left.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Anchor {
    /// The right side stays: the left edge is dragged.
    pub right: bool,
    /// The bottom stays: the top edge is dragged.
    pub bottom: bool,
}

impl Anchor {
    pub fn of(edge: Edge) -> Self {
        Self {
            right: matches!(edge, Edge::Left | Edge::TopLeft | Edge::BottomLeft),
            bottom: matches!(edge, Edge::Top | Edge::TopLeft | Edge::TopRight),
        }
    }
}

/// The frame a window is drawn in: `wanted`'s place, the size of what it
/// committed (`committed`, a whole frame), the anchored sides where
/// `wanted` has them. A window still drawing its old size keeps the frame
/// that fits it, so the frame never runs ahead of its content.
pub fn shown(wanted: Rect, committed: (f32, f32), anchor: Anchor) -> Rect {
    let (w, h) = committed;
    let x = if anchor.right { wanted.x + wanted.w - w } else { wanted.x };
    let y = if anchor.bottom { wanted.y + wanted.h - h } else { wanted.y };
    Rect::new(x, y, w, h)
}

/// How far a window not yet shown moves when its client picks its own
/// size (`before` → `after`, the top left kept): back to the middle it
/// was opened at, kept inside `area` where it fits. A small dialog the
/// app sized itself opens where a window would, not to the top left of it.
pub fn opening_shift(before: Rect, after: Rect, area: Rect) -> (f32, f32) {
    let axis = |b0: f32, bw: f32, a0: f32, aw: f32, lo: f32, room: f32| {
        let mut to = b0 + (bw - aw) / 2.0;
        if aw <= room {
            to = to.clamp(lo, lo + room - aw);
        }
        to - a0
    };
    (axis(before.x, before.w, after.x, after.w, area.x, area.w), axis(before.y, before.h, after.y, after.h, area.y, area.h))
}

/// A configure with a new size the window has not answered yet.
#[derive(Debug, Clone, Copy)]
struct Asked<S> {
    serial: S,
    size: (i32, i32),
    at: Instant,
}

/// A window whose content is not yet the size it was last asked for, or
/// that answered since the last frame went on screen (it hears its next
/// size with that frame's callbacks).
#[derive(Debug, Clone, Copy)]
struct Sizing<S> {
    asked: Option<Asked<S>>,
    /// The frame to ask for once `asked` is answered and a frame went on
    /// screen (the newest only).
    queued: Option<(f32, f32)>,
    anchor: Anchor,
    /// The content size it committed last.
    seen: (i32, i32),
    /// A frame went on screen since its answer: the next size goes at once.
    free: bool,
}

/// What a window's commit was, as far as its size goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Committed {
    /// Drawn before the last size asked: its size is not the client's
    /// choice, and the window's frame must not follow it.
    pub stale: bool,
    /// It answered the configure in flight, this long after it was sent.
    pub answered: Option<Duration>,
    /// Its size is not the one the window was drawn at before: the frame
    /// around it changes too.
    pub resized: bool,
    /// The sides that stay put while the frame follows it.
    pub anchor: Anchor,
}

/// Counts for `NOVA_PROFILE` ([`crate::frame::profile::ResizeStats`]).
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Counts {
    /// Configures with a new size sent.
    pub sent: u32,
    /// Sizes asked while one was in flight, and so held back.
    pub held: u32,
    /// Of those, the ones a newer size replaced before they were sent.
    pub dropped: u32,
    /// Commits drawn before the last size asked.
    pub stale: u32,
    /// From a configure to the commit that answered it: sum, max, count.
    pub answer_total: Duration,
    pub answer_max: Duration,
    pub answered: u32,
    /// Framed windows drawn in scenes, and of them those whose frame was
    /// not the size of their content.
    pub drawn: u32,
    pub misfit: u32,
}

/// Every window's sizes in flight and the edges being dragged.
#[derive(Debug)]
pub struct Sizes<S> {
    sizing: HashMap<WindowId, Sizing<S>>,
    /// Windows under an interactive resize, by the edge dragged.
    dragged: HashMap<WindowId, Edge>,
    counts: Counts,
    /// Windows drawn in a scene, and of them those whose frame did not
    /// fit their content ([`Self::drawn`]): counted while drawing, which
    /// only reads the state.
    drawn: Cell<(u32, u32)>,
}

impl<S> Default for Sizes<S> {
    fn default() -> Self {
        Self { sizing: HashMap::new(), dragged: HashMap::new(), counts: Counts::default(), drawn: Cell::new((0, 0)) }
    }
}

impl<S: Copy> Sizes<S> {
    /// The user started dragging `edge` of window `id`.
    pub fn begin(&mut self, id: WindowId, edge: Edge) {
        self.dragged.insert(id, edge);
    }

    /// The drag ended; sizes in flight still finish.
    pub fn end(&mut self, id: WindowId) {
        self.dragged.remove(&id);
    }

    /// Window `id` is under an interactive resize (xdg_toplevel's resizing state).
    pub fn dragged(&self, id: WindowId) -> bool {
        self.dragged.contains_key(&id)
    }

    /// The sides of `id` that stay while its frame follows its content,
    /// when its content is not yet the size asked; `None` when it is.
    pub fn unsynced(&self, id: WindowId) -> Option<Anchor> {
        self.sizing.get(&id).filter(|s| s.asked.is_some() || s.queued.is_some()).map(|s| s.anchor)
    }

    /// Window `id` should be asked for content of `size` (its frame
    /// `frame`). True when the configure may go now; otherwise the frame
    /// waits for the answer to the one in flight, or for the frame that
    /// shows the answer ([`Self::due`]).
    pub fn want(&mut self, id: WindowId, size: (i32, i32), frame: (f32, f32)) -> bool {
        let Some(s) = self.sizing.get_mut(&id) else { return true };
        if s.asked.is_none() && s.free {
            return true;
        }
        if s.asked.is_some_and(|asked| asked.size == size) {
            // Asked already: whatever waited is no longer wanted.
            if s.queued.take().is_some() {
                self.counts.dropped = self.counts.dropped.saturating_add(1);
            }
            return false;
        }
        if s.queued.replace(frame).is_some() {
            self.counts.dropped = self.counts.dropped.saturating_add(1);
        }
        self.counts.held = self.counts.held.saturating_add(1);
        false
    }

    /// A configure of content `size` went to window `id` as `serial`, at
    /// `now`, while its content is `committed`.
    pub fn sent(&mut self, id: WindowId, serial: S, size: (i32, i32), committed: (i32, i32), now: Instant) {
        // After the drag the last sizes keep its anchor.
        let kept = self.sizing.get(&id).map(|s| s.anchor).unwrap_or_default();
        let anchor = self.dragged.get(&id).map_or(kept, |&e| Anchor::of(e));
        if size == committed {
            // Nothing to wait for (a state change, or back to the size it has).
            if self.sizing.remove(&id).is_some_and(|s| s.queued.is_some()) {
                self.counts.dropped = self.counts.dropped.saturating_add(1);
            }
            return;
        }
        self.counts.sent = self.counts.sent.saturating_add(1);
        let s = self.sizing.entry(id).or_insert(Sizing { asked: None, queued: None, anchor, seen: committed, free: false });
        s.anchor = anchor;
        s.free = false;
        s.asked = Some(Asked { serial, size, at: now });
        if s.queued.take().is_some() {
            self.counts.dropped = self.counts.dropped.saturating_add(1);
        }
    }

    /// Window `id` committed content of `size` at `now`; `answers` says
    /// whether the commit carries the configure of a serial (or a later one).
    pub fn committed(&mut self, id: WindowId, size: (i32, i32), answers: impl Fn(&S) -> bool, now: Instant) -> Committed {
        let Some(s) = self.sizing.get_mut(&id) else { return Committed::default() };
        let resized = std::mem::replace(&mut s.seen, size) != size;
        let mut out = Committed { resized, anchor: s.anchor, ..Committed::default() };
        match s.asked {
            Some(asked) if answers(&asked.serial) => {
                let took = now.saturating_duration_since(asked.at);
                out.answered = Some(took);
                s.asked = None;
                self.counts.answered = self.counts.answered.saturating_add(1);
                self.counts.answer_total = self.counts.answer_total.saturating_add(took);
                self.counts.answer_max = self.counts.answer_max.max(took);
            }
            Some(_) => {
                out.stale = true;
                self.counts.stale = self.counts.stale.saturating_add(1);
            }
            None => {}
        }
        out
    }

    /// The frames to ask for now: windows that answered their last size
    /// and want a newer one. Called with a frame's callbacks, so a window
    /// hears at most one new size per frame on screen; one that answered
    /// and wants nothing more is in sync from now on.
    pub fn due(&mut self) -> Vec<(WindowId, (f32, f32))> {
        let mut due = Vec::new();
        self.sizing.retain(|&id, s| {
            if s.asked.is_some() {
                return true;
            }
            let Some(frame) = s.queued.take() else { return false };
            s.free = true;
            due.push((id, frame));
            true
        });
        due
    }

    /// Window `id` was asked for what [`Self::due`] gave, or could not
    /// be: with nothing in flight it is in sync again.
    pub fn settle(&mut self, id: WindowId) {
        if self.sizing.get(&id).is_some_and(|s| s.asked.is_none() && s.queued.is_none()) {
            self.sizing.remove(&id);
        }
    }

    /// Window `id` went away.
    pub fn forget(&mut self, id: WindowId) {
        self.sizing.remove(&id);
        self.dragged.remove(&id);
    }

    /// A scene drew a framed window: `fits` when its frame is the size of
    /// its content.
    pub fn drawn(&self, fits: bool) {
        let (all, off) = self.drawn.get();
        self.drawn.set((all.saturating_add(1), off.saturating_add(u32::from(!fits))));
    }

    /// The counts since the last call.
    pub fn take_counts(&mut self) -> Counts {
        let (drawn, misfit) = self.drawn.take();
        Counts { drawn, misfit, ..std::mem::take(&mut self.counts) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_sized_by_its_app_before_it_shows_keeps_its_middle() {
        let area = Rect::new(0.0, 30.0, 1000.0, 600.0);
        let opened = Rect::new(200.0, 135.0, 600.0, 390.0);
        let small = Rect::new(200.0, 135.0, 300.0, 200.0);
        assert_eq!(opening_shift(opened, small, area), (150.0, 95.0), "zenity's 300×200 in the middle of the 600×390 it was given");
        let big = Rect::new(200.0, 135.0, 900.0, 580.0);
        assert_eq!(opening_shift(opened, big, area), (-150.0, -95.0));
        let low = Rect::new(200.0, 300.0, 600.0, 390.0);
        let tall = Rect::new(200.0, 300.0, 600.0, 600.0);
        assert_eq!(opening_shift(low, tall, area), (0.0, -270.0), "a bigger one stays inside the room for windows");
        let huge = Rect::new(200.0, 135.0, 1200.0, 390.0);
        assert_eq!(opening_shift(opened, huge, area).0, -300.0, "one wider than the room is centred where it was");
        assert_eq!(opening_shift(opened, opened, area), (0.0, 0.0));
    }

    const A: WindowId = WindowId(1);
    const MS: Duration = Duration::from_millis(1);

    /// Serials are counters; a commit answers every serial up to its own.
    fn upto(acked: u32) -> impl Fn(&u32) -> bool {
        move |s| *s <= acked
    }

    #[test]
    fn a_new_size_waits_for_the_answer_to_the_last() {
        let t = Instant::now();
        let mut s = Sizes::<u32>::default();
        assert!(s.want(A, (900, 600), (900.0, 644.0)));
        s.sent(A, 1, (900, 600), (800, 600), t);
        // The pointer moves on three times before the client answers.
        assert!(!s.want(A, (910, 600), (910.0, 644.0)));
        assert!(!s.want(A, (920, 600), (920.0, 644.0)));
        assert!(!s.want(A, (930, 600), (930.0, 644.0)));
        assert!(s.due().is_empty(), "nothing goes before the answer");
        let c = s.committed(A, (900, 600), upto(1), t + 4 * MS);
        assert_eq!(c.answered, Some(4 * MS));
        assert!(!c.stale && c.resized);
        assert_eq!(s.due(), vec![(A, (930.0, 644.0))], "only the newest");
        assert!(s.due().is_empty(), "once");
        let n = s.take_counts();
        assert_eq!((n.sent, n.held, n.dropped, n.answered), (1, 3, 2, 1));
    }

    #[test]
    fn after_an_answer_the_next_size_waits_for_the_frame() {
        let t = Instant::now();
        let mut s = Sizes::<u32>::default();
        s.sent(A, 1, (900, 600), (800, 600), t);
        s.committed(A, (900, 600), upto(1), t);
        assert_eq!(s.unsynced(A), None, "in sync with what it drew");
        // The pointer moves before the answer is on screen.
        assert!(!s.want(A, (920, 600), (920.0, 644.0)));
        assert!(s.unsynced(A).is_some());
        assert_eq!(s.due(), vec![(A, (920.0, 644.0))], "with the frame's callbacks");
        assert!(s.want(A, (920, 600), (920.0, 644.0)), "what was due goes");
        s.sent(A, 2, (920, 600), (900, 600), t);
        s.committed(A, (920, 600), upto(2), t);
        assert!(s.due().is_empty());
        assert!(s.want(A, (930, 600), (930.0, 644.0)), "a frame went by: at once");
    }

    #[test]
    fn a_commit_drawn_before_the_last_configure_is_stale() {
        let t = Instant::now();
        let mut s = Sizes::<u32>::default();
        s.sent(A, 5, (900, 600), (800, 600), t);
        let c = s.committed(A, (800, 600), upto(4), t);
        assert!(c.stale && !c.resized && c.answered.is_none());
        assert!(s.unsynced(A).is_some(), "still waiting");
        let c = s.committed(A, (900, 600), upto(5), t);
        assert!(!c.stale && c.resized);
        assert_eq!(s.unsynced(A), None, "answered, nothing queued: in sync");
        assert_eq!(s.committed(A, (900, 600), upto(9), t), Committed::default(), "nothing to say about a synced window");
    }

    #[test]
    fn the_size_it_has_needs_no_answer() {
        let t = Instant::now();
        let mut s = Sizes::<u32>::default();
        s.sent(A, 1, (800, 600), (800, 600), t);
        assert_eq!(s.unsynced(A), None);
        assert!(s.want(A, (810, 600), (810.0, 644.0)));
        s.sent(A, 2, (810, 600), (800, 600), t);
        // Back to the size it had: it waits for the answer like any other.
        assert!(!s.want(A, (800, 600), (800.0, 644.0)));
        s.committed(A, (810, 600), upto(2), t);
        assert_eq!(s.due(), vec![(A, (800.0, 644.0))]);
        s.sent(A, 3, (800, 600), (810, 600), t);
        assert!(s.unsynced(A).is_some());
    }

    #[test]
    fn asking_again_for_the_size_in_flight_drops_the_queued_one() {
        let t = Instant::now();
        let mut s = Sizes::<u32>::default();
        s.sent(A, 1, (900, 600), (800, 600), t);
        assert!(!s.want(A, (950, 600), (950.0, 644.0)));
        assert!(!s.want(A, (900, 600), (900.0, 644.0)), "the pointer came back");
        s.committed(A, (900, 600), upto(1), t);
        assert!(s.due().is_empty());
        assert_eq!(s.unsynced(A), None);
    }

    #[test]
    fn the_dragged_edge_anchors_the_opposite_side() {
        let t = Instant::now();
        let mut s = Sizes::<u32>::default();
        s.begin(A, Edge::TopLeft);
        assert!(s.dragged(A));
        s.sent(A, 1, (900, 700), (800, 600), t);
        assert_eq!(s.unsynced(A), Some(Anchor { right: true, bottom: true }));
        s.end(A);
        assert!(!s.dragged(A));
        assert_eq!(s.unsynced(A), Some(Anchor { right: true, bottom: true }), "the last size in flight keeps it");
        s.forget(A);
        assert_eq!(s.unsynced(A), None);
    }

    #[test]
    fn the_frame_shown_fits_the_content_at_the_anchored_side() {
        let wanted = Rect::new(100.0, 100.0, 900.0, 700.0);
        assert_eq!(shown(wanted, (800.0, 600.0), Anchor::default()), Rect::new(100.0, 100.0, 800.0, 600.0));
        let left = Anchor { right: true, bottom: false };
        assert_eq!(shown(wanted, (800.0, 600.0), left), Rect::new(200.0, 100.0, 800.0, 600.0), "the right edge stays at 1000");
        let corner = Anchor { right: true, bottom: true };
        assert_eq!(shown(wanted, (800.0, 600.0), corner), Rect::new(200.0, 200.0, 800.0, 600.0));
    }

    #[test]
    fn the_last_size_after_a_drag_keeps_the_anchor() {
        let t = Instant::now();
        let mut s = Sizes::<u32>::default();
        s.begin(A, Edge::Left);
        s.sent(A, 1, (900, 600), (800, 600), t);
        assert!(!s.want(A, (950, 600), (950.0, 644.0)));
        s.end(A);
        s.committed(A, (900, 600), upto(1), t);
        assert_eq!(s.due().len(), 1);
        s.sent(A, 2, (950, 600), (900, 600), t);
        assert_eq!(s.unsynced(A), Some(Anchor { right: true, bottom: false }));
    }

    #[test]
    fn a_due_size_that_could_not_go_leaves_the_window_in_sync() {
        let t = Instant::now();
        let mut s = Sizes::<u32>::default();
        s.sent(A, 1, (900, 600), (800, 600), t);
        s.want(A, (950, 600), (950.0, 644.0));
        s.committed(A, (900, 600), upto(1), t);
        s.due();
        s.settle(A);
        assert_eq!(s.unsynced(A), None);
    }

    #[test]
    fn drawn_frames_are_counted_once() {
        let mut s = Sizes::<u32>::default();
        s.drawn(true);
        s.drawn(false);
        let n = s.take_counts();
        assert_eq!((n.drawn, n.misfit), (2, 1));
        assert_eq!(s.take_counts(), Counts::default());
    }

    #[test]
    fn edges_name_their_anchors() {
        assert_eq!(Anchor::of(Edge::BottomRight), Anchor::default());
        assert_eq!(Anchor::of(Edge::Left), Anchor { right: true, bottom: false });
        assert_eq!(Anchor::of(Edge::TopRight), Anchor { right: false, bottom: true });
    }
}
