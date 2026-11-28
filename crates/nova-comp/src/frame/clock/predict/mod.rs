// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a monitor's frames will cost: the upper edge of what recent frames
//! took, whatever they hold ([`journal::Journal`]: up at once, down over
//! seconds, held after a miss), Mutter's dynamic max render time
//! (MR !1620). A cost model of what a frame holds learnt beside it for
//! stages 1–2 of the frame architecture and was dropped: live, it planned
//! no smoother and took commits longer to the screen
//! (`docs/FRAME-PACING.md` 6m).

pub mod journal;

use journal::Journal;
use std::time::{Duration, Instant};

/// The cost of a monitor's frames, and the frame queued and not yet measured.
#[derive(Debug, Clone, Default)]
pub struct Predictor {
    journal: Journal,
    /// Its number in the monitor's pace ([`Self::queued`]).
    pending: Option<u64>,
}

impl Predictor {
    /// What the next frame will take, to plan it by: `None` before any
    /// frame was measured (drawn at once).
    pub fn expect(&self) -> Option<Duration> {
        self.journal.budget(Duration::ZERO)
    }

    /// Frame number `frame` was queued: the one [`Self::learn`] waits for.
    pub fn queued(&mut self, frame: u64) {
        self.pending = Some(frame);
    }

    /// Frame number `frame` took `took`, its GPU done at `at`: the edge
    /// learns it. Whether it was the frame queued last (one measured after
    /// a later one was queued is not).
    pub fn learn(&mut self, frame: u64, took: Duration, at: Instant) -> bool {
        if self.pending.take_if(|&mut p| p == frame).is_none() {
            return false;
        }
        self.journal.add(took, at);
        true
    }

    /// A frame beyond its plan's edge missed its vblank at `at`: the edge holds.
    pub fn missed(&mut self, at: Instant) {
        self.journal.missed(at);
    }

    /// What the plan expects, as the profile tells it (`NOVA_PROFILE`).
    pub fn spread(&self) -> Spread {
        Spread { edge: self.expect() }
    }

    /// A frame that took `took`, done at `at`, as the backend tells it (tests).
    #[cfg(test)]
    pub fn teach(&mut self, took: Duration, at: Instant) {
        self.queued(u64::MAX);
        self.learn(u64::MAX, took, at);
    }
}

/// What the plan expects of the next frame, as the profile tells it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Spread {
    pub edge: Option<Duration>,
}

impl std::fmt::Display for Spread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.edge {
            Some(edge) => write!(f, "frame edge {:.2} ms", edge.as_secs_f64() * 1000.0),
            None => write!(f, "frame edge -"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn a_frame_is_learnt_once_by_its_number() {
        let t0 = Instant::now();
        let mut p = Predictor::default();
        assert_eq!(p.expect(), None, "nothing measured: drawn at once");
        assert!(!p.learn(1, MS, t0), "nothing queued");
        p.queued(1);
        assert!(!p.learn(2, MS, t0), "not this frame");
        assert!(p.learn(1, 3 * MS, t0));
        assert!(!p.learn(1, MS, t0), "once");
        assert_eq!(p.expect(), Some(3 * MS));
        assert_eq!(p.spread().to_string(), "frame edge 3.00 ms");
    }

    #[test]
    fn a_heavy_frame_raises_the_edge_for_the_cheap_ones_after_it() {
        let t0 = Instant::now();
        let mut p = Predictor::default();
        p.teach(9 * MS, t0);
        p.teach(MS, t0 + 8 * MS);
        assert!(p.expect().unwrap() > 8 * MS, "the edge falls over seconds");
    }
}
