// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Scrolling that moves as macOS's does, for any scrolled view: NovaOS's
//! apps (`nova_app::Scroller` wraps it) and Remote Navision's client on the
//! Mac alike. A wheel's notch moves where the view is headed and the view
//! catches up in a few frames; quick notches add up and gain. Fingers on a
//! touchpad move it one to one, and when they lift it coasts on, slowing
//! down ([`crate::Decay`]); past an edge it gives like a rubber band and
//! springs back. With less motion a notch jumps, and fingers stop where
//! they lift.
//!
//! The view's owner keeps its own offset (others move it too: a key
//! bringing a row into sight, a new folder starting at the top) and its
//! layout clamps it. A [`Scroller`] moves it on in each frame and learns
//! the edges from the clamping, so it needs to know nothing of the content:
//!
//! ```ignore
//! // An event: the wheel or the fingers moved.
//! scroller.scroll(dy, source, time, stop);
//! // A frame:
//! offset = scroller.advance(now, motion, view_height, offset);
//! // …the layout clamps `offset` and draws at `offset + scroller.over()`…
//! scroller.laid(offset);
//! // More frames while `scroller.moving()`.
//! ```
//!
//! Where the numbers come from: the wheel's series and its gain follow
//! Firefox (`WheelTransaction`, a series ends after
//! `mousewheel.scroll_series_timeout` = 80 ms); the flick's speed is
//! measured over GTK 4's last 150 ms of motion (`gtkeventcontrollerscroll.c`)
//! and successive flicks add up as `gtk_scrolled_window_accumulate_velocity`
//! does; the decay, rubber band and bounce are UIScrollView's
//! ([`crate::Decay`]).

use crate::{approach, Bounce, Decay, RectF, RubberBand, Tracker};
use std::time::{Duration, Instant};

/// What moved the view: it decides how the view follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScrollSource {
    /// A wheel's notches (or its tilt): each moves where the view is
    /// headed, the view catches up.
    #[default]
    Wheel,
    /// Fingers on a touchpad: one to one; when they lift (`stop`) the view
    /// coasts on and springs back from past an edge.
    Finger,
    /// Something smooth that never says it stopped (a trackpoint, the
    /// agent's smooth scroll): one to one, nothing after.
    Continuous,
}

/// How long the view takes to catch up with a notch: the time constant of
/// closing in, so half a pixel is left of a 15 px notch after ~150 ms
/// (nine frames at 60 Hz), about as long as macOS's smooth wheel takes,
/// and the first frame already shows a third of it.
const WHEEL_TAU: f32 = 0.045;
/// Less than this left of the notches: the view is there (half a logical
/// pixel is under one physical pixel at every scale NovaOS runs at).
const WHEEL_REST: f32 = 0.5;
/// Notches closer than this in time are one series and gain (Firefox's
/// `mousewheel.scroll_series_timeout`); a slow turn moves a notch at a time.
const SERIES_GAP_MS: u32 = 80;
/// Each notch of a series moves this much more than a notch alone…
const WHEEL_GAIN: f32 = 0.2;
/// …up to this many times as much: a free-spinning wheel (the user's G502
/// has one) sends hundreds of notches a second, and without a ceiling the
/// gain of one long spin would throw the next notch across the whole list.
const WHEEL_MAX_GAIN: f32 = 5.0;
/// A flick coasts on until less than this is left of it.
const COAST_REST: f32 = 0.5;
/// GTK's flick accumulation: a flick at least this fraction as fast as the
/// one still coasting the same way adds to it…
const ACCUMULATE_FLOOR: f32 = 0.33;
/// …by its speed, scaled so a flick as fast as that one doubles it, up to
/// this many times that one's speed (`VELOCITY_ACCUMULATION_MAX`).
const ACCUMULATE_MAX: f32 = 6.0;
/// The first frame after the view sat still moves as far as a 60 Hz
/// frame would: the frame drawn now is seen a frame later, and a notch
/// should already show then.
const FIRST_FRAME: Duration = Duration::from_micros(16_667);
/// Below this the app's offset is where the scroller left it…
const SAME: f32 = 1e-3;
/// …or this part of it, for a far offset that went through another unit
/// and back (a zoomed picture's centre at its zoom) and lost f32's last bits.
const SAME_PART: f32 = 1e-6;

/// Whether `a` and `b` are the same offset, give or take f32's rounding.
fn same(a: f32, b: f32) -> bool {
    (a - b).abs() <= SAME.max(a.abs().max(b.abs()) * SAME_PART)
}

/// One scrolled part of an app along one axis. See the module.
#[derive(Debug, Clone, Default)]
pub struct Scroller {
    /// What is left to go of the wheel's notches.
    wheel: f32,
    /// The last notch: its time, direction and how many came in a row.
    series: Option<(u32, f32, u32)>,
    /// Fingers' or smooth motion since the last frame.
    pending: f32,
    /// `pending` came from fingers: it may pull past an edge.
    stretchy: bool,
    /// Fingers are on the touchpad.
    held: bool,
    /// The fingers' recent motion, for their speed as they lift.
    samples: Tracker,
    /// The flick the fingers caught as they landed and when: a new one the
    /// same way adds to it.
    caught: Option<(f32, u32)>,
    /// A flick coasting on, px/s.
    coast: Option<f32>,
    /// How far it is pulled past an edge (before the rubber band gives):
    /// positive past the end, negative past the start.
    stretch: f32,
    /// Springing back from past an edge.
    bounce: Option<Bounce>,
    /// The last frame, while something moves.
    last: Option<Instant>,
    /// The view's length, for the rubber band.
    dim: f32,
    /// Settings' motion switch, as of the last frame.
    motion: bool,
    /// Where the app's layout left the offset after the last frame.
    laid: Option<f32>,
    /// Where the last frame put it and how far it moved it.
    wanted: f32,
    moved: f32,
    /// It stops dead at an edge: what it scrolls cannot be drawn past it.
    stiff: bool,
}

impl Scroller {
    /// One that stops dead at an edge, without the rubber band: for what
    /// cannot be drawn past its edge (a zoomed picture moved about).
    pub fn stiff() -> Self {
        Self { stiff: true, ..Self::default() }
    }

    /// The wheel or the fingers moved `delta` px (positive: towards the
    /// end), `time` the event's in ms (the compositor's clock); `stop`:
    /// the fingers lifted.
    pub fn scroll(&mut self, delta: f32, source: ScrollSource, time: u32, stop: bool) {
        match source {
            ScrollSource::Wheel if delta != 0.0 => self.notch(delta, time),
            ScrollSource::Wheel => {}
            ScrollSource::Finger => {
                if delta != 0.0 {
                    self.finger(delta, time);
                }
                if stop {
                    self.lift(time);
                }
            }
            ScrollSource::Continuous => {
                self.coast = None;
                self.pending += delta;
            }
        }
    }

    fn notch(&mut self, delta: f32, time: u32) {
        let dir = delta.signum();
        let count = match self.series {
            Some((at, d, n)) if d == dir && time.wrapping_sub(at) <= SERIES_GAP_MS => n + 1,
            _ => 1,
        };
        self.series = Some((time, dir, count));
        // Turning back drops what was left of the other way, and a notch
        // stops a flick, as on a Mac.
        if self.wheel * dir < 0.0 {
            self.wheel = 0.0;
        }
        self.coast = None;
        let gain = (1.0 + WHEEL_GAIN * (count - 1) as f32).min(WHEEL_MAX_GAIN);
        self.wheel += delta * gain;
    }

    fn finger(&mut self, delta: f32, time: u32) {
        if !self.held {
            // Landing catches whatever moves.
            self.held = true;
            self.caught = self.coast.take().map(|v| (v, time));
            self.bounce = None;
            self.samples.clear();
        }
        self.pending += delta;
        self.stretchy = true;
        self.samples.push(delta, time);
    }

    fn lift(&mut self, time: u32) {
        if !self.held {
            return;
        }
        self.held = false;
        let mut v = self.samples.velocity(time);
        self.samples.clear();
        if let Some((last, at)) = self.caught.take() {
            // What the old flick would be going by now.
            let last = Decay::NORMAL.velocity(last, time.wrapping_sub(at) as f32 / 1000.0);
            if v * last > 0.0 && v.abs() >= last.abs() * ACCUMULATE_FLOOR {
                let k = (v - last * ACCUMULATE_FLOOR) / (last * (1.0 - ACCUMULATE_FLOOR));
                v += last * k.min(ACCUMULATE_MAX);
            }
        }
        if !self.motion {
            return;
        }
        if self.stretch != 0.0 {
            self.bounce = Some(Bounce::new(self.stretch, v));
        } else if Decay::NORMAL.distance(v).abs() >= COAST_REST {
            self.coast = Some(v);
        }
    }

    /// This frame's offset: `at` (the owner's, as it may have moved it)
    /// moved on to where the scroller is now, at `now`, `motion` as
    /// Settings has it, the view `dim` px long. The layout clamps it and
    /// hands it to [`Self::laid`].
    pub fn advance(&mut self, now: Instant, motion: bool, dim: f32, at: f32) -> f32 {
        self.motion = motion;
        self.dim = dim;
        if self.laid.is_some_and(|laid| !same(at, laid)) {
            // The app moved it elsewhere: that is where it is now.
            self.halt();
        }
        let dt = crate::clock::between(self.last.unwrap_or(now - FIRST_FRAME), now);
        let mut d = 0.0;
        let p = std::mem::take(&mut self.pending);
        if self.stretch != 0.0 && self.stretchy {
            // Fingers past an edge pull at the band first.
            let s = self.stretch + p;
            if s * self.stretch > 0.0 {
                self.stretch = s;
            } else {
                self.stretch = 0.0;
                d += s;
            }
        } else {
            d += p;
        }
        if !motion || self.wheel.abs() < WHEEL_REST {
            d += std::mem::take(&mut self.wheel);
        } else {
            let step = approach(self.wheel, dt, WHEEL_TAU);
            self.wheel -= step;
            d += step;
        }
        if let Some(v) = self.coast.take() {
            d += Decay::NORMAL.offset(v, dt);
            let v = Decay::NORMAL.velocity(v, dt);
            let left = Decay::NORMAL.distance(v);
            if !motion || left.abs() < COAST_REST {
                d += if motion { left } else { 0.0 };
            } else {
                self.coast = Some(v);
            }
        }
        if let Some(b) = &mut self.bounce {
            if motion && b.step(dt) {
                self.stretch = b.at();
            } else {
                self.bounce = None;
                self.stretch = 0.0;
            }
        }
        if !motion {
            self.stretch = 0.0;
        }
        self.moved = d;
        self.wanted = at + d;
        self.last = self.moving().then_some(now);
        self.wanted
    }

    /// The app's layout clamped this frame's offset to `at`: where it
    /// stopped short of what [`Self::advance`] asked, the view met an edge.
    pub fn laid(&mut self, at: f32) {
        let short = self.wanted - at;
        if !same(self.wanted, at) {
            if self.moved != 0.0 && short * self.moved > 0.0 && short.abs() <= self.moved.abs() + SAME {
                self.edge(short);
            } else {
                self.halt();
            }
        }
        self.stretchy = false;
        self.laid = Some(at);
    }

    /// The view met an edge `short` px before where it was headed.
    fn edge(&mut self, short: f32) {
        self.wheel = 0.0;
        self.series = None;
        if !self.motion || self.stiff {
            self.coast = None;
            return;
        }
        let pulled = self.stretch + if self.stretchy { short } else { 0.0 };
        let v = self.coast.take();
        if self.held {
            self.stretch = pulled;
        } else if v.is_some() || pulled != 0.0 {
            // A flick runs on past the edge and is brought back.
            self.stretch = pulled;
            self.bounce = Some(Bounce::new(pulled, v.unwrap_or(0.0)));
        }
    }

    /// Stop where it is: the app put the offset elsewhere.
    pub fn halt(&mut self) {
        self.wheel = 0.0;
        self.series = None;
        self.coast = None;
        self.caught = None;
        self.bounce = None;
        self.stretch = 0.0;
    }

    /// How far past an edge the view is drawn, px: the app draws its
    /// content at its offset plus this (negative: pulled down past the start).
    pub fn over(&self) -> f32 {
        if self.motion {
            RubberBand::LIST.band(self.stretch, self.dim)
        } else {
            0.0
        }
    }

    /// Something moves on by itself: the next frame should come too. The
    /// fingers resting on the touchpad move nothing.
    pub fn moving(&self) -> bool {
        self.wheel != 0.0 || self.pending != 0.0 || self.coast.is_some() || self.bounce.is_some()
    }

    /// The view is pulled or springing past an edge.
    pub fn stretched(&self) -> bool {
        self.stretch != 0.0
    }
}

/// What of `rect` lies inside `view`, a scrolled part's clip: where a row
/// cut by the view's edge still takes clicks. None when nothing does.
pub fn within(rect: RectF, view: RectF) -> Option<RectF> {
    let (x0, y0) = (rect.x.max(view.x), rect.y.max(view.y));
    let (x1, y1) = ((rect.x + rect.w).min(view.x + view.w), (rect.y + rect.h).min(view.y + view.h));
    if (x0, y0, x1, y1) == (rect.x, rect.y, rect.x + rect.w, rect.y + rect.h) {
        // All of it: as it is, not summed again.
        return Some(rect);
    }
    (x1 > x0 && y1 > y0).then(|| RectF::new(x0, y0, x1 - x0, y1 - y0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Decay, RectF, RubberBand};
    use std::time::{Duration, Instant};

    #[test]
    fn a_row_cut_by_the_view_takes_clicks_only_inside_it() {
        let view = RectF::new(0.0, 100.0, 300.0, 400.0);
        assert_eq!(within(RectF::new(10.0, 90.0, 280.0, 36.0), view), Some(RectF::new(10.0, 100.0, 280.0, 26.0)));
        assert_eq!(within(RectF::new(10.0, 50.0, 280.0, 36.0), view), None);
        assert_eq!(within(RectF::new(10.0, 200.0, 280.0, 36.0), view), Some(RectF::new(10.0, 200.0, 280.0, 36.0)));
    }

    #[test]
    fn within_keeps_a_whole_row_as_it_is_and_drops_one_touching_the_edge() {
        let view = RectF::new(0.0, 100.0, 300.0, 400.0);
        // All of it inside: the very same numbers, not summed again.
        let row = RectF::new(0.1, 100.3, 299.7, 0.7);
        assert_eq!(within(row, view).map(|r| (r.x.to_bits(), r.y.to_bits(), r.w.to_bits(), r.h.to_bits())),
            Some((row.x.to_bits(), row.y.to_bits(), row.w.to_bits(), row.h.to_bits())));
        // Only touching the view's bottom: nothing of it takes clicks.
        assert_eq!(within(RectF::new(10.0, 500.0, 280.0, 36.0), view), None);
        // Wider and taller than the view: the view.
        assert_eq!(within(RectF::new(-50.0, 0.0, 400.0, 1000.0), view), Some(view));
    }

    /// A frame every 1/60 s.
    const FRAME: Duration = Duration::from_micros(16_667);
    const DIM: f32 = 600.0;

    /// A list that scrolls between 0 and `max`, as an app keeps it.
    struct List {
        s: Scroller,
        at: f32,
        max: f32,
        now: Instant,
        /// The compositor's clock, ms.
        ms: u32,
        motion: bool,
        frames: u32,
    }

    impl List {
        fn new(at: f32, max: f32) -> Self {
            Self { s: Scroller::default(), at, max, now: Instant::now(), ms: 1000, motion: true, frames: 0 }
        }

        fn frame(&mut self) {
            self.now += FRAME;
            self.ms += 17;
            self.frames += 1;
            self.at = self.s.advance(self.now, self.motion, DIM, self.at).clamp(0.0, self.max);
            self.s.laid(self.at);
        }

        /// Frames until nothing moves; how many.
        fn settle(&mut self) -> u32 {
            let from = self.frames;
            while self.s.moving() {
                self.frame();
                assert!(self.frames - from < 2000, "it comes to rest");
            }
            self.frames - from
        }

        fn wheel(&mut self, dy: f32) {
            self.s.scroll(dy, ScrollSource::Wheel, self.ms, false);
        }

        /// Fingers moving `dy` per frame for `n` frames, then lifting.
        fn swipe(&mut self, dy: f32, n: u32) {
            for _ in 0..n {
                self.s.scroll(dy, ScrollSource::Finger, self.ms, false);
                self.frame();
            }
            self.s.scroll(0.0, ScrollSource::Finger, self.ms, true);
        }
    }

    #[test]
    fn a_notch_glides_to_where_it_aimed_over_a_few_frames_then_nothing_ticks() {
        let mut l = List::new(0.0, 10_000.0);
        l.wheel(15.0);
        assert!(l.s.moving());
        l.frame();
        assert!(l.at > 3.0 && l.at < 15.0, "the first frame already moves: {}", l.at);
        let n = l.settle();
        assert!((l.at - 15.0).abs() < 1e-3, "one notch: {}", l.at);
        assert!((5..=12).contains(&(n + 1)), "a notch takes {} frames", n + 1);
        let at = l.at;
        l.frame();
        assert_eq!(l.at, at);
        assert!(!l.s.moving(), "at rest nothing asks for frames");
    }

    #[test]
    fn quick_notches_add_up_and_gain_slow_ones_move_a_notch_each() {
        let mut quick = List::new(0.0, 100_000.0);
        for _ in 0..10 {
            quick.wheel(15.0);
            quick.frame();
            quick.frame();
        }
        quick.settle();
        assert!(quick.at > 10.0 * 15.0 * 1.5, "a quick turn goes farther: {}", quick.at);
        let mut slow = List::new(0.0, 100_000.0);
        for _ in 0..4 {
            slow.wheel(15.0);
            slow.settle();
            slow.ms += 200;
        }
        assert!((slow.at - 60.0).abs() < 1e-3, "{}", slow.at);
        // The gain has a ceiling.
        let mut spin = List::new(0.0, 1e9);
        for _ in 0..500 {
            spin.wheel(15.0);
            spin.ms += 1;
        }
        spin.settle();
        assert!(spin.at <= 500.0 * 15.0 * WHEEL_MAX_GAIN, "{}", spin.at);
    }

    #[test]
    fn turning_the_wheel_back_drops_what_was_left_the_other_way() {
        let mut l = List::new(500.0, 10_000.0);
        for _ in 0..5 {
            l.wheel(15.0);
        }
        l.frame();
        let there = l.at;
        l.wheel(-15.0);
        l.settle();
        assert!(l.at < there, "it turned at once: {} from {there}", l.at);
    }

    #[test]
    fn the_wheel_stops_at_the_edge_without_a_bounce() {
        let mut l = List::new(990.0, 1000.0);
        for _ in 0..4 {
            l.wheel(15.0);
        }
        l.settle();
        assert_eq!((l.at, l.s.over()), (1000.0, 0.0));
        assert!(!l.s.moving());
    }

    #[test]
    fn with_less_motion_a_notch_jumps_and_fingers_stop_where_they_lift() {
        let mut l = List::new(0.0, 10_000.0);
        l.motion = false;
        l.frame();
        l.wheel(15.0);
        l.frame();
        assert_eq!(l.at, 15.0);
        assert!(!l.s.moving(), "in one frame");
        l.swipe(40.0, 5);
        assert_eq!(l.at, 215.0, "one to one");
        assert!(!l.s.moving(), "no coasting");
        l.at = 0.0;
        l.s.laid(0.0);
        l.swipe(-40.0, 3);
        assert_eq!((l.at, l.s.over()), (0.0, 0.0), "no rubber band");
    }

    #[test]
    fn fingers_move_it_one_to_one_and_a_flick_coasts_on_slowing_down() {
        let mut l = List::new(0.0, 100_000.0);
        // 20 px a frame: ~1200 px/s.
        l.swipe(20.0, 10);
        assert_eq!(l.at, 200.0, "one to one while held");
        assert!(l.s.moving(), "it coasts on");
        let mut last = 0.0;
        let mut steps = Vec::new();
        while l.s.moving() {
            l.frame();
            steps.push(l.at - last);
            last = l.at;
        }
        // The last step lands what was left of it.
        let coasting = &steps[1..steps.len() - 1];
        assert!(coasting.windows(2).all(|w| w[1] <= w[0] + 1e-3), "slowing down: {steps:?}");
        let coasted = l.at - 200.0;
        // The fingers' last 150 ms: seven moves of 20 px over the 136 ms
        // since the oldest one in it (the stop came a frame after the last).
        let v = 140.0 / 0.136;
        assert!((coasted - Decay::NORMAL.distance(v)).abs() < 2.0, "coasted {coasted} for {v} px/s");
    }

    #[test]
    fn fingers_that_rest_before_lifting_do_not_flick() {
        let mut l = List::new(0.0, 10_000.0);
        for _ in 0..10 {
            l.s.scroll(20.0, ScrollSource::Finger, l.ms, false);
            l.frame();
        }
        for _ in 0..12 {
            l.frame();
        }
        assert!(!l.s.moving(), "resting fingers ask for no frames");
        l.s.scroll(0.0, ScrollSource::Finger, l.ms, true);
        assert!(!l.s.moving());
        assert_eq!(l.at, 200.0);
    }

    #[test]
    fn pulled_past_the_edge_it_gives_less_and_less_then_springs_back() {
        let mut l = List::new(0.0, 1000.0);
        for _ in 0..10 {
            l.s.scroll(-30.0, ScrollSource::Finger, l.ms, false);
            l.frame();
        }
        let over = l.s.over();
        assert!(over < 0.0 && over > -300.0, "the band gives less than the pull: {over}");
        assert_eq!(l.at, 0.0, "the offset stays at the edge");
        assert!((RubberBand::LIST.stretch(over, DIM) + 300.0).abs() < 1.0, "the pull is all there");
        // Going back retraces the band before the content moves.
        l.s.scroll(100.0, ScrollSource::Finger, l.ms, false);
        l.frame();
        assert_eq!(l.at, 0.0);
        assert!(l.s.over() > over && l.s.over() < 0.0);
        l.s.scroll(0.0, ScrollSource::Finger, l.ms, true);
        let n = l.settle();
        assert_eq!((l.at, l.s.over()), (0.0, 0.0));
        assert!(!l.s.stretched());
        assert!(n > 10 && n < 90, "springs back in {n} frames");
    }

    #[test]
    fn a_flick_into_the_end_runs_past_it_and_comes_back() {
        let mut l = List::new(800.0, 1000.0);
        l.swipe(30.0, 4);
        let mut deepest = 0.0f32;
        while l.s.moving() {
            l.frame();
            deepest = deepest.max(l.s.over());
        }
        assert_eq!(l.at, 1000.0);
        assert!(deepest > 5.0 && deepest < DIM, "{deepest}");
        assert_eq!(l.s.over(), 0.0);
    }

    #[test]
    fn a_second_flick_the_same_way_adds_to_the_first() {
        let mut one = List::new(0.0, 1e9);
        one.swipe(20.0, 6);
        one.frame();
        let mut two = List::new(0.0, 1e9);
        two.swipe(20.0, 6);
        two.frame();
        two.swipe(20.0, 6);
        let after_second = two.at;
        two.settle();
        one.settle();
        let single = one.at - 120.0;
        assert!(two.at - after_second > single * 1.5, "{} vs {single}", two.at - after_second);
    }

    #[test]
    fn the_app_moving_it_elsewhere_stops_the_glide() {
        let mut l = List::new(0.0, 10_000.0);
        for _ in 0..5 {
            l.wheel(15.0);
        }
        l.frame();
        // A new folder: back to the top.
        l.at = 0.0;
        l.frame();
        assert_eq!(l.at, 0.0);
        assert!(!l.s.moving());
        // The layout bringing a row into sight does the same.
        l.wheel(15.0);
        l.frame();
        l.at = 400.0;
        l.s.laid(400.0);
        assert!(!l.s.moving());
    }

    #[test]
    fn halting_drops_the_glide_the_flick_and_the_pull() {
        let mut l = List::new(0.0, 1000.0);
        for _ in 0..5 {
            l.wheel(15.0);
        }
        l.frame();
        l.s.halt();
        assert!(!l.s.moving(), "the wheel's glide");
        let at = l.at;
        l.frame();
        assert_eq!(l.at, at);
        for _ in 0..5 {
            l.s.scroll(-30.0, ScrollSource::Finger, l.ms, false);
            l.frame();
        }
        assert!(l.s.stretched());
        l.s.halt();
        assert!(!l.s.stretched() && l.s.over() == 0.0, "the pull past the edge");
    }

    #[test]
    fn a_stiff_one_stops_dead_at_the_edge() {
        let mut l = List::new(900.0, 1000.0);
        l.s = Scroller::stiff();
        l.swipe(40.0, 5);
        assert_eq!((l.at, l.s.over()), (1000.0, 0.0));
        assert!(l.settle() <= 1, "the flick ends at the edge: no pull, no bounce");
        assert_eq!((l.at, l.s.over()), (1000.0, 0.0));
    }

    #[test]
    fn a_far_offset_through_another_unit_is_still_the_same() {
        // A zoomed picture's centre: px at its zoom and back.
        let k = 8.0f32;
        let mut l = List::new(3700.3 * k, 1e9);
        for _ in 0..3 {
            l.wheel(15.0);
        }
        l.frame();
        l.at = l.at / k * k;
        l.frame();
        assert!(l.s.moving(), "not taken for the app's own move");
    }

    #[test]
    fn nothing_scrolled_nothing_moves() {
        let mut l = List::new(123.0, 1000.0);
        for _ in 0..3 {
            l.frame();
        }
        assert_eq!(l.at, 123.0);
        assert!(!l.s.moving());
        l.s.scroll(0.0, ScrollSource::Finger, l.ms, true);
        l.s.scroll(0.0, ScrollSource::Wheel, l.ms, false);
        assert!(!l.s.moving(), "a stop without a swipe, an empty notch");
    }

    #[test]
    fn smooth_motion_without_a_stop_is_one_to_one_and_does_not_pull() {
        let mut l = List::new(0.0, 500.0);
        l.s.scroll(120.0, ScrollSource::Continuous, l.ms, false);
        l.frame();
        assert_eq!(l.at, 120.0);
        l.s.scroll(-400.0, ScrollSource::Continuous, l.ms, false);
        l.frame();
        assert_eq!((l.at, l.s.over()), (0.0, 0.0));
        assert!(!l.s.moving());
    }
}
