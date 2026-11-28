// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agents' ring: it turns a step at a time while they work, a turn a
//! second, as in the prototype. The compositor's `agent/service` steps it,
//! and Remote Navision's client turns its own by the same number: the
//! bar's (`nova-remote-client/src/local/bar.rs`), and the agents'
//! popover's ([`Spin`], from how long the server's has turned:
//! `local/menus.rs`).

use std::time::{Duration, Instant};

/// The ring turns this many degrees a step, a step this often: a turn a
/// second at 15 frames a second.
pub const SPIN: (u32, Duration) = (24, Duration::from_millis(1000 / 15));

/// The ring on a clock: since when it turns, and the step it shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Spin {
    since: Option<Instant>,
    step: u32,
}

impl Spin {
    /// A ring that has turned for `turned` by `now`: what a model that
    /// says how long it has turned is on this side's clock.
    pub fn turned_for(turned: Duration, now: Instant) -> Self {
        // Started before this clock's start: as if it starts now.
        let mut s = Self { since: Some(now.checked_sub(turned).unwrap_or(now)), step: 0 };
        s.step(now);
        s
    }

    /// [`Spin::turned_for`] as the wire says it, in ms.
    pub fn turned_ms(ms: u32, now: Instant) -> Self {
        Self::turned_for(Duration::from_millis(ms.into()), now)
    }

    /// It turns while `on`, from its first step at `now` when it starts
    /// (one turning already keeps its start), and stops when not.
    pub fn run(&mut self, on: bool, now: Instant) {
        match (on, self.since) {
            (true, None) => *self = Self { since: Some(now), step: 0 },
            (false, Some(_)) => *self = Self::default(),
            _ => {}
        }
    }

    /// Whether it turns.
    pub fn turning(&self) -> bool {
        self.since.is_some()
    }

    /// Move to the step due at `now`, while it turns: whether it moved.
    pub fn step(&mut self, now: Instant) -> bool {
        let Some(since) = self.since else { return false };
        let step = (now.saturating_duration_since(since).as_millis() / SPIN.1.as_millis()) as u32;
        let moved = step != self.step;
        self.step = step;
        moved
    }

    /// When its next step is due, while it turns.
    pub fn next(&self) -> Option<Instant> {
        self.since.map(|since| since + SPIN.1 * (self.step + 1))
    }

    /// Where its bright quarter is, in degrees: the step it took last.
    pub fn angle(&self) -> u16 {
        ((self.step % (360 / SPIN.0)) * SPIN.0) as u16
    }

    /// How long it has turned by `now`; none at rest.
    pub fn turned(&self, now: Instant) -> Option<Duration> {
        self.since.map(|since| now.saturating_duration_since(since))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn spin_is_the_rings_old_step_24_degrees_at_15_a_second() {
        // The number the compositor's `agent/service` and the client's
        // `local/bar.rs` each had before it was shared.
        assert_eq!(SPIN, (24, Duration::from_millis(1000 / 15)));
    }

    #[test]
    fn spin_turns_the_ring_once_in_about_a_second_and_lands_on_a_whole_turn() {
        let (degrees, every) = SPIN;
        assert_eq!(360 % degrees, 0, "a whole number of steps a turn");
        let turn = every * (360 / degrees);
        assert!(turn >= Duration::from_millis(950) && turn <= Duration::from_millis(1050), "a turn a second: {turn:?}");
    }

    // T28: the ring is one type both sides turn (inventory 6, 7): the
    // compositor's `agent/service`, and the client's bar and agents'
    // popover, which the server tells only how long it has turned.

    /// The angle a ring shows `elapsed` after it started, as `agent/service`
    /// stepped it before it was shared: a step each `SPIN.1`, `SPIN.0`
    /// degrees a step, round the circle.
    fn angle_after(elapsed: Duration) -> u16 {
        let steps = (elapsed.as_millis() / SPIN.1.as_millis()) as u32;
        ((steps * SPIN.0) % 360) as u16
    }

    #[test]
    fn a_ring_at_rest_shows_its_first_step_and_wakes_nothing() {
        let t0 = Instant::now();
        let mut s = Spin::default();
        assert!(!s.turning());
        assert_eq!((s.angle(), s.next(), s.turned(t0)), (0, None, None));
        assert!(!s.step(t0 + SPIN.1 * 3), "at rest it does not move");
        assert_eq!(s.angle(), 0);
        s.run(false, t0);
        assert_eq!((s.turning(), s.next()), (false, None), "stopping one at rest changes nothing");
    }

    #[test]
    fn it_steps_by_spin_from_when_it_starts_and_lands_on_a_whole_turn() {
        let t0 = Instant::now();
        let mut s = Spin::default();
        s.run(true, t0);
        assert!(s.turning(), "it turns once started");
        assert_eq!(s.angle(), 0, "from its first step");
        assert_eq!(s.next(), Some(t0 + SPIN.1), "its next step is a step's time away");
        assert!(!s.step(t0 + SPIN.1 / 2), "not yet");
        assert!(s.step(t0 + SPIN.1), "a step's time on, it moves");
        assert_eq!(s.angle(), SPIN.0 as u16);
        assert_eq!(s.next(), Some(t0 + SPIN.1 * 2));
        assert!(!s.step(t0 + SPIN.1 + SPIN.1 / 2), "the same step: nothing moves");
        assert!(s.step(t0 + SPIN.1 * 7));
        assert_eq!(s.angle(), angle_after(SPIN.1 * 7), "late frames take the step due, not one each");
        s.step(t0 + SPIN.1 * 15);
        assert_eq!(s.angle(), 0, "a whole turn");
        assert_eq!(s.turned(t0 + SPIN.1 * 15), Some(SPIN.1 * 15), "it says how long it has turned");
    }

    #[test]
    fn started_again_while_it_turns_it_keeps_its_start_and_stopped_it_wakes_nothing() {
        let t0 = Instant::now();
        let mut s = Spin::default();
        s.run(true, t0);
        s.run(true, t0 + SPIN.1 * 2);
        assert!(s.step(t0 + SPIN.1 * 3));
        assert_eq!(s.angle(), angle_after(SPIN.1 * 3), "still from its first start");
        s.run(false, t0 + SPIN.1 * 4);
        assert!(!s.turning());
        assert_eq!((s.next(), s.turned(t0 + SPIN.1 * 4)), (None, None), "no wake-ups once it rests");
        assert!(!s.step(t0 + SPIN.1 * 9), "stopped, it does not move");
        s.run(true, t0 + SPIN.1 * 10);
        assert_eq!(s.angle(), 0, "started again, from its first step");
        assert_eq!(s.next(), Some(t0 + SPIN.1 * 11));
    }

    #[test]
    fn a_ring_told_how_long_it_turned_shows_what_the_one_that_turned_shows() {
        // The server's ring started at `t0`; the client hears at `told`
        // that it has turned this long, and turns its own from there on
        // its own clock (here the same instants, as the test can compare).
        let t0 = Instant::now();
        let mut server = Spin::default();
        server.run(true, t0);
        let told = t0 + Duration::from_millis(5 * 66 + 10);
        server.step(told);
        let turned = server.turned(told).expect("the server's ring turns");
        assert_eq!(turned, told - t0);
        let mut client = Spin::turned_for(turned, told);
        assert!(client.turning(), "told it turns: it turns");
        client.step(told);
        assert_eq!(client.angle(), angle_after(told - t0), "the same step at once");
        assert_eq!(client.angle(), server.angle());
        let mut now = told;
        for _ in 0..40 {
            now += Duration::from_millis(16);
            assert_eq!(client.step(now), server.step(now), "they step together");
            assert_eq!(client.angle(), server.angle(), "{:?} after the start", now - t0);
            assert_eq!(client.next(), server.next());
        }
        assert_eq!(client.angle(), angle_after(now - t0));
        let fresh = Spin::turned_for(Duration::ZERO, now);
        assert_eq!((fresh.turning(), fresh.angle(), fresh.next()), (true, 0, Some(now + SPIN.1)), "just started: its first step");
    }
}
