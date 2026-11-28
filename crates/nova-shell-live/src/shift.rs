// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A part of the chrome on its way out of sight or back, on the frame
//! clock: how far on a spring, its opacity on a tween, as
//! [`nova_shell_ui::Away`] hands them to the drawing. Setting where it
//! goes only sets targets; [`Shift::tick`] moves them to each frame's time.
//! With less motion it does not slide: it dissolves where it goes. The
//! compositor moves the dock and the top bar by it
//! (`nova-comp/src/chrome/dock_bar/`), Remote Navision's client its own
//! dock (`nova-remote-client/src/local/dock.rs`).

use nova_anim::{Animated, Fade, Role, Spring, Tween};
use nova_shell_ui::Away;
use std::time::Instant;

/// How a part goes and comes back: the roles it moves by.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pace {
    pub back: Role,
    pub out: Role,
}

/// The dock (the kit's «Док и верхняя панель»): back with its opacity in
/// 200 ms, away without overshoot, faded in 160.
pub const DOCK: Pace = Pace { back: Role::CHROME_BACK, out: Role::CHROME_AWAY };
/// The top bar's left and middle pills: the standard spring both ways,
/// their opacity in 220 ms.
const PILLS: Role = Role { spring: Spring::STANDARD, fade: Fade { secs: 0.22, curve: nova_anim::CubicBezier::EASE } };
pub const BAR: Pace = Pace { back: PILLS, out: PILLS };

#[derive(Debug, Clone, Copy)]
pub struct Shift {
    /// 0 at home, 1 gone.
    way: Animated,
    alpha: Tween,
    /// When it was last moved; none while it rests.
    stepped: Option<Instant>,
}

impl Shift {
    /// At rest, home or gone.
    pub fn new(gone: bool) -> Self {
        let way = if gone { 1.0 } else { 0.0 };
        Self { way: Animated::new(way, Spring::STANDARD), alpha: Tween::new(1.0 - way), stepped: None }
    }

    /// Head home or away from where it is now; `motion` off: there at once.
    pub fn set(&mut self, gone: bool, pace: &Pace, now: Instant, motion: bool) {
        let to = if gone { 1.0 } else { 0.0 };
        if self.way.target() == to {
            return;
        }
        let role = if gone { pace.out } else { pace.back };
        role.go(&mut self.way, to, motion);
        role.fade_to(&mut self.alpha, 1.0 - to, motion);
        self.stepped.get_or_insert(now);
    }

    /// Move to `now`. Returns whether it still moves.
    pub fn tick(&mut self, now: Instant) -> bool {
        let Some(at) = self.stepped else { return false };
        let dt = nova_anim::clock::between(at, now);
        self.stepped = Some(now);
        // Not short-circuiting: both advance.
        let moving = self.way.step(dt) | self.alpha.step(dt);
        if !moving {
            self.stepped = None;
        }
        moving
    }

    pub fn away(&self) -> Away {
        Away { way: self.way.value(), alpha: self.alpha.value() }
    }

    /// Where it heads: gone or home.
    pub fn gone(&self) -> bool {
        self.way.target() >= 0.5
    }

    /// There at once, where it heads: nothing left to move.
    pub fn settle(&mut self) {
        *self = Self::new(self.gone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn run(s: &mut Shift, from: Instant, secs: f32) -> (Instant, Vec<Away>) {
        let mut seen = Vec::new();
        let mut t = from;
        while t < from + Duration::from_secs_f32(secs) {
            t += Duration::from_millis(16);
            if !s.tick(t) {
                break;
            }
            seen.push(s.away());
        }
        (t, seen)
    }

    #[test]
    fn the_dock_slides_away_fading_and_rests_with_nothing_due() {
        let t0 = Instant::now();
        let mut s = Shift::new(false);
        assert_eq!(s.away(), Away::HOME);
        assert!(!s.tick(t0), "at rest nothing moves");
        s.set(true, &DOCK, t0, true);
        let (t, seen) = run(&mut s, t0, 2.0);
        assert_eq!(s.away(), Away::GONE, "all the way, faded out");
        assert!(seen.windows(2).all(|w| w[1].way >= w[0].way && w[1].way <= 1.0), "the exit spring does not overshoot");
        let faded = seen.iter().position(|a| a.alpha == 0.0).unwrap();
        assert!(faded <= 11, "faded in about 160 ms ({faded} frames)");
        assert!(t - t0 < Duration::from_millis(700), "and rests soon after: {:?}", t - t0);
        assert!(!s.tick(t + Duration::from_secs(1)), "then nothing moves");
    }

    #[test]
    fn it_turns_back_from_where_it_is_and_reduced_motion_dissolves() {
        let t0 = Instant::now();
        let mut s = Shift::new(false);
        s.set(true, &DOCK, t0, true);
        let (t, _) = run(&mut s, t0, 0.08);
        let half = s.away();
        assert!(half.way > 0.0 && half.way < 1.0);
        s.set(false, &DOCK, t, true);
        s.tick(t + Duration::from_millis(16));
        assert!((s.away().way - half.way).abs() < 0.2, "no jump when it turns back");
        run(&mut s, t, 2.0);
        assert!(s.away().way.abs() < 0.02 && s.away().alpha == 1.0, "home again: {:?}", s.away());
        let mut still = Shift::new(false);
        still.set(true, &BAR, t0, false);
        assert_eq!(still.away().way, 1.0, "it does not slide");
        assert!(still.tick(t0 + Duration::from_millis(60)) && still.away().alpha > 0.0 && still.away().alpha < 1.0, "it dissolves");
        assert!(!still.tick(t0 + Duration::from_millis(130)), "in 120 ms");
        assert_eq!(still.away(), Away::GONE);
        still.set(true, &BAR, t0, true);
        assert!(!still.tick(t0 + Duration::from_millis(150)), "the same place again changes nothing");
    }

    #[test]
    fn settled_it_is_where_it_heads_with_nothing_to_move() {
        let t0 = Instant::now();
        let mut s = Shift::new(false);
        s.set(true, &DOCK, t0, true);
        s.settle();
        assert_eq!((s.away(), s.gone()), (Away::GONE, true));
        assert!(!s.tick(t0 + Duration::from_millis(16)), "no frames due");
    }

    // T28: the server settles its top bar where it heads and tells the
    // client only that (`BarModel::away_to`); the client draws it in with
    // its own `Shift` by `BAR`. Two shifts told the same at the same
    // instants are where each other is, and a settled one rests exactly
    // home or gone, so the server's model of it does not change frame by frame.
    #[test]
    fn the_bar_settled_rests_exactly_where_it_heads_and_two_alike_move_alike() {
        let t0 = Instant::now();
        for gone in [true, false] {
            let mut s = Shift::new(!gone);
            s.set(gone, &BAR, t0, true);
            s.settle();
            assert_eq!(s.away(), if gone { Away::GONE } else { Away::HOME });
            assert!(!s.tick(t0 + Duration::from_millis(16)), "settled, nothing moves");
        }
        for motion in [true, false] {
            let (mut a, mut b) = (Shift::new(false), Shift::new(false));
            a.set(true, &BAR, t0, motion);
            b.set(true, &BAR, t0, motion);
            let mut t = t0;
            for _ in 0..60 {
                t += Duration::from_millis(16);
                assert_eq!(a.tick(t), b.tick(t));
                assert_eq!(a.away(), b.away(), "motion {motion}, {:?} on", t - t0);
            }
            assert_eq!(a.away(), Away::GONE, "drawn in by the end");
        }
    }
}
