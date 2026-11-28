// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The light round the Помощник's window while an agent works: it fades
//! in when an agent starts, goes round the window's outline once every
//! [`LAP`], and fades out when the work ends. It moves only while it
//! shows; at rest nothing asks for a frame. The compositor steps it on its
//! frame clock (`nova-comp/src/chrome/spark.rs`), Remote Navision's client
//! on its own (`nova-remote-client/src/local/windows.rs`).

use nova_anim::{CubicBezier, Tween};
use std::time::{Duration, Instant};

/// Once round the window.
pub const LAP: Duration = Duration::from_millis(3600);
/// Fading in as work starts, out as it ends.
const IN: f32 = 0.5;
const OUT: f32 = 0.8;

/// Where the light is round the window, 0 to 1, and how strongly it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub at: f32,
    pub glow: f32,
}

#[derive(Debug)]
pub struct SparkMotion {
    glow: Tween,
    /// The light has been running since then; `None` at rest.
    since: Option<Instant>,
    last: Option<Instant>,
    at: f32,
}

impl Default for SparkMotion {
    fn default() -> Self {
        Self { glow: Tween::new(0.0), since: None, last: None, at: 0.0 }
    }
}

impl SparkMotion {
    /// Move on to `now`, the light wanted (`on`) or not: whether it still
    /// shows, so a frame is due at the next vblank.
    pub fn tick(&mut self, on: bool, now: Instant) -> bool {
        let dt = nova_anim::clock::since(self.last, now);
        self.last = Some(now);
        let (to, secs) = if on { (1.0, IN) } else { (0.0, OUT) };
        self.glow.set_target(to, secs, CubicBezier::EASE_IN_OUT);
        self.glow.step(dt);
        if on && self.since.is_none() {
            self.since = Some(now);
        }
        if !on && self.glow.value() <= 0.0 {
            self.since = None;
        }
        self.at = self.since.map_or(0.0, |since| share(nova_anim::clock::ago(since, now)));
        self.since.is_some()
    }

    /// Where the light is and how strongly it shows, while it does.
    pub fn light(&self) -> Option<Light> {
        self.since.map(|_| Light { at: self.at, glow: self.glow.value() }).filter(|s| s.glow > 0.0)
    }
}

/// How far round the window the light is after `run`: 0 to 1, a lap a [`LAP`].
fn share(run: Duration) -> f32 {
    (run.as_secs_f64() / LAP.as_secs_f64()).fract() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_goes_round_once_a_lap() {
        assert_eq!(share(Duration::ZERO), 0.0);
        assert!((share(LAP / 4) - 0.25).abs() < 1e-6);
        assert!((share(LAP * 3 + LAP / 2) - 0.5).abs() < 1e-6, "laps after laps");
    }

    #[test]
    fn it_fades_in_with_work_and_out_after_it_then_rests() {
        let t0 = Instant::now();
        let mut s = SparkMotion::default();
        assert!(!s.tick(false, t0), "at rest: no frames");
        assert_eq!(s.light(), None);
        assert!(s.tick(true, t0));
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        assert!(s.tick(true, at(250)));
        let half = s.light().unwrap();
        assert!(half.glow > 0.0 && half.glow < 1.0, "fading in: {half:?}");
        s.tick(true, at(900));
        let full = s.light().unwrap();
        assert_eq!(full.glow, 1.0);
        assert!((full.at - 0.25).abs() < 1e-3, "a quarter of the way round: {full:?}");
        // The work ends: it fades, still going round, then stops for good.
        assert!(s.tick(false, at(1300)));
        let fading = s.light().unwrap();
        assert!(fading.glow < 1.0 && fading.at > full.at, "{fading:?}");
        s.tick(false, at(2000));
        assert!(!s.tick(false, at(2100)), "faded out: no more frames");
        assert_eq!(s.light(), None);
        assert!(!s.tick(false, at(5000)));
    }
}
