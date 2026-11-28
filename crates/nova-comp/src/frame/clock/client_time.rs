// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How long a client takes from its frame callback to its commit, kept per
//! surface: its early callback ([`super::heed::Moment::Early`]) comes that
//! long before the late draw, not a fixed [`EARLY_LEAD`] — a client that
//! commits within half a millisecond hears 0.5 + [`LEAD_MARGIN`] before
//! the draw and draws with input 1.5 ms newer. Mutter's automatic
//! frame-callback delaying (MR !1620) and sway's per-view `max_render_time`
//! do the same, by measure and by hand.
//!
//! The time is the upper edge of recent ones ([`Journal`]: up at once,
//! down slowly), so a client that takes longer now and then keeps its
//! longer lead, and one that speeds up gains the time back over seconds,
//! not at once — a client that times its drawing by the callback (the
//! feedback loop of wayland#258) moves its lead only slowly. A surface
//! measured fewer than [`SAMPLES`] times hears [`EARLY_LEAD`] before.

use super::{heed::EARLY_LEAD, predict::journal::Journal};
use std::time::{Duration, Instant};

/// Kept besides a client's measured time: its wake to read the callback
/// (scheduling) and the compositor's own wake for the draw.
pub const LEAD_MARGIN: Duration = Duration::from_micros(500);
/// Measured callbacks before the measure counts: the first few frames of a
/// window (its first paint, its fonts) are not its pace.
pub const SAMPLES: u8 = 8;

/// One surface's callback → commit times.
#[derive(Debug, Clone, Copy, Default)]
pub struct ClientTime {
    /// When it last heard a callback that its next commit answers.
    heard: Option<Instant>,
    journal: Journal,
    samples: u8,
}

impl ClientTime {
    /// It heard a frame callback at `at`.
    pub fn heard(&mut self, at: Instant) {
        self.heard = Some(at);
    }

    /// It committed at `at`: the time since its callback, once.
    pub fn committed(&mut self, at: Instant) {
        if let Some(h) = self.heard.take() {
            self.journal.add(at.saturating_duration_since(h), at);
            self.samples = self.samples.saturating_add(1);
        }
    }

    /// How long before the late draw it hears its early callback: its
    /// measured time and [`LEAD_MARGIN`], or [`EARLY_LEAD`] until measured;
    /// never more than [`EARLY_LEAD`] — a client that takes longer is
    /// judged slow by its misses and hears after the draw.
    pub fn lead(&self) -> Duration {
        match self.journal.budget(LEAD_MARGIN) {
            Some(lead) if self.samples >= SAMPLES => lead.min(EARLY_LEAD),
            _ => EARLY_LEAD,
        }
    }

    /// When it hears its early callback for a late draw at `draw`.
    pub fn due(&self, draw: Instant) -> Instant {
        draw.checked_sub(self.lead()).unwrap_or(draw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    fn steady(c: &mut ClientTime, t0: Instant, took: Duration, n: u32) -> Instant {
        let mut at = t0;
        for _ in 0..n {
            at += MS * 8;
            c.heard(at);
            c.committed(at + took);
        }
        at
    }

    #[test]
    fn a_quick_client_hears_its_time_and_the_margin_before_the_draw() {
        let t0 = Instant::now();
        let mut c = ClientTime::default();
        assert_eq!(c.lead(), EARLY_LEAD, "not measured: the fixed lead");
        steady(&mut c, t0, MS / 5, u32::from(SAMPLES) - 1);
        assert_eq!(c.lead(), EARLY_LEAD, "too few to count");
        steady(&mut c, t0 + MS * 100, MS / 5, 200);
        assert_eq!(c.lead(), MS / 5 + LEAD_MARGIN);
        let draw = t0 + MS * 5000;
        assert_eq!(c.due(draw), draw - MS / 5 - LEAD_MARGIN);
    }

    #[test]
    fn a_slow_frame_now_and_then_keeps_the_longer_lead() {
        let t0 = Instant::now();
        let mut c = ClientTime::default();
        let at = steady(&mut c, t0, MS / 5, 200);
        c.heard(at + MS * 8);
        c.committed(at + MS * 8 + MS);
        assert_eq!(c.lead(), MS + LEAD_MARGIN, "up at once");
        let at = steady(&mut c, at + MS * 16, MS / 5, 10);
        assert!(c.lead() > MS / 5 + LEAD_MARGIN, "down slowly: {:?}", c.lead());
        steady(&mut c, at, MS / 5, 2000);
        assert!(c.lead() < MS / 2 + LEAD_MARGIN, "back within seconds: {:?}", c.lead());
    }

    #[test]
    fn a_client_slower_than_the_fixed_lead_keeps_it() {
        let t0 = Instant::now();
        let mut c = ClientTime::default();
        steady(&mut c, t0, MS * 5, 200);
        assert_eq!(c.lead(), EARLY_LEAD, "judged slow by its misses, not given more");
        // A commit without a callback (a client drawing on its own) measures nothing.
        let before = c.lead();
        c.committed(t0 + MS * 9000);
        assert_eq!(c.lead(), before);
    }
}
