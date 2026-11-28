// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Speed tests off the caller's thread: saved results are loaded once on a
//! thread of their own, and each run opens its drive (the password window
//! may ask meanwhile), measures and saves on another. A write test that
//! may free its drive ([`Bench::run_with`]) reads the disks afresh,
//! unmounts what is mounted on it, measures and mounts it all again, after
//! a stop or a failure too; runs take turns, so one never starts while the
//! last is still putting volumes back. The caller gets a channel of events
//! and a callback to wake its loop; between runs no thread is left.

use super::free::{self, DiskOps, Restored};
use super::{engine, rule, store, BenchResult, BlockDev, Phase, Progress, Spec};
use crate::model::{Drive, Snapshot};
use crate::op::OpError;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// Opens a drive for a speed test: udisks's `OpenForBenchmark`, or a
/// simulated device. May block (polkit asks for a password).
pub trait DevOpener: Send + Sync + 'static {
    fn open(&self, drive: &Drive, writable: bool) -> Result<Box<dyn BlockDev>, OpError>;
}

/// A source that cannot measure.
pub struct Unsupported;

impl DevOpener for Unsupported {
    fn open(&self, drive: &Drive, _: bool) -> Result<Box<dyn BlockDev>, OpError> {
        Err(OpError::NotSupported(format!("{} cannot be measured here", drive.device)))
    }
}

/// Which run an event is about.
pub type RunId = u64;

/// What the runner tells its caller.
#[derive(Debug, Clone)]
pub enum BenchEvent {
    /// Results saved before, by drive key ([`store::key`]).
    Saved(Vec<(String, BenchResult)>),
    Progress { run: RunId, progress: Progress },
    /// Finished, and saved under `key`.
    Done { run: RunId, key: String, result: BenchResult },
    Failed { run: RunId, error: OpError },
    /// What was unmounted for the run came back (or not): sent before its
    /// `Done` or `Failed`.
    Restored { run: RunId, restored: Restored },
}

/// The runner. Dropping it cancels the run under way.
pub struct Bench {
    opener: Arc<dyn DevOpener>,
    /// Frees a drive for the write test; `None`: the source cannot.
    ops: Option<Arc<dyn DiskOps>>,
    dir: Option<PathBuf>,
    out: Sender<BenchEvent>,
    notify: Arc<dyn Fn() + Send + Sync>,
    current: Option<(RunId, Arc<AtomicBool>)>,
    next: RunId,
    /// Held by a run from start to end: runs take turns.
    turn: Arc<Mutex<()>>,
    /// Runs that free their drive: waited for when the runner goes, so
    /// what they unmounted is mounted again before the program ends.
    freeing: Vec<JoinHandle<()>>,
}

fn send(out: &Sender<BenchEvent>, notify: &(dyn Fn() + Send + Sync), event: BenchEvent) {
    if out.send(event).is_ok() {
        notify();
    }
}

impl Bench {
    /// A runner opening drives with `opener` and saving results in `dir`
    /// (loaded right away on a thread of their own); `notify` is called
    /// after every event is queued.
    pub fn start(opener: Arc<dyn DevOpener>, dir: Option<PathBuf>, notify: impl Fn() + Send + Sync + 'static) -> (Bench, Receiver<BenchEvent>) {
        let (out, rx) = mpsc::channel();
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(notify);
        if let Some(d) = dir.clone() {
            let (out, notify) = (out.clone(), notify.clone());
            let spawned = std::thread::Builder::new().name("nova-disks bench load".into()).spawn(move || {
                let saved = store::load_all(&d);
                if !saved.is_empty() {
                    send(&out, &*notify, BenchEvent::Saved(saved));
                }
            });
            if let Err(err) = spawned {
                tracing::warn!(%err, "cannot load saved speed tests");
            }
        }
        (Bench { opener, ops: None, dir, out, notify, current: None, next: 1, turn: Arc::default(), freeing: Vec::new() }, rx)
    }

    /// Lets write tests free their drive with `ops` ([`Bench::run_with`]).
    pub fn with_ops(mut self, ops: Option<Arc<dyn DiskOps>>) -> Bench {
        self.ops = ops;
        self
    }

    /// Whether write tests can free a mounted drive here.
    pub fn can_free(&self) -> bool {
        self.ops.is_some()
    }

    /// Measures `drive` as `spec` says. A write test is refused (`Busy`)
    /// unless [`rule::write_test`] allows it with the disks as in `snap`;
    /// a run already under way is cancelled first.
    pub fn run(&mut self, snap: &Snapshot, drive: &Drive, spec: Spec) -> Result<RunId, OpError> {
        self.run_with(snap, drive, spec, false)
    }

    /// As [`Bench::run`]; with `free`, a write test may also unmount (and
    /// lock) what is on the drive for the run and mount it again after
    /// ([`free::plan`]). What no run can take away — the system, swap,
    /// LVM, read-only — is refused either way.
    pub fn run_with(&mut self, snap: &Snapshot, drive: &Drive, spec: Spec, free: bool) -> Result<RunId, OpError> {
        let free = free && spec.write;
        if spec.write {
            match free::plan(snap, drive) {
                Ok(None) => {}
                Ok(Some(_)) if free && self.ops.is_some() => {}
                Ok(Some(_)) if free => return Err(OpError::NotSupported("this source cannot unmount for a speed test".into())),
                Ok(Some(_)) | Err(_) => return Err(busy(snap, drive)),
            }
        }
        self.cancel();
        self.freeing.retain(|h| !h.is_finished());
        let run = self.next;
        self.next += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.current = Some((run, cancel.clone()));
        let job = Job { run, drive: drive.clone(), spec, free, opener: self.opener.clone(), ops: self.ops.clone(), dir: self.dir.clone(), cancel, turn: self.turn.clone(), out: self.out.clone(), notify: self.notify.clone() };
        let handle = std::thread::Builder::new().name(format!("nova-disks bench {run}")).spawn(move || job.go()).map_err(|e| OpError::Failed(format!("cannot start: {e}")))?;
        if free {
            self.freeing.push(handle);
        }
        Ok(run)
    }

    /// Stops the run under way, if any; it ends with `Cancelled`.
    pub fn cancel(&mut self) {
        if let Some((_, flag)) = self.current.take() {
            flag.store(true, Ordering::Relaxed);
        }
    }

    /// The run under way, as [`Bench::run`] numbered it.
    pub fn running(&self) -> Option<RunId> {
        self.current.as_ref().map(|c| c.0)
    }

    /// Forget the run `run` once it ended (its last event came).
    pub fn ended(&mut self, run: RunId) {
        if self.running() == Some(run) {
            self.current = None;
        }
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.cancel();
        for h in self.freeing.drain(..) {
            let _ = h.join();
        }
    }
}

/// Why a write test may not run with the disks as `snap` shows them.
fn busy(snap: &Snapshot, drive: &Drive) -> OpError {
    OpError::Busy(rule::write_test(snap, drive).err().map_or_else(|| "in use".to_string(), |why| format!("{why:?}")))
}

/// One run, on its own thread.
struct Job {
    run: RunId,
    drive: Drive,
    spec: Spec,
    /// May unmount for the write test.
    free: bool,
    opener: Arc<dyn DevOpener>,
    ops: Option<Arc<dyn DiskOps>>,
    dir: Option<PathBuf>,
    cancel: Arc<AtomicBool>,
    turn: Arc<Mutex<()>>,
    out: Sender<BenchEvent>,
    notify: Arc<dyn Fn() + Send + Sync>,
}

impl Job {
    fn tell(&self, event: BenchEvent) {
        send(&self.out, &*self.notify, event);
    }

    fn phase(&self, phase: Phase) {
        self.tell(BenchEvent::Progress { run: self.run, progress: Progress { phase, done: 0.0, result: BenchResult::default() } });
    }

    fn go(self) {
        let run = self.run;
        self.phase(if self.free { Phase::Freeing } else { Phase::Opening });
        let turn = self.turn.clone();
        let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
        let result = match (self.plan(), self.ops.as_ref()) {
            (Ok(Some((plan, snap))), Some(ops)) => {
                let mut runner = ops.runner();
                let (done, freed) = free::take(runner.as_mut(), &plan, &snap, &self.cancel);
                let result = freed.and_then(|()| self.measure());
                if done > 0 {
                    self.phase(Phase::Restoring);
                    let restored = free::give_back(runner.as_mut(), &plan, done, &snap);
                    self.tell(BenchEvent::Restored { run, restored });
                }
                result
            }
            (Err(e), _) => Err(e),
            _ => self.measure(),
        };
        match result {
            Ok(result) => {
                let key = store::key(&self.drive);
                if let Some(d) = &self.dir {
                    if let Err(err) = store::save(d, &key, &result) {
                        tracing::warn!(%err, "cannot save the speed test");
                    }
                }
                self.tell(BenchEvent::Done { run, key, result });
            }
            Err(error) => self.tell(BenchEvent::Failed { run, error }),
        }
    }

    /// What to unmount first, from the disks as they are now: the last run
    /// may have mounted them again since the caller's snapshot. Without
    /// `free`, a write test the fresh disks forbid is refused.
    fn plan(&self) -> Result<Option<(free::Free, Snapshot)>, OpError> {
        let Some(ops) = self.ops.as_ref().filter(|_| self.spec.write) else { return Ok(None) };
        let snap = ops.read()?;
        let drive = snap.drive(&self.drive.id).ok_or_else(|| OpError::NotFound(self.drive.id.clone()))?;
        match free::plan(&snap, drive) {
            Ok(None) => Ok(None),
            Ok(Some(plan)) if self.free => Ok(Some((plan, snap))),
            Ok(Some(_)) | Err(_) => Err(busy(&snap, drive)),
        }
    }

    fn measure(&self) -> Result<BenchResult, OpError> {
        if self.free {
            self.phase(Phase::Opening);
        }
        let mut dev = self.opener.open(&self.drive, self.spec.write)?;
        engine::run(dev.as_mut(), &self.spec, &self.cancel, &mut |p| self.tell(BenchEvent::Progress { run: self.run, progress: p.clone() }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::FdDev;
    use crate::fake::server;
    use std::time::Duration;

    /// Opens a file instead of the drive.
    struct FileOpener(PathBuf);

    impl DevOpener for FileOpener {
        fn open(&self, _: &Drive, writable: bool) -> Result<Box<dyn BlockDev>, OpError> {
            FdDev::open(&self.0, writable).map(|d| Box::new(d) as Box<dyn BlockDev>).map_err(|e| OpError::Failed(e.to_string()))
        }
    }

    /// A device in memory that takes its time over every read.
    struct Slow(u64);

    impl BlockDev for Slow {
        fn size(&self) -> u64 {
            self.0
        }
        fn read_at(&mut self, _: &mut [u8], _: u64) -> std::io::Result<()> {
            std::thread::sleep(Duration::from_millis(5));
            Ok(())
        }
        fn write_at(&mut self, _: &[u8], _: u64) -> std::io::Result<()> {
            Ok(())
        }
        fn direct(&self) -> bool {
            true
        }
    }

    struct SlowOpener;

    impl DevOpener for SlowOpener {
        fn open(&self, _: &Drive, _: bool) -> Result<Box<dyn BlockDev>, OpError> {
            Ok(Box::new(Slow(1 << 30)))
        }
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-bench-runner-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn until_end(rx: &Receiver<BenchEvent>) -> (Vec<f32>, BenchEvent) {
        let mut done = Vec::new();
        loop {
            match rx.recv_timeout(Duration::from_secs(10)).expect("an event") {
                BenchEvent::Progress { progress, .. } => done.push(progress.done),
                BenchEvent::Saved(_) | BenchEvent::Restored { .. } => {}
                end => return (done, end),
            }
        }
    }

    #[test]
    fn runs_saves_and_loads_again() {
        let dir = tmp("run");
        let img = dir.join("disk.img");
        std::fs::write(&img, vec![3u8; 4 << 20]).unwrap();
        let store = dir.join("store");
        let (mut bench, rx) = Bench::start(Arc::new(FileOpener(img.clone())), Some(store.clone()), || {});
        let s = server();
        let spec = Spec { samples: 4, sample_size: 1 << 20, write: true, access: 10, seed: 3 };
        // The Seagate is mounted: no write test.
        assert!(matches!(bench.run(&s, &s.drives[1], spec), Err(OpError::Busy(_))));
        let run = bench.run(&s, &s.drives[3], spec).unwrap();
        assert_eq!(bench.running(), Some(run));
        let (done, end) = until_end(&rx);
        assert_eq!(done.first(), Some(&0.0), "opening first");
        let BenchEvent::Done { run: r, key, result } = end else { panic!("{end:?}") };
        assert_eq!((r, key.as_str(), result.read.len(), result.write.len()), (run, "25453Q806284", 4, 4));
        bench.ended(run);
        assert_eq!(bench.running(), None);
        assert_eq!(std::fs::read(&img).unwrap(), vec![3u8; 4 << 20]);
        // A new runner finds it.
        let (_again, rx) = Bench::start(Arc::new(Unsupported), Some(store), || {});
        let BenchEvent::Saved(saved) = rx.recv_timeout(Duration::from_secs(5)).unwrap() else { panic!() };
        assert_eq!(saved[0].0, "25453Q806284");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cancel_and_failures_end_the_run() {
        let (mut bench, rx) = Bench::start(Arc::new(SlowOpener), None, || {});
        let s = server();
        bench.run(&s, &s.drives[3], Spec { samples: 1000, sample_size: 4096, write: false, access: 10, seed: 1 }).unwrap();
        // Wait for it to measure, then stop it.
        while !matches!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), BenchEvent::Progress { progress: Progress { phase: Phase::Transfer, .. }, .. }) {}
        bench.cancel();
        let (_, end) = until_end(&rx);
        assert!(matches!(end, BenchEvent::Failed { error: OpError::Cancelled, .. }), "{end:?}");
        let (mut none, rx) = Bench::start(Arc::new(Unsupported), None, || {});
        none.run(&s, &s.drives[3], Spec::default()).unwrap();
        assert!(matches!(until_end(&rx).1, BenchEvent::Failed { error: OpError::NotSupported(_), .. }));
    }

    /// Every event of a run up to its end: phases, what came back, the end.
    fn events(rx: &Receiver<BenchEvent>, mut at: impl FnMut(&BenchEvent)) -> (Vec<Phase>, Option<Restored>, BenchEvent) {
        let (mut phases, mut restored) = (Vec::<Phase>::new(), None);
        loop {
            let e = rx.recv_timeout(Duration::from_secs(10)).expect("an event");
            at(&e);
            match e {
                BenchEvent::Progress { progress, .. } => {
                    if phases.last() != Some(&progress.phase) {
                        phases.push(progress.phase);
                    }
                }
                BenchEvent::Restored { restored: r, .. } => restored = Some(r),
                BenchEvent::Saved(_) => {}
                end => return (phases, restored, end),
            }
        }
    }

    fn mounted(ops: &dyn DiskOps, at: &str) -> bool {
        let snap = ops.read().unwrap();
        snap.volume(&snap.drives[1].volumes[0].id).unwrap().mount_points == [at]
    }

    #[test]
    fn a_mounted_drive_is_unmounted_for_the_write_test_and_mounted_back() {
        use crate::fake::{Fake, FakeOpener};
        use crate::source::DiskSource;
        let mut fake = Fake::new();
        let snap = fake.read().unwrap();
        let ops = fake.ops().unwrap();
        /// Looks at the disks as the drive is opened.
        struct Watching(Arc<dyn DiskOps>, Arc<std::sync::Mutex<Option<bool>>>);
        impl DevOpener for Watching {
            fn open(&self, drive: &Drive, writable: bool) -> Result<Box<dyn BlockDev>, OpError> {
                *self.1.lock().unwrap() = Some(mounted(&*self.0, "/srv/storage"));
                FakeOpener { pace: Duration::ZERO }.open(drive, writable)
            }
        }
        let seen = Arc::new(std::sync::Mutex::new(None));
        let (bench, rx) = Bench::start(Arc::new(Watching(ops.clone(), seen.clone())), None, || {});
        let mut bench = bench.with_ops(Some(ops.clone()));
        let sea = snap.drives[1].clone();
        let spec = Spec { samples: 4, sample_size: 1 << 20, write: true, access: 10, seed: 1 };
        assert!(matches!(bench.run(&snap, &sea, spec), Err(OpError::Busy(_))), "not without leave to unmount");
        assert!(matches!(bench.run_with(&snap, &snap.drives[0], spec, true), Err(OpError::Busy(m)) if m.contains("System")), "the system drive never");
        bench.run_with(&snap, &sea, spec, true).unwrap();
        let (phases, restored, end) = events(&rx, |_| {});
        assert_eq!(phases, [Phase::Freeing, Phase::Opening, Phase::Transfer, Phase::Access, Phase::Restoring]);
        assert_eq!(*seen.lock().unwrap(), Some(false), "unmounted while it writes");
        let restored = restored.expect("what came back");
        assert_eq!(restored.mounted, ["/srv/storage"]);
        assert!(restored.clean());
        assert!(matches!(end, BenchEvent::Done { ref result, .. } if result.write.len() == 4), "{end:?}");
        assert!(mounted(&*ops, "/srv/storage"), "where fstab mounts it");
    }

    #[test]
    fn a_stopped_run_still_mounts_back_and_so_does_a_runner_dropped_mid_run() {
        use crate::fake::Fake;
        use crate::source::DiskSource;
        let mut fake = Fake::new();
        let snap = fake.read().unwrap();
        let ops = fake.ops().unwrap();
        let (bench, rx) = Bench::start(Arc::new(SlowOpener), None, || {});
        let mut bench = bench.with_ops(Some(ops.clone()));
        let spec = Spec { samples: 1000, sample_size: 4096, write: true, access: 10, seed: 1 };
        bench.run_with(&snap, &snap.drives[1], spec, true).unwrap();
        let mut stopped = false;
        let (phases, restored, end) = events(&rx, |e| {
            if matches!(e, BenchEvent::Progress { progress: Progress { phase: Phase::Transfer, .. }, .. }) && !stopped {
                stopped = true;
                bench.cancel();
            }
        });
        assert_eq!(phases.last(), Some(&Phase::Restoring));
        assert_eq!(restored.unwrap().mounted, ["/srv/storage"]);
        assert!(matches!(end, BenchEvent::Failed { error: OpError::Cancelled, .. }), "{end:?}");
        assert!(mounted(&*ops, "/srv/storage"));
        // A runner that goes mid-run waits for the volumes to come back.
        bench.run_with(&snap, &snap.drives[1], spec, true).unwrap();
        while !matches!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), BenchEvent::Progress { progress: Progress { phase: Phase::Transfer, .. }, .. }) {}
        assert!(!mounted(&*ops, "/srv/storage"));
        drop(bench);
        assert!(mounted(&*ops, "/srv/storage"), "mounted again before the runner is gone");
    }
}
