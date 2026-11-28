// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Gesture physics, in closed form so a missed frame lands where it
//! would have anyway: momentum dying away after a flick, and where it
//! would come to rest ([`Decay`]), the rubber band past an edge
//! ([`RubberBand`]: a list's, a desktop strip's), the spring that brings
//! an overscrolled list back ([`Bounce`]) and a wheel's catch-up to where
//! its notches aimed ([`approach`]).
//!
//! Taken from: UIScrollView's deceleration (speed keeps 0.998 of itself
//! per millisecond, `.normal`) and its rubber band `(1 − 1/(x·c/d + 1))·d`
//! with c = 0.55, as reconstructed in
//! <https://github.com/super-ultra/ScrollMechanics> (`DecelerationTimingParameters`,
//! `RubberBand`); the bounce is that project's critically damped spring of
//! stiffness 100, which is also GTK 4's overshoot (`OVERSHOOT_FRICTION` 20
//! in `gtkscrolledwindow.c`, `gtkkineticscrolling.c`: y'' = −m·y' − m²/4·y).
//! The touchpad's deceleration for a swipe's end point is GNOME Shell's
//! and niri's `DECELERATION_TOUCHPAD` (js/ui/swipeTracker.js,
//! src/input/swipe_tracker.rs), the projection Apple's (WWDC 2018,
//! «Designing Fluid Interfaces»); the desktop strip's band is niri's
//! `RubberBand` (src/rubber_band.rs) — the same curve as UIScrollView's.

/// Momentum that dies away: per millisecond the speed keeps `rate` of
/// itself (UIScrollView's `decelerationRate`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Decay {
    pub rate: f32,
}

impl Decay {
    /// UIScrollView's `.normal`: a flick of 2000 px/s travels about 1000 px
    /// and its speed halves every 350 ms.
    pub const NORMAL: Decay = Decay { rate: 0.998 };
    /// A swipe on a touchpad (GNOME's and niri's `DECELERATION_TOUCHPAD`):
    /// a flick of 3 desktops a second would coast about one more.
    pub const TOUCHPAD: Decay = Decay { rate: 0.997 };

    /// The exponent per second: v(t) = v₀·e^(k·t), k < 0.
    fn k(self) -> f32 {
        1000.0 * self.rate.clamp(1e-6, 1.0 - 1e-6).ln()
    }

    /// The speed `t` seconds after setting off at `v0`.
    pub fn velocity(self, v0: f32, t: f32) -> f32 {
        v0 * (self.k() * t).exp()
    }

    /// How far it went in `t` seconds from `v0`.
    pub fn offset(self, v0: f32, t: f32) -> f32 {
        let k = self.k();
        v0 * ((k * t).exp() - 1.0) / k
    }

    /// How far it goes in all from `v0`: where it comes to rest.
    pub fn distance(self, v0: f32) -> f32 {
        -v0 / self.k()
    }

    /// Where something at `at` going at `v0` comes to rest: the end point
    /// a released gesture aims at.
    pub fn projected(self, at: f32, v0: f32) -> f32 {
        at + self.distance(v0)
    }
}

/// How hard something resists being pulled past its edge, and the most
/// it ever gives: `(1 − 1/(x·c/d + 1))·d` for a pull of `x` with
/// stiffness `c` and `d` = `limit` of the length (UIScrollView's and
/// niri's curve: one to one at first, never more than `d`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RubberBand {
    pub stiffness: f32,
    /// The most it gives, as a part of the length it is given.
    pub limit: f32,
}

impl RubberBand {
    /// A list pulled past its end: UIScrollView's, giving up to the view's length.
    pub const LIST: RubberBand = RubberBand { stiffness: 0.55, limit: 1.0 };
    /// A desktop strip pulled past its first or last desktop or past the
    /// neighbours of the one it started on: niri's workspace swipe, up to
    /// 6 % of a desktop.
    pub const DESK: RubberBand = RubberBand { stiffness: 0.5, limit: 0.06 };

    /// What a pull of `stretch` past an edge shows of it, on something
    /// `len` long (at least 1: a pixel, a desktop; a view not laid out yet
    /// is 0 long). Signed like `stretch`.
    pub fn band(self, stretch: f32, len: f32) -> f32 {
        let d = self.limit * len.max(1.0);
        stretch.signum() * (1.0 - 1.0 / (stretch.abs() * self.stiffness / d + 1.0)) * d
    }

    /// The pull that shows `shown` past the edge ([`Self::band`]'s
    /// inverse): a finger catching something overstretched goes on from there.
    pub fn stretch(self, shown: f32, len: f32) -> f32 {
        let d = self.limit * len.max(1.0);
        // Shown is always under `d`; just short of it is a very long pull.
        let s = (shown.abs() / d).min(1.0 - 1e-4);
        shown.signum() * (1.0 / (1.0 - s) - 1.0) * d / self.stiffness
    }

    /// `x` kept within `min..=max`, giving past them, on something `len` long.
    pub fn clamp(self, x: f32, min: f32, max: f32, len: f32) -> f32 {
        let k = x.clamp(min, max);
        k + self.band(x - k, len)
    }
}

/// A critically damped spring bringing `x` back to 0, solved exactly:
/// x(t) = e^(−ω·t)·(x₀ + (v₀ + ω·x₀)·t).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounce {
    x0: f32,
    v0: f32,
    t: f32,
}

/// The bounce's natural frequency, 1/s: stiffness 100 (ScrollMechanics'
/// bounce, GTK's overshoot friction 20 = 2ω).
const BOUNCE_OMEGA: f32 = 10.0;
/// At rest: under a tenth of a pixel away and slower than a pixel a second.
const BOUNCE_REST: (f32, f32) = (0.1, 1.0);

impl Bounce {
    /// From `x0` past the edge, moving at `v0` px/s (away from it when
    /// signed like `x0`).
    pub fn new(x0: f32, v0: f32) -> Self {
        Self { x0, v0, t: 0.0 }
    }

    pub fn at(&self) -> f32 {
        let w = BOUNCE_OMEGA;
        (-w * self.t).exp() * (self.x0 + (self.v0 + w * self.x0) * self.t)
    }

    pub fn velocity(&self) -> f32 {
        let w = BOUNCE_OMEGA;
        let c2 = self.v0 + w * self.x0;
        (-w * self.t).exp() * (c2 - w * (self.x0 + c2 * self.t))
    }

    /// Advance by `dt` seconds. Returns `true` while still moving; at rest
    /// it is at 0.
    pub fn step(&mut self, dt: f32) -> bool {
        self.t += dt.max(0.0);
        let moving = self.at().abs() >= BOUNCE_REST.0 || self.velocity().abs() >= BOUNCE_REST.1;
        if !moving {
            *self = Self::new(0.0, 0.0);
        }
        moving
    }
}

/// How much of `left` to go is covered in `dt` seconds when closing in
/// on a target exponentially with time constant `tau` (a wheel's smooth
/// scroll): the same however the time is cut into frames.
pub fn approach(left: f32, dt: f32, tau: f32) -> f32 {
    left * (1.0 - (-dt.max(0.0) / tau.max(1e-4)).exp())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flick_goes_as_far_as_uiscrollview_says_and_frames_do_not_change_it() {
        let d = Decay::NORMAL;
        assert!((d.distance(2000.0) - 999.0).abs() < 1.0, "{}", d.distance(2000.0));
        assert!((d.velocity(2000.0, 0.3466) - 1000.0).abs() < 2.0, "halves in ~350 ms");
        // Stepped in frames of any length it is where it would be at once.
        let (mut x, mut v) = (0.0f32, 2000.0f32);
        for _ in 0..30 {
            x += d.offset(v, 1.0 / 60.0);
            v = d.velocity(v, 1.0 / 60.0);
        }
        assert!((x - d.offset(2000.0, 0.5)).abs() < 0.05, "{x}");
        assert!(d.offset(-500.0, 10.0) < 0.0 && (d.offset(-500.0, 100.0) - d.distance(-500.0)).abs() < 1e-3);
    }

    #[test]
    fn the_rubber_band_gives_less_and_less_and_its_inverse_finds_the_pull() {
        let (band, dim) = (RubberBand::LIST, 600.0);
        assert!((band.band(1.0, dim) - 0.55).abs() < 0.01, "a little at first");
        let (a, b) = (band.band(100.0, dim), band.band(200.0, dim));
        assert!(a < 100.0 && b < 2.0 * a && b > a, "{a} {b}");
        assert!(band.band(1e7, dim) < dim, "never more than the view");
        assert_eq!(band.band(-100.0, dim), -a, "either edge");
        assert_eq!(band.band(0.0, dim), 0.0);
        for s in [-900.0, -40.0, 0.0, 3.0, 250.0, 5000.0] {
            let back = band.stretch(band.band(s, dim), dim);
            assert!((back - s).abs() < s.abs() * 1e-3 + 1e-3, "{s} → {back}");
        }
    }

    #[test]
    fn the_desk_band_is_niris_and_clamps_between_neighbours() {
        let band = RubberBand::DESK;
        // niri: (1 − 1/(x·0.5/0.06 + 1))·0.06.
        assert!((band.band(0.1, 1.0) - (1.0 - 1.0 / (0.1 * 0.5 / 0.06 + 1.0)) * 0.06).abs() < 1e-6);
        assert_eq!(band.clamp(1.5, 0.0, 3.0, 1.0), 1.5);
        let (a, b, c) = (band.clamp(3.1, 0.0, 3.0, 1.0) - 3.0, band.clamp(3.5, 0.0, 3.0, 1.0) - 3.0, band.clamp(13.0, 0.0, 3.0, 1.0) - 3.0);
        assert!(0.0 < a && a < b && b < c && c < 0.06, "{a} {b} {c}");
        assert!((band.clamp(-0.5, 0.0, 3.0, 1.0) + b).abs() < 1e-6, "the same on the other side");
    }

    #[test]
    fn a_swipe_coasts_a_third_of_a_second_of_its_speed() {
        assert!((Decay::TOUCHPAD.projected(1.0, 3.0) - (1.0 + 3.0 / 3.0045)).abs() < 1e-3);
        assert_eq!(Decay::TOUCHPAD.projected(2.0, 0.0), 2.0);
    }

    #[test]
    fn the_bounce_comes_back_without_overshoot_and_rests_at_zero() {
        let mut b = Bounce::new(80.0, 0.0);
        let mut least = f32::MAX;
        let mut t = 0.0;
        while b.step(1.0 / 60.0) {
            least = least.min(b.at());
            t += 1.0 / 60.0;
            assert!(t < 2.0, "it comes to rest");
        }
        assert!(least > -0.01, "critically damped: never past the edge, {least}");
        assert!(t > 0.4 && t < 1.2, "back in about half a second: {t}");
        assert_eq!(b.at(), 0.0);
    }

    #[test]
    fn a_flick_into_the_edge_goes_out_and_comes_back() {
        let mut b = Bounce::new(0.0, 2000.0);
        let mut peak = 0.0f32;
        while b.step(1.0 / 120.0) {
            peak = peak.max(b.at());
        }
        // e^-1·v/ω at t = 1/ω.
        assert!((peak - 2000.0 / (BOUNCE_OMEGA * std::f32::consts::E)).abs() < 1.0, "{peak}");
    }

    #[test]
    fn approach_is_the_same_in_one_step_or_many() {
        let once = approach(15.0, 0.1, 0.05);
        let mut left = 15.0;
        for _ in 0..10 {
            left -= approach(left, 0.01, 0.05);
        }
        assert!((15.0 - left - once).abs() < 1e-3);
        assert_eq!(approach(15.0, 0.0, 0.05), 0.0);
        assert!(approach(15.0, 10.0, 0.05) > 14.999);
    }
}
