// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How dialogs come onto the screen, with no time or Wayland in it: a dialog
//! grows in from 94 % ([`Role::POPOVER`]) while it fades in (the kit: shape
//! on a spring, opacity on a tween), and the window under a modal dialog
//! darkens under the scrim, fading back when the last one goes. With less
//! motion it does not grow: it and the scrim dissolve. The compositor steps
//! it on its frame clock (`nova-comp/src/windows/dialogs/`), Remote
//! Navision's client on its own (`nova-remote-client/src/local/windows.rs`).

use nova_anim::{Animated, Fade, Role, Tween};
use nova_core::WindowId;
use std::collections::HashMap;

/// The size a dialog grows from (the kit's press scale).
pub const START: f32 = 0.94;

/// A dialog on screen now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    pub id: WindowId,
    pub parent: WindowId,
    pub modal: bool,
}

/// One dialog coming in: how far it has grown (0 → 1) and how opaque it is.
struct Appear {
    grown: Animated,
    alpha: Tween,
}

#[derive(Default)]
pub struct DialogMotion {
    appear: HashMap<WindowId, Appear>,
    /// How dark the scrim over each parent is, 0 to 1.
    shade: HashMap<WindowId, Tween>,
}

impl DialogMotion {
    /// Nothing is drawn differently and nothing moves.
    pub fn is_empty(&self) -> bool {
        self.appear.is_empty() && self.shade.is_empty()
    }

    /// Move on by `dt` seconds with `shown` the dialogs on screen now; new
    /// ones start coming in, gone ones are forgotten and their parents'
    /// scrim fades. Without `motion` everything is where it goes at once.
    /// True while something moves.
    pub fn step(&mut self, shown: &[Shown], dt: f32, motion: bool) -> bool {
        self.appear.retain(|id, _| shown.iter().any(|s| s.id == *id));
        for s in shown {
            self.appear.entry(s.id).or_insert_with(|| {
                let (mut grown, mut alpha) = (Animated::new(0.0, Role::POPOVER.spring), Tween::new(0.0));
                Role::POPOVER.go(&mut grown, 1.0, motion);
                Role::POPOVER.fade_to(&mut alpha, 1.0, motion);
                Appear { grown, alpha }
            });
        }
        let dark = |p: &WindowId| shown.iter().any(|s| s.parent == *p && s.modal);
        for s in shown.iter().filter(|s| s.modal) {
            self.shade.entry(s.parent).or_insert_with(|| Tween::new(0.0));
        }
        for (parent, level) in &mut self.shade {
            let (to, fade) = if dark(parent) { (1.0, Fade::APPEAR) } else { (0.0, Fade::VANISH) };
            if level.target() != to {
                (if motion { fade } else { Fade::DISSOLVE }).run(level, to);
            }
        }
        let mut moving = false;
        for a in self.appear.values_mut() {
            moving |= a.grown.step(dt) | a.alpha.step(dt);
        }
        for level in self.shade.values_mut() {
            moving |= level.step(dt);
        }
        self.shade.retain(|_, level| level.target() > 0.0 || !level.is_settled());
        moving
    }

    /// Everything where it goes at once: nothing left to move (a Remote
    /// Navision client grows the dialogs in on its own clock, or one came
    /// to dialogs that were there before it).
    pub fn settle(&mut self) {
        for a in self.appear.values_mut() {
            a.grown.snap(a.grown.target());
            a.alpha.snap(a.alpha.target());
        }
        for level in self.shade.values_mut() {
            level.snap(level.target());
        }
        self.shade.retain(|_, level| level.target() > 0.0);
    }

    /// How a dialog is drawn: its scale about its middle and its opacity.
    /// One that has not come in yet is not seen.
    pub fn pose(&self, id: WindowId) -> (f32, f32) {
        self.appear.get(&id).map_or((START, 0.0), |a| (START + (1.0 - START) * a.grown.value(), a.alpha.value().clamp(0.0, 1.0)))
    }

    /// How dark the scrim over window `id` is, 0 to 1.
    pub fn shade(&self, id: WindowId) -> f32 {
        self.shade.get(&id).map_or(0.0, |l| l.value().clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: WindowId = WindowId(1);
    const B: WindowId = WindowId(2);

    fn run(m: &mut DialogMotion, shown: &[Shown], secs: f32) -> bool {
        let mut moving = false;
        for _ in 0..(secs * 60.0) as usize {
            moving = m.step(shown, 1.0 / 60.0, true);
        }
        moving
    }

    #[test]
    fn a_dialog_grows_and_fades_in_while_its_parent_darkens() {
        let mut m = DialogMotion::default();
        let shown = [Shown { id: B, parent: A, modal: true }];
        assert!(m.step(&shown, 1.0 / 60.0, true));
        let (scale, alpha) = m.pose(B);
        assert!(scale > START && scale < 1.0 && alpha > 0.0 && alpha < 1.0, "{scale} {alpha}");
        assert!(m.shade(A) > 0.0 && m.shade(A) < 1.0);
        assert!(!run(&mut m, &shown, 1.0), "it comes to rest");
        assert_eq!(m.pose(B), (1.0, 1.0));
        assert_eq!(m.shade(A), 1.0);
    }

    #[test]
    fn the_scrim_fades_when_the_dialog_goes_and_is_forgotten() {
        let mut m = DialogMotion::default();
        run(&mut m, &[Shown { id: B, parent: A, modal: true }], 1.0);
        assert!(m.step(&[], 1.0 / 60.0, true));
        assert_eq!(m.pose(B), (START, 0.0), "a closed dialog is gone at once");
        assert!(m.shade(A) > 0.0 && m.shade(A) < 1.0);
        assert!(!run(&mut m, &[], 1.0));
        assert!(m.is_empty(), "nothing is kept once it is still");
    }

    #[test]
    fn a_dialog_that_is_not_modal_leaves_its_parent_as_it_is() {
        let mut m = DialogMotion::default();
        run(&mut m, &[Shown { id: B, parent: A, modal: false }], 1.0);
        assert_eq!(m.shade(A), 0.0);
        assert_eq!(m.pose(B), (1.0, 1.0));
    }

    #[test]
    fn without_motion_it_dissolves_in_without_growing() {
        let mut m = DialogMotion::default();
        let shown = [Shown { id: B, parent: A, modal: true }];
        assert!(m.step(&shown, 0.06, false));
        let (scale, alpha) = m.pose(B);
        assert!(scale == 1.0 && alpha > 0.0 && alpha < 1.0, "{scale} {alpha}");
        assert!(m.shade(A) > 0.0 && m.shade(A) < 1.0);
        assert!(!m.step(&shown, 0.07, false));
        assert_eq!((m.pose(B), m.shade(A)), ((1.0, 1.0), 1.0));
    }

    #[test]
    fn settled_the_dialog_is_in_and_its_parent_dark_with_nothing_to_move() {
        let mut m = DialogMotion::default();
        let shown = [Shown { id: B, parent: A, modal: true }];
        m.step(&shown, 0.0, true);
        m.settle();
        assert_eq!((m.pose(B), m.shade(A)), ((1.0, 1.0), 1.0));
        assert!(!m.step(&shown, 1.0 / 60.0, true), "nothing moves");
        m.step(&[], 0.0, true);
        m.settle();
        assert!(m.is_empty(), "gone, and its scrim with it");
    }
}
