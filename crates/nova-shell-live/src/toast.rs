// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A toast over the dock: a short message that slides in, stays a moment
//! and goes (prototype `toast()`), e.g. for a dock item with no app yet.
//! It slides in on a spring ([`Role::NOTICE_IN`]): a new toast in place of
//! one still sliding goes on from where that one is. Frames are due while
//! it slides; its end is one deadline. A toast is a glass capsule with no
//! opacity of its own, so with less motion it is simply there.

use crate::Live;
use nova_anim::{Animated, Role};
use std::time::{Duration, Instant};

/// How long a toast stays (prototype: 1800 ms).
pub const SHOWN: Duration = Duration::from_millis(1800);

#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    text: String,
    since: Instant,
    /// How far it has slid in, 0 to 1.
    shown: Animated,
    /// When it was last moved; none while it rests.
    stepped: Option<Instant>,
}

impl Toast {
    /// `text` sliding in since `now`, in place of `was` (the toast showing,
    /// if any): it goes on from where that one is.
    pub fn new(text: String, was: Option<Toast>, now: Instant, motion: bool) -> Self {
        let shown = was.map(|mut t| {
            t.step(now);
            t.shown
        });
        let mut shown = shown.unwrap_or_else(|| Animated::new(0.0, Role::NOTICE_IN.spring));
        Role::NOTICE_IN.go(&mut shown, 1.0, motion);
        Self { text, since: now, shown, stepped: motion.then_some(now) }
    }

    /// The text and how far it has slid in (0 to 1), while it shows.
    pub fn view(&self, now: Instant) -> Option<(&str, f32)> {
        (now.saturating_duration_since(self.since) < SHOWN).then_some((&self.text, self.shown.value()))
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// When it came.
    pub fn since(&self) -> Instant {
        self.since
    }

    /// When it goes.
    pub fn ends(&self) -> Instant {
        self.since + SHOWN
    }
}

impl Live for Toast {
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

    fn frames(t: &mut Toast, t0: Instant, from: u64, to: u64) -> bool {
        let mut moving = true;
        for n in (from..=to).step_by(16) {
            moving = t.step(t0 + Duration::from_millis(n));
        }
        moving
    }

    #[test]
    fn a_toast_slides_in_stays_and_goes() {
        let t0 = Instant::now();
        let mut toast = Toast::new("Редактор: появится в следующих версиях".into(), None, t0, true);
        assert_eq!(toast.view(t0), Some(("Редактор: появится в следующих версиях", 0.0)));
        assert!(frames(&mut toast, t0, 16, 96));
        let (_, half) = toast.view(t0 + Duration::from_millis(96)).unwrap();
        assert!(half > 0.5 && half < 1.0, "{half}");
        assert!(!frames(&mut toast, t0, 112, 700), "no frames while it just stays");
        assert_eq!(toast.view(t0 + Duration::from_millis(700)).map(|v| v.1), Some(1.0));
        assert_eq!(toast.view(toast.ends()), None);
        let still = Toast::new("…".into(), None, t0, false);
        assert_eq!(still.view(t0).map(|v| v.1), Some(1.0), "reduced motion: there at once");
        assert!(!still.clone().step(t0 + Duration::from_millis(16)));
    }

    #[test]
    fn a_new_toast_goes_on_from_where_the_one_before_was() {
        let t0 = Instant::now();
        let mut first = Toast::new("Раз".into(), None, t0, true);
        frames(&mut first, t0, 16, 48);
        let (at, speed) = (first.shown.value(), first.shown.velocity());
        let second = Toast::new("Два".into(), Some(first), t0 + Duration::from_millis(48), true);
        assert_eq!((second.shown.value(), second.shown.velocity()), (at, speed), "no jump back to the start");
        assert_eq!(second.ends(), t0 + Duration::from_millis(48) + SHOWN, "it stays its own while");
    }
}
