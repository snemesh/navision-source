// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! When the backend has had nothing to do for long enough to go: requests
//! in flight are counted, and the main thread sleeps on a condition
//! variable until the count has stayed at zero for the idle time. Nothing
//! ticks meanwhile.

use std::{
    sync::{Condvar, Mutex},
    time::Duration,
};

#[derive(Default)]
pub struct Idle {
    /// Requests in flight, and how many ever began.
    state: Mutex<(usize, u64)>,
    changed: Condvar,
}

/// One request in flight; it ends when dropped.
pub struct Busy<'a>(&'a Idle);

impl Idle {
    pub fn begin(&self) -> Busy<'_> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.0 += 1;
        s.1 += 1;
        self.changed.notify_all();
        Busy(self)
    }

    /// Sleep until no request has been in flight for `idle`.
    pub fn wait(&self, idle: Duration) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            while s.0 > 0 {
                s = self.changed.wait(s).unwrap_or_else(|e| e.into_inner());
            }
            let began = s.1;
            let (next, waited) = self.changed.wait_timeout_while(s, idle, |s| s.0 == 0 && s.1 == began).unwrap_or_else(|e| e.into_inner());
            s = next;
            if waited.timed_out() {
                return;
            }
        }
    }
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        let mut s = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        s.0 -= 1;
        self.0.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn it_waits_for_the_last_request_and_then_the_idle_time() {
        let idle = Idle::default();
        // The request begins here, before the wait, and ends on another
        // thread: no sleep stands in for «the worker has begun by now»,
        // which a loaded machine outlasts (#2431).
        let busy = idle.begin();
        let started = Instant::now();
        std::thread::scope(|s| {
            s.spawn(move || {
                // not a wait: the request's own length, which the wait must outlast.
                std::thread::sleep(Duration::from_millis(300));
                drop(busy);
            });
            idle.wait(Duration::from_millis(200));
        });
        let took = started.elapsed();
        assert!(took >= Duration::from_millis(500), "the request, then the idle time: {took:?}");
        // Nothing in flight: only the idle time. Its upper end is not
        // checked — a loaded machine wakes late; a wait that never ends
        // hangs the test instead.
        let started = Instant::now();
        idle.wait(Duration::from_millis(100));
        assert!(started.elapsed() >= Duration::from_millis(100));
    }
}
