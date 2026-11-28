// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Easing in a set time, as a CSS `transition` does: a value goes from
//! where it is to a target along a cubic Bézier curve. For what must not
//! overshoot — light, colour, opacity; shapes move on springs.

/// A CSS `cubic-bezier(x1, y1, x2, y2)` timing curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubicBezier {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

impl CubicBezier {
    /// CSS `ease-out`.
    pub const EASE_OUT: Self = Self { x1: 0.0, y1: 0.0, x2: 0.58, y2: 1.0 };
    /// CSS `ease`: what the kit fades opacity with.
    pub const EASE: Self = Self { x1: 0.25, y1: 0.1, x2: 0.25, y2: 1.0 };
    /// The kit's «Появление»: things coming in, `cubic-bezier(.2, .8, .2, 1)`.
    pub const ENTER: Self = Self { x1: 0.2, y1: 0.8, x2: 0.2, y2: 1.0 };
    /// The kit's «Исчезновение»: things going away, `cubic-bezier(.4, 0, 1, 1)`.
    pub const LEAVE: Self = Self { x1: 0.4, y1: 0.0, x2: 1.0, y2: 1.0 };
    /// CSS `ease-in-out`.
    pub const EASE_IN_OUT: Self = Self { x1: 0.42, y1: 0.0, x2: 0.58, y2: 1.0 };

    /// How far along it is (0 to 1, more for curves that overshoot) when
    /// the share `x` of its time has passed.
    pub fn at(self, x: f32) -> f32 {
        if x <= 0.0 {
            return 0.0;
        }
        if x >= 1.0 {
            return 1.0;
        }
        bezier(self.solve(x), self.y1, self.y2)
    }

    /// The curve's parameter where its time is `x`: Newton's method, and
    /// halving where the slope is too flat for it.
    fn solve(self, x: f32) -> f32 {
        let mut t = x;
        for _ in 0..8 {
            let err = bezier(t, self.x1, self.x2) - x;
            if err.abs() < 1e-6 {
                return t;
            }
            let d = slope(t, self.x1, self.x2);
            if d.abs() < 1e-6 {
                break;
            }
            t = (t - err / d).clamp(0.0, 1.0);
        }
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        t = x;
        for _ in 0..32 {
            let v = bezier(t, self.x1, self.x2);
            if (v - x).abs() < 1e-6 {
                break;
            }
            if v < x { lo = t } else { hi = t }
            t = (lo + hi) / 2.0;
        }
        t
    }
}

/// One coordinate of the curve from 0 through `p1` and `p2` to 1, at `t`.
fn bezier(t: f32, p1: f32, p2: f32) -> f32 {
    let u = 1.0 - t;
    3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t
}

fn slope(t: f32, p1: f32, p2: f32) -> f32 {
    let u = 1.0 - t;
    3.0 * u * u * p1 + 6.0 * u * t * (p2 - p1) + 3.0 * t * t * (1.0 - p2)
}

/// A single value easing to its target in a set time. A new target starts
/// from where the value is now, as an interrupted CSS transition does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tween {
    from: f32,
    to: f32,
    value: f32,
    elapsed: f32,
    duration: f32,
    curve: CubicBezier,
}

impl Tween {
    pub fn new(value: f32) -> Self {
        Self { from: value, to: value, value, elapsed: 0.0, duration: 0.0, curve: CubicBezier::EASE_OUT }
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    /// Head for `to` in `secs` along `curve`; the same target again changes nothing.
    pub fn set_target(&mut self, to: f32, secs: f32, curve: CubicBezier) {
        if to == self.to {
            return;
        }
        if to == self.value {
            self.snap(to);
            return;
        }
        *self = Self { from: self.value, to, value: self.value, elapsed: 0.0, duration: secs.max(0.0), curve };
    }

    /// Jump to a value without easing (reduced motion).
    pub fn snap(&mut self, value: f32) {
        *self = Self::new(value);
    }

    pub fn is_settled(&self) -> bool {
        self.elapsed >= self.duration && self.value == self.to
    }

    /// Advance by `dt` seconds. Returns `true` while still moving.
    pub fn step(&mut self, dt: f32) -> bool {
        if self.is_settled() {
            return false;
        }
        self.elapsed += dt.max(0.0);
        if self.elapsed >= self.duration {
            self.value = self.to;
            return false;
        }
        self.value = self.from + (self.to - self.from) * self.curve.at(self.elapsed / self.duration);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reaching_the_target_midway_does_not_drop_the_overshoot() {
        let mut tween = Tween::new(0.0);
        let curve = CubicBezier { x1: 0.0, y1: 1.0, x2: 1.0, y2: 4.0 / 3.0 };
        tween.set_target(1.0, 1.0, curve);
        assert!(tween.step(0.5));
        assert_eq!(tween.value(), 1.0);
        assert!(!tween.is_settled());
        assert!(tween.step(0.25));
        assert!(tween.value() > 1.0);
        assert!(!tween.step(0.25));
        assert_eq!(tween.value(), 1.0);
    }

    #[test]
    fn ease_out_matches_css() {
        let e = CubicBezier::EASE_OUT;
        assert_eq!((e.at(0.0), e.at(1.0)), (0.0, 1.0));
        // cubic-bezier(0, 0, .58, 1), solved to 1e-9 elsewhere.
        for (x, y) in [(0.1, 0.160572), (0.25, 0.378138), (0.5, 0.684643), (0.75, 0.906535), (0.9, 0.982973)] {
            assert!((e.at(x) - y).abs() < 1e-4, "at({x}) = {} ≠ {y}", e.at(x));
        }
    }

    #[test]
    fn a_tween_eases_in_its_time_and_stops() {
        let mut light = Tween::new(0.0);
        light.set_target(1.0, 0.09, CubicBezier::EASE_OUT);
        assert!(light.step(0.045));
        assert!((light.value() - 0.684643).abs() < 1e-3);
        assert!(!light.step(0.045), "done at its time");
        assert_eq!(light.value(), 1.0);
        assert!(!light.step(0.1) && light.is_settled());
    }

    #[test]
    fn a_new_target_starts_from_where_it_is() {
        let mut light = Tween::new(0.0);
        light.set_target(1.0, 0.09, CubicBezier::EASE_OUT);
        light.step(0.045);
        let at = light.value();
        light.set_target(1.0, 0.09, CubicBezier::EASE_OUT);
        assert_eq!(light.value(), at, "the same target keeps it going");
        light.set_target(0.0, 0.46, CubicBezier::EASE_OUT);
        assert_eq!(light.value(), at, "no jump");
        light.step(0.23);
        assert!(light.value() < at && light.value() > 0.0);
        light.step(0.23);
        assert_eq!(light.value(), 0.0);
    }

    #[test]
    fn snapping_skips_the_easing() {
        let mut light = Tween::new(0.0);
        light.set_target(1.0, 0.09, CubicBezier::EASE_OUT);
        light.snap(1.0);
        assert!(light.is_settled() && !light.step(0.016));
    }
}
