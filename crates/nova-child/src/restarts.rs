// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How often a service that keeps going away is started again: a service
//! that crashes at start would otherwise be restarted in a loop.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// The window a service's crashes are counted in: a minute holds several
/// starts that die at once (a broken build, a missing library, a bad
/// config), so a crash loop is cut after `limit` of them instead of
/// restarting forever, while a service that crashed once an hour ago is
/// forgiven and started again. When the limit is hit the caller logs that
/// it gave up (`journalctl`/the session log) and the feature stays off
/// until NovaOS restarts.
pub const CRASH_WINDOW: Duration = Duration::from_secs(60);

/// At most `limit` restarts within any `window`.
#[derive(Debug)]
pub struct Restarts {
    limit: usize,
    window: Duration,
    crashes: VecDeque<Instant>,
}

impl Restarts {
    pub fn new(limit: usize, window: Duration) -> Self {
        Self { limit, window, crashes: VecDeque::new() }
    }

    /// One more crash at `now`: whether to start the service again.
    pub fn crashed(&mut self, now: Instant) -> bool {
        self.crashes.push_back(now);
        while self.crashes.front().is_some_and(|t| now.duration_since(*t) > self.window) {
            self.crashes.pop_front();
        }
        self.crashes.len() <= self.limit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_a_minute_then_none_until_the_minute_is_over() {
        let mut r = Restarts::new(3, CRASH_WINDOW);
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        assert!(r.crashed(at(0)) && r.crashed(at(10)) && r.crashed(at(20)));
        assert!(!r.crashed(at(30)), "the fourth within a minute");
        assert!(!r.crashed(at(65)), "0 has left the window, but 10, 20, 30 have not");
        assert!(r.crashed(at(200)), "a quiet spell forgives");
    }
}
