// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The desktops of one monitor as a strip, side by side, and where it
//! stands: a position in desktops on the role «Смена стола»
//! ([`Role::DESK`]) that keeps its speed when it is aimed elsewhere
//! mid-way, takes the fingers' speed when they let go, and can be knocked
//! against the end. With less motion it does as every role does: the
//! position is there at once and the picture dissolves into the new
//! desktop on the role's fade ([`nova_anim::Fade::DISSOLVE`], 120 ms).
//! What part of which desktop the screen shows is [`Strip::shown`]. Pure.

use nova_anim::{Animated, Role, Spring, Tween};

/// The knock against the first or the last desktop, desktops per second:
/// on [`nova_anim::Spring::DESK`] it gives about 4 % of a screen and comes back.
pub const BUMP: f64 = 2.8;
/// At rest within half a pixel of a 4K screen (a desktop is 3840 of
/// them): below what the eye sees, and well above what `f32` resolves
/// near the last desktops, so the strip does come to rest there.
const REST: f32 = 0.5 / 3840.0;

/// With less motion: desktop `from` dissolving into `to` in place,
/// `alpha` how much of `to` shows.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Dissolve {
    from: usize,
    to: usize,
    alpha: Tween,
}

/// Where the strip stands, in desktops, and the dissolve under way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strip {
    pos: Animated,
    dissolve: Option<Dissolve>,
}

impl Strip {
    /// At rest on desktop `at`.
    pub fn new(at: usize) -> Self {
        Self { pos: Animated::new(at as f32, Role::DESK.spring).with_rest(REST), dissolve: None }
    }

    pub fn pos(&self) -> f64 {
        f64::from(self.pos.value())
    }

    /// The desktop it heads for.
    pub fn target(&self) -> f64 {
        f64::from(self.pos.target())
    }

    #[cfg(test)]
    fn velocity(&self) -> f64 {
        f64::from(self.pos.velocity())
    }

    /// Head for desktop `to` from where it is, as fast as it goes now, on
    /// `spring` (a look's own, [`super::look::Look::spring`]); with less
    /// motion (`motion` off) be there and dissolve from what shows now.
    pub fn aim(&mut self, to: usize, motion: bool, spring: Spring) {
        if motion {
            self.dissolve = None;
            self.pos.set_spring(spring);
            self.pos.set_target(to as f32);
            return;
        }
        // What shows now: a dissolve under way, or the fingers' place between two.
        let (a, b, shown) = match self.dissolve {
            Some(d) => (d.from, d.to, d.alpha.value()),
            None => {
                let p = self.pos.value().max(0.0);
                (p.floor() as usize, p.floor() as usize + 1, p.fract())
            }
        };
        let (from, at, end) = if to == b {
            (a, shown, 1.0)
        } else if to == a {
            (a, shown, 0.0)
        } else {
            // Elsewhere: from the desktop that shows most.
            (if shown >= 0.5 { b } else { a }, 0.0, 1.0)
        };
        let to_b = if to == a && from == a { b } else { to };
        let mut alpha = Tween::new(at);
        Role::DESK.fade_to(&mut alpha, end, false);
        self.dissolve = (at != end).then_some(Dissolve { from, to: to_b, alpha });
        Role::DESK.go(&mut self.pos, to as f32, false);
    }

    /// Faster by `v` desktops per second (a knock, or the fingers' speed).
    pub fn kick(&mut self, v: f64) {
        self.pos.set_velocity(self.pos.velocity() + v as f32);
    }

    /// Fingers hold it at `pos`: no spring, no speed of its own.
    pub fn hold(&mut self, pos: f64) {
        self.dissolve = None;
        self.pos.snap(pos as f32);
    }

    #[cfg(test)]
    pub fn settled(&self) -> bool {
        self.pos.is_settled() && self.dissolve.is_none()
    }

    /// On by `dt` seconds; whether it still moves.
    pub fn step(&mut self, dt: f64) -> bool {
        let moving = self.pos.step(dt as f32);
        let fading = self.dissolve.as_mut().is_some_and(|d| d.alpha.step(dt as f32));
        if !fading {
            self.dissolve = None;
        }
        moving || fading
    }

    /// What a screen shows of `count` desktops: the one or two the strip
    /// straddles side by side, or with `dissolve` («Меньше движения») a
    /// dissolve under way, or the two the fingers hold between, in place.
    pub fn shown(&self, count: usize, dissolve: bool) -> Vec<Shown> {
        match self.dissolve {
            Some(d) if dissolve => {
                let t = d.alpha.value().clamp(0.0, 1.0);
                [(d.from, 1.0 - t), (d.to, t)].into_iter().filter(|&(w, a)| w < count && a > 0.0).map(|(workspace, alpha)| Shown { workspace, shift: 0.0, alpha, scale: 1.0 }).collect()
            }
            _ => shown_at(self.pos(), count, dissolve),
        }
    }
}

/// A desktop the screen shows: `shift` screens to the right of it (one
/// to the left at -1), seen through `alpha`, drawn `scale` of its size
/// about the middle of the screen ([`super::look`]; 1 on the strip).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    pub workspace: usize,
    pub shift: f32,
    pub alpha: f32,
    pub scale: f32,
}

/// What a screen shows with the strip at `pos` of `count` desktops: the
/// one or two it straddles side by side, or with `dissolve` («Меньше
/// движения») both in place, one fading into the other. Past the ends
/// the end desktop moves off and the wallpaper shows.
fn shown_at(pos: f64, count: usize, dissolve: bool) -> Vec<Shown> {
    if count == 0 {
        return Vec::new();
    }
    let last = (count - 1) as f64;
    let pos = if dissolve { pos.clamp(0.0, last) } else { pos };
    let a = pos.floor().clamp(0.0, last);
    [a, a + 1.0]
        .into_iter()
        .filter(|&w| w <= last)
        .filter_map(|w| {
            let d = w - pos;
            (d.abs() < 1.0).then(|| if dissolve { Shown { workspace: w as usize, shift: 0.0, alpha: (1.0 - d.abs()) as f32, scale: 1.0 } } else { Shown { workspace: w as usize, shift: d as f32, alpha: 1.0, scale: 1.0 } })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &mut Strip, secs: f64) -> (f64, f64) {
        let (mut lo, mut hi) = (s.pos(), s.pos());
        let mut t = 0.0;
        while t < secs {
            s.step(1.0 / 120.0);
            lo = lo.min(s.pos());
            hi = hi.max(s.pos());
            t += 1.0 / 120.0;
        }
        (lo, hi)
    }

    #[test]
    fn a_switch_goes_without_overshoot_in_about_a_third_of_a_second() {
        let mut s = Strip::new(0);
        s.aim(1, true, Spring::DESK);
        assert!(s.step(1.0 / 120.0));
        let (_, hi) = run(&mut s, 0.3);
        assert!(s.pos() > 0.99, "{} at 300 ms", s.pos());
        assert!(hi <= 1.0);
        run(&mut s, 1.0);
        assert!(s.settled() && s.pos() == 1.0);
        assert!(!s.step(1.0 / 120.0), "at rest it says so");
    }

    #[test]
    fn aimed_back_mid_way_it_turns_without_a_jump() {
        let mut s = Strip::new(0);
        s.aim(1, true, Spring::DESK);
        run(&mut s, 0.08);
        let (at, v) = (s.pos(), s.velocity());
        assert!(at > 0.1 && at < 0.9 && v > 0.0);
        s.aim(0, true, Spring::DESK);
        assert_eq!((s.pos(), s.velocity()), (at, v), "it goes on from where it is, as fast");
        s.step(1.0 / 240.0);
        assert!(s.pos() > at, "still going right for a moment");
        run(&mut s, 1.0);
        assert_eq!(s.pos(), 0.0);
    }

    #[test]
    fn several_desktops_in_one_go() {
        let mut s = Strip::new(0);
        s.aim(3, true, Spring::DESK);
        let (_, hi) = run(&mut s, 1.0);
        assert!(s.settled() && s.pos() == 3.0 && hi <= 3.0);
    }

    #[test]
    fn released_fingers_hand_over_their_speed() {
        let mut s = Strip::new(1);
        s.hold(1.3);
        s.aim(2, true, Spring::DESK);
        s.kick(3.0);
        let before = s.pos();
        s.step(1.0 / 120.0);
        assert!(s.pos() - before > 3.0 / 120.0 * 0.9, "the first frame goes on at the fingers' speed");
        run(&mut s, 1.0);
        assert_eq!(s.pos(), 2.0);
    }

    #[test]
    fn a_knock_at_the_end_gives_a_little_and_comes_back() {
        let mut s = Strip::new(3);
        s.kick(BUMP);
        let (_, hi) = run(&mut s, 1.0);
        assert!(hi - 3.0 > 0.025 && hi - 3.0 < 0.05, "gives {}", hi - 3.0);
        assert!(s.settled() && s.pos() == 3.0);
    }

    #[test]
    fn a_late_frame_does_not_throw_it_off() {
        let mut s = Strip::new(0);
        s.aim(2, true, Spring::DESK);
        s.step(0.5);
        assert!(s.pos().is_finite() && s.pos() <= 2.0 && s.pos() > 1.5);
    }

    #[test]
    fn the_screen_shows_the_desktops_it_straddles() {
        assert_eq!(shown_at(1.0, 3, false), vec![Shown { workspace: 1, shift: 0.0, alpha: 1.0, scale: 1.0 }]);
        let s = shown_at(0.25, 3, false);
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].workspace, s[0].shift), (0, -0.25), "the one left goes off to the left");
        assert_eq!((s[1].workspace, s[1].shift), (1, 0.75));
        // Past the ends: the end desktop moves off, nothing beyond it.
        assert_eq!(shown_at(-0.25, 3, false), vec![Shown { workspace: 0, shift: 0.25, alpha: 1.0, scale: 1.0 }]);
        assert_eq!(shown_at(2.25, 3, false), vec![Shown { workspace: 2, shift: -0.25, alpha: 1.0, scale: 1.0 }]);
        assert!(shown_at(0.5, 0, false).is_empty());
    }

    #[test]
    fn with_less_motion_it_is_there_at_once_and_dissolves_in_120_ms() {
        let mut s = Strip::new(0);
        s.aim(1, false, Spring::DESK);
        assert_eq!(s.pos(), 1.0, "no sliding");
        assert_eq!(s.shown(3, true), vec![Shown { workspace: 0, shift: 0.0, alpha: 1.0, scale: 1.0 }], "the old one first");
        assert!(s.step(0.06));
        let half = s.shown(3, true);
        assert_eq!(half.iter().map(|x| x.workspace).collect::<Vec<_>>(), [0, 1]);
        assert!(half.iter().all(|x| x.shift == 0.0 && x.alpha > 0.0 && x.alpha < 1.0), "{half:?}");
        assert!(!s.step(0.061), "done in 120 ms");
        assert!(s.settled());
        assert_eq!(s.shown(3, true), vec![Shown { workspace: 1, shift: 0.0, alpha: 1.0, scale: 1.0 }]);
    }

    #[test]
    fn with_less_motion_a_second_switch_dissolves_on_from_what_shows() {
        let mut s = Strip::new(0);
        s.aim(1, false, Spring::DESK);
        s.step(0.03);
        let shown = s.shown(3, true)[1].alpha;
        s.aim(0, false, Spring::DESK);
        let back = s.shown(3, true);
        assert!((back[1].alpha - shown).abs() < 1e-6, "no jump: {back:?}");
        assert!(!s.step(0.13));
        assert_eq!(s.shown(3, true), vec![Shown { workspace: 0, shift: 0.0, alpha: 1.0, scale: 1.0 }]);
        // Let go between two after a swipe: from the fingers' blend.
        s.hold(1.3);
        s.aim(1, false, Spring::DESK);
        let from = s.shown(3, true);
        assert!(from.iter().any(|x| x.workspace == 2 && (x.alpha - 0.3).abs() < 1e-3), "{from:?}");
        s.step(0.2);
        assert_eq!(s.shown(3, true), vec![Shown { workspace: 1, shift: 0.0, alpha: 1.0, scale: 1.0 }]);
    }

    #[test]
    fn with_less_motion_one_fades_into_the_other_in_place() {
        let s = shown_at(0.25, 3, true);
        assert_eq!(s, vec![Shown { workspace: 0, shift: 0.0, alpha: 0.75, scale: 1.0 }, Shown { workspace: 1, shift: 0.0, alpha: 0.25, scale: 1.0 }]);
        assert_eq!(shown_at(-0.2, 3, true), vec![Shown { workspace: 0, shift: 0.0, alpha: 1.0, scale: 1.0 }], "no give past the ends");
    }
}
