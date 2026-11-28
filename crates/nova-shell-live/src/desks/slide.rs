// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Fingers on a touchpad carrying the desktops: which swipes are the
//! desktops' ([`Recognizer`]), how far and how fast the fingers went
//! ([`Tracker`]), where the strip stands under them ([`follow`]), the give
//! past the ends ([`rubber`]) and the desktop to settle on as they lift
//! ([`settle_on`]). Pure: the compositor feeds it libinput's swipes
//! (`nova-comp/src/windows/desk_slide/`), Remote Navision's client the Mac's.
//!
//! The physics is `nova-anim`'s, the one every gesture uses — the speed
//! ([`nova_anim::Tracker`]), the coasting ([`Decay::TOUCHPAD`], Apple's
//! projection) and niri's band ([`RubberBand::DESK`]); what is the
//! desktops' own is the choice of the end point, after GNOME Shell's
//! `SwipeTracker._getEndProgress` (js/ui/swipeTracker.js). A swipe is held
//! back until the fingers have travelled [`LOCK_DISTANCE`], then locked to
//! the axis they went along most, as GNOME Shell's `TouchpadSwipeGesture`
//! does. Up and down are left for the overview of windows (not yet made).
//! Positions are in desktops (1 = a screen's width).

use super::strip::Strip;
use nova_anim::{Decay, RubberBand};
use std::time::Duration;

/// Touchpad units for a desktop's width: GNOME's `TOUCHPAD_BASE_WIDTH`.
/// libinput's swipe deltas are pointer-like units, so a desktop goes by
/// in about the same hand travel as the pointer takes across a screen.
pub const UNITS_PER_DESK: f64 = 400.0;
/// Slower than this when let go, the nearer desktop wins; faster, the
/// fingers' direction does. GNOME's `VELOCITY_THRESHOLD_TOUCHPAD` (0.6
/// units per ms) in desktops per second.
const FLICK: f64 = 0.6 * 1000.0 / UNITS_PER_DESK;
/// Travel before the axis is decided, in touchpad units: GNOME's
/// `DRAG_THRESHOLD_DISTANCE`. Less, and a diagonal start picks the wrong
/// axis; more, and the desktop visibly lags the fingers at the start.
pub const LOCK_DISTANCE: f64 = 16.0;

/// The fingers' travel and their recent speed.
#[derive(Debug, Default, Clone)]
pub struct Tracker {
    speed: nova_anim::Tracker,
    pos: f64,
    /// The last report's time: the speed is measured as of it.
    last: u32,
}

impl Tracker {
    /// The fingers moved by `delta` desktops; `at` is the event's time
    /// (the event clock of whoever feeds it).
    pub fn push(&mut self, delta: f64, at: Duration) {
        let ms = at.as_millis() as u32;
        self.speed.push(delta as f32, ms);
        self.pos += delta;
        self.last = ms;
    }

    /// How far the fingers took the desktops.
    pub fn pos(&self) -> f64 {
        self.pos
    }

    /// Desktops per second over the last moments as of the last report.
    pub fn velocity(&self) -> f64 {
        f64::from(self.speed.velocity(self.last))
    }
}

/// The fingers moved on by `dx` touchpad units at `at`: where the strip
/// stands under them, having stood at `base` when they touched on desktop
/// `start` of `count`. Fingers going left bring the desktop on the right;
/// past the neighbours the strip gives only a little ([`rubber`]).
pub fn follow(tracker: &mut Tracker, dx: f64, at: Duration, base: f64, start: usize, count: usize) -> f64 {
    tracker.push(-dx / UNITS_PER_DESK, at);
    let last = count.saturating_sub(1) as f64;
    let (lo, hi) = ((start as f64 - 1.0).max(0.0), (start as f64 + 1.0).min(last));
    rubber(base + tracker.pos(), lo, hi)
}

/// Where something at `pos` going at `velocity` (per second) coasts to.
fn projected(pos: f64, velocity: f64) -> f64 {
    f64::from(Decay::TOUCHPAD.projected(pos as f32, velocity as f32))
}

/// The desktop to settle on when fingers let go at `pos` at `velocity`,
/// having started on `start` of `count`: the neighbours at most, as on
/// macOS and in GNOME. A slow release goes to the nearer; a flick away
/// from `start` goes the fingers' way, at least one desktop.
pub fn settle_on(pos: f64, velocity: f64, start: usize, count: usize) -> usize {
    let last = count.saturating_sub(1) as f64;
    let lo = (start as f64 - 1.0).max(0.0);
    let hi = (start as f64 + 1.0).min(last);
    let to = if velocity.abs() < FLICK {
        pos.round()
    } else {
        let mut to = projected(pos, velocity).round();
        // Flicked away from where they started, the fingers turn the page
        // even if a short flick would coast back to it; flicked back, they go home.
        let away = pos == start as f64 || (pos - start as f64).signum() == velocity.signum();
        if to == start as f64 && away {
            to += velocity.signum();
        }
        to
    };
    to.clamp(lo, hi) as usize
}

/// `x` kept within `min..=max` (in desktops) with niri's give past them.
pub fn rubber(x: f64, min: f64, max: f64) -> f64 {
    f64::from(RubberBand::DESK.clamp(x as f32, min as f32, max as f32, 1.0))
}

/// The fingers lifted off `strip`, which they held since they touched on
/// desktop `start` of `count`; `tracker` is their travel and speed. The
/// desktop it settles on: `start` if the swipe was given up (`cancelled`),
/// else [`settle_on`] from where the strip stands at the fingers' speed.
/// The strip heads there from where it is on [`nova_anim::Spring::DESK`]
/// and, with `motion`, goes on at the fingers' speed; with less motion it
/// is there at once and dissolves from the blend the fingers held. What
/// the compositor did in `Slides::swipe_end`
/// (`nova-comp/src/windows/desk_slide/slides.rs`), so Remote Navision's
/// client lets go of the strip as it does.
pub fn release(strip: &mut Strip, tracker: &Tracker, start: usize, count: usize, cancelled: bool, motion: bool) -> usize {
    let velocity = tracker.velocity();
    let to = if cancelled { start } else { settle_on(strip.pos(), velocity, start, count) };
    strip.aim(to, motion, nova_anim::Spring::DESK);
    if motion {
        strip.kick(velocity);
    }
    to
}

/// What a swipe event means for the desktops.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Swipe {
    /// Nothing for now (held back, or not the desktops').
    None,
    /// The desktops follow the fingers from here: their travel so far.
    Start { dx: f64 },
    /// The fingers moved on sideways.
    Move { dx: f64 },
    /// The fingers lifted; `cancelled` when the swipe was given up.
    End { cancelled: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum State {
    #[default]
    Idle,
    Pending { x: f64, y: f64 },
    Desks,
    /// Not the desktops' (other fingers, or up and down) until the next begin.
    Ignored,
}

/// Which touchpad swipes are the desktops': three or four fingers that go
/// sideways. The caller feeds the begin, updates and end of a swipe.
#[derive(Debug, Default)]
pub struct Recognizer {
    state: State,
}

impl Recognizer {
    pub fn begin(&mut self, fingers: u32) -> Swipe {
        self.state = if (3..=4).contains(&fingers) { State::Pending { x: 0.0, y: 0.0 } } else { State::Ignored };
        Swipe::None
    }

    pub fn update(&mut self, dx: f64, dy: f64) -> Swipe {
        match &mut self.state {
            State::Pending { x, y } => {
                *x += dx;
                *y += dy;
                if x.hypot(*y) < LOCK_DISTANCE {
                    return Swipe::None;
                }
                if x.abs() > y.abs() {
                    let dx = *x;
                    self.state = State::Desks;
                    Swipe::Start { dx }
                } else {
                    self.state = State::Ignored;
                    Swipe::None
                }
            }
            State::Desks => Swipe::Move { dx },
            State::Idle | State::Ignored => Swipe::None,
        }
    }

    pub fn end(&mut self, cancelled: bool) -> Swipe {
        let was = std::mem::take(&mut self.state);
        if was == State::Desks {
            Swipe::End { cancelled }
        } else {
            Swipe::None
        }
    }

    #[cfg(test)]
    fn sliding(&self) -> bool {
        self.state == State::Desks
    }
}

/// The same touchpad swipes as the compositor's own test
/// (`nova-comp/src/windows/desk_slide/mod.rs`, `tests`), stepped through
/// the shared types the way the compositor's strip steps them: the same
/// places, speeds and desktops, numbers taken from the compositor before
/// the move. A client that drives these types so leads the strip 1:1.
#[cfg(test)]
mod tests {
    use super::*;

    /// What a swipe did: where the strip stood after each update (`None`
    /// while it did not follow), the fingers' speed as they lifted, and
    /// the desktop it settles on (`None`: the swipe was not the desktops').
    struct Run {
        at: Vec<Option<f64>>,
        velocity: f64,
        to: Option<usize>,
    }

    /// `(dx, dy, ms)` updates on a monitor showing `start` of 4, as the
    /// compositor's `Slides` feeds them: the strip at the fingers' travel
    /// from where it stood, with the band past the neighbours.
    fn swipe(start: usize, fingers: u32, events: &[(f64, f64, u64)], cancelled: bool) -> Run {
        let count = 4;
        let (lo, hi) = ((start as f64 - 1.0).max(0.0), (start as f64 + 1.0).min(count as f64 - 1.0));
        let mut r = Recognizer::default();
        assert_eq!(r.begin(fingers), Swipe::None, "a begin says nothing yet");
        let mut held: Option<(Tracker, f64)> = None;
        let mut at = Vec::new();
        for &(dx, dy, t) in events {
            let dx = match r.update(dx, dy) {
                Swipe::Start { dx } => {
                    held = Some((Tracker::default(), start as f64));
                    Some(dx)
                }
                Swipe::Move { dx } => Some(dx),
                Swipe::None => None,
                Swipe::End { .. } => panic!("an update never ends a swipe"),
            };
            let pos = match (dx, held.as_mut()) {
                (Some(dx), Some((tracker, pos))) => {
                    tracker.push(-dx / UNITS_PER_DESK, Duration::from_millis(t));
                    *pos = rubber(start as f64 + tracker.pos(), lo, hi);
                    Some(*pos)
                }
                _ => None,
            };
            at.push(pos);
        }
        let end = r.end(cancelled);
        let Some((tracker, pos)) = held else {
            assert_eq!(end, Swipe::None, "no swipe of the desktops, no end of one");
            return Run { at, velocity: 0.0, to: None };
        };
        assert_eq!(end, Swipe::End { cancelled });
        let velocity = tracker.velocity();
        let to = if cancelled { start } else { settle_on(pos, velocity, start, count) };
        Run { at, velocity, to: Some(to) }
    }

    fn by(n: std::ops::Range<u64>, dx: f64) -> impl Iterator<Item = (f64, f64, u64)> {
        n.map(move |i| (dx, 0.0, i * 8))
    }

    /// The strip follows from update `first` on, stands at `want[i]` after
    /// update `i`, the fingers lift at `velocity` and it settles on `to`.
    fn check(r: &Run, first: usize, want: &[(usize, f64)], velocity: f64, to: usize) {
        let follows: Vec<bool> = r.at.iter().map(Option::is_some).collect();
        let wanted: Vec<bool> = (0..r.at.len()).map(|i| i >= first).collect();
        assert_eq!(follows, wanted, "the moments the strip follows the fingers");
        for &(i, w) in want {
            let got = r.at[i].unwrap();
            assert!((got - w).abs() < 1e-5, "after update {i}: {got}, the compositor's {w}");
        }
        assert!((r.velocity - velocity).abs() < 1e-3, "speed at the lift: {}, the compositor's {velocity}", r.velocity);
        assert_eq!(r.to, Some(to), "the desktop it settles on");
    }

    #[test]
    fn desks_slide_keeps_the_compositor_s_measures() {
        assert_eq!(UNITS_PER_DESK, 400.0, "GNOME's TOUCHPAD_BASE_WIDTH");
        assert_eq!(LOCK_DISTANCE, 16.0, "GNOME's DRAG_THRESHOLD_DISTANCE");
    }

    #[test]
    fn desks_slide_slow_releases_as_on_the_compositor() {
        let past: Vec<_> = [(-10.0, 0.0, 0), (-10.0, 0.0, 8)].into_iter().chain(by(2..30, -8.0)).chain(by(30..60, 0.0)).collect();
        check(&swipe(1, 3, &past, false), 1, &[(1, 1.05), (15, 1.33), (29, 1.61), (59, 1.61)], 0.0, 2);
        let short: Vec<_> = by(0..20, -8.0).chain(by(20..50, 0.0)).collect();
        check(&swipe(1, 3, &short, false), 1, &[(1, 1.04), (19, 1.4), (49, 1.4)], 0.0, 1);
    }

    #[test]
    fn desks_slide_flicks_as_on_the_compositor() {
        check(&swipe(1, 4, &by(0..8, 12.0).collect::<Vec<_>>(), false), 1, &[(1, 0.94), (7, 0.76)], -3.75, 0);
        let late: Vec<_> = by(0..25, -12.0).chain(by(25..30, 15.0)).collect();
        check(&swipe(1, 3, &late, false), 1, &[(24, 1.75), (29, 1.5625)], 1.406_25, 2);
        let back: Vec<_> = by(0..25, -12.0).chain(by(25..37, 15.0)).collect();
        check(&swipe(1, 3, &back, false), 1, &[(36, 1.3)], -1.875, 1);
    }

    #[test]
    fn desks_slide_glides_either_side_of_a_flick_as_on_the_compositor() {
        check(&swipe(1, 3, &by(0..30, -4.0).collect::<Vec<_>>(), false), 3, &[(29, 1.3)], 1.25, 1);
        check(&swipe(1, 3, &by(0..30, -5.0).collect::<Vec<_>>(), false), 3, &[(29, 1.375)], 1.5625, 2);
    }

    #[test]
    fn desks_slide_cancelled_goes_home_as_on_the_compositor() {
        let r = swipe(1, 3, &by(0..40, -12.0).collect::<Vec<_>>(), true);
        check(&r, 1, &[(19, 1.6), (39, 2.037_5)], 3.75, 1);
    }

    #[test]
    fn desks_slide_band_past_the_first_desktop_as_on_the_compositor() {
        let r = swipe(0, 3, &by(0..100, 20.0).collect::<Vec<_>>(), false);
        check(&r, 0, &[(0, -0.017_647_061), (10, -0.049_253_732), (50, -0.057_303_37), (99, -0.058_593_75)], -6.25, 0);
    }

    #[test]
    fn desks_slide_leaves_up_down_and_two_fingers_alone_as_on_the_compositor() {
        for (fingers, events) in [(3, [(3.0, -20.0, 0), (-60.0, 0.0, 8)]), (2, [(40.0, 0.0, 0), (40.0, 0.0, 8)])] {
            let r = swipe(1, fingers, &events, false);
            assert_eq!(r.at, [None, None], "{fingers} fingers: the strip does not follow");
            assert_eq!(r.to, None);
        }
    }

    #[test]
    fn desks_slide_new_begin_starts_afresh() {
        let mut r = Recognizer::default();
        r.begin(3);
        assert_eq!(r.update(30.0, 0.0), Swipe::Start { dx: 30.0 });
        r.begin(3);
        assert_eq!(r.update(10.0, 0.0), Swipe::None, "a begin without an end before it starts over");
        assert_eq!(r.end(false), Swipe::None, "held back: no end of a swipe that never started");
        assert_eq!(r.update(50.0, 0.0), Swipe::None, "nothing after the end");
    }
}

/// The compositor's own tests of the tracker and the recognizer, moved
/// here with them from `nova-comp/src/windows/desk_slide/{track,recognize}.rs`.
#[cfg(test)]
mod moved {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn travel_and_speed_of_the_fingers() {
        let mut t = Tracker::default();
        assert_eq!(t.velocity(), 0.0);
        for i in 1..=20 {
            t.push(0.02, ms(i * 10));
        }
        assert!((t.pos() - 0.4).abs() < 1e-9);
        assert!((t.velocity() - 2.0).abs() < 0.01, "{}", t.velocity());
        for i in 21..60 {
            t.push(0.0, ms(i * 10));
        }
        assert_eq!(t.velocity(), 0.0, "fingers that stopped before lifting have no speed");
    }

    #[test]
    fn coasting_goes_a_third_of_a_second_of_the_speed() {
        assert!((projected(1.0, 3.0) - (1.0 + 3.0 / 3.0045)).abs() < 1e-3);
        assert_eq!(projected(2.0, 0.0), 2.0);
    }

    #[test]
    fn slow_releases_go_to_the_nearer_desktop() {
        assert_eq!(settle_on(1.4, 0.0, 1, 4), 1);
        assert_eq!(settle_on(1.6, 0.5, 1, 4), 2);
        assert_eq!(settle_on(0.6, -0.5, 1, 4), 1);
        assert_eq!(settle_on(0.4, 0.0, 1, 4), 0);
    }

    #[test]
    fn a_flick_goes_its_way_by_one_whatever_the_distance() {
        assert_eq!(settle_on(1.1, 2.0, 1, 4), 2, "a short flick still turns the page");
        assert_eq!(settle_on(0.9, -2.0, 1, 4), 0);
        assert_eq!(settle_on(1.9, 20.0, 1, 4), 2, "never past the neighbour");
        assert_eq!(settle_on(1.7, -2.0, 1, 4), 1, "flicked back: home");
        assert_eq!(settle_on(3.02, 4.0, 3, 4), 3, "the last stays the last");
        assert_eq!(settle_on(-0.03, -4.0, 0, 4), 0);
        assert_eq!(settle_on(0.0, 4.0, 0, 1), 0, "one desktop: nowhere to go");
    }

    #[test]
    fn the_band_gives_less_and_less_and_never_past_its_limit() {
        assert_eq!(rubber(1.5, 0.0, 3.0), 1.5);
        let a = rubber(3.1, 0.0, 3.0) - 3.0;
        let b = rubber(3.5, 0.0, 3.0) - 3.0;
        let c = rubber(13.0, 0.0, 3.0) - 3.0;
        assert!(0.0 < a && a < b && b < c && c < 0.06, "{a} {b} {c}");
        assert!(a < 0.1 / 2.0, "it gives less than pulled");
        assert!((rubber(-0.5, 0.0, 3.0) + b).abs() < 1e-6, "the same on the other side");
    }

    #[test]
    fn three_fingers_sideways_are_held_back_then_start_with_their_travel() {
        let mut r = Recognizer::default();
        assert_eq!(r.begin(3), Swipe::None);
        assert_eq!(r.update(-6.0, 1.0), Swipe::None);
        assert_eq!(r.update(-6.0, 1.0), Swipe::None);
        assert_eq!(r.update(-6.0, -1.0), Swipe::Start { dx: -18.0 });
        assert!(r.sliding());
        assert_eq!(r.update(-4.0, 9.0), Swipe::Move { dx: -4.0 }, "locked: going up later moves nothing");
        assert_eq!(r.end(false), Swipe::End { cancelled: false });
        assert!(!r.sliding());
        assert_eq!(r.update(-50.0, 0.0), Swipe::None, "nothing after the end");
    }

    #[test]
    fn four_fingers_too_but_not_two_or_five() {
        let mut r = Recognizer::default();
        r.begin(4);
        assert_eq!(r.update(20.0, 0.0), Swipe::Start { dx: 20.0 });
        for fingers in [1, 2, 5] {
            r.begin(fingers);
            assert_eq!(r.update(40.0, 0.0), Swipe::None);
            assert_eq!(r.end(false), Swipe::None);
        }
    }

    #[test]
    fn up_and_down_are_not_the_desktops() {
        let mut r = Recognizer::default();
        r.begin(3);
        assert_eq!(r.update(3.0, -20.0), Swipe::None);
        assert_eq!(r.update(-60.0, 0.0), Swipe::None, "the axis is decided once");
        assert_eq!(r.end(false), Swipe::None);
    }

    #[test]
    fn a_cancelled_swipe_says_so_and_a_new_begin_starts_afresh() {
        let mut r = Recognizer::default();
        r.begin(3);
        r.update(30.0, 0.0);
        assert_eq!(r.end(true), Swipe::End { cancelled: true });
        r.begin(3);
        r.update(30.0, 0.0);
        r.begin(3);
        assert!(!r.sliding(), "a begin without an end before it starts over");
        assert_eq!(r.update(10.0, 0.0), Swipe::None);
    }
}


/// T23b: the lift of the fingers ([`release`]) as the compositor's own
/// tests see it (`nova-comp/src/windows/desk_slide/mod.rs` and
/// `slides.rs`, `tests`): one monitor's strip kept and ticked the way its
/// `Slides` keeps and ticks it, the same swipes, and after the lift the
/// strip in the same places at the same moments, at rest at the same
/// moment, on the same desktop. Numbers taken from the compositor before
/// the move; a client that lets go through [`release`] matches it.
#[cfg(test)]
mod released {
    use super::*;
    use std::time::Instant;

    /// Desktops on the monitor.
    const COUNT: usize = 4;
    /// The ticks after the fingers lift, ms from the lift.
    const AFTER: [u64; 7] = [0, 8, 16, 24, 50, 100, 200];

    /// What the screen shows: (desktop, shift in screens).
    type Place = Vec<(usize, f32)>;

    struct Drag {
        start: usize,
        base: f64,
        tracker: Tracker,
    }

    /// One monitor's strip and the fingers on it, as the compositor's
    /// `Slides` keeps them: a strip only while off its desktop, held while
    /// the fingers are on it, stepped by the frame clock's time since its
    /// last step, dropped at rest.
    #[derive(Default)]
    struct Monitor {
        fingers: Recognizer,
        drag: Option<Drag>,
        strip: Option<Strip>,
        last: Option<Instant>,
    }

    impl Monitor {
        fn begin(&mut self, fingers: u32) {
            self.fingers.begin(fingers);
            self.drag = None;
        }

        /// `dx` touchpad units at `ms` on desktop `start`: where the strip stands, if it follows.
        fn update(&mut self, dx: f64, dy: f64, ms: u64, start: usize) -> Option<f64> {
            let dx = match self.fingers.update(dx, dy) {
                Swipe::Start { dx } => {
                    let base = self.strip.as_ref().map_or(start as f64, Strip::pos);
                    self.drag = Some(Drag { start, base, tracker: Tracker::default() });
                    dx
                }
                Swipe::Move { dx } => dx,
                Swipe::None | Swipe::End { .. } => return None,
            };
            let d = self.drag.as_mut()?;
            let pos = follow(&mut d.tracker, dx, Duration::from_millis(ms), d.base, d.start, COUNT);
            self.strip.get_or_insert_with(|| Strip::new(d.start)).hold(pos);
            Some(pos)
        }

        /// The fingers lift: the desktop the strip settles on, through [`release`].
        fn end(&mut self, cancelled: bool, motion: bool) -> Option<usize> {
            let Swipe::End { cancelled: given_up } = self.fingers.end(cancelled) else { return None };
            let d = self.drag.take()?;
            let strip = self.strip.get_or_insert_with(|| Strip::new(d.start));
            Some(release(strip, &d.tracker, d.start, COUNT, given_up, motion))
        }

        fn swipe(&mut self, start: usize, fingers: u32, events: &[(f64, f64, u64)]) {
            self.begin(fingers);
            for &(dx, dy, t) in events {
                self.update(dx, dy, t, start);
            }
        }

        /// A frame at `now`: whether the strip still moves.
        fn tick(&mut self, now: Instant) -> bool {
            let dt = f64::from(nova_anim::clock::since(self.last, now));
            let mut moving = false;
            if self.drag.is_none() {
                if let Some(s) = self.strip.as_mut() {
                    moving = s.step(dt);
                    if !moving {
                        self.strip = None;
                    }
                }
            }
            self.last = moving.then_some(now);
            moving
        }

        fn pos(&self) -> Option<f64> {
            self.strip.as_ref().map(Strip::pos)
        }

        fn place(&self) -> Option<Place> {
            self.strip.as_ref().map(|s| s.shown(COUNT, false).iter().map(|x| (x.workspace, x.shift)).collect())
        }

        /// Ticks at each of [`AFTER`] from `t1` (what `seen` saw then), then 8 ms frames until at rest: when, ms after `t1`.
        fn lifted<T>(&mut self, t1: Instant, seen: impl Fn(&Self) -> T) -> (Vec<T>, u64) {
            let at = AFTER.iter().map(|&k| {
                self.tick(t1 + Duration::from_millis(k));
                seen(self)
            });
            let at: Vec<_> = at.collect();
            let mut now = t1 + Duration::from_millis(*AFTER.last().unwrap());
            let mut frames = 0;
            while self.tick(now) && frames < 1000 {
                now += Duration::from_millis(8);
                frames += 1;
            }
            (at, (now - t1).as_millis() as u64)
        }
    }

    fn by(n: std::ops::Range<u64>, dx: f64) -> impl Iterator<Item = (f64, f64, u64)> {
        n.map(move |i| (dx, 0.0, i * 8))
    }

    fn near(got: &Option<Place>, want: &[(usize, f32)], what: &str) {
        let got = got.as_ref().unwrap_or_else(|| panic!("{what}: the strip is at rest, the compositor's {want:?}"));
        let same = got.len() == want.len() && got.iter().zip(want).all(|(g, w)| g.0 == w.0 && (g.1 - w.1).abs() < 1e-5);
        assert!(same, "{what}: {got:?}, the compositor's {want:?}");
    }

    /// A swipe on desktop `start` let go (`cancelled` or not) with motion:
    /// it settles on `to`, shows `want` at each of [`AFTER`] and comes to rest `rest` ms after the lift.
    fn lift(start: usize, fingers: u32, events: &[(f64, f64, u64)], cancelled: bool, to: usize, want: [&[(usize, f32)]; 7], rest: u64) {
        let mut m = Monitor::default();
        m.swipe(start, fingers, events);
        assert_eq!(m.end(cancelled, true), Some(to), "the desktop it settles on");
        assert_eq!(m.strip.as_ref().map(Strip::target), Some(to as f64), "it heads for the desktop it says");
        let (after, at_rest) = m.lifted(Instant::now(), Monitor::place);
        for (k, (got, w)) in AFTER.iter().zip(after.iter().zip(want)) {
            near(got, w, &format!("{k} ms after the lift"));
        }
        assert_eq!(at_rest, rest, "the moment the strip comes to rest");
    }

    #[test]
    fn release_slow_past_the_middle_goes_on_as_on_the_compositor() {
        let events: Vec<_> = [(-10.0, 0.0, 0), (-10.0, 0.0, 8)].into_iter().chain(by(2..30, -8.0)).chain(by(30..60, 0.0)).collect();
        lift(
            1,
            3,
            &events,
            false,
            2,
            [
                &[(1, -0.61), (2, 0.39)],
                &[(1, -0.620_230_9), (2, 0.379_769_1)],
                &[(1, -0.639_679_2), (2, 0.360_320_8)],
                &[(1, -0.664_469_7), (2, 0.335_530_28)],
                &[(1, -0.754_776_1), (2, 0.245_223_88)],
                &[(1, -0.886_796_7), (2, 0.113_203_29)],
                &[(1, -0.980_406_9), (2, 0.019_593_12)],
            ],
            512,
        );
    }

    #[test]
    fn release_slow_short_of_the_middle_comes_back_as_on_the_compositor() {
        let events: Vec<_> = by(0..20, -8.0).chain(by(20..50, 0.0)).collect();
        lift(
            1,
            3,
            &events,
            false,
            1,
            [
                &[(1, -0.4), (2, 0.6)],
                &[(1, -0.389_506_82), (2, 0.610_493_2)],
                &[(1, -0.369_559_76), (2, 0.630_440_24)],
                &[(1, -0.344_133_62), (2, 0.655_866_4)],
                &[(1, -0.251_511_57), (2, 0.748_488_4)],
                &[(1, -0.116_105_914), (2, 0.883_894_1)],
                &[(1, -0.020_095_468), (2, 0.979_904_53)],
            ],
            512,
        );
    }

    #[test]
    fn release_short_flick_turns_the_page_with_its_speed_as_on_the_compositor() {
        lift(
            1,
            4,
            &by(0..8, 12.0).collect::<Vec<_>>(),
            false,
            0,
            [
                &[(0, -0.76), (1, 0.24)],
                &[(0, -0.718_338_43), (1, 0.281_661_57)],
                &[(0, -0.667_035_9), (1, 0.332_964_12)],
                &[(0, -0.611_188_3), (1, 0.388_811_7)],
                &[(0, -0.432_711_24), (1, 0.567_288_76)],
                &[(0, -0.194_903_67), (1, 0.805_096_3)],
                &[(0, -0.033_331_625), (1, 0.966_668_37)],
            ],
            544,
        );
    }

    #[test]
    fn release_turning_back_too_late_goes_on_as_on_the_compositor() {
        let events: Vec<_> = by(0..25, -12.0).chain(by(25..30, 15.0)).collect();
        lift(
            1,
            3,
            &events,
            false,
            2,
            [
                &[(1, -0.5625), (2, 0.4375)],
                &[(1, -0.582_123_64), (2, 0.417_876_36)],
                &[(1, -0.608_966_8), (2, 0.391_033_17)],
                &[(1, -0.639_603_5), (2, 0.360_396_5)],
                &[(1, -0.741_844_4), (2, 0.258_155_58)],
                &[(1, -0.882_645_7), (2, 0.117_354_274)],
                &[(1, -0.979_839_2), (2, 0.020_160_794)],
            ],
            512,
        );
    }

    #[test]
    fn release_flick_back_goes_home_as_on_the_compositor() {
        let events: Vec<_> = by(0..25, -12.0).chain(by(25..37, 15.0)).collect();
        lift(
            1,
            3,
            &events,
            false,
            1,
            [
                &[(1, -0.3), (2, 0.7)],
                &[(1, -0.281_267_88), (2, 0.718_732_1)],
                &[(1, -0.259_605_88), (2, 0.740_394_1)],
                &[(1, -0.236_767_41), (2, 0.763_232_6)],
                &[(1, -0.166_053_3), (2, 0.833_946_7)],
                &[(1, -0.074_230_67), (2, 0.925_769_3)],
                &[(1, -0.012_646_675), (2, 0.987_353_3)],
            ],
            488,
        );
    }

    #[test]
    fn release_cancelled_goes_home_from_past_the_neighbour_as_on_the_compositor() {
        lift(
            1,
            3,
            &by(0..40, -12.0).collect::<Vec<_>>(),
            true,
            1,
            [
                &[(2, -0.037_499_905), (3, 0.962_500_1)],
                &[(2, -0.032_007_694), (3, 0.967_992_3)],
                &[(1, -0.993_673_56), (2, 0.006_326_437)],
                &[(1, -0.935_261_96), (2, 0.064_738_035)],
                &[(1, -0.697_519_06), (2, 0.302_480_94)],
                &[(1, -0.326_847_43), (2, 0.673_152_57)],
                &[(1, -0.056_972_384), (2, 0.943_027_6)],
            ],
            568,
        );
    }

    #[test]
    fn release_band_past_the_first_desktop_comes_back_as_on_the_compositor() {
        lift(
            0,
            3,
            &by(0..100, 20.0).collect::<Vec<_>>(),
            false,
            0,
            [
                &[(0, 0.058_593_75)],
                &[(0, 0.093_264_06)],
                &[(0, 0.112_681_06)],
                &[(0, 0.121_519_44)],
                &[(0, 0.112_110_615)],
                &[(0, 0.059_837_133)],
                &[(0, 0.011_026_628)],
            ],
            480,
        );
    }

    #[test]
    fn release_glides_either_side_of_a_flick_as_on_the_compositor() {
        // 4 units per 8 ms is 1.25 desktops a second, 5 is 1.5625: either side of a flick.
        lift(
            1,
            3,
            &by(0..30, -4.0).collect::<Vec<_>>(),
            false,
            1,
            [
                &[(1, -0.3), (2, 0.7)],
                &[(1, -0.299_371_48), (2, 0.700_628_5)],
                &[(1, -0.288_879_16), (2, 0.711_120_84)],
                &[(1, -0.272_322_06), (2, 0.727_677_94)],
                &[(1, -0.203_687_31), (2, 0.796_312_7)],
                &[(1, -0.095_645_31), (2, 0.904_354_7)],
                &[(1, -0.016_688_228), (2, 0.983_311_8)],
            ],
            504,
        );
        lift(
            1,
            3,
            &by(0..30, -5.0).collect::<Vec<_>>(),
            false,
            2,
            [
                &[(1, -0.375), (2, 0.625)],
                &[(1, -0.400_447_5), (2, 0.599_552_5)],
                &[(1, -0.437_199_35), (2, 0.562_800_65)],
                &[(1, -0.480_068_56), (2, 0.519_931_44)],
                &[(1, -0.625_830_2), (2, 0.374_169_83)],
                &[(1, -0.829_291_8), (2, 0.170_708_18)],
                &[(1, -0.970_621_6), (2, 0.029_378_414)],
            ],
            536,
        );
    }

    /// As the compositor's `a_second_swipe_catches_the_sliding_strip_where_it_is`
    /// (`slides.rs`): the first swipe let go past the middle, its strip
    /// sliding to desktop 2 for 50 ms, then a second swipe on desktop 2
    /// takes it where it is and lets go.
    #[test]
    fn release_of_a_second_swipe_starts_where_the_sliding_strip_was_caught() {
        type Case = (&'static str, Vec<(f64, f64, u64)>, [(usize, f64); 2], usize, [f64; 7], u64);
        let cases: [Case; 3] = [
            (
                "on to the next",
                (0..10).map(|i| (-12.0, 0.0, 1000 + i * 8)).collect(),
                [(1, 1.814_776_1), (9, 2.054_776_2)],
                3,
                [2.054_776_2, 2.101_296_7, 2.161_835_9, 2.229_457_4, 2.450_823_8, 2.751_332_5, 2.957_362_9],
                552,
            ),
            (
                "flicked back",
                (0..8).map(|i| (12.0, 0.0, 1000 + i * 8)).collect(),
                [(1, 1.694_776_2), (7, 1.514_776_1)],
                1,
                [1.514_776_1, 1.479_547_5, 1.440_473_7, 1.400_213_8, 1.278_519_6, 1.123_723_7, 1.021_011_9],
                520,
            ),
            (
                "caught and let go still",
                [(-10.0, 0.0, 1000), (-10.0, 0.0, 1008)].into_iter().chain((2..32).map(|i| (0.0, 0.0, 1000 + i * 8))).collect(),
                [(1, 1.804_776_1), (31, 1.804_776_1)],
                2,
                [1.804_776_1, 1.809_897_4, 1.819_632_6, 1.832_042_2, 1.877_247_2, 1.943_333_4, 1.990_192_2],
                472,
            ),
        ];
        let first: Vec<_> = [(-10.0, 0.0, 0), (-10.0, 0.0, 8)].into_iter().chain(by(2..30, -8.0)).chain(by(30..60, 0.0)).collect();
        for (what, events, held, to, after, rest) in cases {
            let mut m = Monitor::default();
            m.swipe(1, 3, &first);
            assert_eq!(m.end(false, true), Some(2), "{what}: the first swipe");
            let t0 = Instant::now();
            for k in [0, 8, 16, 24, 50] {
                m.tick(t0 + Duration::from_millis(k));
            }
            let caught = m.pos().unwrap();
            assert!((caught - 1.754_776_1).abs() < 1e-6, "{what}: on its way: {caught}");
            m.begin(3);
            let ups: Vec<_> = events.iter().map(|&(dx, dy, t)| m.update(dx, dy, t, 2)).collect();
            assert_eq!(ups[0], None, "{what}: held back at first");
            for (i, w) in held {
                let got = ups[i].unwrap();
                assert!((got - w).abs() < 1e-6, "{what}: after update {i}: {got}, the compositor's {w}");
            }
            assert!(!m.tick(t0 + Duration::from_millis(130)), "{what}: a held strip has no spring");
            assert_eq!(m.end(false, true), Some(to), "{what}: the desktop it settles on");
            assert_eq!(m.strip.as_ref().map(Strip::target), Some(to as f64), "{what}: it heads there");
            let (got, at_rest) = m.lifted(t0 + Duration::from_millis(200), Monitor::pos);
            for ((k, g), w) in AFTER.iter().zip(got).zip(after) {
                assert!(g.is_some_and(|g| (g - w).abs() < 1e-6), "{what}: {k} ms after the lift: {g:?}, the compositor's {w}");
            }
            assert_eq!(at_rest, rest, "{what}: the moment it comes to rest");
        }
    }

    /// As the compositor's `with_less_motion_the_lift_dissolves_from_the_fingers_blend`
    /// (`slides.rs`): there at once, no push of the fingers' speed (a flick
    /// too), dissolving from the blend the fingers held.
    #[test]
    fn release_with_less_motion_dissolves_from_the_fingers_blend_as_on_the_compositor() {
        let slow: Vec<_> = [(-10.0, 0.0, 0), (-10.0, 0.0, 8)].into_iter().chain(by(2..30, -8.0)).chain(by(30..60, 0.0)).collect();
        type Case = (&'static str, u32, Vec<(f64, f64, u64)>, usize, [usize; 2], [Option<[f32; 2]>; 7]);
        let cases: [Case; 2] = [
            (
                "slow, past the middle",
                3,
                slow,
                2,
                [1, 2],
                [
                    Some([0.39, 0.61]),
                    Some([0.370_422_48, 0.629_577_5]),
                    Some([0.330_555_44, 0.669_444_56]),
                    Some([0.274_854_6, 0.725_145_4]),
                    Some([0.114_811_66, 0.885_188_34]),
                    Some([0.006_445_050_2, 0.993_554_95]),
                    None,
                ],
            ),
            (
                "a flick",
                4,
                by(0..8, 12.0).collect(),
                0,
                [0, 1],
                [
                    Some([0.24, 0.76]),
                    Some([0.278_151_04, 0.721_848_96]),
                    Some([0.355_840_68, 0.644_159_3]),
                    Some([0.464_385_87, 0.535_614_13]),
                    Some([0.776_264_55, 0.223_735_45]),
                    Some([0.987_440_4, 0.012_559_593]),
                    None,
                ],
            ),
        ];
        let blend = |m: &Monitor| m.strip.as_ref().map(|s| (s.pos(), s.shown(COUNT, true).iter().map(|x| (x.workspace, x.shift, x.alpha)).collect::<Vec<_>>()));
        for (what, fingers, events, to, pair, want) in cases {
            let mut m = Monitor::default();
            m.swipe(1, fingers, &events);
            assert_eq!(m.end(false, false), Some(to), "{what}");
            assert_eq!((m.pos(), m.strip.as_ref().map(Strip::target)), (Some(to as f64), Some(to as f64)), "{what}: there at once");
            let (got, at_rest) = m.lifted(Instant::now(), blend);
            for ((k, g), w) in AFTER.iter().zip(got).zip(want) {
                match (g, w) {
                    (Some((pos, shown)), Some([a, b])) => {
                        assert_eq!(pos, to as f64, "{what}, {k} ms: no speed handed over");
                        let same = shown.len() == 2 && shown[0].0 == pair[0] && shown[1].0 == pair[1] && shown.iter().all(|x| x.1 == 0.0) && (shown[0].2 - a).abs() < 1e-5 && (shown[1].2 - b).abs() < 1e-5;
                        assert!(same, "{what}, {k} ms: {shown:?}, the compositor's {pair:?} at {a} {b} in place");
                    }
                    (None, None) => {}
                    (g, w) => panic!("{what}, {k} ms: {g:?}, the compositor's {w:?}"),
                }
            }
            assert_eq!(at_rest, 200, "{what}: done in the dissolve's time");
        }
    }

    /// What the lift promises whoever calls it, apart from the numbers.
    #[test]
    fn release_says_where_it_heads_and_takes_the_strip_from_where_it_is() {
        // Given up: home, however far and fast the fingers went.
        let mut t = Tracker::default();
        for i in 0..10 {
            t.push(0.05, Duration::from_millis(i * 8));
        }
        let mut s = Strip::new(1);
        s.hold(1.9);
        assert_eq!(release(&mut s, &t, 1, 4, true, true), 1);
        assert_eq!(s.target(), 1.0);
        assert!((s.pos() - 1.9).abs() < 1e-6, "no jump at the lift: {}", s.pos());
        // Not given up: the fingers' way, and it says the desktop it heads for.
        let mut s = Strip::new(1);
        s.hold(1.4);
        assert_eq!(release(&mut s, &t, 1, 4, false, true), 2);
        assert_eq!(s.target(), 2.0);
        assert!((s.pos() - 1.4).abs() < 1e-6, "no jump at the lift: {}", s.pos());
        // One desktop: nowhere to go.
        let mut s = Strip::new(0);
        s.hold(0.05);
        assert_eq!(release(&mut s, &t, 0, 1, false, true), 0);
        assert_eq!(s.target(), 0.0);
    }
}
