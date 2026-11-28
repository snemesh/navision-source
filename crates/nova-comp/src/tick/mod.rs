// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Work after every wake of the event loop, registered in one place: each
//! [`Ticker`] names its tick together with what wakes the loop for it
//! ([`Wake`]), so a tick cannot be added without saying when it is due.
//! The compositor's own list is [`table::TICKERS`].
//!
//! The core is generic over the state it ticks, so the order of the ticks
//! and the earliest deadline are tested without a compositor.

pub mod table;

use std::time::Instant;

/// What wakes the loop for a ticker's work.
pub enum Wake<S> {
    /// A deadline of its own, `None` while it has nothing timed to do. It
    /// may move through the frame clock as well.
    At(fn(&S, Instant) -> Option<Instant>),
    /// It moves only through the frame clock ([`crate::frame::clock::FrameClock::animate`]):
    /// while anything animates, the loop wakes at the next vblank
    /// ([`Paced::frame_due`]); at rest it has nothing timed to do.
    Frame,
    /// No time of its own: it takes in what a client, a device or a
    /// worker's ping brought, and runs on that wake.
    Event,
}

/// The frame clock's own wake (the next vblank while something animates)
/// and the time a pass ticks to.
pub trait Paced {
    fn frame_due(&self, now: Instant) -> Option<Instant>;

    /// The time the tickers of a pass at `now` advance to: when the frame
    /// they go into is shown, where the backend knows it
    /// ([`crate::frame::clock::FrameClock::tick_time`]).
    fn tick_time(&mut self, now: Instant) -> Instant {
        now
    }

    /// Whether the whole scene is marked changed now; `None` while nobody
    /// asks why ([`crate::frame::profile::Why`]): then no ticker is watched.
    fn scene_marked(&self) -> Option<bool> {
        None
    }

    /// The ticker `by` marked the scene changed in a pass.
    fn marked_by(&mut self, _by: &'static str) {}
}

/// One piece of after-dispatch work.
pub struct Ticker<S> {
    /// Unique in a table; the table's tests check its order and wakes by it,
    /// and the profile names the ticker that marked the scene changed.
    pub name: &'static str,
    pub tick: fn(&mut S, Instant),
    pub wake: Wake<S>,
}

/// Every ticker, in the table's order, with one time for the pass: the
/// time its frame is shown ([`Paced::tick_time`]), so that what moves is
/// drawn where it stands when it reaches the screen. Deadlines met up to
/// one frame early are met for that frame. The first ticker to mark the
/// whole scene changed in a pass is named ([`Paced::marked_by`]).
pub fn run<S: Paced>(tickers: &[Ticker<S>], state: &mut S, now: Instant) {
    let at = state.tick_time(now);
    let mut watch = state.scene_marked() == Some(false);
    for t in tickers {
        (t.tick)(state, at);
        if watch && state.scene_marked() == Some(true) {
            state.marked_by(t.name);
            watch = false;
        }
    }
}

/// The earliest moment the loop must wake: the frame clock's vblank while
/// something animates, else the soonest ticker deadline; `None` when
/// nothing is timed at all.
pub fn next_due<S: Paced>(tickers: &[Ticker<S>], state: &S, now: Instant) -> Option<Instant> {
    let own = tickers.iter().filter_map(|t| match t.wake {
        Wake::At(due) => due(state, now),
        Wake::Frame | Wake::Event => None,
    });
    own.chain(state.frame_due(now)).min()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    struct Fake {
        ran: Vec<&'static str>,
        seen: Vec<Instant>,
        animating: bool,
        vblank: Instant,
        shown: Option<Instant>,
        a: Option<Instant>,
        b: Option<Instant>,
        /// `None`: nobody asks who marked the scene.
        marked: Option<bool>,
        by: Vec<&'static str>,
    }

    impl Paced for Fake {
        fn frame_due(&self, _: Instant) -> Option<Instant> {
            self.animating.then_some(self.vblank)
        }

        fn tick_time(&mut self, now: Instant) -> Instant {
            self.shown.unwrap_or(now)
        }

        fn scene_marked(&self) -> Option<bool> {
            self.marked
        }

        fn marked_by(&mut self, by: &'static str) {
            self.by.push(by);
        }
    }

    fn fake(now: Instant) -> Fake {
        Fake { ran: Vec::new(), seen: Vec::new(), animating: false, vblank: now + Duration::from_millis(16), shown: None, a: None, b: None, marked: None, by: Vec::new() }
    }

    fn log(s: &mut Fake, name: &'static str, now: Instant) {
        s.ran.push(name);
        s.seen.push(now);
    }

    const TABLE: &[Ticker<Fake>] = &[
        Ticker { name: "a", tick: |s, now| log(s, "a", now), wake: Wake::At(|s, _| s.a) },
        Ticker { name: "moves", tick: |s, now| log(s, "moves", now), wake: Wake::Frame },
        Ticker { name: "b", tick: |s, now| log(s, "b", now), wake: Wake::At(|s, _| s.b) },
        Ticker { name: "event", tick: |s, now| log(s, "event", now), wake: Wake::Event },
    ];

    #[test]
    fn runs_every_ticker_in_order_with_one_now() {
        let now = Instant::now();
        let mut s = fake(now);
        run(TABLE, &mut s, now);
        assert_eq!(s.ran, ["a", "moves", "b", "event"]);
        assert!(s.seen.iter().all(|t| *t == now));
    }

    #[test]
    fn every_ticker_advances_to_the_time_its_frame_is_shown() {
        let now = Instant::now();
        let mut s = fake(now);
        s.shown = Some(now + Duration::from_millis(7));
        run(TABLE, &mut s, now);
        assert!(s.seen.iter().all(|t| *t == now + Duration::from_millis(7)), "{:?}", s.seen);
    }

    /// A ticker that marks the scene changed.
    fn marks(s: &mut Fake, name: &'static str, now: Instant) {
        log(s, name, now);
        s.marked = s.marked.map(|_| true);
    }

    #[test]
    fn the_first_ticker_to_mark_the_scene_is_named() {
        let table: &[Ticker<Fake>] = &[
            Ticker { name: "quiet", tick: |s, now| log(s, "quiet", now), wake: Wake::Frame },
            Ticker { name: "ring", tick: |s, now| marks(s, "ring", now), wake: Wake::Frame },
            Ticker { name: "clock", tick: |s, now| marks(s, "clock", now), wake: Wake::Frame },
        ];
        let now = Instant::now();
        let mut s = fake(now);
        run(table, &mut s, now);
        assert!(s.by.is_empty(), "not profiling: nothing is watched");
        s.marked = Some(false);
        run(table, &mut s, now);
        assert_eq!(s.by, ["ring"], "the clock marked a scene marked already");
        run(table, &mut s, now);
        assert_eq!(s.by, ["ring"], "marked before the pass: not a ticker's");
    }

    #[test]
    fn nothing_timed_sleeps() {
        let now = Instant::now();
        assert_eq!(next_due(TABLE, &fake(now), now), None);
    }

    #[test]
    fn earliest_deadline_wins() {
        let now = Instant::now();
        let mut s = fake(now);
        s.a = Some(now + Duration::from_secs(5));
        s.b = Some(now + Duration::from_secs(2));
        assert_eq!(next_due(TABLE, &s, now), s.b);
        s.b = None;
        assert_eq!(next_due(TABLE, &s, now), s.a);
    }

    #[test]
    fn animation_wakes_at_the_vblank_unless_a_deadline_is_sooner() {
        let now = Instant::now();
        let mut s = fake(now);
        s.a = Some(now + Duration::from_secs(1));
        s.animating = true;
        assert_eq!(next_due(TABLE, &s, now), Some(s.vblank));
        s.b = Some(now + Duration::from_millis(3));
        assert_eq!(next_due(TABLE, &s, now), s.b);
    }

    #[test]
    fn frame_and_event_tickers_add_no_deadline_of_their_own() {
        let now = Instant::now();
        let mut s = fake(now);
        s.animating = true;
        assert_eq!(next_due(&TABLE[1..2], &s, now), Some(s.vblank));
        s.animating = false;
        assert_eq!(next_due(&TABLE[1..2], &s, now), None);
        assert_eq!(next_due(&TABLE[3..], &s, now), None);
    }
}
