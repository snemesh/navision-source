// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Mouse gestures built on pointer paths: click (single or multiple), drag and scroll.

use crate::path::{glide, Glide, SAMPLE_MS};
use crate::timeline::Timeline;
use crate::{Action, Button, Point, Profile, Rng, Size, Step};

/// Share of the half-size an aim point may stray from the centre.
const AIM_LIMIT: f64 = 0.8;
/// Scroll pixels per wheel notch (the usual Wayland axis value).
const NOTCH_PX: f64 = 15.0;
/// Fitts width used when grabbing or dropping in a drag.
const DRAG_WIDTH: f64 = 8.0;

/// A point inside the target box, spread around the centre rather than dead on it.
pub(crate) fn aim(center: Point, target: Size, p: &Profile, rng: &mut Rng) -> Point {
    let mut axis = |c: f64, size: f64| {
        let half = size / 2.0;
        c + (rng.gauss() * p.aim_spread * half).clamp(-AIM_LIMIT * half, AIM_LIMIT * half)
    };
    Point::new(axis(center.x, target.w), axis(center.y, target.h))
}

/// Move to a point inside the target centred at `center` and click `count` times.
pub fn click(
    from: Point,
    center: Point,
    target: Size,
    button: Button,
    count: u32,
    p: &Profile,
    rng: &mut Rng,
) -> Vec<Step> {
    let mut tl = Timeline::new(p.instant);
    let spot = if p.instant {
        center
    } else {
        aim(center, target, p, rng)
    };
    glide(
        &mut tl,
        from,
        spot,
        target.fitts_width(),
        p,
        rng,
        Glide::AIM,
    );
    if count > 0 {
        tl.wait(rng.within(p.dwell_ms));
    }
    for k in 0..count {
        // Past any gesture: refused whole, so not planned further.
        if tl.too_long() {
            break;
        }
        tl.push(Action::Press(button));
        tl.wait(rng.within(p.hold_ms));
        tl.push(Action::Release(button));
        if k + 1 < count {
            // The hand twitches a little between clicks but stays on the target.
            let gap = rng.within(p.double_gap_ms);
            tl.wait(gap / 2.0);
            if !p.instant {
                let lim = |size: f64| (size / 2.0 * (1.0 - AIM_LIMIT)).min(0.6);
                let nudge = Point::new(
                    rng.range(-1.0, 1.0) * lim(target.w),
                    rng.range(-1.0, 1.0) * lim(target.h),
                );
                tl.push(Action::Move(spot + nudge));
            }
            tl.wait(gap / 2.0);
        }
    }
    tl.finish()
}

/// Move to `a`, press, pause, carry to `b` along a curve, pause, release.
pub fn drag(
    from: Point,
    a: Point,
    b: Point,
    button: Button,
    p: &Profile,
    rng: &mut Rng,
) -> Vec<Step> {
    let mut tl = Timeline::new(p.instant);
    glide(&mut tl, from, a, DRAG_WIDTH, p, rng, Glide::AIM);
    tl.wait(rng.within(p.dwell_ms));
    tl.push(Action::Press(button));
    tl.wait(rng.within(p.dwell_ms) + 60.0 * p.speed);
    glide(
        &mut tl,
        a,
        b,
        DRAG_WIDTH,
        p,
        rng,
        Glide {
            overshoot: false,
            slow: 1.25,
        },
    );
    tl.wait(rng.within(p.dwell_ms));
    tl.push(Action::Release(button));
    tl.finish()
}

/// Move to `at` and scroll by whole wheel notches (`dy` > 0 scrolls down).
/// A wheel turns in uneven bursts; `smooth` scrolls like a touchpad, with decay.
pub fn scroll(
    from: Point,
    at: Point,
    dx: i32,
    dy: i32,
    smooth: bool,
    p: &Profile,
    rng: &mut Rng,
) -> Vec<Step> {
    let mut tl = Timeline::new(p.instant);
    if from.dist(at) >= 0.5 {
        glide(&mut tl, from, at, 40.0, p, rng, Glide::AIM);
        tl.wait(rng.within(p.dwell_ms));
    }
    if p.instant {
        let (x, y) = (dx as f64 * NOTCH_PX, dy as f64 * NOTCH_PX);
        tl.push(Action::Scroll {
            dx: x,
            dy: y,
            discrete: (!smooth).then_some((dx, dy)),
        });
    } else if smooth {
        swipes(&mut tl, dx, dy, p, rng);
    } else {
        notches(&mut tl, dx, dy, p, rng);
    }
    tl.finish()
}

/// Wheel notches in bursts of 2–5, quick inside a burst, a pause while the finger resets.
fn notches(tl: &mut Timeline, dx: i32, dy: i32, p: &Profile, rng: &mut Rng) {
    let total = dx.unsigned_abs().max(dy.unsigned_abs());
    let mut burst = 0;
    let mut limit = rng.range(2.0, 6.0) as u32;
    for i in 0..total {
        // Past any gesture: refused whole, so not planned further.
        if tl.too_long() {
            break;
        }
        if i > 0 {
            if burst >= limit {
                tl.wait(rng.range(120.0, 280.0) * p.speed);
                burst = 0;
                limit = rng.range(2.0, 6.0) as u32;
            } else {
                tl.wait(rng.range(25.0, 60.0) * p.speed);
            }
        }
        let sx = if i < dx.unsigned_abs() {
            dx.signum()
        } else {
            0
        };
        let sy = if i < dy.unsigned_abs() {
            dy.signum()
        } else {
            0
        };
        tl.push(Action::Scroll {
            dx: sx as f64 * NOTCH_PX,
            dy: sy as f64 * NOTCH_PX,
            discrete: Some((sx, sy)),
        });
        burst += 1;
    }
}

/// Touchpad-like swipes of up to six notches each, every sample smaller than the last.
fn swipes(tl: &mut Timeline, dx: i32, dy: i32, p: &Profile, rng: &mut Rng) {
    let (mut left_x, mut left_y) = (dx as f64 * NOTCH_PX, dy as f64 * NOTCH_PX);
    let swipes = (dx.unsigned_abs().max(dy.unsigned_abs()) as f64 / 6.0)
        .ceil()
        .max(1.0) as usize;
    for k in 0..swipes {
        // Past any gesture: refused whole, so not planned further.
        if tl.too_long() {
            break;
        }
        if k > 0 {
            tl.wait(rng.range(150.0, 300.0) * p.speed);
        }
        let share = 1.0 / (swipes - k) as f64;
        let (sx, sy) = (left_x * share, left_y * share);
        let decay = rng.range(0.8, 0.88);
        let frames = ((0.02f64).ln() / decay.ln()).ceil() as i32;
        let norm: f64 = (0..frames).map(|i| decay.powi(i)).sum();
        let (mut done_x, mut done_y) = (0.0, 0.0);
        for i in 0..frames {
            if i > 0 {
                tl.wait(SAMPLE_MS);
            }
            let (ux, uy) = if i + 1 == frames {
                (sx - done_x, sy - done_y)
            } else {
                let w = decay.powi(i) / norm;
                (sx * w, sy * w)
            };
            done_x += ux;
            done_y += uy;
            tl.push(Action::Scroll {
                dx: ux,
                dy: uy,
                discrete: None,
            });
        }
        left_x -= sx;
        left_y -= sy;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn presses(steps: &[Step]) -> Vec<(Duration, &Action)> {
        steps
            .iter()
            .filter(|s| matches!(s.action, Action::Press(_) | Action::Release(_)))
            .map(|s| (s.at, &s.action))
            .collect()
    }

    fn last_move(steps: &[Step]) -> Point {
        steps
            .iter()
            .rev()
            .find_map(|s| match s.action {
                Action::Move(p) => Some(p),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn click_aims_inside_target_and_not_always_centre() {
        let (center, size) = (Point::new(400.0, 300.0), Size::new(24.0, 16.0));
        let mut off_centre = 0;
        for seed in 0..200 {
            let steps = click(
                Point::new(0.0, 0.0),
                center,
                size,
                Button::Left,
                1,
                &Profile::elderly(),
                &mut Rng::new(seed),
            );
            let q = last_move(&steps);
            assert!(
                (q.x - center.x).abs() < size.w / 2.0 && (q.y - center.y).abs() < size.h / 2.0,
                "{q:?}"
            );
            if q.dist(center) > 1.0 {
                off_centre += 1;
            }
            let pr = presses(&steps);
            assert_eq!(pr.len(), 2);
            let hold = (pr[1].0 - pr[0].0).as_secs_f64() * 1000.0;
            assert!((100.0..=201.0).contains(&hold), "hold {hold}");
        }
        assert!(off_centre > 100, "aim is robotic: {off_centre}");
    }

    #[test]
    fn double_click_interval_and_stays_on_target() {
        let p = Profile::normal();
        let (center, size) = (Point::new(50.0, 50.0), Size::new(20.0, 20.0));
        for seed in 0..100 {
            let steps = click(
                Point::new(600.0, 400.0),
                center,
                size,
                Button::Left,
                2,
                &p,
                &mut Rng::new(seed),
            );
            let pr = presses(&steps);
            assert_eq!(pr.len(), 4);
            assert!(
                matches!(pr[0].1, Action::Press(Button::Left))
                    && matches!(pr[3].1, Action::Release(Button::Left))
            );
            let gap = (pr[2].0 - pr[1].0).as_secs_f64() * 1000.0;
            assert!((99.0..=201.0).contains(&gap), "gap {gap}");
            for w in steps.windows(2) {
                assert!(w[1].at > w[0].at);
            }
            let after_press = steps
                .iter()
                .skip_while(|s| !matches!(s.action, Action::Press(_)));
            for s in after_press {
                if let Action::Move(q) = s.action {
                    assert!((q.x - center.x).abs() < 10.0 && (q.y - center.y).abs() < 10.0);
                }
            }
        }
    }

    #[test]
    fn instant_click_is_jump_and_immediate_press() {
        let steps = click(
            Point::new(0.0, 0.0),
            Point::new(10.0, 20.0),
            Size::new(30.0, 30.0),
            Button::Right,
            1,
            &Profile::instant(),
            &mut Rng::new(5),
        );
        let actions: Vec<_> = steps.iter().map(|s| &s.action).collect();
        assert_eq!(
            actions,
            [
                &Action::Move(Point::new(10.0, 20.0)),
                &Action::Press(Button::Right),
                &Action::Release(Button::Right)
            ]
        );
        assert!(steps.iter().all(|s| s.at == Duration::ZERO));
    }

    #[test]
    fn drag_presses_at_a_and_releases_at_b() {
        let (a, b) = (Point::new(100.0, 100.0), Point::new(500.0, 350.0));
        let steps = drag(
            Point::new(0.0, 0.0),
            a,
            b,
            Button::Left,
            &Profile::normal(),
            &mut Rng::new(8),
        );
        let press = steps
            .iter()
            .position(|s| s.action == Action::Press(Button::Left))
            .unwrap();
        let release = steps
            .iter()
            .position(|s| s.action == Action::Release(Button::Left))
            .unwrap();
        assert_eq!(last_move(&steps[..press]), a);
        assert_eq!(last_move(&steps[..release]), b);
        assert!(release > press + 10, "carried along a path");
        for w in steps.windows(2) {
            assert!(w[1].at > w[0].at);
        }
    }

    #[test]
    fn wheel_scroll_notches_add_up_with_uneven_gaps() {
        let p = Profile::normal();
        let steps = scroll(
            Point::new(5.0, 5.0),
            Point::new(5.0, 5.0),
            0,
            12,
            false,
            &p,
            &mut Rng::new(4),
        );
        let mut sum = (0, 0);
        let mut gaps = Vec::new();
        for w in steps.windows(2) {
            gaps.push(w[1].at - w[0].at);
        }
        for s in &steps {
            if let Action::Scroll {
                discrete: Some((x, y)),
                ..
            } = s.action
            {
                sum = (sum.0 + x, sum.1 + y);
            }
        }
        assert_eq!(sum, (0, 12));
        assert!(gaps.iter().any(|g| *g != gaps[0]), "gaps are all equal");
    }

    #[test]
    fn smooth_scroll_decays_and_totals_exactly() {
        let steps = scroll(
            Point::new(0.0, 0.0),
            Point::new(300.0, 200.0),
            0,
            -8,
            true,
            &Profile::normal(),
            &mut Rng::new(2),
        );
        let deltas: Vec<f64> = steps
            .iter()
            .filter_map(|s| match s.action {
                Action::Scroll {
                    dy, discrete: None, ..
                } => Some(dy),
                _ => None,
            })
            .collect();
        let total: f64 = deltas.iter().sum();
        assert!((total + 8.0 * NOTCH_PX).abs() < 1e-9, "total {total}");
        assert!(deltas[0].abs() > deltas[5].abs(), "speed decays");
    }

    #[test]
    fn same_seed_same_click() {
        let run = |seed| {
            click(
                Point::new(0.0, 0.0),
                Point::new(300.0, 300.0),
                Size::new(30.0, 30.0),
                Button::Left,
                2,
                &Profile::normal(),
                &mut Rng::new(seed),
            )
        };
        assert_eq!(run(11), run(11));
        assert_ne!(run(11), run(12));
    }

    /// The compositor refuses a plan past this; the planner stops just after.
    const REFUSED: usize = 50_000;

    fn scrolled(steps: &[Step]) -> (f64, i32) {
        steps.iter().fold((0.0, 0), |(px, n), s| match s.action {
            Action::Scroll { dy, discrete, .. } => (px + dy, n + discrete.map_or(0, |d| d.1)),
            _ => (px, n),
        })
    }

    #[test]
    fn a_scroll_past_any_gesture_is_planned_only_until_it_is_too_long() {
        for smooth in [false, true] {
            let steps = scroll(Point::new(0.0, 0.0), Point::new(0.0, 0.0), 0, 1_000_000, smooth, &Profile::normal(), &mut Rng::new(1));
            let n = steps.len();
            assert!(n > REFUSED, "still too long to be replayed, not a shorter scroll: {n}");
            assert!(n <= REFUSED + 64, "smooth {smooth}: {n} steps for one request");
            // The most one request can ask, planned at once all the same.
            let steps = scroll(Point::new(0.0, 0.0), Point::new(0.0, 0.0), i32::MIN, i32::MAX, smooth, &Profile::normal(), &mut Rng::new(1));
            assert!(steps.len() <= REFUSED + 64);
        }
        // As many notches as a long page asks are all there, as before.
        let steps = scroll(Point::new(0.0, 0.0), Point::new(0.0, 0.0), 0, 500, false, &Profile::normal(), &mut Rng::new(1));
        assert_eq!(scrolled(&steps), (500.0 * NOTCH_PX, 500));
        let steps = scroll(Point::new(0.0, 0.0), Point::new(0.0, 0.0), 0, -500, true, &Profile::normal(), &mut Rng::new(1));
        assert!((scrolled(&steps).0 + 500.0 * NOTCH_PX).abs() < 1e-6);
    }

    #[test]
    fn clicks_past_any_gesture_are_planned_only_until_too_long() {
        for p in [Profile::instant(), Profile::normal()] {
            let steps = click(Point::new(0.0, 0.0), Point::new(5.0, 5.0), Size::POINT, Button::Left, 1_000_000, &p, &mut Rng::new(1));
            let n = steps.len();
            assert!(n > REFUSED && n <= REFUSED + 64, "{n} steps for one click request");
            let steps = click(Point::new(0.0, 0.0), Point::new(5.0, 5.0), Size::POINT, Button::Left, u32::MAX, &p, &mut Rng::new(1));
            assert!(steps.len() <= REFUSED + 64);
        }
        let steps = click(Point::new(0.0, 0.0), Point::new(5.0, 5.0), Size::POINT, Button::Left, 3, &Profile::normal(), &mut Rng::new(1));
        assert_eq!(presses(&steps).len(), 6, "a triple click as before");
    }
}
