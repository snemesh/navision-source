// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A frame that could not be drawn, or that the kernel would not take.
//! What it was drawn for stays due, so the try after it shows it; a run of
//! failures is tried again after 1, 2, 4… periods, up to once a second (a
//! GPU that keeps failing; a context lost to a GPU reset is not tried
//! here but made anew, [`crate::backend::gpu_reset`]), each try on a vblank
//! of the monitor, and the log hears of the run now and then, not on every
//! vblank of every monitor. A queued flip's vblank that comes meanwhile
//! lets the next pass try at once ([`OutputFrame::unflipped`] is the
//! estimate only). Before (#1628) three tries went at once and then one a
//! second: a fourth stray EBUSY in a row showed one frame a second until a
//! try made it.

use super::OutputFrame;
use nova_core::WindowId;
use std::time::{Duration, Instant};

/// The longest wait between tries: a GPU that keeps failing costs a try a
/// second, and one that comes back shows within a second.
const SLOWLY: Duration = Duration::from_secs(1);
/// The log hears of a run of failures at its first, then this often.
const TELL_EVERY: Duration = Duration::from_secs(10);

/// A run of failed frames on one output.
#[derive(Debug, Clone, Default)]
pub struct Failing {
    run: u32,
    told: Option<Instant>,
}

/// What to do about a failed frame.
#[derive(Debug, PartialEq, Eq)]
pub struct Failed {
    /// Arm a wake then for the next try (`None`: one is armed already).
    pub wake: Option<Instant>,
    /// Worth a line in the log: how many failed in a row so far.
    pub tell: Option<u32>,
}

/// How many periods the try after failure number `run` of a row waits:
/// 1, 2, 4… — no more than [`SLOWLY`].
fn periods_after(run: u32, interval: Duration) -> u32 {
    let most = (SLOWLY.as_nanos() / interval.as_nanos().max(1)).clamp(1, u32::MAX as u128) as u32;
    (1u32 << run.saturating_sub(1).min(31)).min(most)
}

impl OutputFrame {
    /// Its frame failed at `now`, having taken `content` to draw: those
    /// windows are due again (the rest of what was due never stopped being),
    /// and nothing is drawn on it until the next try, when its clients hear.
    pub fn failed(&mut self, content: Vec<WindowId>, now: Instant) -> Failed {
        for w in content {
            if !self.content.contains(&w) {
                self.content.push(w);
            }
        }
        let f = &mut self.failing;
        f.run += 1;
        let tell = (f.told.is_none_or(|at| now.saturating_duration_since(at) >= TELL_EVERY)).then_some(f.run);
        if tell.is_some() {
            f.told = Some(now);
        }
        let periods = periods_after(f.run, self.interval);
        self.pending = true;
        let wake = match self.unflipped {
            Some(_) => None,
            None => {
                // The `periods`-th vblank from now, in phase with the last.
                let at = super::next_frame(self.last_vblank, self.interval, now + self.interval * (periods - 1));
                self.unflipped = Some(at);
                Some(at)
            }
        };
        Failed { wake, tell }
    }

    /// A frame was queued: how many had failed in a row before it, if any.
    pub fn recovered(&mut self) -> Option<u32> {
        let run = std::mem::take(&mut self.failing).run;
        (run > 0).then_some(run)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::clock::Changes;
    use nova_core::OutputId;

    const HZ60: Duration = Duration::from_nanos(16_666_667);

    #[test]
    fn what_a_failed_frame_took_is_due_at_the_next_try() {
        // #934: the windows' list was taken for the frame and never given
        // back, so a line printed in a terminal showed only with the next
        // change on the monitor.
        let t0 = Instant::now();
        let mut frame = OutputFrame { last_vblank: Some(t0), ..OutputFrame::new(HZ60) };
        frame.drawn();
        frame.take(&Changes { content: vec![(OutputId(1), WindowId(7))], ..Default::default() }, OutputId(1), false);
        let taken = std::mem::take(&mut frame.content);
        assert!(!frame.due(), "as the backend holds it while it draws");
        let failed = frame.failed(taken, t0 + Duration::from_millis(5));
        assert_eq!(failed, Failed { wake: Some(t0 + HZ60), tell: Some(1) });
        assert!(frame.pending && frame.content == [WindowId(7)]);
        assert!(frame.unflipped_vblank() && frame.due(), "tried again with the window's new picture");
    }

    #[test]
    fn a_gpu_that_keeps_failing_is_tried_slowly_and_told_of_now_and_then() {
        // #935: a try and a warning on every vblank of every monitor, for good.
        let t0 = Instant::now();
        let mut frame = OutputFrame { last_vblank: Some(t0), ..OutputFrame::new(HZ60) };
        let mut now = t0;
        let mut told = Vec::new();
        let mut tries = 0;
        while now < t0 + Duration::from_secs(25) {
            let failed = frame.failed(Vec::new(), now);
            tries += 1;
            told.extend(failed.tell);
            now = failed.wake.expect("each try arms the next");
            assert!(frame.unflipped_vblank());
        }
        assert!((28..=33).contains(&tries), "1, 2, 4… periods, then one a second: {tries}");
        assert_eq!(told.len(), 3, "the first, then every ten seconds: {told:?}");
        assert_eq!(frame.recovered(), Some(tries));
        assert_eq!(frame.recovered(), None);
        assert_eq!(frame.failed(Vec::new(), now).tell, Some(1), "a new run is told of at once");
    }

    #[test]
    fn stray_refusals_in_a_row_back_off_by_periods_not_to_a_second() {
        // #1628: three tries at once, then a second: a fourth EBUSY in a
        // row showed one frame a second until a try made it.
        for interval in [HZ60, Duration::from_nanos(6_944_444)] {
            let t0 = Instant::now();
            let mut frame = OutputFrame { last_vblank: Some(t0), ..OutputFrame::new(interval) };
            let mut now = t0 + interval / 3;
            let mut waits = Vec::new();
            for _ in 0..5 {
                let wake = frame.failed(Vec::new(), now).wake.unwrap();
                assert!((wake - t0).as_nanos().is_multiple_of(interval.as_nanos()), "on a vblank of the monitor");
                waits.push(((wake - now).as_nanos() as f64 / interval.as_nanos() as f64).ceil() as u32);
                assert!(frame.unflipped_vblank());
                now = wake;
            }
            assert_eq!(waits, [1, 2, 4, 8, 16], "{interval:?}");
            assert_eq!(frame.recovered(), Some(5), "one frame through ends the run");
            assert_eq!(frame.failed(Vec::new(), now).wake, Some(now + interval), "a new run starts at the next vblank");
        }
    }

    #[test]
    fn a_failed_try_is_never_more_than_a_second_away() {
        assert_eq!(periods_after(1, HZ60), 1);
        assert_eq!(periods_after(7, HZ60), 59);
        assert_eq!(periods_after(1000, HZ60), 59);
        assert_eq!(periods_after(3, Duration::from_secs(2)), 1, "a period longer than the cap");
    }
}
