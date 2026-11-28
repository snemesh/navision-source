// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What frames took lately, as an upper edge that jumps up at once and
//! falls over seconds, held after a miss (Mutter's dynamic max render
//! time, MR !1620): the time journal of a monitor's frames
//! ([`super::Predictor`]) and of clients' times
//! ([`crate::frame::clock::client_time`]).

use std::time::{Duration, Instant};

/// How long the edge stops falling after a frame beyond it missed its
/// vblank ([`Journal::missed`]): the edge fell faster than such frames come
/// back. A frame that reaches the held edge keeps it held, so a heavy frame
/// every second (a window drawing among cheap ones) stays covered; once
/// they stop, the edge falls again ten seconds later.
const PEAK_HOLD: Duration = Duration::from_secs(10);

/// How quickly the average follows the frame times (KWin: 500 ms); shown
/// in `NOVA_PROFILE`, not budgeted.
const AVERAGE_TIME: Duration = Duration::from_millis(500);
/// How slowly the upper edge falls to lower frames (Mutter lowers its max
/// estimate by a quarter of the difference a second): a heavy frame that
/// comes every second or two (a window drawing among cheap ones) keeps it
/// up, a heavy minute is forgotten within seconds.
const PEAK_TIME: Duration = Duration::from_secs(4);

/// What frames took lately ([`Journal::add`]).
#[derive(Debug, Clone, Copy, Default)]
pub struct Journal {
    average: Duration,
    /// The upper edge of recent frames: up at once, down slowly.
    peak: Duration,
    last: Option<Instant>,
    /// The edge does not fall before this ([`PEAK_HOLD`]).
    held_until: Option<Instant>,
}

impl Journal {
    /// A frame drawn at `at` took `took`. The weight of a sample grows with
    /// the time since the one before, so an idle monitor's next frame is
    /// not judged by a frame of minutes ago (after a long pause the edge
    /// goes halfway to it).
    ///
    /// The edge, not average + deviations (KWin): frames of one monitor
    /// come in kinds — a small window's commit (0.1–0.5 ms) among another
    /// window's full redraws (3–6 ms) — and the deviation of such a mix
    /// is the distance between the kinds, so twice of it budgeted more than
    /// a period for frames that never took 7 ms (live, 2026-10-27).
    pub fn add(&mut self, took: Duration, at: Instant) {
        let since = self.last.map_or(Duration::MAX, |l| at.saturating_duration_since(l));
        self.last = Some(at);
        self.average = mix(took, self.average, ratio_of(since, AVERAGE_TIME, 0.01, 1.0));
        let held = self.held_until.is_some_and(|until| at < until);
        if took >= self.peak {
            self.peak = took;
            if held {
                self.held_until = Some(at + PEAK_HOLD);
            }
        } else if !held {
            self.peak = mix(took, self.peak, ratio_of(since, PEAK_TIME, 0.0, 0.5));
        }
    }

    /// A frame beyond the edge it was planned with missed its vblank (its
    /// time is in already, and the edge jumped to it): the edge falls too
    /// fast for frames like it, and holds for [`PEAK_HOLD`]. The one way a
    /// miss widens the budget of a frame's work; a miss of the kernel's
    /// widens the [`Margin`](crate::frame::clock::margin::Margin) instead, and one of a frame the plan gave less
    /// than its budget (capped) widens nothing. Late drawing stays on:
    /// drawing at once after each vblank would take a client's commit a
    /// period later, since its callback came on the vblank and the frame for
    /// the next one is queued by the time it commits.
    pub fn missed(&mut self, at: Instant) {
        self.held_until = Some(at + PEAK_HOLD);
    }

    /// How long before its vblank a frame must start: the upper edge of
    /// recent frames and the monitor's `margin` ([`Margin::get`](crate::frame::clock::margin::Margin::get)); `None`
    /// before anything was measured. [`plan`](crate::frame::clock::pace::plan) caps it to leave [`CLIENT_WINDOW`](crate::frame::clock::pace::CLIENT_WINDOW).
    pub fn budget(&self, margin: Duration) -> Option<Duration> {
        self.last.map(|_| self.peak + margin)
    }
}

fn ratio_of(since: Duration, time: Duration, min: f64, max: f64) -> f64 {
    (since.as_secs_f64() / time.as_secs_f64()).clamp(min, max)
}

fn mix(new: Duration, old: Duration, ratio: f64) -> Duration {
    Duration::from_secs_f64(new.as_secs_f64() * ratio + old.as_secs_f64() * (1.0 - ratio))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HZ120: Duration = Duration::from_nanos(8_333_333);
    const MS: Duration = Duration::from_millis(1);
    const MARGIN: Duration = Duration::from_millis(1);

    fn steady(journal: &mut Journal, t0: Instant, took: Duration, frames: u32) -> Instant {
        let mut at = t0;
        for _ in 0..frames {
            at += HZ120;
            journal.add(took, at);
        }
        at
    }

    fn held(j: &Journal) -> bool {
        j.last.zip(j.held_until).is_some_and(|(last, until)| last < until)
    }

    #[test]
    fn a_hitch_widens_the_budget_at_once_and_is_forgotten_slowly() {
        let t0 = Instant::now();
        let mut j = Journal::default();
        let at = steady(&mut j, t0, 2 * MS, 200);
        let calm = j.budget(MARGIN).unwrap();
        assert_eq!(calm, 2 * MS + MARGIN);
        j.add(6 * MS, at + HZ120);
        let wide = j.budget(MARGIN).unwrap();
        assert_eq!(wide, 6 * MS + MARGIN, "the edge jumps to the hitch: {calm:?} → {wide:?}");
        let after_1s = steady(&mut j, at + HZ120, 2 * MS, 120);
        assert!(j.budget(MARGIN).unwrap() > calm + 2 * MS + MS / 2, "still wide a second later: {:?}", j.budget(MARGIN));
        steady(&mut j, after_1s, 2 * MS, 120 * 30);
        assert!(j.budget(MARGIN).unwrap() < calm + MS / 2, "settled after half a minute: {:?}", j.budget(MARGIN));
    }


    #[test]
    fn an_idle_monitor_trusts_its_next_frame() {
        let t0 = Instant::now();
        let mut j = Journal::default();
        let at = steady(&mut j, t0, 5 * MS, 100);
        // A minute later, a frame of 1 ms: the average follows at once.
        j.add(MS, at + Duration::from_secs(60));
        let b = j.budget(MARGIN).unwrap();
        assert!(b < MS + MARGIN + 2 * (4 * MS) + MS / 10 && b >= MS + MARGIN, "{b:?}");
    }


    #[test]
    fn a_miss_beyond_the_edge_holds_it_while_such_frames_come() {
        let t0 = Instant::now();
        let mut j = Journal::default();
        let at = steady(&mut j, t0, 3 * MS, 200);
        // A 5 ms frame missed: the edge jumps to it and holds.
        j.add(5 * MS, at + HZ120);
        j.missed(at + HZ120);
        let kept = steady(&mut j, at + HZ120, 3 * MS, 120 * 9);
        assert!(held(&j) && j.peak == 5 * MS, "held for ten seconds");
        // Another such frame keeps it held for ten more.
        j.add(5 * MS, kept + HZ120);
        let later = steady(&mut j, kept + HZ120, 3 * MS, 120 * 9);
        assert_eq!(j.peak, 5 * MS, "still held");
        // Then it falls as ever.
        steady(&mut j, later, 3 * MS, 120 * 30);
        assert!(!held(&j) && j.peak < 3 * MS + MS / 10, "{:?}", j.peak);
    }

}
