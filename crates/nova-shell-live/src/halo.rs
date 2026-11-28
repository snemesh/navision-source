// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent's halo round its pointer: held at full strength a moment
//! after a gesture ends and then faded out. Its numbers and its rings are
//! here, and the state that runs them ([`Halo`]): NovaOS's compositor
//! steps it (`nova-comp/src/agent/hands/halo.rs`), and Remote Navision's
//! client runs the same fade from how long the halo has left when the
//! frame was sent (`nova-remote-client/src/cursor.rs`).

use nova_anim::clock::{ago, stretch};
use std::time::{Duration, Instant};

/// Full strength this long after the gesture, then fading for [`FADE`].
pub const HOLD: Duration = Duration::from_millis(1000);
pub const FADE: Duration = Duration::from_millis(500);

/// Rings from the outside in: radius (logical px), fill and edge opacity.
pub const RINGS: [(f32, f32, f32); 3] = [(30.0, 0.12, 0.0), (22.0, 0.18, 0.95), (14.0, 0.14, 0.0)];

/// How strong a halo is with `left` to go before it is gone, 0 to 1: full
/// while more than [`FADE`] is left, then easing out, quick at first and
/// gentle at the end.
pub fn strength(left: Duration) -> f32 {
    if left >= FADE {
        return 1.0;
    }
    let x = left.as_secs_f32() / FADE.as_secs_f32();
    x * x
}

#[derive(Debug, Default)]
pub struct Halo {
    /// A gesture runs: full strength.
    driving: bool,
    /// When the last gesture ended.
    ended: Option<Instant>,
}

impl Halo {
    /// The halo as a client is told it at `now` (`Frame::agent_pointer`):
    /// `left_ms` is `u32::MAX` while the agent drives, else its gesture
    /// ended `ago_ms` (motion time) before. One told before this side's
    /// clock began is gone.
    pub fn told(ago_ms: u32, left_ms: u32, now: Instant) -> Self {
        if left_ms == u32::MAX {
            return Self { driving: true, ended: None };
        }
        Self { driving: false, ended: now.checked_sub(stretch(Duration::from_millis(u64::from(ago_ms)))) }
    }

    /// A gesture starts at `now`: whether that changes how it looks (it
    /// was gone or fading) — only then is the pointer drawn again.
    pub fn start(&mut self, now: Instant) -> bool {
        let changed = self.alpha(now) < 1.0;
        self.driving = true;
        self.ended = None;
        changed
    }

    /// The gesture ended at `now`: it holds at full strength for [`HOLD`]
    /// and then fades, at the vblank ([`Self::fading`]). Nothing to draw
    /// now: a frame for it would take the flip a client's answer to the
    /// last step needs (live, 2026-10-27: a click's release shown two
    /// periods late).
    pub fn stop(&mut self, now: Instant) {
        if self.driving {
            self.driving = false;
            self.ended = Some(now);
        }
    }

    /// How strong it is at `now`, 0 to 1.
    pub fn alpha(&self, now: Instant) -> f32 {
        self.left(now).map_or(0.0, strength)
    }

    /// How long it has left at `now`: [`Duration::MAX`] while the agent
    /// drives, none once it is gone.
    pub fn left(&self, now: Instant) -> Option<Duration> {
        if self.driving {
            return Some(Duration::MAX);
        }
        let t = ago(self.ended?, now);
        (HOLD + FADE).checked_sub(t).filter(|left| !left.is_zero())
    }

    /// It is gone after a gesture: true once, when it has just faded out.
    pub fn faded(&mut self, now: Instant) -> bool {
        if !self.driving && self.ended.is_some_and(|e| ago(e, now) >= HOLD + FADE) {
            self.ended = None;
            return true;
        }
        false
    }

    /// It is fading at `now`: a frame per vblank.
    pub fn fading(&self, now: Instant) -> bool {
        !self.driving && self.ended.is_some_and(|e| (HOLD..HOLD + FADE).contains(&ago(e, now)))
    }

    /// When it starts to fade or is gone, if that is still ahead.
    pub fn next_change(&self, now: Instant) -> Option<Instant> {
        let e = self.ended.filter(|_| !self.driving)?;
        [e + stretch(HOLD), e + stretch(HOLD + FADE)].into_iter().find(|&t| t > now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // T31: the halo's numbers and fade are one, the compositor's and the
    // client's (inventory 43). The fade below is the compositor's as it
    // was before it was shared: full for a second after the gesture, then
    // easing out over half a second, `(1 − x)²`.

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// The compositor's strength `since` the gesture ended, as
    /// `agent/hands/halo.rs` had it.
    fn before(since: Duration) -> f32 {
        if since < ms(1000) {
            1.0
        } else if since < ms(1500) {
            let x = (since - ms(1000)).as_secs_f32() / 0.5;
            (1.0 - x) * (1.0 - x)
        } else {
            0.0
        }
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn halo_numbers_are_novaos_own() {
        assert_eq!(HOLD, ms(1000), "it holds a second");
        assert_eq!(FADE, ms(500), "and fades in half a second");
        assert_eq!(RINGS, [(30.0, 0.12, 0.0), (22.0, 0.18, 0.95), (14.0, 0.14, 0.0)], "the rings NovaOS draws");
    }

    #[test]
    fn halo_holds_then_fades_then_goes() {
        let t0 = Instant::now();
        let mut h = Halo::default();
        assert_eq!(h.alpha(t0), 0.0);
        assert_eq!(h.left(t0), None, "none before any gesture");
        assert!(h.start(t0), "it shows up");
        assert!(!h.start(t0), "already shown");
        assert_eq!(h.alpha(t0 + ms(5000)), 1.0, "full while driving");
        assert_eq!(h.left(t0 + ms(5000)), Some(Duration::MAX), "while the agent drives it has all the time");
        assert_eq!(h.next_change(t0), None, "nothing to wake for while driving");
        h.stop(t0);
        assert_eq!(h.alpha(t0 + ms(999)), 1.0);
        assert!(!h.fading(t0 + ms(500)));
        assert_eq!(h.next_change(t0 + ms(500)), Some(t0 + HOLD));
        assert!(h.fading(t0 + ms(1200)));
        let mid = h.alpha(t0 + ms(1250));
        assert!(mid > 0.0 && mid < 1.0, "{mid}");
        assert_eq!(h.next_change(t0 + ms(1250)), Some(t0 + HOLD + FADE));
        assert!(!h.faded(t0 + ms(1400)));
        assert!(h.faded(t0 + ms(1500)));
        assert!(!h.faded(t0 + ms(1600)), "once");
        assert_eq!(h.alpha(t0 + ms(1500)), 0.0);
        assert_eq!(h.left(t0 + ms(1500)), None, "gone");
    }

    #[test]
    fn halo_fades_as_the_compositor_did() {
        let t0 = Instant::now();
        let mut h = Halo::default();
        h.start(t0);
        h.stop(t0 + ms(300));
        for since in [0, 500, 999, 1000, 1100, 1250, 1400, 1499, 1500, 2000] {
            let a = h.alpha(t0 + ms(300 + since));
            assert!(near(a, before(ms(since))), "{since} ms after the gesture: {a}, before it was {}", before(ms(since)));
        }
        assert!(near(h.alpha(t0 + ms(1550)), 0.25), "halfway through the fade a quarter is left");
    }

    #[test]
    fn halo_left_counts_down_from_the_end_of_the_gesture() {
        let t0 = Instant::now();
        let mut h = Halo::default();
        h.start(t0);
        h.stop(t0);
        assert_eq!(h.left(t0), Some(HOLD + FADE), "all of it when the gesture ends");
        assert_eq!(h.left(t0 + ms(300)), Some(ms(1200)));
        assert_eq!(h.left(t0 + ms(1250)), Some(ms(250)));
        assert_eq!(h.left(t0 + ms(1500)), None, "gone at the end");
        assert_eq!(h.left(t0 + ms(9000)), None);
        h.start(t0 + ms(9000));
        assert_eq!(h.left(t0 + ms(9001)), Some(Duration::MAX), "a new gesture holds it again");
    }

    #[test]
    fn halo_strength_by_time_left_is_its_fade() {
        assert_eq!(strength(Duration::MAX), 1.0, "while the agent drives");
        assert_eq!(strength(HOLD + FADE), 1.0);
        assert_eq!(strength(FADE + ms(1)), 1.0, "it holds while more than the fade is left");
        assert!(near(strength(FADE), 1.0), "the fade starts at full strength");
        assert!(near(strength(ms(250)), 0.25), "half the fade left: a quarter");
        assert!(near(strength(ms(125)), 0.0625));
        assert_eq!(strength(Duration::ZERO), 0.0, "nothing left: gone");
        // What a client runs from how long it has left is what the compositor shows.
        let t0 = Instant::now();
        let mut h = Halo::default();
        h.start(t0);
        h.stop(t0);
        for at in [0, 700, 1000, 1100, 1250, 1400, 1499, 1500, 1800] {
            let now = t0 + ms(at);
            let told = strength(h.left(now).unwrap_or(Duration::ZERO));
            assert!(near(told, h.alpha(now)), "{at} ms: {told} by time left, {} on NovaOS", h.alpha(now));
        }
    }
}
