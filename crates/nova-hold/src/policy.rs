// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the holder does after the compositor ended: start it again, stop,
//! or give up. Pure: exit codes and times in, a decision out, so the
//! limits are tested without a process.
//!
//! The rules are those `scripts/nova-supervise` had: the restart code
//! («Перезапустить NovaOS») starts it again unless a build asks for that
//! all the time; 0 and the deliberate signals (129, 130, 143) stop; any
//! other end is a crash, started again unless too many come close together.

use std::time::{Duration, Instant};

/// What the compositor's end means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    /// Start it again.
    Again,
    /// Start it again after a crash.
    AgainAfterCrash,
    /// Stopped on purpose: the session is over for NovaOS's apps.
    Stop,
    /// Too many restarts or crashes close together; why, in words.
    GiveUp(String),
}

/// The limits and the window they count in.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub restart_code: i32,
    /// Crashes within `window` that end the loop: a build that cannot
    /// start must not restart forever.
    pub crashes: usize,
    /// Restarts within `window` beyond which the loop ends: more than a
    /// person asks for, so only a build that restarts as it starts.
    pub restarts: usize,
    pub window: Duration,
}

/// Ends seen lately.
#[derive(Debug)]
pub struct Policy {
    limits: Limits,
    crashes: Vec<Instant>,
    restarts: Vec<Instant>,
}

impl Policy {
    pub fn new(limits: Limits) -> Self {
        Self { limits, crashes: Vec::new(), restarts: Vec::new() }
    }

    /// The compositor ended with `status` (an exit code, 128 + a signal for
    /// a killed one) at `now`.
    pub fn ended(&mut self, status: i32, now: Instant) -> Next {
        let l = self.limits;
        if status == l.restart_code {
            let n = recent(&mut self.restarts, now, l.window);
            if n > l.restarts {
                return Next::GiveUp(format!("NovaOS asked to restart more than {} times within {} s; not starting it again", l.restarts, l.window.as_secs()));
            }
            return Next::Again;
        }
        if matches!(status, 0 | 129 | 130 | 143) {
            return Next::Stop;
        }
        let n = recent(&mut self.crashes, now, l.window);
        if n >= l.crashes {
            return Next::GiveUp(format!("NovaOS crashed {} times within {} s; not starting it again", l.crashes, l.window.as_secs()));
        }
        Next::AgainAfterCrash
    }
}

/// Keep the times of `list` within `window` of `now`, add `now`: how many.
fn recent(list: &mut Vec<Instant>, now: Instant, window: Duration) -> usize {
    list.retain(|&t| now.saturating_duration_since(t) < window);
    list.push(now);
    list.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    fn policy() -> Policy {
        Policy::new(Limits { restart_code: 75, crashes: 3, restarts: 10, window: 60 * S })
    }

    #[test]
    fn crashes_close_together_give_up_and_old_ones_leave_the_window() {
        let t0 = Instant::now();
        let mut p = policy();
        assert_eq!(p.ended(134, t0), Next::AgainAfterCrash);
        assert_eq!(p.ended(1, t0 + S), Next::AgainAfterCrash, "an error exit is a crash too");
        assert!(matches!(p.ended(137, t0 + 2 * S), Next::GiveUp(why) if why.contains("crashed 3 times within 60 s")));
        let mut p = policy();
        p.ended(134, t0);
        p.ended(134, t0 + S);
        assert_eq!(p.ended(134, t0 + 61 * S), Next::AgainAfterCrash, "the first two left the window");
    }

    #[test]
    fn the_restart_code_and_deliberate_stops() {
        let t0 = Instant::now();
        let mut p = policy();
        for i in 0..10 {
            assert_eq!(p.ended(75, t0 + i * S), Next::Again, "a restart never counts as a crash");
        }
        assert!(matches!(p.ended(75, t0 + 10 * S), Next::GiveUp(why) if why.contains("more than 10 times")));
        for code in [0, 129, 130, 143] {
            assert_eq!(policy().ended(code, t0), Next::Stop);
        }
    }
}
