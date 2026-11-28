// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Pointer paths: Fitts' law timing, a curved Bézier route, minimum-jerk speed,
//! tremor and the occasional overshoot with a short correction.

use std::f64::consts::TAU;

use crate::timeline::Timeline;
use crate::{Action, Point, Profile, Rng, Size, Step};

/// Pointer sample period, like an ordinary 125 Hz mouse.
pub(crate) const SAMPLE_MS: f64 = 8.0;
/// Shortest single stroke, ms.
const MIN_STROKE_MS: f64 = 60.0;
/// Longest overshoot past the target, px.
const MAX_OVERSHOOT: f64 = 40.0;

/// Options for one glide.
#[derive(Clone, Copy)]
pub(crate) struct Glide {
    /// Allow an overshoot and correction.
    pub overshoot: bool,
    /// Duration multiplier on top of the profile (dragging is slower).
    pub slow: f64,
}

impl Glide {
    pub const AIM: Glide = Glide {
        overshoot: true,
        slow: 1.0,
    };
}

/// Move the pointer from `from` to exactly `to`, aiming at a target of `target` size.
/// The first step is at zero and the last one is a `Move(to)`.
pub fn move_to(
    from: Point,
    to: Point,
    target: Size,
    profile: &Profile,
    rng: &mut Rng,
) -> Vec<Step> {
    let mut tl = Timeline::new(profile.instant);
    glide(
        &mut tl,
        from,
        to,
        target.fitts_width(),
        profile,
        rng,
        Glide::AIM,
    );
    tl.finish()
}

/// Append a movement to `tl`; ends with a sample exactly at `to`.
pub(crate) fn glide(
    tl: &mut Timeline,
    from: Point,
    to: Point,
    width: f64,
    p: &Profile,
    rng: &mut Rng,
    g: Glide,
) {
    let d = from.dist(to);
    if p.instant || d < 0.5 {
        tl.push(Action::Move(to));
        return;
    }
    let chance = p.overshoot * (d / 600.0).clamp(0.3, 1.5);
    if g.overshoot && d > 3.0 * width && rng.chance(chance) {
        let u = (to - from) * (1.0 / d);
        let n = Point::new(-u.y, u.x);
        let extra = (d * p.overshoot_size * rng.range(0.5, 1.0)).min(MAX_OVERSHOOT);
        let past = to + u * extra + n * (rng.gauss() * extra * 0.3);
        stroke(tl, from, past, width, p, rng, g.slow);
        tl.wait(rng.range(40.0, 110.0) * p.speed);
        stroke(tl, past, to, width, p, rng, g.slow);
    } else {
        stroke(tl, from, to, width, p, rng, g.slow);
    }
}

/// Movement time by Fitts' law, scaled by the profile, ms.
pub(crate) fn fitts_ms(d: f64, width: f64, p: &Profile, rng: &mut Rng) -> f64 {
    let bits = (d / width.max(1.0) + 1.0).log2();
    let jitter = (1.0 + p.variance * rng.gauss()).max(0.6);
    ((p.fitts_a + p.fitts_b * bits) * 1000.0 * p.speed * jitter).max(MIN_STROKE_MS)
}

/// Minimum-jerk position along the path for normalised time `t`.
fn min_jerk(t: f64) -> f64 {
    t * t * t * (10.0 - 15.0 * t + 6.0 * t * t)
}

fn bezier(p0: Point, p1: Point, p2: Point, p3: Point, s: f64) -> Point {
    let r = 1.0 - s;
    p0 * (r * r * r) + p1 * (3.0 * r * r * s) + p2 * (3.0 * r * s * s) + p3 * (s * s * s)
}

/// Smooth hand tremor: two sines near the physiological 8–12 Hz per axis.
struct Tremor {
    waves: [(f64, f64); 4],
    amp: f64,
}

impl Tremor {
    fn new(amp: f64, rng: &mut Rng) -> Self {
        let mut wave = || (rng.range(8.0, 12.0), rng.range(0.0, TAU));
        Self {
            waves: [wave(), wave(), wave(), wave()],
            amp,
        }
    }

    fn at(&self, secs: f64) -> Point {
        let w = |(f, ph): (f64, f64)| (TAU * f * secs + ph).sin();
        let x = 0.6 * w(self.waves[0]) + 0.4 * w(self.waves[1]);
        let y = 0.6 * w(self.waves[2]) + 0.4 * w(self.waves[3]);
        Point::new(x, y) * self.amp
    }
}

/// One sub-movement sampled every [`SAMPLE_MS`].
fn stroke(
    tl: &mut Timeline,
    from: Point,
    to: Point,
    width: f64,
    p: &Profile,
    rng: &mut Rng,
    slow: f64,
) {
    let d = from.dist(to);
    let total = fitts_ms(d, width, p, rng) * slow;
    let n = (total / SAMPLE_MS).ceil().max(2.0) as usize;

    let n_dir = Point::new(-(to.y - from.y) / d, (to.x - from.x) / d);
    let side = rng.sign();
    let off1 = d * p.curvature * rng.range(0.2, 1.0) * side;
    let same = if rng.chance(0.8) { 1.0 } else { -0.5 };
    let off2 = d * p.curvature * rng.range(0.2, 1.0) * side * same;
    let along = |k: f64| from + (to - from) * k;
    let c1 = along(rng.range(0.2, 0.4)) + n_dir * off1;
    let c2 = along(rng.range(0.6, 0.8)) + n_dir * off2;
    let tremor = Tremor::new(p.tremor, rng);

    for i in 1..=n {
        let t = i as f64 / n as f64;
        let pt = if i == n {
            to
        } else {
            bezier(from, c1, c2, to, min_jerk(t)) + tremor.at(t * total / 1000.0) * (1.0 - t)
        };
        tl.push(Action::Move(pt));
        if i < n {
            tl.wait(SAMPLE_MS);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moves(steps: &[Step]) -> Vec<Point> {
        steps
            .iter()
            .map(|s| match s.action {
                Action::Move(p) => p,
                ref a => panic!("unexpected {a:?}"),
            })
            .collect()
    }

    fn duration(steps: &[Step]) -> f64 {
        steps.last().unwrap().at.as_secs_f64()
    }

    /// Mean duration over several seeds, so variance does not decide a comparison.
    fn mean_duration(to: Point, size: Size) -> f64 {
        let p = Profile {
            overshoot: 0.0,
            ..Profile::normal()
        };
        (0..20)
            .map(|s| {
                duration(&move_to(
                    Point::new(0.0, 0.0),
                    to,
                    size,
                    &p,
                    &mut Rng::new(s),
                ))
            })
            .sum::<f64>()
            / 20.0
    }

    #[test]
    fn ends_exactly_at_target_and_starts_near_start() {
        let (from, to) = (Point::new(100.0, 100.0), Point::new(900.0, 500.0));
        for seed in 0..50 {
            let pts = moves(&move_to(
                from,
                to,
                Size::new(20.0, 20.0),
                &Profile::normal(),
                &mut Rng::new(seed),
            ));
            assert_eq!(*pts.last().unwrap(), to);
            assert!(pts[0].dist(from) < 5.0, "first sample {:?}", pts[0]);
        }
    }

    #[test]
    fn timestamps_increase_and_no_jumps() {
        let (from, to) = (Point::new(0.0, 0.0), Point::new(1500.0, 300.0));
        for name in ["normal", "fast", "careful", "elderly"] {
            let p = Profile::named(name).unwrap();
            for seed in 0..30 {
                let steps = move_to(from, to, Size::new(10.0, 10.0), &p, &mut Rng::new(seed));
                assert_eq!(steps[0].at.as_nanos(), 0);
                for w in steps.windows(2) {
                    assert!(w[1].at > w[0].at, "{name}/{seed}: time went back");
                }
                for w in moves(&steps).windows(2) {
                    assert!(
                        w[0].dist(w[1]) < 80.0,
                        "{name}/{seed}: jump {:?} -> {:?}",
                        w[0],
                        w[1]
                    );
                }
            }
        }
    }

    #[test]
    fn fitts_longer_for_far_and_small_targets() {
        let near = mean_duration(Point::new(200.0, 0.0), Size::new(40.0, 40.0));
        let far = mean_duration(Point::new(1600.0, 0.0), Size::new(40.0, 40.0));
        let small = mean_duration(Point::new(200.0, 0.0), Size::new(4.0, 4.0));
        assert!(far > near * 1.3, "far {far} near {near}");
        assert!(small > near * 1.3, "small {small} near {near}");
        let elderly = duration(&move_to(
            Point::new(0.0, 0.0),
            Point::new(800.0, 0.0),
            Size::new(20.0, 20.0),
            &Profile {
                overshoot: 0.0,
                variance: 0.0,
                ..Profile::elderly()
            },
            &mut Rng::new(1),
        ));
        let fast = duration(&move_to(
            Point::new(0.0, 0.0),
            Point::new(800.0, 0.0),
            Size::new(20.0, 20.0),
            &Profile {
                overshoot: 0.0,
                variance: 0.0,
                ..Profile::fast()
            },
            &mut Rng::new(1),
        ));
        assert!(elderly > fast * 2.0, "elderly {elderly} fast {fast}");
    }

    #[test]
    fn deterministic_from_seed() {
        let (from, to) = (Point::new(10.0, 10.0), Point::new(700.0, 400.0));
        let p = Profile::normal();
        let a = move_to(from, to, Size::new(16.0, 16.0), &p, &mut Rng::new(99));
        let b = move_to(from, to, Size::new(16.0, 16.0), &p, &mut Rng::new(99));
        let c = move_to(from, to, Size::new(16.0, 16.0), &p, &mut Rng::new(100));
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn path_curves_but_stays_bounded() {
        let (from, to) = (Point::new(0.0, 0.0), Point::new(800.0, 0.0));
        let p = Profile {
            overshoot: 0.0,
            ..Profile::normal()
        };
        let bound = 0.75 * 800.0 * p.curvature + 2.0 * p.tremor;
        for seed in 0..50 {
            let pts = moves(&move_to(
                from,
                to,
                Size::new(20.0, 20.0),
                &p,
                &mut Rng::new(seed),
            ));
            let dev = pts.iter().map(|q| q.y.abs()).fold(0.0, f64::max);
            assert!(dev > 2.0, "seed {seed}: robotic straight line ({dev})");
            assert!(dev <= bound, "seed {seed}: deviation {dev} > {bound}");
        }
    }

    #[test]
    fn overshoot_goes_past_then_returns() {
        let (from, to) = (Point::new(0.0, 0.0), Point::new(1000.0, 0.0));
        let p = Profile {
            overshoot: 1.0,
            ..Profile::normal()
        };
        let pts = moves(&move_to(
            from,
            to,
            Size::new(10.0, 10.0),
            &p,
            &mut Rng::new(3),
        ));
        let max_x = pts.iter().map(|q| q.x).fold(f64::MIN, f64::max);
        assert!(
            max_x > 1010.0 && max_x <= 1000.0 + MAX_OVERSHOOT + 2.0,
            "max x {max_x}"
        );
        assert_eq!(*pts.last().unwrap(), to);
    }

    #[test]
    fn instant_is_a_single_jump() {
        let to = Point::new(500.0, 300.0);
        let steps = move_to(
            Point::new(0.0, 0.0),
            to,
            Size::POINT,
            &Profile::instant(),
            &mut Rng::new(1),
        );
        assert_eq!(
            steps,
            vec![Step {
                at: Default::default(),
                action: Action::Move(to)
            }]
        );
    }

    #[test]
    fn min_jerk_shape() {
        assert_eq!(min_jerk(0.0), 0.0);
        assert_eq!(min_jerk(1.0), 1.0);
        assert!((min_jerk(0.5) - 0.5).abs() < 1e-12);
    }
}
