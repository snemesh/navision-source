// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The time a frame takes after it is queued where nothing tells it: a
//! driver that hands no fence out of the frame's GPU work (a GL without
//! native fences, a fence that will not export). The frame's measured
//! time is then its CPU's alone, the GPU's work after the queue unseen, and
//! a miss cannot say whether the GPU or the kernel was slow: the
//! [`Margin`](super::margin::Margin)'s tail, made for the kernel and capped
//! at a quarter period, rose a quarter millisecond a miss — a dozen
//! frames missed in a row to rise, a miss again each time it fell, and a
//! GPU that takes more than a quarter period missed every frame though one
//! drawn right after its vblank would have made it (#1628).
//!
//! So such frames learn from where they landed, as Mutter does without a
//! KMS-ready time (`clutter-frame-clock.c`: the update's duration is then
//! its dispatch to its flip, `to_flip_us`). A flip's time says no more than
//! «within the budget» for a frame on time, though, and learnt as a cost it
//! keeps the budget where it is for good; here a blind frame that missed
//! had less time than it needed, and the allowance goes past the time it
//! had by a step that doubles with each miss in a row — an eighth of the
//! period, then a quarter, a half: three misses from nothing cap the plan,
//! frames start right after their vblank (Mutter's fallback without an
//! estimate: 0.875 of the period, `SYNC_DELAY_FALLBACK_FRACTION`). What a
//! miss proved holds as the floor for a minute, a step above it; after that
//! the allowance falls slowly and probes for less, one late frame a minute
//! at most. A frame on time says only that it had enough, and lets it fall.

use std::time::{Duration, Instant};

/// The first step past a missed frame's time, as a share of the period:
/// an eighth, then doubled with each miss in a row ([`Blind::missed`]).
const FIRST_STEP_OF_PERIOD: u32 = 8;
/// How far above what a miss proved the floor stays: what the kernel takes
/// after the GPU at the least ([`super::margin`]'s floor of its tail).
const ABOVE_PROVEN: Duration = Duration::from_micros(250);
/// How long a raised allowance holds before it falls: frames that miss now
/// and then (a heavy one every few seconds) keep it up.
const HOLD: Duration = Duration::from_secs(10);
/// How long what a miss proved stays the floor: probing below it only
/// misses again. A minute forgets a scene that was heavy then.
const PROVEN_HOLD: Duration = Duration::from_secs(60);
/// How fast it falls after the hold, per second of frames: a period of
/// 16.7 ms comes down to a 4 ms frame's in two minutes, a late frame each
/// time it probes too low.
const FALL_PER_SEC: Duration = Duration::from_micros(100);
/// The fall counts time between judged frames up to this: a monitor idle
/// for a minute has not shown that less would do.
const JUDGED_GAP: Duration = Duration::from_millis(100);

/// What one monitor's blind frames take beyond their measured time.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Blind {
    extra: Duration,
    /// Misses in a row: the next step is the first doubled this many times.
    run: u32,
    raised_at: Option<Instant>,
    judged_at: Option<Instant>,
    /// What a miss proved the allowance must exceed, and when.
    proven: Option<(Duration, Instant)>,
}

impl Blind {
    /// Added to a frame's budget: nothing until a blind frame missed.
    pub fn get(&self) -> Duration {
        self.extra
    }

    /// Blind misses in a row.
    pub fn run(&self) -> u32 {
        self.run
    }

    /// A blind frame missed its vblank at `at` though planned with its
    /// whole budget: it had `had` from its start to its vblank, of which
    /// `base` was its budget without this allowance. It needed more than
    /// `had`: the allowance goes past it by the run's step, and not below it
    /// for [`PROVEN_HOLD`].
    pub fn missed(&mut self, had: Duration, base: Duration, interval: Duration, at: Instant) {
        let proof = had.saturating_sub(base).min(interval);
        let kept = self.proven.filter(|&(p, when)| p >= proof && at < when + PROVEN_HOLD);
        self.proven = Some(kept.unwrap_or((proof, at)));
        let step = (interval / FIRST_STEP_OF_PERIOD).saturating_mul(1 << self.run.min(8));
        self.extra = self.extra.max((proof + step).min(interval));
        self.run += 1;
        self.raised_at = Some(at);
        self.judged_at = Some(at);
    }

    /// A frame made its vblank at `at`: the run ends, and after the hold the
    /// allowance falls — to a step above what a miss proved, for a minute.
    pub fn on_time(&mut self, at: Instant) {
        self.run = 0;
        let (Some(raised), Some(judged)) = (self.raised_at, self.judged_at) else { return };
        self.judged_at = Some(at);
        let from = judged.max(raised + HOLD);
        if at <= from {
            return;
        }
        let fell = FALL_PER_SEC.mul_f64((at - from).min(JUDGED_GAP).as_secs_f64());
        let floor = self.proven.filter(|&(_, when)| at < when + PROVEN_HOLD).map_or(Duration::ZERO, |(p, _)| p + ABOVE_PROVEN);
        self.extra = self.extra.saturating_sub(fell).max(floor.min(self.extra));
    }
}

#[cfg(test)]
mod tests {
    use super::super::pace::{capped, Pace};
    use super::*;

    const MS: Duration = Duration::from_millis(1);
    const HZ60: Duration = Duration::from_nanos(16_666_667);
    const HZ144: Duration = Duration::from_nanos(6_944_444);

    #[test]
    fn misses_in_a_row_double_the_step_and_a_frame_on_time_ends_the_run() {
        let t0 = Instant::now();
        let mut b = Blind::default();
        assert_eq!(b.get(), Duration::ZERO);
        b.missed(2 * MS, 2 * MS, HZ60, t0);
        assert_eq!(b.get(), HZ60 / 8, "nothing proved beyond the base: one step");
        b.missed(2 * MS + HZ60 / 8, 2 * MS, HZ60, t0 + HZ60);
        assert_eq!(b.get(), HZ60 / 8 * 3);
        b.missed(2 * MS + HZ60 / 8 * 3, 2 * MS, HZ60, t0 + HZ60 * 2);
        assert_eq!(b.get(), HZ60 / 8 * 7);
        assert!(capped(Some(2 * MS + b.get()), HZ60), "three misses: the plan is capped");
        b.on_time(t0 + HZ60 * 3);
        assert_eq!(b.run(), 0);
        b.missed(3 * MS, 2 * MS, HZ60, t0 + HZ60 * 4);
        assert_eq!(b.get(), HZ60 / 8 * 7, "a smaller proof lowers nothing");
    }

    #[test]
    fn it_holds_falls_to_above_the_proof_and_below_after_a_minute() {
        let t0 = Instant::now();
        let mut b = Blind::default();
        b.missed(6 * MS, 2 * MS, HZ60, t0);
        let raised = b.get();
        assert_eq!(raised, 4 * MS + HZ60 / 8);
        let mut at = t0;
        let mut frames = |b: &mut Blind, secs: u32| {
            for _ in 0..60 * secs {
                at += HZ60;
                b.on_time(at);
            }
        };
        frames(&mut b, 9);
        assert_eq!(b.get(), raised, "held");
        frames(&mut b, 40);
        assert_eq!(b.get(), 4 * MS + ABOVE_PROVEN, "a step above what the miss proved");
        frames(&mut b, 60);
        assert!(b.get() < 4 * MS, "probing below after a minute: {:?}", b.get());
        frames(&mut b, 60);
        assert_eq!(b.get(), Duration::ZERO);
    }

    /// A monitor whose driver hands out no fence: the backend learns each
    /// frame's CPU time when it is queued ([`Pace::blind`]), the GPU then
    /// takes `gpu` more and the kernel a third of a millisecond; the frame
    /// is on the first vblank whose interval starts after that. Frames
    /// follow each other as on screen: the next is planned after the last
    /// flip. Per frame: whether it missed its plan, and whether its plan was capped.
    fn run(interval: Duration, gpu: Duration, frames: u32) -> Vec<(bool, bool)> {
        let t0 = Instant::now();
        let vblank_len = MS / 2;
        let cpu = MS;
        let mut pace = Pace::new(vblank_len);
        let mut vblank = t0;
        let mut out = Vec::new();
        for _ in 0..frames {
            let was_capped = capped(pace.budget(), interval);
            let p = pace.plan(Some(vblank), interval, false, vblank + MS / 20);
            pace.release();
            let frame = pace.queued(p);
            pace.blind(frame, cpu, p.render_at + cpu);
            let aimed = p.shown_at.unwrap();
            let taken = p.render_at + cpu + gpu + MS / 3;
            let mut shown = aimed;
            while taken > shown - vblank_len {
                shown += interval;
            }
            out.push((shown > aimed, was_capped));
            pace.presented(shown, interval, false);
            vblank = shown;
        }
        out
    }

    fn misses(v: &[(bool, bool)]) -> usize {
        v.iter().filter(|(m, _)| *m).count()
    }

    #[test]
    fn a_driver_without_fences_settles_on_a_plan_that_makes_its_vblank() {
        // Ten minutes. Without the allowance (#1628), every 8 and 12 ms frame
        // at 60 Hz missed for good and 4 ms ones a dozen in a row each time
        // the tail fell.
        for (interval, gpu, hz) in [(HZ60, 4 * MS, 60), (HZ60, 8 * MS, 60), (HZ60, 12 * MS, 60), (HZ144, 4 * MS, 144)] {
            let frames = hz * 600;
            let o = run(interval, gpu, frames);
            let first = misses(&o[..(hz * 2) as usize]);
            assert!(first <= 4, "{gpu:?} at {hz} Hz: up within a few misses: {first}");
            let after = &o[(hz * 2) as usize..];
            let rest = misses(after);
            assert!(rest <= 12, "{gpu:?} at {hz} Hz: one probe a minute at most, no saw: {rest} of {}", after.len());
            let mut longest = 0;
            let mut row = 0;
            for &(missed, _) in after {
                row = if missed { row + 1 } else { 0 };
                longest = longest.max(row);
            }
            assert!(longest <= 1, "{gpu:?} at {hz} Hz: never two in a row: {longest}");
        }
    }

    #[test]
    fn a_frame_longer_than_the_period_is_drawn_right_after_its_vblank() {
        // 8 or 12 ms of GPU at 144 Hz cannot make the next vblank:
        // the plan is capped (started at once after the vblank), and its
        // misses teach nothing more.
        for gpu in [8 * MS, 12 * MS] {
            let o = run(HZ144, gpu, 144 * 60);
            let calm = &o[144 * 2..];
            assert!(calm.iter().all(|&(_, capped)| capped), "{gpu:?}: capped from the third miss on");
        }
    }
}
