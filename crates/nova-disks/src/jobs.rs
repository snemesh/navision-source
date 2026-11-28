// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Long work the model does itself rather than the disk service (copying a
//! disk image), shown as jobs beside the service's own: progress, rate,
//! the end expected, and a stop flag `CancelJob` raises.

use crate::model::{Job, ObjectId};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How often a job tells the service where it is: often enough for a
/// smooth bar, rarely enough not to wake the window for every block.
pub const REPORT: Duration = Duration::from_millis(250);

/// What an operation's thread tells the service about its job.
#[derive(Debug)]
pub(crate) enum Update {
    Start(Job, Arc<AtomicBool>),
    Move(Job),
    End(ObjectId),
}

type Report = Arc<dyn Fn(Update) + Send + Sync>;

/// The local jobs running, with their stop flags; the service's worker
/// owns it.
#[derive(Default)]
pub(crate) struct Local {
    jobs: Vec<(Job, Arc<AtomicBool>)>,
}

impl Local {
    /// Takes `u` in; whether the jobs changed.
    pub fn apply(&mut self, u: Update) -> bool {
        match u {
            Update::Start(job, stop) => self.jobs.push((job, stop)),
            Update::Move(job) => match self.jobs.iter_mut().find(|(j, _)| j.id == job.id) {
                Some((j, _)) => *j = job,
                None => return false,
            },
            Update::End(id) => {
                let n = self.jobs.len();
                self.jobs.retain(|(j, _)| j.id != id);
                return self.jobs.len() != n;
            }
        }
        true
    }

    /// Asks job `id` to stop; false when it is not a local job.
    pub fn cancel(&self, id: &ObjectId) -> bool {
        match self.jobs.iter().find(|(j, _)| &j.id == id) {
            Some((_, stop)) => {
                stop.store(true, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    pub fn jobs(&self) -> impl Iterator<Item = &Job> {
        self.jobs.iter().map(|(j, _)| j)
    }

    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }
}

/// Handed to a runner with each step: how its own long work reports.
pub struct Tracker {
    id: ObjectId,
    send: Option<Report>,
}

impl Tracker {
    /// Reports to the service as job `nova-disks/jobs/{op}`.
    pub(crate) fn new(op: u64, send: Report) -> Tracker {
        Tracker { id: ObjectId::new(format!("nova-disks/jobs/{op}")), send: Some(send) }
    }

    /// Reports nowhere and is never stopped.
    pub fn none() -> Tracker {
        Tracker { id: ObjectId::new("nova-disks/jobs/none"), send: None }
    }

    /// A job doing `operation` (`image-create`) on `objects`, `total` bytes.
    pub fn start(&self, operation: &str, objects: Vec<ObjectId>, total: u64) -> Progress {
        let now = Instant::now();
        let job = Job { id: self.id.clone(), operation: operation.into(), progress: Some(0.0), bytes: Some(total), started: epoch_us(), objects, cancelable: true, ..Job::default() };
        let stop = Arc::new(AtomicBool::new(false));
        if let Some(send) = &self.send {
            send(Update::Start(job.clone(), stop.clone()));
        }
        Progress { job, send: self.send.clone(), stop, start: now, last: now }
    }
}

/// A running local job.
pub struct Progress {
    job: Job,
    send: Option<Report>,
    stop: Arc<AtomicBool>,
    start: Instant,
    last: Instant,
}

impl Progress {
    /// `done` bytes are done; reported now and then. False once a stop is
    /// asked.
    pub fn update(&mut self, done: u64) -> bool {
        let now = Instant::now();
        if now.duration_since(self.last) >= REPORT {
            self.last = now;
            self.fill(done, now.duration_since(self.start));
            if let Some(send) = &self.send {
                send(Update::Move(self.job.clone()));
            }
        }
        !self.stopped()
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// The job as it is after `done` bytes in `took`.
    fn fill(&mut self, done: u64, took: Duration) {
        let total = self.job.bytes.unwrap_or(0);
        self.job.progress = Some(if total == 0 { 1.0 } else { (done as f64 / total as f64).min(1.0) });
        let secs = took.as_secs_f64();
        if secs > 0.0 && done > 0 {
            let rate = done as f64 / secs;
            self.job.rate = Some(rate as u64);
            let left = total.saturating_sub(done) as f64 / rate;
            self.job.expected_end = Some(epoch_us() + (left * 1e6) as u64);
        }
    }

    pub fn job(&self) -> &Job {
        &self.job
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        if let Some(send) = &self.send {
            send(Update::End(self.job.id.clone()));
        }
    }
}

fn epoch_us() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_micros() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn a_job_starts_moves_stops_and_ends() {
        let (tx, rx) = mpsc::channel();
        let tracker = Tracker::new(7, Arc::new(move |u| tx.send(u).unwrap()));
        let mut local = Local::default();
        let mut p = tracker.start("image-create", vec![ObjectId::new("sda")], 1000);
        assert!(local.apply(rx.recv().unwrap()));
        let id = ObjectId::new("nova-disks/jobs/7");
        assert_eq!(local.jobs().map(|j| j.id.clone()).collect::<Vec<_>>(), std::slice::from_ref(&id));
        // Reports come at most every REPORT.
        assert!(p.update(10));
        assert!(rx.try_recv().is_err());
        p.last -= REPORT;
        p.start -= Duration::from_secs(1);
        assert!(p.update(500));
        assert!(local.apply(rx.recv().unwrap()));
        let j = local.jobs().next().unwrap();
        assert_eq!(j.progress, Some(0.5));
        assert!(j.rate.unwrap() > 400 && j.rate.unwrap() < 600, "{:?}", j.rate);
        assert!(j.expected_end.unwrap() > j.started);
        assert!(local.cancel(&id) && !local.cancel(&ObjectId::new("udisks job")));
        assert!(!p.update(600), "asked to stop");
        drop(p);
        assert!(local.apply(rx.recv().unwrap()));
        assert!(local.is_empty());
    }

    #[test]
    fn nowhere_is_fine() {
        let mut p = Tracker::none().start("image-restore", Vec::new(), 0);
        p.last -= REPORT;
        assert!(p.update(0));
        assert_eq!(p.job().progress, Some(1.0));
    }
}
