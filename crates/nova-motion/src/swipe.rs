// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A swipe of several fingers on a touchpad, as libinput reports one: a
//! begin, a stream of small deltas at the pad's rate, an end. The fingers
//! speed up and slow down as a hand does (minimum jerk), or with `flick`
//! leave the pad still speeding up, so what the compositor does with the
//! speed of a released swipe can be tested without a touchpad.

use crate::{Action, Profile, Rng, Timeline};

/// Between two reports of a touchpad: Apple's Magic Trackpad and most
/// precision pads report at 90–125 Hz.
const REPORT_MS: f64 = 8.0;
/// How long a hand takes for a swipe of 400 units of the pad (a desktop's
/// worth in GNOME's and NovaOS's mapping), before the profile's speed.
const SWIPE_MS: f64 = 260.0;
/// Reports of one swipe at most: half a minute at the pad's rate. The plan
/// is built at once on the compositor's main thread, so its size must not
/// follow the time asked: a swipe of a day was 10.8 million steps (430 MB),
/// one of `u64::MAX` ms never ended. A longer swipe still takes the time
/// asked, with its reports further apart.
const MAX_REPORTS: f64 = 4096.0;

/// Steps of a swipe of `fingers` by `(dx, dy)` pad units, in `ms` if given.
pub fn swipe(fingers: u32, dx: f64, dy: f64, flick: bool, ms: Option<u64>, p: &Profile, rng: &mut Rng) -> Vec<crate::Step> {
    let mut tl = Timeline::new(p.instant);
    tl.push(Action::SwipeBegin { fingers });
    let dist = dx.hypot(dy);
    if p.instant || dist < 0.5 {
        tl.push(Action::SwipeUpdate { dx, dy });
        tl.push(Action::SwipeEnd { cancelled: false });
        return tl.finish();
    }
    // Longer swipes take longer, but not in proportion: a hand moves faster over a longer way.
    let ms = ms.map_or_else(|| SWIPE_MS * (dist / 400.0).sqrt() * p.speed * rng.range(0.9, 1.1), |ms| ms as f64);
    let n = (ms / REPORT_MS).ceil().clamp(2.0, MAX_REPORTS) as usize;
    let mut done = 0.0;
    for i in 1..=n {
        tl.wait(ms / n as f64);
        let t = i as f64 / n as f64;
        let at = if flick { t * t } else { min_jerk(t) };
        let k = at - done;
        done = at;
        tl.push(Action::SwipeUpdate { dx: dx * k, dy: dy * k });
    }
    tl.push(Action::SwipeEnd { cancelled: false });
    tl.finish()
}

/// How far a hand has got at `t` of its way (0–1): Flash and Hogan's
/// minimum-jerk profile, at rest at both ends.
fn min_jerk(t: f64) -> f64 {
    t * t * t * (10.0 - 15.0 * t + 6.0 * t * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deltas(steps: &[crate::Step]) -> Vec<f64> {
        steps.iter().filter_map(|s| match s.action {
            Action::SwipeUpdate { dx, .. } => Some(dx),
            _ => None,
        }).collect()
    }

    #[test]
    fn a_swipe_begins_moves_by_the_whole_way_and_ends() {
        let steps = swipe(3, -400.0, 0.0, false, None, &Profile::normal(), &mut Rng::new(1));
        assert_eq!(steps.first().unwrap().action, Action::SwipeBegin { fingers: 3 });
        assert_eq!(steps.last().unwrap().action, Action::SwipeEnd { cancelled: false });
        let d = deltas(&steps);
        assert!((d.iter().sum::<f64>() + 400.0).abs() < 1e-6);
        assert!(d.len() > 10, "a report every few ms: {}", d.len());
        let last = steps.last().unwrap().at.as_millis();
        assert!((150..450).contains(&last), "about a quarter second: {last} ms");
        // A hand slows down before it lifts; a flick does not.
        assert!(d.last().unwrap().abs() < d[d.len() / 2].abs() / 4.0);
        let f = deltas(&swipe(3, -400.0, 0.0, true, None, &Profile::normal(), &mut Rng::new(1)));
        assert!(f.last().unwrap().abs() > f[f.len() / 2].abs());
    }

    #[test]
    fn a_slow_swipe_takes_the_time_asked() {
        let steps = swipe(3, -150.0, 0.0, false, Some(900), &Profile::normal(), &mut Rng::new(1));
        assert_eq!(steps.last().unwrap().at.as_millis(), 900);
        assert!((deltas(&steps).iter().sum::<f64>() + 150.0).abs() < 1e-6);
    }

    #[test]
    fn a_very_long_swipe_is_a_plan_of_bounded_size() {
        // A day, and the longest time that can be asked: the plan is built
        // on the compositor's main thread.
        for ms in [86_400_000, u64::MAX] {
            let steps = swipe(3, -400.0, 0.0, false, Some(ms), &Profile::normal(), &mut Rng::new(1));
            assert!(steps.len() <= MAX_REPORTS as usize + 2, "{ms} ms: {} steps", steps.len());
            assert!((deltas(&steps).iter().sum::<f64>() + 400.0).abs() < 1e-6, "the whole way still");
        }
        let day = swipe(3, -400.0, 0.0, false, Some(86_400_000), &Profile::normal(), &mut Rng::new(1));
        assert_eq!(day.last().unwrap().at.as_secs(), 86_400, "and the time asked");
        // Half a minute and less is reported at the pad's rate, as before.
        assert_eq!(swipe(3, -400.0, 0.0, false, Some(8_000), &Profile::normal(), &mut Rng::new(1)).len(), 1000 + 2);
    }

    #[test]
    fn instant_is_one_update_at_once() {
        let steps = swipe(4, 120.0, 5.0, false, None, &Profile::instant(), &mut Rng::new(1));
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[1].action, Action::SwipeUpdate { dx: 120.0, dy: 5.0 });
        assert!(steps.iter().all(|s| s.at.is_zero()));
    }
}
