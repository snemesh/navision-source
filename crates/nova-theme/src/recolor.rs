// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A new accent eases in instead of jumping: from the old colours to the
//! new ones in OKLab, 300 ms along the kit's «Перекраска» curve. The
//! compositor and the apps step it on their frames and stop once it is
//! there; under reduced motion it jumps.

use crate::Color;
use nova_anim::{CubicBezier, Tween};
use std::time::Instant;

/// The kit's «Перекраска»: 300 ms, `cubic-bezier(.45, 0, .55, 1)`.
const SECS: f32 = 0.3;
const CURVE: CubicBezier = CubicBezier { x1: 0.45, y1: 0.0, x2: 0.55, y2: 1.0 };

/// The accent between two of them: light end and deep end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Recolor {
    from: [Color; 2],
    to: [Color; 2],
    /// From 0 at `from` to 1 at `to`.
    way: Tween,
    stepped: Option<Instant>,
    /// When the change under way set off.
    started: Option<Instant>,
    /// The number of the change: one more for each new accent.
    event: u32,
}

impl Recolor {
    /// At rest on `accent`.
    pub fn new(accent: [Color; 2]) -> Self {
        Self { from: accent, to: accent, way: Tween::new(1.0), stepped: None, started: None, event: 0 }
    }

    /// The colours to draw now: exactly the accent once it is there.
    pub fn now(&self) -> [Color; 2] {
        match self.way.value() {
            t if t >= 1.0 => self.to,
            t => [self.from[0].mix_oklab(self.to[0], t), self.from[1].mix_oklab(self.to[1], t)],
        }
    }

    /// Head for `accent` from wherever it is, a change on its way included;
    /// `motion` off: be there at once.
    pub fn to(&mut self, accent: [Color; 2], now: Instant, motion: bool) {
        if accent == self.to {
            return;
        }
        self.from = self.now();
        self.to = accent;
        self.event = self.event.wrapping_add(1);
        self.way = Tween::new(0.0);
        if motion {
            self.way.set_target(1.0, SECS, CURVE);
            self.stepped = Some(now);
            self.started = Some(now);
        } else {
            self.way.snap(1.0);
        }
    }

    /// While it moves: the colours it set off from, those it heads for
    /// and how long before `now` it set off (what a Remote Navision client
    /// replays it from).
    pub fn going(&self, now: Instant) -> Option<([Color; 2], [Color; 2], std::time::Duration)> {
        let started = self.started.filter(|_| !self.way.is_settled())?;
        Some((self.from, self.to, now.saturating_duration_since(started)))
    }

    /// The number of the change it is on: a new accent, a new number.
    pub fn event(&self) -> u32 {
        self.event
    }

    /// Move to `now`. Returns whether it still moves.
    pub fn tick(&mut self, now: Instant) -> bool {
        let dt = nova_anim::clock::since(self.stepped, now);
        self.stepped = Some(now);
        let moving = self.way.step(dt);
        if !moving {
            self.stepped = None;
        }
        moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const INDIGO: [Color; 2] = [Color::hex(0x7F97F8), Color::hex(0x4B5DDF)];
    const ROSE: [Color; 2] = [Color::hex(0xF28CB4), Color::hex(0xE3578E)];

    fn close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 2e-3 && (a.g - b.g).abs() < 2e-3 && (a.b - b.b).abs() < 2e-3
    }

    #[test]
    fn it_eases_in_300_ms_and_then_rests() {
        let t0 = Instant::now();
        let mut r = Recolor::new(INDIGO);
        assert!(!r.tick(t0), "at rest nothing moves");
        r.to(ROSE, t0, true);
        assert!(close(r.now()[1], INDIGO[1]), "it starts where it was");
        assert!(r.tick(t0 + Duration::from_millis(150)));
        let half = r.now()[1];
        assert!(!close(half, INDIGO[1]) && !close(half, ROSE[1]), "halfway it is neither");
        // The curve is symmetric: at half the time, half the way in OKLab.
        assert!(close(half, INDIGO[1].mix_oklab(ROSE[1], 0.5)), "{half:?}");
        assert!(!r.tick(t0 + Duration::from_millis(300)), "there at 300 ms");
        assert_eq!(r.now(), ROSE, "exactly the accent");
        assert!(!r.tick(t0 + Duration::from_secs(5)), "and nothing wakes for it");
    }

    #[test]
    fn a_new_accent_midway_starts_from_where_it_is() {
        let t0 = Instant::now();
        let mut r = Recolor::new(INDIGO);
        r.to(ROSE, t0, true);
        r.tick(t0 + Duration::from_millis(100));
        let there = r.now();
        r.to(INDIGO, t0 + Duration::from_millis(100), true);
        assert!(close(r.now()[0], there[0]) && close(r.now()[1], there[1]), "no jump");
        assert!(r.tick(t0 + Duration::from_millis(250)));
        assert!(!r.tick(t0 + Duration::from_millis(400)));
        assert!(close(r.now()[0], INDIGO[0]));
    }

    #[test]
    fn reduced_motion_jumps() {
        let t0 = Instant::now();
        let mut r = Recolor::new(INDIGO);
        r.to(ROSE, t0, false);
        assert!(!r.tick(t0), "no frames for it to move in");
        assert!(close(r.now()[1], ROSE[1]));
    }

    // T30: a Remote Navision client eases the accent in on its own clock
    // with this same code. The server tells it once what the change goes
    // from and to, its number and how long ago it started
    // (`Recolor::going`, `Recolor::event`); the client replays it as
    // `Recolor::new(from)` heading for `to` from that long ago.

    const MINT: [Color; 2] = [Color::hex(0x6FE3C1), Color::hex(0x23B08A)];
    /// `ms` milliseconds.
    fn millis(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// What a client makes of `going`: the same change, started `ago` before `then`.
    fn replayed(going: ([Color; 2], [Color; 2], Duration), then: Instant) -> Recolor {
        let (from, to, ago) = going;
        let mut r = Recolor::new(from);
        r.to(to, then - ago, true);
        r
    }

    #[test]
    fn recolor_tells_what_it_goes_from_and_to_and_how_long_ago_it_started() {
        let t0 = Instant::now();
        let mut r = Recolor::new(INDIGO);
        assert_eq!(r.going(t0), None, "at rest nothing is under way");
        r.to(ROSE, t0, true);
        assert_eq!(r.going(t0), Some((INDIGO, ROSE, Duration::ZERO)), "it has just set off");
        r.tick(t0 + millis(100));
        assert_eq!(r.going(t0 + millis(100)), Some((INDIGO, ROSE, millis(100))), "from and to stay, the time goes on");
        assert_eq!(r.going(t0 + millis(120)), Some((INDIGO, ROSE, millis(120))), "how long ago is counted to the moment asked, not the last step");
        assert!(!r.tick(t0 + millis(300)));
        assert_eq!(r.going(t0 + millis(300)), None, "there: nothing to tell");
    }

    #[test]
    fn recolor_a_new_accent_midway_goes_from_where_it_was_and_starts_its_time_again() {
        let t0 = Instant::now();
        let mut r = Recolor::new(INDIGO);
        r.to(ROSE, t0, true);
        r.tick(t0 + millis(100));
        let there = r.now();
        r.to(MINT, t0 + millis(100), true);
        assert_eq!(r.going(t0 + millis(100)), Some((there, MINT, Duration::ZERO)), "the old colours are where it was, not the accent it left");
    }

    #[test]
    fn recolor_with_less_motion_tells_nothing() {
        let t0 = Instant::now();
        let mut r = Recolor::new(INDIGO);
        r.to(ROSE, t0, false);
        assert_eq!(r.going(t0), None, "it jumped: no change to play elsewhere");
    }

    #[test]
    fn recolor_replayed_from_what_it_tells_is_the_same_colour_all_the_way() {
        // The client's copy comes at some moment into the change and steps
        // on its own frames; at each moment it has the compositor's colour.
        let t0 = Instant::now();
        for (told_at, midway) in [(0, None), (120, None), (150, Some((60, MINT)))] {
            let mut here = Recolor::new(INDIGO);
            here.to(ROSE, t0, true);
            if let Some((at, accent)) = midway {
                here.tick(t0 + millis(at));
                here.to(accent, t0 + millis(at), true);
            }
            here.tick(t0 + millis(told_at));
            let then = t0 + millis(told_at);
            let mut there = replayed(here.going(then).expect("under way"), then);
            for ms in [told_at, told_at + 16, told_at + 90, told_at + 200, told_at + 400] {
                let moving = here.tick(t0 + millis(ms));
                assert_eq!(there.tick(t0 + millis(ms)), moving, "told at {told_at} ms: it moves as long at {ms} ms");
                let (a, b) = (here.now(), there.now());
                assert!(close(a[0], b[0]) && close(a[1], b[1]), "told at {told_at} ms, at {ms} ms: {a:?} here, {b:?} on the client");
            }
        }
    }

    #[test]
    fn recolor_numbers_each_change() {
        let t0 = Instant::now();
        let mut r = Recolor::new(INDIGO);
        let first = r.event();
        r.to(ROSE, t0, true);
        let rose = r.event();
        assert_ne!(rose, first, "a new accent is a new change");
        r.to(ROSE, t0 + millis(50), true);
        assert_eq!(r.event(), rose, "the same accent again is the same change: a client does not play it again");
        r.to(MINT, t0 + millis(100), true);
        assert_ne!(r.event(), rose, "the next one has its own number");
        assert_ne!(r.event(), first);
    }
}
