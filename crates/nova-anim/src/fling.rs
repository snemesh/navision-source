// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How fast fingers on a touchpad were going as they lifted: their motion
//! over the last [`Tracker::WINDOW_MS`], the one measure every gesture
//! uses — a list's flick ([`crate::Decay`] coasts it on) and a desktop
//! swipe (its end point is [`crate::Decay::projected`]).
//!
//! The window is GTK 4's (`gtkeventcontrollerscroll.c`,
//! `SCROLL_CAPTURE_THRESHOLD_MS`) and GNOME Shell's and niri's
//! (`EVENT_HISTORY_THRESHOLD_MS`, `HISTORY_LIMIT`): long enough to even
//! out libinput's uneven spacing, short enough that fingers resting
//! before they lift read as resting. Times are the compositor's event
//! clock in ms, which wraps; a time of 0 means the event had none and
//! tells no speed.

use std::collections::VecDeque;

/// The fingers' recent motion. What is older than the window is dropped,
/// so it holds what one stretch of motion sent: the window bounds it, not
/// a count.
#[derive(Debug, Clone, Default)]
pub struct Tracker {
    /// Time and motion of each report.
    samples: VecDeque<(u32, f32)>,
}

impl Tracker {
    /// The speed is that of the last 150 ms.
    pub const WINDOW_MS: u32 = 150;

    /// Fingers landed: what came before tells nothing of this motion.
    pub fn clear(&mut self) {
        self.samples.clear();
    }

    /// The fingers moved by `delta` at `time`.
    pub fn push(&mut self, delta: f32, time: u32) {
        // Without a time there is no speed to tell.
        if time == 0 {
            return;
        }
        self.samples.push_back((time, delta));
        while self.samples.front().is_some_and(|(t, _)| time.wrapping_sub(*t) > Self::WINDOW_MS) {
            self.samples.pop_front();
        }
    }

    /// The speed per second as the fingers lifted at `time`: their motion
    /// over the window before it. Fingers that rested longer than the
    /// window, or sent fewer than two reports in it, have none.
    pub fn velocity(&self, time: u32) -> f32 {
        let recent: Vec<_> = self.samples.iter().filter(|(t, _)| time.wrapping_sub(*t) <= Self::WINDOW_MS).collect();
        let (Some(first), true) = (recent.first(), recent.len() >= 2) else { return 0.0 };
        let span = time.wrapping_sub(first.0).max(recent[recent.len() - 1].0.wrapping_sub(first.0));
        if span == 0 {
            return 0.0;
        }
        // The first report's motion happened before the window started.
        let moved: f32 = recent[1..].iter().map(|(_, d)| d).sum();
        moved / span as f32 * 1000.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_speed_is_that_of_the_last_moments() {
        let mut t = Tracker::default();
        assert_eq!(t.velocity(100), 0.0);
        // Slow for a while, then 8 every 10 ms: 800 a second.
        for i in 1..30 {
            t.push(1.0, i * 10);
        }
        for i in 30..50 {
            t.push(8.0, i * 10);
        }
        assert!((t.velocity(490) - 800.0).abs() < 1.0, "{}", t.velocity(490));
        assert!(t.samples.len() <= 16, "only the window is kept");
    }

    #[test]
    fn fingers_resting_before_they_lift_have_no_speed() {
        let mut t = Tracker::default();
        for i in 1..10 {
            t.push(20.0, i * 10);
        }
        assert!(t.velocity(100) > 0.0);
        assert!(t.velocity(100 + Tracker::WINDOW_MS) < t.velocity(100), "slower the longer they rest");
        assert_eq!(t.velocity(300), 0.0, "a rest longer than the window");
    }

    #[test]
    fn no_time_no_speed_and_one_report_is_not_enough() {
        let mut t = Tracker::default();
        t.push(50.0, 0);
        t.push(50.0, 0);
        assert_eq!(t.velocity(10), 0.0);
        t.push(50.0, 100);
        assert_eq!(t.velocity(100), 0.0);
        t.clear();
        assert!(t.samples.is_empty());
    }

    #[test]
    fn the_clock_wrapping_does_not_break_it() {
        let mut t = Tracker::default();
        let start = u32::MAX - 25;
        for i in 0..6 {
            t.push(10.0, start.wrapping_add(i * 10));
        }
        assert!((t.velocity(start.wrapping_add(50)) - 1000.0).abs() < 1.0, "{}", t.velocity(start.wrapping_add(50)));
    }
}
