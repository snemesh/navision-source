// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! When the machine is read: once a second and the journal every half
//! minute, each on a worker thread that lives only while it reads
//! (`nova_app::worker`). A reading is asked for only from a frame being
//! drawn, so a window nobody sees (another desktop, covered, minimized:
//! the compositor sends it no frame callbacks) reads nothing at all.

use nova_app::worker::{Order, Worker};
use nova_app::Waker;
use nova_monitor::journal::{self, Journal};
use nova_monitor::{Sampler, Snapshot};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often the machine is read while the window is shown. Why: rates
/// (processor, drives, network) are averages between two readings, and a
/// second is the step people read a live chart at; reading `/proc` for
/// some hundreds of processes takes a few ms of the worker's time.
pub const EVERY: Duration = Duration::from_secs(1);
/// How often the journal is read while the window is shown. Why: it is a
/// day of lines, counted by the hour; `journalctl` takes a fraction of a second.
pub const JOURNAL_EVERY: Duration = Duration::from_secs(30);
/// How many of the latest journal lines the window keeps.
const JOURNAL_KEEP: usize = 12;

pub struct Sampling {
    sampler: Worker<(), Snapshot>,
    journal: Worker<(), Result<Journal, String>>,
    asked: Option<Instant>,
    journal_asked: Option<Instant>,
    /// Reads nothing: the window has readings of its own (`crate::fake`).
    still: bool,
}

impl Sampling {
    pub fn new(wake: Waker) -> Self {
        let state = Arc::new(Mutex::new(Sampler::default()));
        let sampler = Worker::new("monitor-sample", Order::Latest, wake.clone(), move |()| state.lock().unwrap_or_else(|e| e.into_inner()).sample());
        let journal = Worker::new("monitor-journal", Order::Latest, wake, |()| journal::read(JOURNAL_KEEP));
        Self { sampler, journal, asked: None, journal_asked: None, still: false }
    }

    /// Sampling that never reads the machine, nor asks for a frame.
    pub fn still(wake: Waker) -> Self {
        Self { still: true, ..Self::new(wake) }
    }

    /// A frame is drawn at `now`: read what is due.
    pub fn frame(&mut self, now: Instant) {
        if self.still {
            return;
        }
        if due(self.asked, EVERY, now) && !self.sampler.busy() {
            self.sampler.push(());
            self.asked = Some(now);
        }
        if due(self.journal_asked, JOURNAL_EVERY, now) && !self.journal.busy() {
            self.journal.push(());
            self.journal_asked = Some(now);
        }
    }

    /// Read again at the next frame, whatever is due (the window came back into view).
    pub fn refresh(&mut self) {
        self.asked = None;
    }

    pub fn snapshots(&self) -> Vec<Snapshot> {
        self.sampler.answers()
    }

    pub fn journals(&self) -> Vec<Result<Journal, String>> {
        self.journal.answers()
    }

    /// When the next frame should come for the next reading: `None` once
    /// that time has passed without a frame (the window is not shown), so
    /// no timer spins while nobody looks.
    pub fn next(&self, now: Instant) -> Option<Instant> {
        self.asked.map(|a| a + EVERY).filter(|at| *at > now)
    }
}

fn due(asked: Option<Instant>, every: Duration, now: Instant) -> bool {
    // A frame a little early for its second still reads: frames come on vblanks.
    asked.is_none_or(|a| now + Duration::from_millis(20) >= a + every)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_is_due_once_a_second() {
        let t = Instant::now();
        assert!(due(None, EVERY, t));
        assert!(!due(Some(t), EVERY, t + Duration::from_millis(500)));
        assert!(due(Some(t), EVERY, t + Duration::from_millis(990)), "a vblank early still reads");
    }

    #[test]
    fn no_timer_after_the_second_passed_unseen() {
        let s = Sampling { asked: Some(Instant::now()), ..Sampling::new(Arc::new(|| {})) };
        let now = Instant::now();
        assert!(s.next(now).is_some());
        assert_eq!(s.next(now + EVERY * 2), None, "nobody drew: nothing wakes the window");
    }
}
