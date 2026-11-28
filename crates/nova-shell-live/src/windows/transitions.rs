// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How windows come, go and take focus, with no time or Wayland in it: a
//! window grows in from 94 % ([`Role::WINDOW_OPEN`]), rising 10 px, as it
//! fades in — one started from the Dock flies out of its icon instead
//! ([`Origin`]); a closed one shrinks to 96 % ([`Role::WINDOW_CLOSE`]), without
//! overshoot, as it fades out in 180 ms — from wherever its coming in had
//! got to, at the speed it had; focus lights a frame up ([`Role::FOCUS`])
//! as it lets the one before go. With less motion each of them is the
//! dissolve every role has.

use nova_anim::{Animated, Role, Tween};
use nova_core::{Rect, WindowId};
use std::collections::{HashMap, HashSet};

/// The size a window grows from (the kit's `scale(.94)`).
pub const START: f32 = 0.94;
/// How far below its place it starts (`translateY(10px)`).
pub const RISE: f32 = 10.0;
/// The size a closed window shrinks to (`scale(.96)`).
pub const END: f32 = 0.96;
/// A closing window's size rests within this of 96 % (a tenth of a pixel
/// on a 1000 px window).
const SCALE_REST: f32 = 1e-4;

/// How a window is drawn now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    /// Its size about the middle of its place, 1 at rest.
    pub scale: f32,
    /// How far below its place, px.
    pub drop: f32,
    pub alpha: f32,
    /// How far off its frame it is drawn as it glides to a new place
    /// ([`super::glide`]), x and y.
    pub shift: (f32, f32),
}

impl Pose {
    pub const REST: Pose = Pose { scale: 1.0, drop: 0.0, alpha: 1.0, shift: (0.0, 0.0) };
}

/// Where a window coming in starts: the place of what it came out of (its
/// Dock icon), as its size against its own and how far its middle is off
/// its frame's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Origin {
    pub scale: f32,
    pub shift: (f32, f32),
}

impl Origin {
    /// The smallest a window starts at: a window far bigger than its icon
    /// still starts as something seen.
    const SMALLEST: f32 = 0.04;

    /// A window placed at `frame` coming out of `icon`, both in the same space.
    pub fn of(icon: Rect, frame: Rect) -> Origin {
        let scale = (icon.w / frame.w.max(1.0)).max(icon.h / frame.h.max(1.0)).clamp(Self::SMALLEST, 1.0);
        let middle = |r: Rect| (r.x + r.w / 2.0, r.y + r.h / 2.0);
        let ((ix, iy), (fx, fy)) = (middle(icon), middle(frame));
        Origin { scale, shift: (ix - fx, iy - fy) }
    }
}

/// A window coming in: how far it has grown (0 → 1) and how opaque it is.
struct Coming {
    grown: Animated,
    alpha: Tween,
    /// Out of its Dock icon, not grown in place.
    from: Option<Origin>,
    /// Not drawn yet: its first frame shows it unseen, as it starts
    /// ([`Transitions::step`]).
    unseen: bool,
}

impl Coming {
    /// The size it starts at.
    fn start(&self) -> f32 {
        self.from.map_or(START, |o| o.scale)
    }

    fn pose(&self) -> Pose {
        let g = self.grown.value();
        let alpha = self.alpha.value().clamp(0.0, 1.0);
        let scale = self.start() + (1.0 - self.start()) * g;
        match self.from {
            Some(o) => Pose { scale, drop: 0.0, alpha, shift: (o.shift.0 * (1.0 - g), o.shift.1 * (1.0 - g)) },
            None => Pose { scale, drop: RISE * (1.0 - g), alpha, shift: (0.0, 0.0) },
        }
    }
}

/// A closed window's picture going: its size on its way to [`END`], how
/// far below its place it was when it closed, its opacity.
struct Going {
    key: u64,
    scale: Animated,
    drop: f32,
    alpha: Tween,
}

#[derive(Default)]
pub struct Transitions {
    /// Windows that have shown content: each comes in once.
    seen: HashSet<WindowId>,
    coming: HashMap<WindowId, Coming>,
    going: Vec<Going>,
    /// The focused window as last told, and frames on their way to or
    /// from being lit by it.
    focused: Option<WindowId>,
    lit: HashMap<WindowId, Tween>,
}

impl Transitions {
    /// Nothing moves and nothing is drawn differently.
    pub fn is_still(&self) -> bool {
        self.coming.is_empty() && self.going.is_empty() && self.lit.is_empty()
    }

    /// A window comes in or a closed one goes: its size, place and
    /// opacity move.
    pub fn posing(&self) -> bool {
        !self.coming.is_empty() || !self.going.is_empty()
    }

    /// A frame lights up or goes dim by focus.
    pub fn lighting(&self) -> bool {
        !self.lit.is_empty()
    }

    /// The windows drawn differently while it moves: coming in, or their
    /// frames lighting up or going dim.
    pub fn touched(&self) -> impl Iterator<Item = WindowId> + '_ {
        self.coming.keys().chain(self.lit.keys()).copied()
    }

    /// Whether `id` has shown content before.
    pub fn knows(&self, id: WindowId) -> bool {
        self.seen.contains(&id)
    }

    /// Window `id` shows content for the first time; `shown`: on a desktop
    /// someone sees, where it comes in — out of `from` when it was started
    /// from the Dock, else growing in place. One that first shows elsewhere
    /// is simply there when its desktop is. Whether it came in now.
    pub fn mapped(&mut self, id: WindowId, shown: bool, from: Option<Origin>, motion: bool) -> bool {
        if !self.seen.insert(id) || !shown {
            return false;
        }
        let (mut grown, mut alpha) = (Animated::new(0.0, Role::WINDOW_OPEN.spring), Tween::new(0.0));
        Role::WINDOW_OPEN.go(&mut grown, 1.0, motion);
        Role::WINDOW_OPEN.fade_to(&mut alpha, 1.0, motion);
        // With less motion it dissolves in place, wherever it came from.
        let from = from.filter(|_| motion);
        self.coming.insert(id, Coming { grown, alpha, from, unseen: true });
        true
    }

    /// Forget the windows `alive` says are gone.
    pub fn forget(&mut self, alive: impl Fn(WindowId) -> bool) {
        self.seen.retain(|id| alive(*id));
        self.coming.retain(|id, _| alive(*id));
        self.lit.retain(|id, _| alive(*id));
    }

    /// The focused window is `focused` now: its frame lights up, the one
    /// before goes dim, each from where it is.
    pub fn focus(&mut self, focused: Option<WindowId>, motion: bool) {
        if focused == self.focused {
            return;
        }
        for (id, to) in [(self.focused, 0.0), (focused, 1.0)] {
            let Some(id) = id else { continue };
            Role::FOCUS.fade_to(self.lit.entry(id).or_insert_with(|| Tween::new(1.0 - to)), to, motion);
        }
        self.focused = focused;
    }

    /// Focus was on `focused` before anyone watched: frames are lit as
    /// they stay, nothing fades.
    pub fn focus_found(&mut self, focused: Option<WindowId>) {
        self.lit.clear();
        self.focused = focused;
    }

    /// Focus moved to `focused` from a window whose frame it shows now
    /// (`same_frame`: another tab of it): the frame's light stays as it
    /// was, neither going dim nor lighting up again.
    pub fn pass_light(&mut self, focused: Option<WindowId>, same_frame: impl Fn(WindowId, WindowId) -> bool) {
        let (Some(was), Some(now)) = (self.focused, focused) else { return };
        if was == now || !same_frame(was, now) {
            return;
        }
        match self.lit.remove(&was) {
            Some(t) => self.lit.insert(now, t),
            None => self.lit.remove(&now),
        };
        self.focused = focused;
    }

    /// Window `id` closed, its picture under `key`: it shrinks and fades
    /// out from how it is drawn now — one still coming in turns round
    /// where it is, at the speed it grew.
    pub fn close(&mut self, key: u64, id: WindowId, motion: bool) {
        let role = Role::WINDOW_CLOSE;
        let (scale, speed, drop, alpha) = match self.coming.remove(&id) {
            Some(c) => {
                let p = c.pose();
                (p.scale, (1.0 - c.start()) * c.grown.velocity(), p.drop, p.alpha)
            }
            None => (1.0, 0.0, 0.0, 1.0),
        };
        let mut scale = Animated::new(scale, role.spring).with_rest(SCALE_REST).with_velocity(if motion { speed } else { 0.0 });
        // With less motion it stays the size it is and only dissolves.
        let to = if motion { END } else { scale.value() };
        role.go(&mut scale, to, motion);
        let mut alpha = Tween::new(alpha);
        role.fade_to(&mut alpha, 0.0, motion);
        self.going.push(Going { key, scale, drop, alpha });
    }

    /// Move on by `dt` seconds; what came to rest is let go. True while
    /// something moves.
    pub fn step(&mut self, dt: f32) -> bool {
        let mut moving = false;
        for c in self.coming.values_mut() {
            // Its first frame draws it where it starts, unseen: that frame
            // takes its app's first buffer onto the GPU (a terminal's is
            // 11 MB at 4K, 3 ms) and nothing of its frame, which fades in
            // from the next one with its shadows and glass.
            if std::mem::take(&mut c.unseen) {
                moving = true;
                continue;
            }
            moving |= c.grown.step(dt) | c.alpha.step(dt);
        }
        self.coming.retain(|_, c| !c.grown.is_settled() || !c.alpha.is_settled());
        // A picture is gone once it has faded, whatever its size.
        for g in &mut self.going {
            g.scale.step(dt);
            moving |= g.alpha.step(dt);
        }
        self.going.retain(|g| !g.alpha.is_settled());
        for t in self.lit.values_mut() {
            moving |= t.step(dt);
        }
        self.lit.retain(|_, t| !t.is_settled());
        moving
    }

    /// How window `id` is drawn.
    pub fn pose(&self, id: WindowId) -> Pose {
        self.coming.get(&id).map_or(Pose::REST, Coming::pose)
    }

    /// How lit window `id`'s frame is, 0 to 1; `focused` is what it is
    /// once at rest.
    pub fn lit(&self, id: WindowId, focused: bool) -> f32 {
        self.lit.get(&id).map_or(if focused { 1.0 } else { 0.0 }, |t| t.value().clamp(0.0, 1.0))
    }

    /// How the picture under `key` is drawn; `None` once it is gone.
    pub fn going(&self, key: u64) -> Option<Pose> {
        let g = self.going.iter().find(|g| g.key == key)?;
        Some(Pose { scale: g.scale.value(), drop: g.drop, alpha: g.alpha.value().clamp(0.0, 1.0), shift: (0.0, 0.0) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: WindowId = WindowId(1);
    const B: WindowId = WindowId(2);

    fn run(t: &mut Transitions, secs: f32) -> bool {
        let mut moving = false;
        for _ in 0..(secs * 60.0).round() as usize {
            moving = t.step(1.0 / 60.0);
        }
        moving
    }

    #[test]
    fn a_window_grows_in_from_94_percent_rising_as_it_fades_in() {
        let mut t = Transitions::default();
        t.mapped(A, true, None, true);
        assert_eq!(t.pose(A), Pose { scale: START, drop: RISE, alpha: 0.0, shift: (0.0, 0.0) });
        assert!(t.step(1.0 / 60.0));
        assert_eq!(t.pose(A).alpha, 0.0, "its first frame shows it where it starts, unseen");
        assert!(t.step(1.0 / 60.0));
        run(&mut t, 0.1);
        let p = t.pose(A);
        assert!(p.scale > START && p.scale < 1.0 && p.drop > 0.0 && p.drop < RISE, "{p:?}");
        assert!(p.alpha > 0.5 && p.alpha < 1.0, "most of the way in after 117 ms: {p:?}");
        run(&mut t, 0.1);
        assert_eq!(t.pose(A).alpha, 1.0, "faded in by 200 ms");
        assert!(t.pose(A).scale < 1.0, "while the spring still moves");
        assert!(!run(&mut t, 1.0), "it comes to rest");
        assert_eq!(t.pose(A), Pose::REST);
        assert!(t.is_still());
    }

    #[test]
    fn a_window_started_from_the_dock_flies_out_of_its_icon() {
        let mut t = Transitions::default();
        let frame = Rect::new(200.0, 100.0, 800.0, 600.0);
        let icon = Rect::new(560.0, 900.0, 48.0, 48.0);
        let from = Origin::of(icon, frame);
        assert_eq!(from, Origin { scale: 0.08, shift: (-16.0, 524.0) }, "as big as its icon, where it is");
        t.mapped(A, true, Some(from), true);
        let p = t.pose(A);
        assert_eq!((p.scale, p.shift, p.drop), (0.08, (-16.0, 524.0), 0.0), "it starts as its icon");
        t.step(1.0 / 60.0);
        run(&mut t, 0.12);
        let p = t.pose(A);
        assert!(p.scale > 0.3 && p.scale < 1.0 && p.shift.1 > 0.0 && p.shift.1 < 400.0, "on its way up and out: {p:?}");
        assert!(!run(&mut t, 2.0) && t.pose(A) == Pose::REST, "in its place");
        // With less motion it only dissolves in place.
        let mut t = Transitions::default();
        t.mapped(B, true, Some(from), false);
        assert_eq!((t.pose(B).scale, t.pose(B).shift), (1.0, (0.0, 0.0)), "no flight");
    }

    #[test]
    fn a_window_comes_in_once_and_only_where_it_is_seen() {
        let mut t = Transitions::default();
        assert!(!t.mapped(A, false, None, true));
        assert!(t.knows(A) && t.is_still(), "first shown on another desktop: just there");
        assert!(t.mapped(B, true, None, true), "it comes in: its sound plays");
        run(&mut t, 1.0);
        assert!(!t.mapped(B, true, None, true));
        assert!(t.is_still(), "a desktop switched back to does not bring it in again");
        t.forget(|id| id == A);
        assert!(!t.knows(B));
    }

    #[test]
    fn a_closed_window_shrinks_to_96_percent_and_fades_out_without_overshoot() {
        let mut t = Transitions::default();
        t.close(7, B, true);
        assert_eq!(t.going(7), Some(Pose::REST));
        let mut smallest: f32 = 1.0;
        for _ in 0..9 {
            assert!(t.step(1.0 / 60.0));
            smallest = smallest.min(t.going(7).unwrap().scale);
        }
        let p = t.going(7).unwrap();
        assert!(p.alpha > 0.0 && p.alpha < 0.5, "ease-in: slow first, gone fast: {p:?}");
        assert!(smallest >= END && p.scale < 0.98, "{p:?}");
        run(&mut t, 0.04);
        assert_eq!(t.going(7), None, "gone in 180 ms");
        assert!(t.is_still());
    }

    #[test]
    fn closed_while_it_comes_in_it_turns_round_where_it_is() {
        let mut t = Transitions::default();
        t.mapped(A, true, None, true);
        run(&mut t, 0.05);
        let p = t.pose(A);
        assert!(p.scale > START && p.scale < 0.99 && p.alpha < 1.0, "half way in: {p:?}");
        t.close(9, A, true);
        assert_eq!(t.pose(A), Pose::REST, "the window itself is let go");
        let g = t.going(9).unwrap();
        assert_eq!((g.scale, g.drop, g.alpha), (p.scale, p.drop, p.alpha), "no jump in size, place or opacity");
        t.step(1.0 / 240.0);
        assert!(t.going(9).unwrap().scale > p.scale, "still growing a moment at the speed it had");
        run(&mut t, 0.3);
        assert_eq!(t.going(9), None, "then gone");
    }

    #[test]
    fn focus_found_where_it_was_lights_nothing_up_and_moves_on_from_there() {
        let mut t = Transitions::default();
        t.focus(Some(A), true);
        t.focus_found(Some(B));
        assert!(t.is_still(), "no fade for what was there before");
        assert_eq!((t.lit(A, false), t.lit(B, true)), (0.0, 1.0));
        t.focus(Some(A), true);
        assert!(t.step(0.075) && t.lit(B, false) < 1.0, "from there on focus fades as ever");
    }

    #[test]
    fn focus_lights_the_new_frame_up_in_150_ms_as_the_old_one_dims() {
        let mut t = Transitions::default();
        t.focus(Some(A), true);
        run(&mut t, 1.0);
        assert_eq!((t.lit(A, true), t.lit(B, false)), (1.0, 0.0));
        t.focus(Some(B), true);
        assert!(t.step(0.075));
        let (a, b) = (t.lit(A, false), t.lit(B, true));
        assert!(a > 0.0 && a < 1.0 && b > 0.0 && b < 1.0 && (a + b - 1.0).abs() < 1e-4, "{a} {b}");
        assert!(!t.step(0.08), "done by 150 ms");
        assert_eq!((t.lit(A, false), t.lit(B, true)), (0.0, 1.0));
        assert!(t.is_still());
    }

    #[test]
    fn focus_taken_back_midway_turns_back_from_where_it_is() {
        let mut t = Transitions::default();
        t.focus(Some(A), true);
        run(&mut t, 1.0);
        t.focus(Some(B), true);
        t.step(0.05);
        let b = t.lit(B, true);
        t.focus(Some(A), true);
        assert_eq!(t.lit(B, false), b, "no jump");
        t.step(1.0 / 240.0);
        assert!(t.lit(B, false) < b);
    }

    #[test]
    fn with_less_motion_everything_is_a_120_ms_dissolve() {
        let mut t = Transitions::default();
        t.mapped(A, true, None, false);
        t.close(3, B, false);
        t.focus(Some(A), false);
        t.step(0.06);
        let g = t.going(3).unwrap();
        assert!(g.scale == 1.0 && g.alpha > 0.0 && g.alpha < 1.0, "{g:?}");
        // The window coming in shows unseen first, then fades in.
        t.step(0.0);
        let p = t.pose(A);
        assert_eq!((p.scale, p.drop), (1.0, 0.0), "no growing, no rising");
        t.step(0.06);
        assert!(t.pose(A).alpha > 0.0 && t.pose(A).alpha < 1.0);
        assert!(!t.step(0.061));
        assert!(t.is_still() && t.pose(A) == Pose::REST && t.going(3).is_none());
    }

    #[test]
    fn focus_moving_to_another_tab_of_the_frame_keeps_its_light() {
        let mut t = Transitions::default();
        t.focus(Some(A), true);
        run(&mut t, 1.0);
        assert!(!t.lighting());
        t.pass_light(Some(B), |_, _| true);
        t.focus(Some(B), true);
        assert!(!t.lighting(), "the frame stays lit: nothing to fade");
        assert_eq!((t.lit(B, true), t.lit(A, false)), (1.0, 0.0));
        t.pass_light(Some(A), |_, _| false);
        t.focus(Some(A), true);
        assert!(t.lighting(), "another window: one frame dims, the other lights up");
    }
}
