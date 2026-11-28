// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Увеличение»: how far the dock is magnified, on the frame clock, and
//! where along it the pointer is ([`nova_shell_ui::DockLens`] lays the
//! icons out). The pointer over the dock sets the target; leaving it, the
//! icons shrink back where it left. Only the amount moves on a spring
//! ([`Role::MAGNIFY`]): along the dock the icons follow the pointer at
//! once. At rest nothing here wakes the loop. The compositor's dock
//! (`nova-comp/src/chrome/dock_bar`) and the client's (`nova-remote-client/src/local/dock.rs`)
//! both move it, so the client's grows as the server's would, frame for frame.

use nova_anim::{Animated, Role};
use nova_shell_ui::DockLens;
use std::time::Instant;

/// How far the dock is magnified and where along it, on the frame clock.
#[derive(Debug, Clone, Copy)]
pub struct Magnify {
    /// 0 at rest, 1 magnified.
    amount: Animated,
    /// The pointer's x on the dock's output, or where it left.
    at: f32,
    /// When it was last moved; none while it rests.
    stepped: Option<Instant>,
}

impl Default for Magnify {
    fn default() -> Self {
        Self { amount: Animated::new(0.0, Role::MAGNIFY.spring), at: 0.0, stepped: None }
    }
}

impl Magnify {
    /// The pointer is at `at` over the dock, or (`None`) away from it, or
    /// magnification is off. Returns whether the dock looks different now.
    /// `motion` off: nothing grows (the dock is drawn as without it).
    pub fn point(&mut self, at: Option<f32>, now: Instant, motion: bool) -> bool {
        let to = if at.is_some() && motion { 1.0 } else { 0.0 };
        let shown = self.shown();
        let moved = match at {
            Some(x) if motion && x != self.at => {
                self.at = x;
                shown
            }
            _ => false,
        };
        if self.amount.target() != to {
            Role::MAGNIFY.go(&mut self.amount, to, motion);
            self.stepped.get_or_insert(now);
            return true;
        }
        moved
    }

    /// Move to `now`. Returns whether it still moves.
    pub fn tick(&mut self, now: Instant) -> bool {
        let Some(at) = self.stepped else { return false };
        let dt = nova_anim::clock::between(at, now);
        self.stepped = Some(now);
        let moving = self.amount.step(dt);
        if !moving {
            self.stepped = None;
        }
        moving
    }

    /// Something of it shows or is on its way.
    fn shown(&self) -> bool {
        self.amount.value() > 0.0 || self.amount.target() > 0.0
    }

    /// What the dock is drawn with, magnified at most `peak` times.
    pub fn lens(&self, peak: f32) -> DockLens {
        DockLens { at: self.at, amount: self.amount.value(), peak }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_anim::{Animated, Role};
    use nova_shell_ui::DockLens;
    use std::time::{Duration, Instant};

    /// One frame of a 120 Hz screen.
    const STEP: Duration = Duration::from_micros(8333);

    /// Frames of 120 Hz from `t` until it rests, at most `secs`.
    fn run(m: &mut Magnify, mut t: Instant, secs: f32) -> (Instant, Vec<f32>) {
        let mut seen = Vec::new();
        let end = t + Duration::from_secs_f32(secs);
        while t < end {
            t += STEP;
            if !m.tick(t) {
                break;
            }
            seen.push(m.lens(2.0).amount);
        }
        (t, seen)
    }

    /// What the compositor's dock did before the type was shared
    /// (`nova-comp/src/chrome/dock_bar/magnify.rs`): the amount on
    /// `Role::MAGNIFY`'s spring, stepped by `nova_anim::clock::between`
    /// from the moment the pointer came or left. Every frame from `t0`
    /// heading for `to` from `from`, until it rests.
    fn before(from: Animated, to: f32, t0: Instant) -> Vec<f32> {
        let mut a = from;
        Role::MAGNIFY.go(&mut a, to, true);
        let (mut at, mut seen) = (t0, Vec::new());
        for _ in 0..240 {
            let now = at + STEP;
            let moving = a.step(nova_anim::clock::between(at, now));
            at = now;
            seen.push(a.value());
            if !moving {
                break;
            }
        }
        seen
    }

    /// Frames of the shared type, until it rests, as `before` counts them.
    fn frames(m: &mut Magnify, t0: Instant) -> (Instant, Vec<f32>) {
        let (mut t, mut seen) = (t0, Vec::new());
        for _ in 0..240 {
            t += STEP;
            let moving = m.tick(t);
            seen.push(m.lens(2.0).amount);
            if !moving {
                break;
            }
        }
        (t, seen)
    }

    #[test]
    fn magnify_grows_and_shrinks_as_the_compositor_did_at_the_start_the_middle_and_the_end() {
        let t0 = Instant::now();
        let mut m = Magnify::default();
        assert_eq!(m.lens(2.0), DockLens { at: 0.0, amount: 0.0, peak: 2.0 }, "at rest nothing is grown");
        assert!(m.point(Some(500.0), t0, true));
        assert_eq!(m.lens(2.0).amount, 0.0, "step 0: the pointer came, nothing grew yet");
        let (t, grown) = frames(&mut m, t0);
        let was = before(Animated::new(0.0, Role::MAGNIFY.spring), 1.0, t0);
        assert_eq!(grown.len(), was.len(), "it rests on the same frame");
        let mid = grown.len() / 2;
        for k in [0, mid, grown.len() - 1] {
            assert_eq!(grown[k].to_bits(), was[k].to_bits(), "frame {k} of {}: {} against {}", grown.len(), grown[k], was[k]);
        }
        assert_eq!(grown, was, "every frame as before");
        assert_eq!(m.lens(2.0), DockLens { at: 500.0, amount: 1.0, peak: 2.0 }, "the end: grown, where the pointer is");

        assert!(m.point(None, t, true), "left: it shrinks");
        let (_, shrunk) = frames(&mut m, t);
        let mut full = Animated::new(0.0, Role::MAGNIFY.spring);
        full.snap(1.0);
        let was = before(full, 0.0, t);
        assert_eq!(shrunk.len(), was.len());
        let mid = shrunk.len() / 2;
        for k in [0, mid, shrunk.len() - 1] {
            assert_eq!(shrunk[k].to_bits(), was[k].to_bits(), "frame {k} of {}: {} against {}", shrunk.len(), shrunk[k], was[k]);
        }
        assert_eq!(m.lens(2.0), DockLens { at: 500.0, amount: 0.0, peak: 2.0 }, "back where the pointer left");
    }

    #[test]
    fn magnify_grows_in_quickly_without_overshoot_and_shrinks_back_where_the_pointer_left() {
        let t0 = Instant::now();
        let mut m = Magnify::default();
        assert!(!m.tick(t0), "at rest nothing moves");
        assert!(m.point(Some(500.0), t0, true), "the pointer came: redraw");
        let (t, seen) = run(&mut m, t0, 1.0);
        assert!(seen.windows(2).all(|w| w[1] >= w[0]) && seen.iter().all(|&a| a <= 1.0), "no overshoot: {seen:?}");
        assert!(seen[29] > 0.97, "all but there in a quarter second: {}", seen[29]);
        assert!(seen.len() < 48, "at rest within 0.4 s: {} frames at 120 Hz", seen.len());
        assert_eq!(m.lens(2.0).amount, 1.0);
        assert!(m.point(Some(520.0), t, true), "magnified, a move is redrawn");
        assert!(!m.tick(t), "but nothing animates: the icons follow the pointer");
        assert!(!m.point(Some(520.0), t, true), "the same place: nothing to draw");
        assert!(m.point(None, t, true), "left: it shrinks");
        let (_, seen) = run(&mut m, t, 1.0);
        assert!(!seen.is_empty() && seen.windows(2).all(|w| w[1] <= w[0]));
        assert_eq!(m.lens(2.0), DockLens { at: 520.0, amount: 0.0, peak: 2.0 }, "back where the pointer left");
        assert!(!m.point(None, t, true) && !m.tick(t + Duration::from_secs(1)), "at rest away: nothing wakes");
    }

    #[test]
    fn magnify_at_rest_a_pointer_moving_elsewhere_or_with_less_motion_changes_nothing() {
        let t0 = Instant::now();
        let mut m = Magnify::default();
        assert!(!m.point(None, t0, true));
        assert!(!m.point(Some(10.0), t0, false) && !m.tick(t0 + Duration::from_millis(16)), "less motion: nothing grows");
        assert_eq!(m.lens(1.5).amount, 0.0);
        assert_eq!(m.lens(1.5).at, 0.0, "with less motion the pointer is not followed either");
    }

    #[test]
    fn magnify_with_motion_turned_off_while_grown_shrinks_at_once() {
        let t0 = Instant::now();
        let mut m = Magnify::default();
        m.point(Some(300.0), t0, true);
        let (t, _) = run(&mut m, t0, 1.0);
        assert_eq!(m.lens(2.0).amount, 1.0);
        assert!(m.point(Some(300.0), t, false), "motion off: it changes");
        assert_eq!(m.lens(2.0).amount, 0.0, "no motion: gone at once, no spring");
        assert!(!m.tick(t + STEP), "and nothing animates after");
    }

    #[test]
    fn magnify_follows_the_pointer_along_the_dock_while_it_grows() {
        let t0 = Instant::now();
        let mut m = Magnify::default();
        m.point(Some(100.0), t0, true);
        let t = t0 + STEP;
        assert!(m.tick(t));
        assert!(m.point(Some(180.0), t, true), "growing: a move is drawn");
        assert_eq!(m.lens(2.0).at, 180.0, "along the dock it follows at once");
        assert!(m.tick(t + STEP), "the amount goes on growing");
    }

    #[test]
    fn magnify_coming_back_as_it_shrinks_turns_it_round_with_its_speed() {
        let t0 = Instant::now();
        let mut m = Magnify::default();
        m.point(Some(100.0), t0, true);
        let (t, _) = run(&mut m, t0, 1.0);
        m.point(None, t, true);
        let mut t = t;
        for _ in 0..4 {
            t += STEP;
            m.tick(t);
        }
        let mid = m.lens(2.0).amount;
        assert!(mid > 0.0 && mid < 1.0);
        m.point(Some(140.0), t, true);
        t += STEP;
        m.tick(t);
        assert!((m.lens(2.0).amount - mid).abs() < 0.2, "no jump: {mid} → {}", m.lens(2.0).amount);
    }

    #[test]
    fn magnify_is_a_copy_a_dock_keeps_by_value() {
        fn shared<T: Copy + Clone + std::fmt::Debug + Default>() {}
        shared::<Magnify>();
    }
}
