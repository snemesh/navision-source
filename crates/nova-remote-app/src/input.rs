// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the person does in the window, as the server's input: winit's
//! events to [`Input`] and [`PointerMotion`], in the server's logical
//! points (winit gives physical pixels), with time in milliseconds since
//! the session's window opened. Pure: the app sends what this returns.

use crate::keys;
use nova_remote_protocol::input::button;
use nova_remote_protocol::{Axis, Input, PointerMotion, ScrollSource};
use nova_shell_live::desks::slide::{Swipe, LOCK_DISTANCE};
use std::time::{Duration, Instant};
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, TouchPhase};
use winit::keyboard::PhysicalKey;

/// What one notch of a wheel is in v120 units, as Linux counts them.
const NOTCH: i32 = 120;
/// How far one notch scrolls, logical px: libinput's default for a wheel.
const NOTCH_PX: f64 = 15.0;

/// The pointer and time as the server should see them.
pub struct Pointer {
    start: Instant,
    seq: u32,
    /// Logical points in the window.
    pub at: (f64, f64),
}

impl Pointer {
    pub fn new(start: Instant) -> Self {
        Self { start, seq: 0, at: (0.0, 0.0) }
    }

    fn time(&self) -> u32 {
        // Wraps after 49 days, as Wayland's times do.
        self.start.elapsed().as_millis() as u32
    }

    /// The pointer moved to `physical` px of a window at `scale`.
    pub fn moved(&mut self, physical: (f64, f64), scale: f64) -> PointerMotion {
        self.at = (physical.0 / scale, physical.1 / scale);
        self.seq = self.seq.wrapping_add(1);
        PointerMotion { seq: self.seq, x: self.at.0, y: self.at.1, time: self.time() }
    }

    /// A press or release where the pointer is; `None` for a button the
    /// server has no code for.
    pub fn button(&self, b: MouseButton, state: ElementState) -> Option<Input> {
        let button = match b {
            MouseButton::Left => button::LEFT,
            MouseButton::Right => button::RIGHT,
            MouseButton::Middle => button::MIDDLE,
            MouseButton::Back => button::BACK,
            MouseButton::Forward => button::FORWARD,
            MouseButton::Other(_) => return None,
        };
        Some(Input::Button { button, pressed: state == ElementState::Pressed, x: self.at.0, y: self.at.1, time: self.time() })
    }

    /// A wheel's notches or a trackpad's motion. winit's y is up-positive
    /// (content follows the fingers) and Wayland's down-positive: the sign
    /// turns. The Mac's own natural-scrolling setting is in winit's numbers
    /// already, so the server's is not applied twice.
    pub fn scroll(&self, delta: MouseScrollDelta, phase: TouchPhase, scale: f64) -> Vec<Input> {
        let time = self.time();
        let stop = matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled);
        let axes = |x: f64, y: f64, v120: Option<(i32, i32)>, source| {
            let mut out = Vec::new();
            for (axis, amount, v) in [(Axis::Vertical, -y, v120.map(|v| v.1)), (Axis::Horizontal, -x, v120.map(|v| v.0))] {
                if amount != 0.0 || stop {
                    out.push(Input::Scroll { axis, amount, v120: v.unwrap_or(0), source, stop: stop && amount == 0.0, time });
                }
            }
            out
        };
        match delta {
            MouseScrollDelta::LineDelta(x, y) => {
                let v = |n: f32| -(n * NOTCH as f32).round() as i32;
                axes(f64::from(x) * NOTCH_PX, f64::from(y) * NOTCH_PX, Some((v(x), v(y))), ScrollSource::Wheel)
            }
            MouseScrollDelta::PixelDelta(p) => axes(p.x / scale, p.y / scale, None, ScrollSource::Finger),
        }
    }

    /// A key, by its place on the keyboard; `None` for a key the server
    /// has no use for, or the system's own repeat (the server repeats keys
    /// itself, at the rate set in NovaOS).
    pub fn key(&self, event: &KeyEvent) -> Option<Input> {
        if event.repeat {
            return None;
        }
        let PhysicalKey::Code(code) = event.physical_key else { return None };
        let key = keys::evdev(code)?;
        Some(Input::Key { key, pressed: event.state == ElementState::Pressed, time: self.time() })
    }
}

/// Touchpad units (libinput's, in which the desktops' swipe counts:
/// `nova_shell_live::desks::slide::UNITS_PER_DESK`, `LOCK_DISTANCE`) per
/// logical point of the Mac trackpad's scroll: one, as libinput's are
/// pointer-like; to be measured live against the hand's travel on NovaOS.
pub const UNITS_PER_POINT: f64 = 1.0;

/// macOS scrolls on by itself after the fingers lift (its momentum), as
/// a cycle of its own: began, moves, ended. winit 0.30 does not mark it;
/// a cycle that begins within this of the fingers' lift is taken for it.
/// NovaOS coasts itself, so it is dropped. One number, in milliseconds
/// (an input's threshold, not motion), measured live.
pub const MOMENTUM_AFTER_MS: u64 = 50;

/// The fingers' trackpad cycles told from macOS's momentum after them:
/// before the desktops' swipe here, and for the lists scrolled on the
/// Mac (`nova_anim::Scroller`, which coasts itself).
#[derive(Debug, Default)]
pub struct Momentum {
    /// When the fingers last lifted.
    lifted: Option<Instant>,
    /// A cycle of macOS's momentum is under way.
    coasting: bool,
}

impl Momentum {
    /// Whether an event of `phase` at `now` is the fingers' own; `false`
    /// for macOS's momentum after they lifted. The momentum's own end is
    /// no lift of fingers.
    pub fn fingers(&mut self, phase: TouchPhase, now: Instant) -> bool {
        if phase == TouchPhase::Started {
            self.coasting = self.lifted.is_some_and(|at| now.saturating_duration_since(at).as_millis() <= u128::from(MOMENTUM_AFTER_MS));
        }
        let own = !self.coasting;
        if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            if own {
                self.lifted = Some(now);
            }
            self.coasting = false;
        }
        own
    }
}

/// Where a trackpad cycle begins: whose it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Under {
    /// ⌥ is held.
    pub option: bool,
    /// The pointer is over the bare desktop: no window, bar or dock.
    pub bare: bool,
    /// The client slides the desktops itself: the server offers
    /// `Input::Desk` (`offers.desk_input`) and the client draws them.
    pub desks: bool,
}

/// What a wheel's or a trackpad's event is for.
#[derive(Debug, Clone, PartialEq)]
pub enum Wheel {
    /// Scroll for the server, as [`Pointer::scroll`] makes it.
    Scroll(Vec<Input>),
    /// The desktops' strip: what the fingers did, in touchpad units
    /// ([`UNITS_PER_POINT`]), at the time since the session's window opened.
    Desks(Swipe, Duration),
    /// Nothing for now: held back until the axis is known, or dropped.
    None,
}

/// Whose the trackpad's cycle under way is.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Cycle {
    /// None under way: an event outside a cycle (a wheel's) scrolls.
    #[default]
    Idle,
    /// The window's (or the server's) scroll, as before.
    Scroll,
    /// Maybe the desktops': held back until the fingers went
    /// `LOCK_DISTANCE`, their travel so far in physical px.
    Pending { x: f64, y: f64 },
    /// The desktops'.
    Desks,
    /// macOS's momentum after the desktops' swipe: dropped to its end.
    Dropped,
}

/// Two fingers on the Mac's trackpad: sideways with ⌥ anywhere, or
/// without it over the bare desktop, they carry the desktops; else they
/// scroll as before. Whose a cycle is is decided as it begins and holds
/// to its end; macOS's momentum after the desktops' swipe is dropped.
#[derive(Debug, Default)]
pub struct Fingers {
    cycle: Cycle,
    momentum: Momentum,
    /// The last cycle of the fingers was the desktops'.
    swiped: bool,
    /// What the last event was, for the lists the Mac scrolls itself.
    gesture: Gesture,
}

impl Fingers {
    /// A wheel's or the trackpad's event at `now`, `under` what began its cycle.
    pub fn wheel(&mut self, pointer: &Pointer, delta: MouseScrollDelta, phase: TouchPhase, scale: f64, under: Under, now: Instant) -> Wheel {
        let MouseScrollDelta::PixelDelta(p) = delta else {
            self.gesture = Gesture::default();
            return Wheel::Scroll(pointer.scroll(delta, phase, scale));
        };
        let own = self.momentum.fingers(phase, now);
        self.gesture = Gesture { began: own && phase == TouchPhase::Started, momentum: !own };
        if phase == TouchPhase::Started {
            self.cycle = if !own {
                if self.swiped { Cycle::Dropped } else { Cycle::Scroll }
            } else if under.desks && (under.option || under.bare) {
                Cycle::Pending { x: 0.0, y: 0.0 }
            } else {
                Cycle::Scroll
            };
        }
        let at = now.saturating_duration_since(pointer.start);
        let units = |px: f64| px / scale * UNITS_PER_POINT;
        let ends = matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled);
        let out = match &mut self.cycle {
            Cycle::Idle | Cycle::Scroll => Wheel::Scroll(pointer.scroll(delta, phase, scale)),
            Cycle::Dropped => Wheel::None,
            Cycle::Desks if ends => Wheel::Desks(Swipe::End { cancelled: phase == TouchPhase::Cancelled }, at),
            Cycle::Desks => Wheel::Desks(Swipe::Move { dx: units(p.x) }, at),
            // Lifted before the axis was known: no swipe, and nothing scrolled to stop.
            Cycle::Pending { .. } if ends => Wheel::None,
            Cycle::Pending { x, y } => {
                *x += p.x;
                *y += p.y;
                let (x, y) = (*x, *y);
                if units(x).hypot(units(y)) < LOCK_DISTANCE {
                    Wheel::None
                } else if x.abs() > y.abs() {
                    self.cycle = Cycle::Desks;
                    Wheel::Desks(Swipe::Start { dx: units(x) }, at)
                } else {
                    // Up and down: scroll, all the travel held back with it.
                    self.cycle = Cycle::Scroll;
                    Wheel::Scroll(pointer.scroll(MouseScrollDelta::PixelDelta(PhysicalPosition::new(x, y)), phase, scale))
                }
            }
        };
        if ends {
            if own {
                self.swiped = self.cycle == Cycle::Desks;
            }
            self.cycle = Cycle::Idle;
        }
        out
    }

    /// What the last event [`Fingers::wheel`] took was, for the lists the
    /// Mac scrolls itself (`nova_remote_client::apps::Motion`).
    pub fn gesture(&self) -> Gesture {
        self.gesture
    }
}

/// What a wheel's or the trackpad's event was, for the lists the Mac
/// scrolls itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Gesture {
    /// It began a cycle of the fingers: the list under the pointer is
    /// chosen again.
    pub began: bool,
    /// macOS's momentum after the fingers lifted: the lists coast on
    /// themselves, so it is not for them.
    pub momentum: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::dpi::PhysicalPosition;

    #[test]
    fn the_pointer_is_in_logical_points_and_counts_up() {
        let mut p = Pointer::new(Instant::now());
        let a = p.moved((200.0, 100.0), 2.0);
        let b = p.moved((202.0, 100.0), 2.0);
        assert_eq!((a.x, a.y, a.seq), (100.0, 50.0, 1));
        assert_eq!(b.seq, 2);
        let Some(Input::Button { button, pressed, x, y, .. }) = p.button(MouseButton::Right, ElementState::Pressed) else { panic!() };
        assert_eq!((button, pressed, x, y), (button::RIGHT, true, 101.0, 50.0), "a press carries where it is");
    }

    #[test]
    fn a_wheel_notch_down_scrolls_down() {
        let p = Pointer::new(Instant::now());
        let out = p.scroll(MouseScrollDelta::LineDelta(0.0, -1.0), TouchPhase::Moved, 2.0);
        assert_eq!(out.len(), 1);
        let Input::Scroll { axis, amount, v120, source, .. } = out[0] else { panic!() };
        assert_eq!((axis, amount, v120, source), (Axis::Vertical, NOTCH_PX, NOTCH, ScrollSource::Wheel));
    }

    #[test]
    fn a_trackpad_scrolls_in_points_and_says_when_the_fingers_lift() {
        let p = Pointer::new(Instant::now());
        let out = p.scroll(MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 20.0)), TouchPhase::Moved, 2.0);
        let Input::Scroll { amount, source, stop, .. } = out[0] else { panic!() };
        assert_eq!((amount, source, stop), (-10.0, ScrollSource::Finger, false));
        let end = p.scroll(MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 0.0)), TouchPhase::Ended, 2.0);
        assert_eq!(end.len(), 2, "both axes stop");
        assert!(end.iter().all(|i| matches!(i, Input::Scroll { stop: true, amount: 0.0, .. })));
    }

    /// T32: two fingers on the Mac's trackpad and the desktops' strip.
    mod t32 {
        use super::*;
        use nova_shell_live::desks::slide::LOCK_DISTANCE;
        use std::time::Duration;

        const SCALE: f64 = 2.0;
        /// Logical points per move: 0.6 of the lock in touchpad units, so
        /// the first move is held back and the second decides the axis.
        fn step() -> f64 {
            0.6 * LOCK_DISTANCE / UNITS_PER_POINT
        }

        const ANYWHERE: Under = Under { option: true, bare: false, desks: true };
        const OVER_WINDOW: Under = Under { option: false, bare: false, desks: true };
        const ON_DESK: Under = Under { option: false, bare: true, desks: true };

        /// Scroll as the server hears it, without its time (read off the wall clock).
        type Told = (Axis, f64, i32, ScrollSource, bool);

        fn told(inputs: &[Input]) -> Vec<Told> {
            inputs
                .iter()
                .map(|i| match i {
                    Input::Scroll { axis, amount, v120, source, stop, .. } => (*axis, *amount, *v120, *source, *stop),
                    other => panic!("only scroll goes for a wheel: {other:?}"),
                })
                .collect()
        }

        fn px(x: f64, y: f64) -> MouseScrollDelta {
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(x * SCALE, y * SCALE))
        }

        /// One trackpad event: when (ms since the session's window opened), what, how, over what.
        type Event = (u64, MouseScrollDelta, TouchPhase, Under);

        /// A cycle as macOS gives it: began at `from` ms with no travel,
        /// `n` moves of `(dx, dy)` logical points 8 ms apart, ended 8 ms
        /// after the last; `under[i]` is what is under event `i` (the last
        /// for the rest).
        fn cycle(from: u64, n: u64, (dx, dy): (f64, f64), under: &[Under]) -> Vec<Event> {
            let at = |i: usize| under[i.min(under.len() - 1)];
            let mut out = vec![(from, px(0.0, 0.0), TouchPhase::Started, at(0))];
            out.extend((1..=n).map(|i| (from + i * 8, px(dx, dy), TouchPhase::Moved, at(i as usize))));
            out.push((from + (n + 1) * 8, px(0.0, 0.0), TouchPhase::Ended, at(n as usize + 1)));
            out
        }

        struct Run {
            t0: Instant,
            pointer: Pointer,
            fingers: Fingers,
        }

        /// What a run of events came to: each event's answer, the desktops'
        /// events in order, all the scroll told.
        struct Out {
            each: Vec<Wheel>,
            desks: Vec<(Swipe, Duration)>,
            scroll: Vec<Input>,
        }

        impl Run {
            fn new() -> Self {
                let t0 = Instant::now();
                Self { t0, pointer: Pointer::new(t0), fingers: Fingers::default() }
            }

            fn feed(&mut self, events: &[Event]) -> Out {
                let mut out = Out { each: Vec::new(), desks: Vec::new(), scroll: Vec::new() };
                for &(ms, delta, phase, under) in events {
                    let w = self.fingers.wheel(&self.pointer, delta, phase, SCALE, under, self.t0 + Duration::from_millis(ms));
                    match &w {
                        Wheel::Scroll(inputs) => out.scroll.extend(inputs.iter().cloned()),
                        Wheel::Desks(Swipe::None, _) | Wheel::None => {}
                        Wheel::Desks(swipe, at) => out.desks.push((*swipe, *at)),
                    }
                    out.each.push(w);
                }
                out
            }
        }

        fn near(a: f64, b: f64) -> bool {
            (a - b).abs() < 1e-9
        }

        /// Fingers going left by `step()` points six times from `from` ms: the
        /// desktops' events a swipe of them gives (left brings the one on the right).
        fn swiped(desks: &[(Swipe, Duration)], from: u64, what: &str) {
            let units = step() * UNITS_PER_POINT;
            assert_eq!(desks.len(), 6, "{what}: start, four moves, end: {desks:?}");
            let (Swipe::Start { dx }, at) = desks[0] else { panic!("{what}: it starts the strip: {desks:?}") };
            assert!(near(dx, -2.0 * units), "{what}: the held-back travel goes with the start, in touchpad units: {dx}");
            assert_eq!(at, Duration::from_millis(from + 16), "{what}: at the Mac's time of the move that decided it");
            for (i, (s, at)) in desks[1..5].iter().enumerate() {
                assert!(matches!(s, Swipe::Move { dx } if near(*dx, -units)), "{what}: move {i}: {s:?}");
                assert_eq!(*at, Duration::from_millis(from + 24 + 8 * i as u64), "{what}: move {i}");
            }
            assert_eq!(desks[5], (Swipe::End { cancelled: false }, Duration::from_millis(from + 56)), "{what}: the lift");
        }

        #[test]
        fn option_two_fingers_anywhere() {
            for (what, under) in [("⌥ over a window", vec![ANYWHERE]), ("⌥ on the desktop", vec![Under { bare: true, ..ANYWHERE }])] {
                let out = Run::new().feed(&cycle(100, 6, (-step(), 0.0), &under));
                assert!(out.scroll.is_empty(), "{what}: the window under it does not scroll: {:?}", out.scroll);
                assert_eq!(out.each[1], Wheel::None, "{what}: the first move is held back until the axis is known");
                swiped(&out.desks, 100, what);
            }
            // ⌥ let go, the pointer over a window, mid-way: still the desktops' to the lift.
            let out = Run::new().feed(&cycle(100, 6, (-step(), 0.0), &[ANYWHERE, ANYWHERE, ANYWHERE, OVER_WINDOW]));
            assert!(out.scroll.is_empty(), "⌥ let go mid-way: {:?}", out.scroll);
            swiped(&out.desks, 100, "⌥ let go mid-way");
            // Fingers to the right bring the desktop on the left.
            let out = Run::new().feed(&cycle(100, 6, (step(), 0.0), &[ANYWHERE]));
            assert!(matches!(out.desks.first(), Some((Swipe::Start { dx }, _)) if *dx > 0.0), "{:?}", out.desks);
        }

        #[test]
        fn bare_two_fingers_only_on_empty_desk() {
            // Over a window without ⌥: the window scrolls, from the first move, as before.
            let events = cycle(100, 6, (-step(), 0.0), &[OVER_WINDOW]);
            let mut run = Run::new();
            let out = run.feed(&events);
            assert!(out.desks.is_empty(), "no desktops over a window without ⌥: {:?}", out.desks);
            for (i, ((_, delta, phase, _), w)) in events.iter().zip(&out.each).enumerate() {
                let Wheel::Scroll(got) = w else { panic!("event {i}: scroll, not {w:?}") };
                assert_eq!(told(got), told(&run.pointer.scroll(*delta, *phase, SCALE)), "event {i}: what scroll made before");
            }
            // On the bare desktop without ⌥: the desktops.
            let out = Run::new().feed(&cycle(100, 6, (-step(), 0.0), &[ON_DESK]));
            assert!(out.scroll.is_empty(), "{:?}", out.scroll);
            swiped(&out.desks, 100, "on the bare desktop");
            // Begun on the desktop, a window comes under the pointer as the strip goes: still the desktops'.
            let out = Run::new().feed(&cycle(100, 6, (-step(), 0.0), &[ON_DESK, ON_DESK, ON_DESK, OVER_WINDOW]));
            assert!(out.scroll.is_empty(), "{:?}", out.scroll);
            swiped(&out.desks, 100, "a window came under the pointer");
            // Begun over a window, the bare desktop comes under it: still the window's.
            let out = Run::new().feed(&cycle(100, 6, (-step(), 0.0), &[OVER_WINDOW, OVER_WINDOW, ON_DESK]));
            assert!(out.desks.is_empty(), "{:?}", out.desks);
            assert_eq!(out.scroll.iter().filter(|i| matches!(i, Input::Scroll { axis: Axis::Horizontal, amount, .. } if *amount != 0.0)).count(), 6);
        }

        #[test]
        fn up_and_down_a_wheel_and_an_older_server_scroll_as_before() {
            // Up and down with ⌥ (or on the desktop): scroll, all the travel the fingers made.
            for (what, under) in [("⌥ over a window", ANYWHERE), ("on the desktop", ON_DESK)] {
                let out = Run::new().feed(&cycle(100, 6, (0.0, -step()), &[under]));
                assert!(out.desks.is_empty(), "{what}: up and down is not the desktops': {:?}", out.desks);
                let down: f64 = out.scroll.iter().map(|i| match i {
                    Input::Scroll { axis: Axis::Vertical, amount, .. } => *amount,
                    _ => 0.0,
                }).sum();
                assert!(near(down, 6.0 * step()), "{what}: none of the travel held back is lost: {down}");
                assert!(out.scroll.iter().any(|i| matches!(i, Input::Scroll { stop: true, .. })), "{what}: and the lift is told");
            }
            // A wheel with ⌥ on the desktop: a wheel, not fingers.
            let mut run = Run::new();
            let notch = MouseScrollDelta::LineDelta(-1.0, 0.0);
            let w = run.feed(&[(100, notch, TouchPhase::Moved, Under { bare: true, ..ANYWHERE })]).each.remove(0);
            let Wheel::Scroll(got) = w else { panic!("a wheel scrolls: {w:?}") };
            assert_eq!(told(&got), told(&run.pointer.scroll(notch, TouchPhase::Moved, SCALE)));
            // A server that takes no Input::Desk: everything scrolls as before, nothing held back.
            let old = Under { desks: false, ..ANYWHERE };
            let events = cycle(100, 6, (-step(), 0.0), &[Under { bare: true, ..old }]);
            let mut run = Run::new();
            let out = run.feed(&events);
            assert!(out.desks.is_empty(), "an older server: {:?}", out.desks);
            for (i, ((_, delta, phase, _), w)) in events.iter().zip(&out.each).enumerate() {
                let Wheel::Scroll(got) = w else { panic!("event {i}: scroll, not {w:?}") };
                assert_eq!(told(got), told(&run.pointer.scroll(*delta, *phase, SCALE)), "event {i}");
            }
        }

        #[test]
        fn a_short_touch_that_never_decides_is_not_a_swipe() {
            let out = Run::new().feed(&cycle(100, 1, (-step(), 0.0), &[ANYWHERE]));
            assert!(out.desks.is_empty(), "no start, so no end of the desktops' swipe: {:?}", out.desks);
        }

        #[test]
        fn macos_momentum_dropped() {
            let gap = MOMENTUM_AFTER_MS;
            // The fingers lift at 156 ms; macOS's momentum begins `after` ms later and scrolls on for 200 ms.
            for after in [1, gap] {
                for (what, under) in [("⌥ still held", ANYWHERE), ("⌥ let go over a window", OVER_WINDOW)] {
                    let mut run = Run::new();
                    swiped(&run.feed(&cycle(100, 6, (-step(), 0.0), &[ANYWHERE])).desks, 100, "the fingers' swipe");
                    let momentum = cycle(156 + after, 25, (-2.0 * step(), 0.0), &[under]);
                    let out = run.feed(&momentum);
                    assert!(out.desks.is_empty(), "{after} ms after the lift, {what}: macOS's momentum is no swipe: {:?}", out.desks);
                    assert!(out.scroll.is_empty(), "{after} ms after the lift, {what}: nor a scroll: {:?}", out.scroll);
                    // The fingers touch again as soon as the momentum ended: its end is not a lift of fingers.
                    let end = momentum.last().unwrap().0;
                    swiped(&run.feed(&cycle(end + 1, 6, (-step(), 0.0), &[ANYWHERE])).desks, end + 1, "fingers right after the momentum");
                }
            }
            // Begun just past the threshold: fingers again.
            let mut run = Run::new();
            run.feed(&cycle(100, 6, (-step(), 0.0), &[ANYWHERE]));
            swiped(&run.feed(&cycle(156 + gap + 1, 6, (-step(), 0.0), &[ANYWHERE])).desks, 156 + gap + 1, "past the threshold");
        }

        #[test]
        fn the_momentum_filter_stands_alone_for_the_lists() {
            let t0 = Instant::now();
            let at = |ms: u64| t0 + Duration::from_millis(ms);
            let mut m = Momentum::default();
            assert!(m.fingers(TouchPhase::Moved, at(0)), "a wheel's notch, no cycle: the fingers'");
            for (ms, phase) in [(10, TouchPhase::Started), (18, TouchPhase::Moved), (26, TouchPhase::Ended)] {
                assert!(m.fingers(phase, at(ms)), "the first cycle is the fingers': {phase:?}");
            }
            let gap = MOMENTUM_AFTER_MS;
            let coast = [(26 + gap, TouchPhase::Started), (26 + gap + 8, TouchPhase::Moved), (26 + gap + 300, TouchPhase::Ended)];
            for (ms, phase) in coast {
                assert!(!m.fingers(phase, at(ms)), "begun {gap} ms after the lift: macOS's momentum, {phase:?} at {ms}");
            }
            for (ms, phase) in [(26 + gap + 301, TouchPhase::Started), (26 + gap + 309, TouchPhase::Moved)] {
                assert!(m.fingers(phase, at(ms)), "fingers again right after the momentum: {phase:?}");
            }
        }

        #[test]
        fn the_momentum_threshold_is_one_number_of_about_50_ms() {
            assert!((30..=100).contains(&MOMENTUM_AFTER_MS), "{MOMENTUM_AFTER_MS} ms");
        }
    }

    /// T48, the observer of T37d: winit does not mark macOS's
    /// momentum, and it comes as a cycle of its own, like a new gesture.
    /// What the fingers did is told for the lists the Mac scrolls itself:
    /// where a gesture begins (the list under the pointer is chosen again)
    /// and what is macOS's momentum (the lists coast themselves).
    mod t48 {
        use super::*;
        use std::time::Duration;

        const SCALE: f64 = 2.0;
        const OVER_WINDOW: Under = Under { option: false, bare: false, desks: true };

        fn px(y: f64) -> MouseScrollDelta {
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, y * SCALE))
        }

        struct Run {
            t0: Instant,
            pointer: Pointer,
            fingers: Fingers,
        }

        impl Run {
            fn new() -> Self {
                let t0 = Instant::now();
                Self { t0, pointer: Pointer::new(t0), fingers: Fingers::default() }
            }

            /// An event at `ms`: what it is for, and what the fingers did.
            fn feed(&mut self, ms: u64, delta: MouseScrollDelta, phase: TouchPhase) -> (Wheel, Gesture) {
                let w = self.fingers.wheel(&self.pointer, delta, phase, SCALE, OVER_WINDOW, self.t0 + Duration::from_millis(ms));
                (w, self.fingers.gesture())
            }

            /// A cycle up and down over a window: began at `from`, three
            /// moves 8 ms apart, ended; each event's answer and gesture.
            fn cycle(&mut self, from: u64) -> Vec<(TouchPhase, Wheel, Gesture)> {
                let events = [(0, 0.0, TouchPhase::Started), (8, 6.0, TouchPhase::Moved), (16, 6.0, TouchPhase::Moved), (24, 6.0, TouchPhase::Moved), (32, 0.0, TouchPhase::Ended)];
                events
                    .into_iter()
                    .map(|(at, y, phase)| {
                        let (w, g) = self.feed(from + at, px(y), phase);
                        (phase, w, g)
                    })
                    .collect()
            }
        }

        #[test]
        fn a_gesture_says_where_it_begins() {
            let mut run = Run::new();
            for (phase, w, g) in run.cycle(100) {
                assert!(matches!(w, Wheel::Scroll(_)), "{phase:?}: scroll, as before: {w:?}");
                assert!(!g.momentum, "{phase:?}: the fingers' own");
                assert_eq!(g.began, phase == TouchPhase::Started, "{phase:?}: only its start begins a gesture");
            }
            // A wheel's notch is no cycle of the fingers, nor momentum.
            let (_, g) = run.feed(1000, MouseScrollDelta::LineDelta(0.0, -1.0), TouchPhase::Moved);
            assert!(!g.momentum, "a notch: {g:?}");
            // The next touch, long after: a new gesture.
            let again = run.cycle(2000);
            assert!(again[0].2.began, "the fingers again: {:?}", again[0].2);
        }

        #[test]
        fn macos_momentum_after_a_scroll_is_marked() {
            let mut run = Run::new();
            run.cycle(100);
            // The fingers lifted at 132 ms; macOS's momentum begins right after.
            let momentum = run.cycle(132 + MOMENTUM_AFTER_MS);
            for (phase, w, g) in &momentum {
                assert!(matches!(w, Wheel::Scroll(_)), "{phase:?}: it still scrolls a window that comes by its pixels, as before: {w:?}");
                assert!(g.momentum, "{phase:?}: macOS's momentum is marked: {g:?}");
                assert!(!g.began, "{phase:?}: and begins no gesture (the list stays): {g:?}");
            }
            // Fingers right after it: their own gesture, not momentum.
            let end = 132 + MOMENTUM_AFTER_MS + 32;
            let fingers = run.cycle(end + 1);
            assert!(fingers[0].2.began && !fingers[0].2.momentum, "{:?}", fingers[0].2);
            assert!(fingers.iter().all(|(_, _, g)| !g.momentum), "the fingers' own: {fingers:?}");
        }
    }
}
