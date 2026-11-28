// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What moves in the window by itself, on the design's springs: a sheet
//! sliding from the title bar over its scrim (standard), the drive menu
//! (snappy) and the message at the bottom (standard). They step with the
//! window's frames and say whether the next frame is needed: none once all
//! are still. A sheet's segments slide their plates as `nova_app::slide`
//! has them.

use nova_anim::{Animated, Spring};
use std::time::Instant;

#[derive(Debug)]
pub struct Motion {
    /// 0 hidden, 1 shown.
    pub sheet: Animated,
    pub menu: Animated,
    pub toast: Animated,
    last: Option<Instant>,
    moving: bool,
}

impl Default for Motion {
    fn default() -> Self {
        Motion {
            sheet: Animated::new(0.0, Spring::STANDARD),
            menu: Animated::new(0.0, Spring::SNAPPY),
            toast: Animated::new(0.0, Spring::STANDARD),
            last: None,
            moving: false,
        }
    }
}

/// Aim `a` at `to`; without motion, be there at once.
fn aim(a: &mut Animated, to: f32, motion: bool) {
    if !motion {
        a.snap(to);
    } else if a.target() != to {
        a.set_target(to);
    }
}

/// What the window wants shown this frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Want {
    pub sheet: bool,
    pub menu: bool,
    pub toast: bool,
}

impl Motion {
    /// A frame at `now`: everything moves toward what is wanted; `motion`
    /// as Settings has it (off: things jump).
    pub fn frame(&mut self, now: Instant, motion: bool, want: Want) {
        let dt = nova_anim::clock::since(self.last, now).min(0.1);
        self.last = Some(now);
        aim(&mut self.sheet, f32::from(u8::from(want.sheet)), motion);
        aim(&mut self.menu, f32::from(u8::from(want.menu)), motion);
        aim(&mut self.toast, f32::from(u8::from(want.toast)), motion);
        let mut moving = false;
        for a in [&mut self.sheet, &mut self.menu, &mut self.toast] {
            moving |= a.step(dt) || !a.is_settled();
        }
        self.moving = moving;
        if !moving {
            self.last = None;
        }
    }

    /// Something moves: the next frame should come too.
    pub fn moving(&self) -> bool {
        self.moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_sheet_slides_in_and_then_nothing_moves() {
        let mut m = Motion::default();
        let t0 = Instant::now();
        let want = Want { sheet: true, ..Want::default() };
        m.frame(t0, true, want);
        assert!(m.moving(), "the first frame asks for the next");
        let mut t = t0;
        for _ in 0..120 {
            t += Duration::from_millis(16);
            m.frame(t, true, want);
        }
        assert!(!m.moving() && m.sheet.value() == 1.0, "settled: no frames");
        m.frame(t + Duration::from_millis(16), true, Want::default());
        assert!(m.moving(), "closing moves again");
    }

    #[test]
    fn without_motion_everything_jumps() {
        let mut m = Motion::default();
        m.frame(Instant::now(), false, Want { menu: true, toast: true, ..Want::default() });
        assert!(!m.moving());
        assert_eq!((m.menu.value(), m.toast.value()), (1.0, 1.0));
    }
}
