// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Windows a layout moves slide to their new places instead of jumping, as
//! in niri and Hyprland: each is drawn off its new frame by where it was,
//! and the offset springs to nothing ([`Role::GLIDE`]). Only the
//! place glides: a window given another size morphs instead
//! ([`super::morph`]). A window moved again on its way keeps
//! going from where it is drawn, at the speed it had. With less motion nothing glides. No time
//! or Wayland in here.

use nova_anim::{Animated, Role};
use nova_core::{Rect, WindowId};
use std::collections::HashMap;

/// Moves shorter than this are not worth a glide.
const STILL: f32 = 0.5;

#[derive(Default)]
pub struct Glides {
    /// How far off its frame each gliding window is drawn, x and y.
    offsets: HashMap<WindowId, (Animated, Animated)>,
}

impl Glides {
    pub fn is_still(&self) -> bool {
        self.offsets.is_empty()
    }

    /// The windows gliding, each with how far off its frame it is drawn now.
    pub fn gliding(&self) -> impl Iterator<Item = (WindowId, (f32, f32))> + '_ {
        self.offsets.iter().map(|(id, (x, y))| (*id, (x.value(), y.value())))
    }

    /// Where window `id` is drawn off its frame now.
    pub fn offset(&self, id: WindowId) -> (f32, f32) {
        self.offsets.get(&id).map_or((0.0, 0.0), |(x, y)| (x.value(), y.value()))
    }

    /// The windows' frames were `before` and are `after` now: each that
    /// moved glides from where it was drawn. True when one glides.
    pub fn relaid(&mut self, before: &[(WindowId, Rect)], after: &[(WindowId, Rect)], motion: bool) -> bool {
        if !motion {
            self.offsets.clear();
            return false;
        }
        let mut started = false;
        for (id, to) in after {
            let Some((_, from)) = before.iter().find(|(b, _)| b == id) else { continue };
            if (from.x - to.x).abs() < STILL && (from.y - to.y).abs() < STILL {
                continue;
            }
            let (dx, dy) = (from.x - to.x, from.y - to.y);
            let (x, y) = self.offsets.entry(*id).or_insert_with(|| (Animated::new(0.0, Role::GLIDE.spring), Animated::new(0.0, Role::GLIDE.spring)));
            x.displace(dx);
            y.displace(dy);
            started = true;
        }
        started
    }

    /// Move on by `dt` seconds; a window that arrived stops gliding. True
    /// while one glides.
    pub fn step(&mut self, dt: f32) -> bool {
        let mut moving = false;
        for (x, y) in self.offsets.values_mut() {
            moving |= x.step(dt) | y.step(dt);
        }
        self.offsets.retain(|_, (x, y)| !x.is_settled() || !y.is_settled());
        moving
    }

    /// Window `id` glides no more: it morphs from where it was drawn.
    pub fn stop(&mut self, id: WindowId) {
        self.offsets.remove(&id);
    }

    /// Forget the windows `alive` says are gone.
    pub fn forget(&mut self, alive: impl Fn(WindowId) -> bool) {
        self.offsets.retain(|id, _| alive(*id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: WindowId = WindowId(1);
    const B: WindowId = WindowId(2);

    fn frames(list: &[(WindowId, f32)]) -> Vec<(WindowId, Rect)> {
        list.iter().map(|&(id, x)| (id, Rect::new(x, 50.0, 400.0, 300.0))).collect()
    }

    #[test]
    fn a_moved_window_starts_where_it_was_and_arrives() {
        let mut g = Glides::default();
        assert!(g.relaid(&frames(&[(A, 0.0), (B, 500.0)]), &frames(&[(A, 0.0), (B, 300.0)]), true));
        assert_eq!(g.offset(A), (0.0, 0.0), "a window that stayed does not glide");
        assert_eq!(g.offset(B), (200.0, 0.0), "drawn where it was");
        let mut t = 0.0;
        while g.step(1.0 / 60.0) {
            t += 1.0 / 60.0;
            assert!(t < 2.0, "it arrives");
        }
        assert!(t > 0.1, "but not at once: {t}");
        assert!(g.is_still() && g.offset(B) == (0.0, 0.0));
    }

    #[test]
    fn moved_again_it_goes_on_from_where_it_is_drawn() {
        let mut g = Glides::default();
        g.relaid(&frames(&[(A, 500.0)]), &frames(&[(A, 300.0)]), true);
        for _ in 0..6 {
            g.step(1.0 / 60.0);
        }
        let (mid, _) = g.offset(A);
        assert!(mid > 0.0 && mid < 200.0, "{mid}");
        let speed = g.offsets[&A].0.velocity();
        g.relaid(&frames(&[(A, 300.0)]), &frames(&[(A, 100.0)]), true);
        assert!((g.offset(A).0 - (mid + 200.0)).abs() < 1e-3, "drawn at 300 + {mid}, as it was");
        assert_eq!(g.offsets[&A].0.velocity(), speed, "at the speed it had");
    }

    #[test]
    fn new_windows_and_less_motion_do_not_glide() {
        let mut g = Glides::default();
        assert!(!g.relaid(&frames(&[]), &frames(&[(A, 300.0)]), true), "a new window comes in its own way");
        g.relaid(&frames(&[(A, 500.0)]), &frames(&[(A, 300.0)]), true);
        assert!(!g.relaid(&frames(&[(B, 500.0)]), &frames(&[(B, 300.0)]), false));
        assert!(g.is_still(), "less motion stops every glide");
        g.relaid(&frames(&[(A, 500.0)]), &frames(&[(A, 300.0)]), true);
        g.forget(|id| id != A);
        assert!(g.is_still());
    }
}
