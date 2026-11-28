// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Помощник's banner at the top right sliding in when news comes
//! (`nova_shell_ui::NoticeView::shown`): one spring from the right
//! ([`Role::NOTICE_IN`]), then it rests until the news goes. With less
//! motion it is simply there. The compositor slides its banner with it,
//! and so does a Remote Navision client that draws the banner itself.

use crate::Live;
use nova_anim::{Animated, Role};
use std::time::Instant;

#[derive(Debug, Clone, PartialEq)]
pub struct Slide {
    /// When the banner came.
    came: Instant,
    /// How far it has slid in, 0 to 1.
    shown: Animated,
    /// When it was last moved; none while it rests.
    stepped: Option<Instant>,
}

impl Slide {
    /// A banner coming at `now`.
    pub fn new(now: Instant, motion: bool) -> Self {
        let mut shown = Animated::new(0.0, Role::NOTICE_IN.spring);
        Role::NOTICE_IN.go(&mut shown, 1.0, motion);
        Self { came: now, shown, stepped: motion.then_some(now) }
    }

    /// How far it has slid in, 0 to 1.
    pub fn shown(&self) -> f32 {
        self.shown.value()
    }

    /// When it came.
    pub fn came(&self) -> Instant {
        self.came
    }
}

impl Live for Slide {
    /// Whether it still slides: a frame per vblank.
    fn step(&mut self, now: Instant) -> bool {
        let Some(at) = self.stepped else { return false };
        let moving = self.shown.step(nova_anim::clock::between(at, now));
        self.stepped = moving.then_some(now);
        moving
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_banner_slides_in_and_rests() {
        let t0 = Instant::now();
        let mut slide = Slide::new(t0, true);
        assert_eq!(slide.shown(), 0.0);
        let mut moving = true;
        for n in (16..=96).step_by(16) {
            moving = slide.step(t0 + Duration::from_millis(n));
        }
        assert!(moving && slide.shown() > 0.3 && slide.shown() < 1.0, "{}", slide.shown());
        for n in (112..=900).step_by(16) {
            moving = slide.step(t0 + Duration::from_millis(n));
        }
        assert!(!moving, "it rests: no more frames");
        assert_eq!(slide.shown(), 1.0);
        assert!(!slide.step(t0 + Duration::from_secs(5)));
        assert_eq!(slide.came(), t0);
    }

    #[test]
    fn with_less_motion_it_is_simply_there() {
        let t0 = Instant::now();
        let mut slide = Slide::new(t0, false);
        assert_eq!(slide.shown(), 1.0);
        assert!(!slide.step(t0 + Duration::from_millis(16)));
    }
}
