// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The wallpaper's ambient clock — star dust that twinkles, waves that
//! drift — as pure state: the stars' time in ticks and the waves' phase.
//! When a tick may come (only while someone sees what it changes) is its
//! owner's: the compositor's plan (`nova-comp/src/chrome/ambient.rs`), or
//! Remote Navision's client, which runs it while the server says so.

use std::time::{Duration, Instant};

/// Star dust twinkles and the waves drift on this tick (15 fps).
pub const TICK: Duration = Duration::from_millis(66);
/// The waves step every this many ticks: 2.5 steps a second. Each step
/// bakes the satin and redraws the wallpaper that shows; on the iGPU at
/// 4K×1.5 that is 2–4 ms, so five a second kept it busy 15–20 % of the
/// time the desk stood still, and at two and a half the frames between
/// steps only twinkle.
pub const DRIFT_TICKS: u32 = 6;
/// How far the waves drift on each step: the same speed as five steps a
/// second of 0.08, about a pixel a step — under the blur of the folds'
/// sheen a step changes a pixel by 2–3/255 at most.
pub const DRIFT_STEP: f32 = 0.2 * 0.4 * (DRIFT_TICKS as f32 / 3.0);
/// The waves drift only after this long without input: a drift step
/// re-bakes the wallpaper's waves, which must never compete with the
/// pointer or a moving window.
pub const QUIET: Duration = Duration::from_millis(1500);
/// After this long without input the wallpaper holds still, and nothing
/// wakes the loop for it while the user is away; any input brings it back.
pub const REST: Duration = Duration::from_secs(60);

/// Where the animation is.
#[derive(Debug)]
pub struct Ambient {
    last: Instant,
    /// Ticks so far: the stars' clock, and what spaces the drift steps.
    ticks: u32,
    /// Drift phase of the waves (advances only while input is quiet).
    phase: f32,
    /// When a frame last drew something besides the wallpaper and the
    /// pointer ([`Ambient::busy`]).
    busy: Option<Instant>,
}

impl Ambient {
    /// Drift phase of the waves.
    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// A frame drew windows or the shell at `at`: the screen is not quiet.
    /// The waves wait for it as for input: a window that draws (the agent
    /// typing into a terminal, an app streaming text, a video) and a drift
    /// step share the one GPU, and on the iGPU a step's bake and redraw
    /// (2–3 ms at 4K) held the app's frames up behind it (live, 16 % of
    /// them late while the agent typed).
    pub fn busy(&mut self, at: Instant) {
        self.busy = Some(self.busy.map_or(at, |b| b.max(at)));
    }

    /// When the screen last drew something besides the wallpaper.
    pub fn busy_at(&self) -> Option<Instant> {
        self.busy
    }

    /// The benchmark steps the waves by hand.
    pub fn drift(&mut self, by: f32) {
        self.phase += by;
    }

    /// When the last tick was.
    pub fn last(&self) -> Instant {
        self.last
    }

    pub fn new(now: Instant) -> Self {
        Self { last: now, ticks: 0, phase: 0.0, busy: None }
    }

    /// The stars' time in seconds, quantized to the tick; slowed with all
    /// motion ([`nova_anim::clock`]), the ticks themselves are not.
    pub fn time(&self) -> f32 {
        self.ticks as f32 / 15.0 / nova_anim::clock::slowdown()
    }

    /// No drift step is half baked: the waves may hold still here.
    pub fn settled(&self) -> bool {
        self.ticks.is_multiple_of(DRIFT_TICKS)
    }

    /// A tick is due at `now`.
    pub fn due(&self, now: Instant) -> bool {
        now >= self.last + TICK
    }

    /// One tick at `now`: the stars' clock advances, and with `drift` the
    /// waves move. A step is baked a third per frame (`Painter::wallpaper`),
    /// so every tick of a drift asks for a frame: a step is shown on the
    /// tick before the next one.
    pub fn tick(&mut self, now: Instant, drift: bool) {
        self.last = now;
        self.ticks = self.ticks.wrapping_add(1);
        if drift && self.ticks.is_multiple_of(DRIFT_TICKS) {
            self.phase += DRIFT_STEP / nova_anim::clock::slowdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_waves_step_every_few_ticks_and_only_while_quiet() {
        let t0 = Instant::now();
        let mut a = Ambient::new(t0);
        assert!(!a.due(t0 + TICK / 2), "not due yet");
        let mut at = t0;
        for i in 1..=DRIFT_TICKS {
            at += TICK;
            assert!(a.due(at));
            a.tick(at, true);
            assert_eq!(a.phase, if i == DRIFT_TICKS { DRIFT_STEP } else { 0.0 }, "tick {i}");
        }
        assert!(!a.due(at), "the next one is a tick away");
        for _ in 0..DRIFT_TICKS {
            at += TICK;
            a.tick(at, false);
        }
        assert_eq!((a.ticks, a.phase), (2 * DRIFT_TICKS, DRIFT_STEP), "the stars' clock runs on, the waves held still");
        assert!((a.time() - (2 * DRIFT_TICKS) as f32 / 15.0).abs() < 1e-6);
        assert!(a.due(at + Duration::from_secs(60)), "after a pause (all hidden) the next tick is due at once");
    }

    #[test]
    fn the_screen_is_busy_until_its_last_drawing() {
        let t0 = Instant::now();
        let mut a = Ambient::new(t0);
        assert_eq!(a.busy_at(), None, "nothing drew yet");
        a.busy(t0 + TICK * 2);
        a.busy(t0 + TICK);
        assert_eq!(a.busy_at(), Some(t0 + TICK * 2), "the latest drawing counts, whatever order frames tell it in");
    }

    #[test]
    fn the_waves_rest_only_between_steps() {
        let t0 = Instant::now();
        let mut a = Ambient::new(t0);
        assert!(a.settled());
        for k in 1..DRIFT_TICKS {
            a.tick(t0 + TICK * k, true);
            assert!(!a.settled(), "tick {k}: between steps");
        }
        a.tick(t0 + TICK * DRIFT_TICKS, true);
        assert!(a.settled(), "a step's ticks are over: they may hold still");
    }
}
