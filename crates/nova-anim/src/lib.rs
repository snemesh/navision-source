// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Spring animations driven by frame time.
//!
//! Springs are described the way designers describe them: `response` is the
//! period of the undamped oscillation in seconds, `damping` is the damping ratio
//! (1.0 = critically damped, no overshoot). Values advance only when the
//! compositor renders a frame, so an idle desktop costs nothing. What a
//! spring would overshoot (light, colour, opacity) eases on a [`Tween`].
//! Modules pick a named [`Role`] rather than numbers of their own.
//!
//! The model is SwiftUI's `Spring(duration:bounce:)`: `response` is its
//! `duration`, `damping` is `1 - bounce` ([`Spring::new`]), so a spring
//! named here and one in Apple's documentation are the same motion.
//!
//! How far a motion goes between two moments is [`clock`]'s to say: every
//! step's `dt` comes from there, so a test can slow all motion at once.

pub mod clock;
mod decay;
mod fling;
mod role;
pub mod scroll;
mod tween;

pub use decay::{approach, Bounce, Decay, RubberBand};
pub use fling::Tracker;
pub use role::{Fade, Role};
pub use tween::{CubicBezier, Tween};

/// Spring parameters (mass = 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    pub response: f32,
    pub damping: f32,
}

impl Spring {
    /// SwiftUI's `Spring(duration:bounce:)`: `duration` the perceptual
    /// pace in seconds, `bounce` from 0 (none, critically damped) up to
    /// 1; below 0 it is overdamped, as Apple maps it.
    pub const fn new(duration: f32, bounce: f32) -> Spring {
        let damping = if bounce >= 0.0 { 1.0 - bounce } else { 1.0 / (1.0 + bounce) };
        Spring { response: duration, damping }
    }

    /// Most shapes moving: SwiftUI's `.snappy` paced to 0.35 s (bounce 0.14).
    pub const STANDARD: Spring = Spring { response: 0.35, damping: 0.86 };
    /// Small things popping in: 0.22 s, bounce 0.1.
    pub const SNAPPY: Spring = Spring { response: 0.22, damping: 0.9 };
    /// Short and firm: a button going in as it is pressed, a focus ring.
    pub const FOCUS: Spring = Spring { response: 0.18, damping: 0.9 };
    /// Springy, about 8 % overshoot: a button let go, a round button turned on.
    pub const BOUNCE: Spring = Spring { response: 0.28, damping: 0.62 };
    /// Closing and going back, without overshoot: the dock sliding away.
    pub const EXIT: Spring = Spring { response: 0.24, damping: 1.0 };
    /// A shape growing into another, a little overshoot: the control centre
    /// out of its pill, a tile into its sheet.
    pub const MORPH: Spring = Spring { response: 0.42, damping: 0.80 };
    /// A chosen segment's plate sliding to the next choice, about 0.22 s
    /// with a whisker of overshoot.
    pub const SEGMENT: Spring = Spring { response: 0.30, damping: 0.82 };
    /// A window flying into the dock: SwiftUI's `.smooth` at 0.36 s, no
    /// bounce, so it sinks into its icon and stays (macOS: about 0.4 s).
    pub const MINIMIZE: Spring = Spring::new(0.36, 0.0);
    /// Back out of the dock onto its place, a little quicker: `.smooth` at 0.3 s.
    pub const RESTORE: Spring = Spring::new(0.3, 0.0);
    /// A whole desktop sliding to the next, or after a swipe's finger:
    /// `.smooth` at 0.26 s, no bounce — all but there in about 0.3 s, as
    /// macOS Spaces; a flick lands and a pull past the edge comes back
    /// without wobbling.
    pub const DESK: Spring = Spring::new(0.26, 0.0);
    /// Something sinking out of the way unhurried: `.smooth` at 0.4 s.
    pub const SETTLE: Spring = Spring::new(0.4, 0.0);

    fn stiffness(self) -> f32 {
        let w = std::f32::consts::TAU / self.response.max(1e-3);
        w * w
    }

    fn friction(self) -> f32 {
        4.0 * std::f32::consts::PI * self.damping / self.response.max(1e-3)
    }
}

/// Largest integration step; keeps stiff springs stable at low frame rates.
const MAX_STEP: f32 = 1.0 / 240.0;

/// The longest time one [`Animated::step`] walks through in [`MAX_STEP`]s;
/// past it the value is at rest on its target at once. Why: a window
/// hidden for a day and a half steps by 130 000 s, where an `f32` no
/// longer changes when a step is taken off it and the walk never ends
/// (and a day of steps before that would hold the frame for seconds).
/// What it cuts: nothing seen, every spring here rests within a second or
/// two, and nobody watched the time skipped.
const LONGEST: f32 = 30.0;
const REST_EPS: f32 = 0.01;

/// A single animated scalar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Animated {
    /// How far from its target it is. Kept as that and not as where it is:
    /// far from 0 (x = 2300 on a 4K screen) an f32 moves in steps of a
    /// quarter of a thousandth, and the last slow steps of a spring are
    /// smaller than that — kept as a place, it stopped short of its target
    /// still moving, and never came to rest.
    offset: f32,
    velocity: f32,
    target: f32,
    spring: Spring,
    /// Closer than this to its target, and slower than `rest_speed` per
    /// second, it is at rest.
    rest: f32,
    rest_speed: f32,
}

impl Animated {
    pub fn new(value: f32, spring: Spring) -> Self {
        Self { offset: 0.0, velocity: 0.0, target: value, spring, rest: REST_EPS, rest_speed: REST_EPS }
    }

    /// At rest within `eps` of its target instead of 0.01: a share of a
    /// long way (0 to 1 over a window's flight) rests within half a pixel,
    /// once it would cover no more than that in a tenth of a second.
    pub fn with_rest(mut self, eps: f32) -> Self {
        self.rest = eps.max(f32::EPSILON);
        self.rest_speed = self.rest * 10.0;
        self
    }

    pub fn value(&self) -> f32 {
        self.target + self.offset
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    /// How fast it moves now, per second: what a segment's plate stretches by.
    pub fn velocity(&self) -> f32 {
        self.velocity
    }

    pub fn set_target(&mut self, target: f32) {
        self.offset += self.target - target;
        self.target = target;
    }

    /// Move on another spring from here on, keeping the current speed: a
    /// button goes in on [`Spring::FOCUS`] and comes back on [`Spring::BOUNCE`].
    pub fn set_spring(&mut self, spring: Spring) {
        self.spring = spring;
    }

    /// Set off at `velocity` per second: a motion that takes over from
    /// another goes on at the speed that one had.
    pub fn with_velocity(mut self, velocity: f32) -> Self {
        self.velocity = velocity;
        self
    }

    /// Go on at `velocity` per second from here: a swipe hands the
    /// finger's speed over as it lets go, an edge kicks it back.
    pub fn set_velocity(&mut self, velocity: f32) {
        self.velocity = velocity;
    }

    /// Shift where it is by `by`, keeping its target and its speed: a
    /// window moved again on its way glides on from where it is drawn.
    pub fn displace(&mut self, by: f32) {
        self.offset += by;
    }

    /// Jump to a value without animating (e.g. while the user drags a window).
    pub fn snap(&mut self, value: f32) {
        self.offset = 0.0;
        self.target = value;
        self.velocity = 0.0;
    }

    pub fn is_settled(&self) -> bool {
        self.offset.abs() < self.rest && self.velocity.abs() < self.rest_speed
    }

    /// Advance by `dt` seconds. Returns `true` while still moving.
    pub fn step(&mut self, dt: f32) -> bool {
        if self.is_settled() {
            self.offset = 0.0;
            self.velocity = 0.0;
            return false;
        }
        let (k, c) = (self.spring.stiffness(), self.spring.friction());
        let mut left = dt.max(0.0);
        if left > LONGEST {
            self.offset = 0.0;
            self.velocity = 0.0;
            return false;
        }
        while left > 0.0 {
            let h = left.min(MAX_STEP);
            let accel = -k * self.offset - c * self.velocity;
            self.velocity += accel * h;
            self.offset += self.velocity * h;
            left -= h;
        }
        if self.is_settled() {
            self.offset = 0.0;
            self.velocity = 0.0;
            return false;
        }
        true
    }
}

/// Axis-aligned rectangle in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Whether the point is in it: its left and top edges are, its right
    /// and bottom ones are the next rectangle's.
    pub fn contains(self, (x, y): (f32, f32)) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

/// An animated rectangle: window geometry moving and resizing on a spring.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimatedRect {
    x: Animated,
    y: Animated,
    w: Animated,
    h: Animated,
}

impl AnimatedRect {
    pub fn new(r: RectF, spring: Spring) -> Self {
        Self {
            x: Animated::new(r.x, spring),
            y: Animated::new(r.y, spring),
            w: Animated::new(r.w, spring),
            h: Animated::new(r.h, spring),
        }
    }

    pub fn current(&self) -> RectF {
        RectF::new(self.x.value(), self.y.value(), self.w.value(), self.h.value())
    }

    /// How fast each side moves now, per second.
    pub fn velocity(&self) -> RectF {
        RectF::new(self.x.velocity(), self.y.velocity(), self.w.velocity(), self.h.velocity())
    }

    pub fn target(&self) -> RectF {
        RectF::new(self.x.target(), self.y.target(), self.w.target(), self.h.target())
    }

    pub fn set_target(&mut self, r: RectF) {
        self.x.set_target(r.x);
        self.y.set_target(r.y);
        self.w.set_target(r.w);
        self.h.set_target(r.h);
    }

    /// Move on another spring from here on, keeping the current speed.
    pub fn set_spring(&mut self, spring: Spring) {
        self.x.set_spring(spring);
        self.y.set_spring(spring);
        self.w.set_spring(spring);
        self.h.set_spring(spring);
    }

    pub fn snap(&mut self, r: RectF) {
        self.x.snap(r.x);
        self.y.snap(r.y);
        self.w.snap(r.w);
        self.h.snap(r.h);
    }

    pub fn step(&mut self, dt: f32) -> bool {
        // Non-short-circuiting `|` so every axis advances.
        self.x.step(dt) | self.y.step(dt) | self.w.step(dt) | self.h.step(dt)
    }

    pub fn is_settled(&self) -> bool {
        self.x.is_settled() && self.y.is_settled() && self.w.is_settled() && self.h.is_settled()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(a: &mut Animated, secs: f32) -> f32 {
        let mut peak = a.value();
        let mut t = 0.0;
        while t < secs {
            a.step(1.0 / 60.0);
            peak = peak.max(a.value());
            t += 1.0 / 60.0;
        }
        peak
    }

    #[test]
    fn a_step_over_days_ends_at_rest() {
        // A spring left in flight while its window was hidden for a day and
        // a half: an f32 of 131072 s and more does not change when 1/240 s
        // is taken off it, and the walk through the time never ended.
        for dt in [131_072.0, 400_000.0, f32::INFINITY] {
            let mut a = Animated::new(0.0, Spring::BOUNCE);
            a.set_target(100.0);
            assert!(!a.step(dt), "at rest after {dt} s");
            assert_eq!(a.value(), 100.0);
        }
        let mut a = Animated::new(0.0, Spring::BOUNCE);
        a.set_target(100.0);
        assert!(a.step(1.0 / 60.0), "an ordinary frame still moves");
        a.step(f32::NAN);
        assert!(a.value().is_finite(), "no time is no step");
    }

    #[test]
    fn far_from_zero_it_still_comes_to_rest() {
        // Live and headless, 2026-11-01: the control centre's «Фокус» sheet
        // on a 4K screen (its tile at x ≈ 2294) never settled going back
        // into the tile: 60 empty frames a second, the panel deaf to clicks.
        for spring in [Spring::STANDARD, Spring::SNAPPY, Spring::MORPH, Spring::EXIT, Spring::FOCUS, Spring::SEGMENT] {
            for (from, to) in [(1994.0, 2294.0), (2214.0, 2294.0), (3500.0, 3000.0), (3500.0, 3800.0)] {
                for dt in [1.0 / 60.0, 1.0 / 144.0, 1.0 / 240.0] {
                    let mut a = Animated::new(from, spring);
                    a.set_target(to);
                    let mut t = 0.0;
                    while a.step(dt) {
                        t += dt;
                        assert!(t < 5.0, "{spring:?} from {from} to {to} at {dt}: still at {} going {}", a.value(), a.velocity());
                    }
                    assert_eq!(a.value(), to);
                }
            }
        }
    }

    #[test]
    fn reaches_target_and_settles() {
        let mut a = Animated::new(0.0, Spring::STANDARD);
        a.set_target(100.0);
        run(&mut a, 2.0);
        assert!(a.is_settled());
        assert_eq!(a.value(), 100.0);
        assert!(!a.step(1.0 / 60.0), "settled spring must report idle");
    }

    #[test]
    fn critical_damping_does_not_overshoot() {
        let mut a = Animated::new(0.0, Spring { response: 0.3, damping: 1.0 });
        a.set_target(100.0);
        let peak = run(&mut a, 2.0);
        assert!(peak <= 100.0 + REST_EPS, "peak {peak}");
    }

    #[test]
    fn underdamped_overshoots_slightly() {
        let mut a = Animated::new(0.0, Spring::STANDARD);
        a.set_target(100.0);
        let peak = run(&mut a, 2.0);
        assert!(peak > 100.0 && peak < 105.0, "peak {peak}");
    }

    #[test]
    fn stable_at_low_frame_rate() {
        let mut a = Animated::new(0.0, Spring::SNAPPY);
        a.set_target(1000.0);
        for _ in 0..40 {
            a.step(0.1);
            assert!(a.value().is_finite() && a.value().abs() < 2000.0);
        }
        assert!(a.is_settled());
    }

    #[test]
    fn the_kits_springs_settle_as_its_table_says() {
        // FOCUS goes in without overshoot to speak of; BOUNCE overshoots ~8 %.
        let mut focus = Animated::new(0.0, Spring::FOCUS);
        focus.set_target(1.0);
        let peak = run(&mut focus, 1.0);
        assert!(focus.is_settled() && peak < 1.002, "FOCUS peak {peak}");
        let mut bounce = Animated::new(0.0, Spring::BOUNCE);
        bounce.set_target(1.0);
        let peak = run(&mut bounce, 2.0);
        assert!(bounce.is_settled() && peak > 1.06 && peak < 1.1, "BOUNCE peak {peak}");
        // EXIT goes without overshoot, all but there by the kit's 300 ms.
        let mut exit = Animated::new(0.0, Spring::EXIT);
        exit.set_target(1.0);
        let at = run(&mut exit, 0.3);
        assert!(at > 0.99 && at < 1.0, "EXIT at 300 ms {at}");
        let peak = run(&mut exit, 0.5);
        assert!(exit.is_settled() && peak <= 1.0, "EXIT peak {peak}");
    }

    #[test]
    fn a_segment_slides_most_of_the_way_in_a_fifth_of_a_second() {
        let mut a = Animated::new(0.0, Spring::SEGMENT);
        a.set_target(100.0);
        a.step(0.05);
        assert!(a.velocity() > 0.0, "on its way");
        let at = run(&mut a, 0.17);
        assert!(at > 90.0, "{at} at 220 ms");
        let peak = run(&mut a, 1.0);
        assert!(a.is_settled() && peak > 100.0 && peak < 103.0, "a whisker over: {peak}");
        assert_eq!(a.velocity(), 0.0);
    }

    #[test]
    fn another_spring_takes_over_at_the_same_speed() {
        // A button pressed and let go halfway in: it turns back without a jump.
        let mut a = Animated::new(0.0, Spring::FOCUS);
        a.set_target(1.0);
        a.step(0.04);
        let (at, v) = (a.value(), a.velocity);
        assert!(at > 0.0 && v > 0.0);
        a.set_spring(Spring::BOUNCE);
        a.set_target(0.0);
        assert_eq!((a.value(), a.velocity), (at, v));
        a.step(1.0 / 240.0);
        assert!(a.value() > at, "still going in for a moment");
        run(&mut a, 2.0);
        assert_eq!(a.value(), 0.0);
    }

    #[test]
    fn swiftui_springs_map_as_apple_documents_them() {
        // Apple's `Spring` page: duration 0.5, bounce 0.3 is stiffness
        // 157.9 and damping 17.6 for a mass of 1.
        let s = Spring::new(0.5, 0.3);
        assert!((s.stiffness() - 157.9).abs() < 0.1, "{}", s.stiffness());
        assert!((s.friction() - 17.6).abs() < 0.05, "{}", s.friction());
        assert_eq!(Spring::new(0.4, 0.0).damping, 1.0, ".smooth is critically damped");
        assert!(Spring::new(0.4, -0.5).damping > 1.0, "a negative bounce overdamps");
    }

    #[test]
    fn displaced_on_its_way_it_keeps_its_speed() {
        let mut a = Animated::new(100.0, Spring::STANDARD);
        a.set_target(0.0);
        a.step(0.05);
        let (at, v) = (a.value(), a.velocity());
        a.displace(40.0);
        assert_eq!((a.value(), a.velocity(), a.target()), (at + 40.0, v, 0.0));
    }

    #[test]
    fn a_flick_hands_its_speed_over() {
        let mut a = Animated::new(0.0, Spring::DESK);
        a.set_velocity(3000.0);
        assert!(!a.is_settled(), "moving at the target is not rest");
        a.step(1.0 / 60.0);
        assert!(a.value() > 0.0, "it goes on the way the finger went");
        while a.step(1.0 / 60.0) {}
        assert_eq!(a.value(), 0.0, "and comes back to its place");
    }

    #[test]
    fn a_finer_rest_waits_for_the_last_half_pixel() {
        let mut coarse = Animated::new(0.0, Spring::MINIMIZE);
        let mut fine = Animated::new(0.0, Spring::MINIMIZE).with_rest(0.5 / 1000.0);
        coarse.set_target(1.0);
        fine.set_target(1.0);
        let (mut tc, mut tf) = (0, 0);
        while coarse.step(1.0 / 60.0) {
            tc += 1;
        }
        while fine.step(1.0 / 60.0) {
            tf += 1;
        }
        assert!(tf > tc && tf < 60, "{tc} then {tf} frames");
    }

    #[test]
    fn rect_animates_all_axes() {
        let mut r = AnimatedRect::new(RectF::new(0.0, 0.0, 100.0, 100.0), Spring::STANDARD);
        let target = RectF::new(50.0, 20.0, 400.0, 300.0);
        r.set_target(target);
        assert!(r.step(1.0 / 60.0));
        for _ in 0..180 {
            r.step(1.0 / 60.0);
        }
        assert!(r.is_settled());
        assert_eq!(r.current(), target);
    }

    #[test]
    fn a_rect_respringing_keeps_its_speed() {
        let mut r = AnimatedRect::new(RectF::new(0.0, 0.0, 100.0, 100.0), Spring::MORPH);
        r.set_target(RectF::new(0.0, 0.0, 500.0, 300.0));
        r.step(0.05);
        let (w, v) = (r.w.value(), r.w.velocity());
        r.set_spring(Spring::EXIT);
        r.set_target(RectF::new(0.0, 0.0, 100.0, 100.0));
        assert_eq!((r.w.value(), r.w.velocity()), (w, v));
    }
}
