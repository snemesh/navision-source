// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window's link to speed tests: the last result of every drive (saved
//! ones arrive from the runner's loading thread), the run under way with
//! its progress, and how it ended. The runner measures on its own threads
//! and wakes the window's loop; nothing here waits or polls.

pub mod words;

use nova_disks::bench::{store_dir, store_key, Bench, BenchEvent, BenchResult, DevOpener, DiskOps, Phase, Restored, RunId, Spec};
use nova_disks::{Drive, ObjectId, OpError, Snapshot};
use std::collections::HashMap;
use std::sync::mpsc::Receiver;
use std::sync::Arc;

/// A run of the speed test, under way or ended.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub id: RunId,
    pub drive: ObjectId,
    pub write: bool,
    pub phase: Phase,
    /// 0 to 1.
    pub done: f32,
    /// Measured so far; all of it once ended.
    pub result: BenchResult,
    pub state: State,
    /// What was unmounted for it, as it came back.
    pub restored: Option<Restored>,
}

/// Where a run is.
#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Running,
    Done,
    Stopped,
    /// Why it failed, in words.
    Failed(String),
}

pub struct Speed {
    bench: Bench,
    events: Receiver<BenchEvent>,
    /// The last result of each drive, by [`store_key`].
    saved: HashMap<String, BenchResult>,
    /// The latest run, until another starts.
    pub run: Option<Run>,
    /// Volumes that did not come back after a run, in words, for a message.
    warning: Option<String>,
}

impl Speed {
    /// Starts the runner over `opener` (and `ops`, which free a mounted
    /// drive for the write test), results saved in the XDG cache; `wake`
    /// wakes the window's loop.
    pub fn start(opener: Arc<dyn DevOpener>, ops: Option<Arc<dyn DiskOps>>, wake: impl Fn() + Send + Sync + 'static) -> Speed {
        // Tests never touch the user's saved results, and the fake's drives
        // (whose serials are the server's) keep theirs apart.
        let fake = std::env::var(nova_disks::FAKE_ENV).is_ok_and(|v| !v.is_empty() && v != "0");
        let dir = if cfg!(test) { None } else { store_dir().map(|d| if fake { d.with_file_name("bench-fake") } else { d }) };
        Speed::with_dir(opener, ops, dir, wake)
    }

    pub fn with_dir(opener: Arc<dyn DevOpener>, ops: Option<Arc<dyn DiskOps>>, dir: Option<std::path::PathBuf>, wake: impl Fn() + Send + Sync + 'static) -> Speed {
        let (bench, events) = Bench::start(opener, dir, wake);
        Speed { bench: bench.with_ops(ops), events, saved: HashMap::new(), run: None, warning: None }
    }

    /// Whether a write test can unmount a mounted drive for its run.
    pub fn can_free(&self) -> bool {
        self.bench.can_free()
    }

    /// What did not come back after the last run, once.
    pub fn take_warning(&mut self) -> Option<String> {
        self.warning.take()
    }

    /// The last finished result of `drive`.
    pub fn last(&self, drive: &Drive) -> Option<&BenchResult> {
        self.saved.get(&store_key(drive))
    }

    /// The run of `drive`, under way or just ended.
    pub fn run_of(&self, drive: &ObjectId) -> Option<&Run> {
        self.run.as_ref().filter(|r| &r.drive == drive)
    }

    /// Whether a run is under way on `drive`.
    pub fn running(&self, drive: &ObjectId) -> bool {
        self.run_of(drive).is_some_and(|r| r.state == State::Running)
    }

    /// Measures `drive`, writing back when `write` (the model checks the
    /// rule again) and unmounting its volumes for that when `free`; a run
    /// already under way stops first.
    pub fn measure(&mut self, snap: &Snapshot, drive: &Drive, write: bool, free: bool) -> Result<(), OpError> {
        let spec = Spec { write, ..Spec::default() };
        let id = self.bench.run_with(snap, drive, spec, free)?;
        let phase = if free { Phase::Freeing } else { Phase::Opening };
        self.run = Some(Run { id, drive: drive.id.clone(), write, phase, done: 0.0, result: BenchResult::default(), state: State::Running, restored: None });
        Ok(())
    }

    /// Stops the run under way.
    pub fn stop(&mut self) {
        self.bench.cancel();
    }

    /// Take in what the runner said. Returns whether anything changed.
    pub fn pump(&mut self) -> bool {
        let mut changed = false;
        while let Ok(event) = self.events.try_recv() {
            changed = true;
            match event {
                BenchEvent::Saved(saved) => {
                    for (key, result) in saved {
                        // A run that ended meanwhile is newer.
                        self.saved.entry(key).or_insert(result);
                    }
                }
                BenchEvent::Progress { run, progress } => {
                    if let Some(r) = self.run.as_mut().filter(|r| r.id == run && r.state == State::Running) {
                        r.phase = progress.phase;
                        // Freeing and putting back carry no measurements.
                        if matches!(progress.phase, Phase::Transfer | Phase::Access) {
                            r.done = progress.done;
                            r.result = progress.result;
                        }
                    }
                }
                BenchEvent::Done { run, key, result } => {
                    self.bench.ended(run);
                    if let Some(r) = self.run.as_mut().filter(|r| r.id == run) {
                        r.done = 1.0;
                        r.result = result.clone();
                        r.state = State::Done;
                    }
                    self.saved.insert(key, result);
                }
                BenchEvent::Restored { run, restored } => {
                    self.warning = words::restored(&restored);
                    if let Some(r) = self.run.as_mut().filter(|r| r.id == run) {
                        r.restored = Some(restored);
                    }
                }
                BenchEvent::Failed { run, error } => {
                    self.bench.ended(run);
                    if let Some(r) = self.run.as_mut().filter(|r| r.id == run) {
                        r.state = if error == OpError::Cancelled { State::Stopped } else { State::Failed(crate::words::error(&error)) };
                    }
                }
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_disks::fake::{server, FakeOpener};
    use std::time::{Duration, Instant};

    fn settle(s: &mut Speed, until: impl Fn(&Speed) -> bool) {
        let t0 = Instant::now();
        while !until(s) && t0.elapsed() < Duration::from_secs(5) {
            s.pump();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn a_run_reports_progress_and_its_result_stays_as_the_drives_last() {
        let dir = std::env::temp_dir().join(format!("nova-disks-speed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = Speed::with_dir(Arc::new(FakeOpener { pace: Duration::ZERO }), None, Some(dir.clone()), || {});
        let snap = server();
        let wd = &snap.drives[3];
        assert!(s.last(wd).is_none());
        s.measure(&snap, wd, true, false).unwrap();
        assert!(s.running(&wd.id));
        settle(&mut s, |s| !s.running(&wd.id));
        let run = s.run_of(&wd.id).unwrap();
        assert_eq!((run.state.clone(), run.done, run.result.write.len()), (State::Done, 1.0, 100));
        assert!((s.last(wd).unwrap().read_stats().unwrap().avg / 1e9 - 6.9).abs() < 0.3);
        // A window opened later finds it saved.
        let mut again = Speed::with_dir(Arc::new(FakeOpener { pace: Duration::ZERO }), None, Some(dir.clone()), || {});
        settle(&mut again, |s| s.last(wd).is_some());
        assert!(again.last(wd).is_some());
        // Writing to the mounted Seagate is refused before anything runs.
        assert!(matches!(s.measure(&snap, &snap.drives[1], true, false), Err(OpError::Busy(_))));
        assert!(matches!(s.measure(&snap, &snap.drives[1], true, true), Err(OpError::NotSupported(_))), "no ops: nothing to unmount with");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stopping_a_run() {
        let mut s = Speed::with_dir(Arc::new(FakeOpener { pace: Duration::from_millis(20) }), None, None, || {});
        let snap = server();
        let sea = &snap.drives[1];
        s.measure(&snap, sea, false, false).unwrap();
        settle(&mut s, |s| s.run.as_ref().is_some_and(|r| r.done > 0.0));
        s.stop();
        settle(&mut s, |s| !s.running(&sea.id));
        assert_eq!(s.run_of(&sea.id).unwrap().state, State::Stopped);
        assert!(s.last(sea).is_none(), "a stopped run is not a result");
    }
}
