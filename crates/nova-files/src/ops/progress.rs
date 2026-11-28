// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A running job's progress, shared between its thread and the window:
//! the cancel flag, what is done, what there is to do once counted, the
//! stage (queued, counting, running) and when the work itself began.
//!
//! The job's thread writes, the window reads on its frames. The window is
//! woken as the job advances, at most ten times a second, and at once when
//! the stage changes; nothing wakes it while no job runs.

use crate::io::Waker;
use std::{
    io,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering},
        Mutex, PoisonError,
    },
    time::{Duration, Instant},
};

/// Where a job stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Waiting for the jobs before it on the same disk.
    Queued,
    /// Counting what it has to do (`ops::scan`).
    Counting,
    /// Doing it.
    Running,
}

/// How much work a job has: bytes of file contents and items (files,
/// folders, links) under the paths it was given.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Total {
    pub bytes: u64,
    pub items: u64,
}

/// Wake-ups of the window as a job advances: at most ten a second, enough
/// for a moving number and a bar, and no frames beyond that.
const WAKE_EVERY: Duration = Duration::from_millis(100);

/// Cancel flag and counters of a running job, shared with the window.
pub struct Progress {
    cancel: AtomicBool,
    bytes: AtomicU64,
    items: AtomicU64,
    /// Entries (files, folders, links) handled inside the items, for a job
    /// measured by them (deleting).
    entries: AtomicU64,
    stage: AtomicU8,
    /// What the job has to do, as counted so far; final once `counted`.
    total_bytes: AtomicU64,
    total_items: AtomicU64,
    counted: AtomicBool,
    /// Waiting for the person to answer a taken name ([`super::clash`]).
    asking: AtomicBool,
    /// When the work itself began (after the queue and the count): the
    /// base of the average speed.
    started: Mutex<Instant>,
    wake: Option<Waker>,
    last_wake: Mutex<Option<Instant>>,
    /// Stops what the job waits on (a child process) when it is cancelled.
    on_cancel: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Progress {
    /// `wake` is called (at most ten times a second) as the job advances.
    pub fn new(wake: Option<Waker>) -> Self {
        Self {
            cancel: AtomicBool::new(false),
            bytes: AtomicU64::new(0),
            items: AtomicU64::new(0),
            entries: AtomicU64::new(0),
            stage: AtomicU8::new(Stage::Running as u8),
            total_bytes: AtomicU64::new(0),
            total_items: AtomicU64::new(0),
            counted: AtomicBool::new(false),
            asking: AtomicBool::new(false),
            started: Mutex::new(Instant::now()),
            wake,
            last_wake: Mutex::new(None),
            on_cancel: Mutex::new(None),
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.stop_waiting();
    }

    /// Call the hook of [`Self::cancel_with`], if one is in place. It runs
    /// under the lock, so the wait cannot end and clear it meanwhile.
    fn stop_waiting(&self) {
        let mut hook = self.on_cancel.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(stop) = hook.take() {
            stop();
        }
    }

    /// Run `wait`, which blocks; a cancel meanwhile (or already made) calls
    /// `stop` once to cut it short. `stop` is never called after `wait`
    /// returns.
    pub(super) fn cancel_with<R>(&self, stop: impl FnOnce() + Send + 'static, wait: impl FnOnce() -> R) -> R {
        *self.on_cancel.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(stop));
        // A cancel made before the hook was in place found nothing to call.
        if self.cancelled() {
            self.stop_waiting();
        }
        let r = wait();
        self.on_cancel.lock().unwrap_or_else(PoisonError::into_inner).take();
        r
    }

    /// Waiting for the person to answer a question about a taken name.
    pub fn asking(&self) -> bool {
        self.asking.load(Ordering::Relaxed)
    }

    /// Run `wait` (the wait for an answer) as asking: the window says so,
    /// and the time spent thinking does not count toward the job's speed
    /// (its start moves on by that much), so the time left stays honest.
    pub(super) fn asking_while<R>(&self, wait: impl FnOnce() -> R) -> R {
        self.asking.store(true, Ordering::Relaxed);
        self.wake_now();
        let since = Instant::now();
        let r = wait();
        *self.started.lock().unwrap_or_else(PoisonError::into_inner) += since.elapsed();
        self.asking.store(false, Ordering::Relaxed);
        self.wake_now();
        r
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Bytes copied so far.
    pub fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }

    /// Top-level items finished so far.
    pub fn items(&self) -> u64 {
        self.items.load(Ordering::Relaxed)
    }

    /// Entries inside the items handled so far (see [`Self::entry_done`]).
    pub fn entries(&self) -> u64 {
        self.entries.load(Ordering::Relaxed)
    }

    pub fn stage(&self) -> Stage {
        match self.stage.load(Ordering::Relaxed) {
            s if s == Stage::Queued as u8 => Stage::Queued,
            s if s == Stage::Counting as u8 => Stage::Counting,
            _ => Stage::Running,
        }
    }

    /// What the job has to do: counted so far while [`Stage::Counting`],
    /// the whole once [`Self::counted`].
    pub fn total(&self) -> Total {
        Total { bytes: self.total_bytes.load(Ordering::Relaxed), items: self.total_items.load(Ordering::Relaxed) }
    }

    /// [`Self::total`] is final.
    pub fn counted(&self) -> bool {
        self.counted.load(Ordering::Relaxed)
    }

    /// Time since the work itself began; None while queued or counting.
    pub fn elapsed(&self) -> Option<Duration> {
        (self.stage() == Stage::Running).then(|| self.started.lock().unwrap_or_else(PoisonError::into_inner).elapsed())
    }

    /// The job waits in a disk's queue.
    pub(crate) fn queue(&self) {
        self.set_stage(Stage::Queued);
    }

    /// The job begins to count its work.
    pub(crate) fn begin_count(&self) {
        self.set_stage(Stage::Counting);
    }

    /// Counted so far, shown while counting.
    pub(super) fn count_more(&self, t: Total) {
        self.store_total(t);
        self.tick();
    }

    /// The whole of the job's work: from here on the window shows a share
    /// of it.
    pub(crate) fn set_total(&self, t: Total) {
        self.store_total(t);
        self.counted.store(true, Ordering::Relaxed);
        self.tick();
    }

    fn store_total(&self, t: Total) {
        self.total_bytes.store(t.bytes, Ordering::Relaxed);
        self.total_items.store(t.items, Ordering::Relaxed);
    }

    /// The work itself begins: the clock of the average speed starts.
    pub(crate) fn run(&self) {
        *self.started.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
        self.set_stage(Stage::Running);
    }

    fn set_stage(&self, s: Stage) {
        if self.stage.swap(s as u8, Ordering::Relaxed) != s as u8 {
            self.wake_now();
        }
    }

    pub(super) fn add_bytes(&self, n: u64) {
        self.bytes.fetch_add(n, Ordering::Relaxed);
        self.tick();
    }

    pub(super) fn item_done(&self) {
        self.items.fetch_add(1, Ordering::Relaxed);
        self.tick();
    }

    /// One entry (file, folder, link) inside the items is done: for jobs
    /// measured by entries, whose total `scan` counted (deleting).
    pub(super) fn entry_done(&self) {
        self.entries.fetch_add(1, Ordering::Relaxed);
        self.tick();
    }

    pub(super) fn check(&self) -> io::Result<()> {
        if self.cancelled() {
            Err(io::Error::new(io::ErrorKind::Interrupted, "отменено"))
        } else {
            Ok(())
        }
    }

    /// Wake the window, at most every [`WAKE_EVERY`].
    fn tick(&self) {
        let Some(wake) = &self.wake else { return };
        let mut last = self.last_wake.lock().unwrap_or_else(PoisonError::into_inner);
        if last.is_none_or(|t| t.elapsed() >= WAKE_EVERY) {
            *last = Some(Instant::now());
            drop(last);
            wake();
        }
    }

    /// Wake the window now: the job changed its stage (once each).
    fn wake_now(&self) {
        let Some(wake) = &self.wake else { return };
        *self.last_wake.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        wake();
    }
}

impl Default for Progress {
    fn default() -> Self {
        Self::new(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{atomic::AtomicUsize, Arc};

    #[test]
    fn stages_wake_at_once_and_counts_at_most_ten_times_a_second() {
        let woken = Arc::new(AtomicUsize::new(0));
        let w = woken.clone();
        let p = Progress::new(Some(Arc::new(move || {
            w.fetch_add(1, Ordering::Relaxed);
        })));
        assert_eq!(p.stage(), Stage::Running, "a job that is not queued runs from the start");
        p.queue();
        assert_eq!((p.stage(), woken.load(Ordering::Relaxed)), (Stage::Queued, 1));
        assert_eq!(p.elapsed(), None, "no clock while queued");
        p.begin_count();
        assert_eq!(woken.load(Ordering::Relaxed), 2, "a stage change wakes at once");
        for i in 0..100 {
            p.count_more(Total { bytes: i, items: i });
        }
        assert_eq!(woken.load(Ordering::Relaxed), 2, "counting right after the stage change waits its turn");
        assert!(!p.counted());
        p.set_total(Total { bytes: 10, items: 2 });
        assert!(p.counted() && p.total() == Total { bytes: 10, items: 2 });
        p.run();
        assert!(p.elapsed().is_some_and(|e| e < Duration::from_secs(5)));
        p.run();
        assert_eq!(woken.load(Ordering::Relaxed), 3, "the same stage again does not wake");
    }
}
