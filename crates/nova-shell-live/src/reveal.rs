// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A new theme opening over the old one, with no time or GPU in it: a
//! circle grows from the middle of what was pressed, from half its smaller
//! side to the screen's far corner, in 420 ms speeding up (the kit's
//! «Круговое раскрытие», `cubic-bezier(.55, .085, .68, .53)`); a theme the
//! clock changes opens from the middle of the screen in 900 ms. With less
//! motion the old theme just dissolves in 200 ms. The compositor draws it
//! with its `reveal` shader (`nova-comp/src/chrome/reveal/`), Remote
//! Navision's client over its own last frame.

use nova_anim::CubicBezier;

/// The kit's curve: slow out of the button, fast to the corners.
const CURVE: CubicBezier = CubicBezier { x1: 0.55, y1: 0.085, x2: 0.68, y2: 0.53 };
/// A theme picked by hand.
pub const PICKED: f32 = 0.42;
/// A theme the clock changes (sunset, sunrise).
pub const AUTO: f32 = 0.9;
/// The dissolve with less motion.
const DISSOLVE: f32 = 0.2;

/// Where the new theme opens from, in the shared logical space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Origin {
    pub x: f32,
    pub y: f32,
    /// The circle's first radius: half the pressed thing's smaller side.
    pub r0: f32,
}

/// What of the old frame is still drawn over the new one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mask {
    /// Everything outside this circle (the output's coordinates).
    Circle { x: f32, y: f32, radius: f32 },
    /// All of it, this opaque.
    Fade(f32),
}

/// One theme change opening on every output.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reveal {
    origin: Origin,
    secs: f32,
    elapsed: f32,
    circle: bool,
}

impl Reveal {
    /// Opening from `origin` in `secs`; without `motion`, a dissolve.
    pub fn new(origin: Origin, secs: f32, motion: bool) -> Self {
        Self { origin, secs: if motion { secs } else { DISSOLVE }, elapsed: 0.0, circle: motion }
    }

    /// Move on by `dt` seconds. True while it opens.
    pub fn step(&mut self, dt: f32) -> bool {
        self.elapsed = (self.elapsed + dt.max(0.0)).min(self.secs);
        !self.is_done()
    }

    pub fn is_done(&self) -> bool {
        self.elapsed >= self.secs
    }

    /// What of the old frame an output whose screen is at `screen` (x, y,
    /// w, h in the shared space) still draws.
    pub fn mask(&self, screen: (f32, f32, f32, f32)) -> Mask {
        let t = (self.elapsed / self.secs.max(1e-3)).clamp(0.0, 1.0);
        if !self.circle {
            return Mask::Fade(1.0 - t);
        }
        let (x, y) = (self.origin.x - screen.0, self.origin.y - screen.1);
        let far = far_corner((x, y), (screen.2, screen.3));
        let r0 = self.origin.r0.min(far);
        Mask::Circle { x, y, radius: r0 + (far - r0) * CURVE.at(t) }
    }
}

/// How far the farthest corner of a `size` screen is from `at` (its coordinates).
fn far_corner((x, y): (f32, f32), (w, h): (f32, f32)) -> f32 {
    let (dx, dy) = (x.max(w - x), y.max(h - y));
    dx.hypot(dy)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (f32, f32, f32, f32) = (0.0, 0.0, 1920.0, 1080.0);
    const BUTTON: Origin = Origin { x: 1500.0, y: 300.0, r0: 14.0 };

    fn radius(m: Mask) -> f32 {
        match m {
            Mask::Circle { radius, .. } => radius,
            Mask::Fade(_) => panic!("a dissolve: {m:?}"),
        }
    }

    #[test]
    fn the_circle_grows_from_the_button_to_the_far_corner_in_420_ms_speeding_up() {
        let mut r = Reveal::new(BUTTON, PICKED, true);
        assert_eq!(r.mask(SCREEN), Mask::Circle { x: 1500.0, y: 300.0, radius: 14.0 });
        let far = 1500.0f32.hypot(780.0);
        let mut radii = vec![14.0];
        for _ in 0..25 {
            assert!(r.step(1.0 / 60.0));
            radii.push(radius(r.mask(SCREEN)));
        }
        let steps: Vec<f32> = radii.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(steps.iter().all(|&d| d > 0.0), "it only grows: {radii:?}");
        assert!(steps[0] * 4.0 < steps[24], "slow out of the button, fast to the corners: {steps:?}");
        assert!(!r.step(1.0 / 60.0) && r.is_done(), "done by 420 ms");
        assert!((radius(r.mask(SCREEN)) - far).abs() < 0.01, "the far corner, top left");
    }

    #[test]
    fn halfway_through_its_time_it_has_not_gone_halfway() {
        let mut r = Reveal::new(BUTTON, PICKED, true);
        r.step(0.21);
        let far = 1500.0f32.hypot(780.0);
        let half = radius(r.mask(SCREEN));
        assert!(half > 0.2 * far && half < 0.45 * far, "{half} of {far}");
    }

    #[test]
    fn every_output_opens_from_the_same_point_in_its_own_coordinates() {
        let mut r = Reveal::new(BUTTON, PICKED, true);
        r.step(0.1);
        let right = (1920.0, 0.0, 1280.0, 1024.0);
        let Mask::Circle { x, y, radius } = r.mask(right) else { panic!() };
        assert_eq!((x, y), (-420.0, 300.0), "left of that screen");
        r.step(1.0);
        let Mask::Circle { radius: end, .. } = r.mask(right) else { panic!() };
        assert!(radius < end && (end - 1700.0f32.hypot(724.0)).abs() < 0.01, "to its own far corner: {end}");
    }

    #[test]
    fn with_less_motion_the_old_theme_dissolves_in_200_ms() {
        let mut r = Reveal::new(BUTTON, AUTO, false);
        assert_eq!(r.mask(SCREEN), Mask::Fade(1.0));
        r.step(0.1);
        assert_eq!(r.mask(SCREEN), Mask::Fade(0.5));
        assert!(!r.step(0.1));
        assert_eq!(r.mask(SCREEN), Mask::Fade(0.0));
    }
}
