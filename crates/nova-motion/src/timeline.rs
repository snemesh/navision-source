// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Builder that stamps actions with a running time offset while a planner works.

use std::time::Duration;

use crate::{Action, Step};

/// Steps of a plan past which the compositor replays none of it
/// (`MAX_STEPS` of its agent's hands: «the gesture is too long»). A plan is
/// built at once on its main thread, so its size must not follow a number
/// one request asks: two billion wheel notches were two billion steps, more
/// memory than there is. A planner of a repeated action (clicks, notches,
/// swipes) stops once its plan is past this: such a plan is refused there
/// whole, never done in part, and a request that fits is planned in full.
pub const TOO_LONG: usize = 50_000;

/// Running clock plus the steps written so far. In instant mode waits do nothing.
pub(crate) struct Timeline {
    steps: Vec<Step>,
    now_ms: f64,
    instant: bool,
}

impl Timeline {
    pub fn new(instant: bool) -> Self {
        Self {
            steps: Vec::new(),
            now_ms: 0.0,
            instant,
        }
    }

    pub fn wait(&mut self, ms: f64) {
        if !self.instant {
            self.now_ms += ms.max(1.0);
        }
    }

    pub fn push(&mut self, action: Action) {
        let at = Duration::from_micros((self.now_ms * 1000.0).round() as u64);
        self.steps.push(Step { at, action });
    }

    /// The plan is past [`TOO_LONG`]: no more of it is worth planning.
    pub fn too_long(&self) -> bool {
        self.steps.len() > TOO_LONG
    }

    pub fn finish(self) -> Vec<Step> {
        self.steps
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Button;

    #[test]
    fn waits_advance_time_unless_instant() {
        let mut t = Timeline::new(false);
        t.push(Action::Press(Button::Left));
        t.wait(70.0);
        t.push(Action::Release(Button::Left));
        let s = t.finish();
        assert_eq!(s[0].at, Duration::ZERO);
        assert_eq!(s[1].at, Duration::from_millis(70));

        let mut t = Timeline::new(true);
        t.wait(70.0);
        t.push(Action::Press(Button::Left));
        assert_eq!(t.finish()[0].at, Duration::ZERO);
    }
}
