// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Runs a disk source off the caller's thread: a worker reads snapshots
//! when the source says the disks changed (a burst of signals makes one
//! read), and each operation runs its steps on a thread of its own. The
//! caller gets a channel of events and a callback to wake its event loop.

use crate::jobs::{Local, Tracker, Update};
use crate::model::Snapshot;
use crate::op::{steps, Op, OpError, Outcome};
use crate::source::{DiskSource, Wake};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Signals closer together than this make one read.
pub const COALESCE: Duration = Duration::from_millis(50);

/// Which operation an event is about, as [`Disks::run`] returned it.
pub type OpId = u64;

/// What the service tells its caller.
#[derive(Debug, Clone)]
pub enum Event {
    /// The disks as they are now (sent only when something changed). Job
    /// progress arrives this way too, in `Snapshot::jobs`: the source's
    /// jobs, then the model's own (copying a disk image).
    Snapshot(Arc<Snapshot>),
    /// Operation `id` is at this step (an unmount before a format, then the
    /// format itself).
    Step { id: OpId, step: Op },
    Done { id: OpId, outcome: Outcome },
    Failed { id: OpId, error: OpError },
    /// The disks cannot be read (no system bus, udisks2 not running).
    Unavailable(OpError),
}

enum Msg {
    Wake,
    Refresh,
    Run(OpId, Op),
    /// An operation's own long work moved.
    Job(Update),
    /// An operation ended with this answer: the disks are read first, so
    /// the answer comes after the snapshot that shows what it did.
    Ended(Event),
    Stop,
}

/// The running service. Dropping it stops the worker; operations already
/// running finish on their threads.
pub struct Disks {
    tx: Sender<Msg>,
    next: std::cell::Cell<OpId>,
}

impl Disks {
    /// Starts `source` on a worker thread. `notify` is called after every
    /// event is queued (from other threads), so the window can wake its loop
    /// and drain the receiver.
    pub fn start(source: Box<dyn DiskSource>, notify: impl Fn() + Send + Sync + 'static) -> (Disks, Receiver<Event>) {
        let (tx, rx) = mpsc::channel();
        let (events, out) = mpsc::channel();
        let worker = Worker { source, snap: Arc::new(Snapshot::default()), read_once: false, local: Local::default(), tx: tx.clone(), out: Out { events, notify: Arc::new(notify) } };
        let spawned = std::thread::Builder::new().name("nova-disks".into()).spawn(move || worker.run(rx));
        if let Err(err) = spawned {
            tracing::warn!(%err, "cannot start the disks worker");
        }
        (Disks { tx, next: std::cell::Cell::new(1) }, out)
    }

    /// Runs `op` after the steps that free its target; its events carry the
    /// returned id.
    pub fn run(&self, op: Op) -> OpId {
        let id = self.next.get();
        self.next.set(id + 1);
        let _ = self.tx.send(Msg::Run(id, op));
        id
    }

    /// Reads the disks again now: free space on mounted filesystems changes
    /// without any signal, so the window asks when it is shown or focused.
    pub fn refresh(&self) {
        let _ = self.tx.send(Msg::Refresh);
    }
}

impl Drop for Disks {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Stop);
    }
}

/// The way out to the caller.
#[derive(Clone)]
struct Out {
    events: Sender<Event>,
    notify: Arc<dyn Fn() + Send + Sync>,
}

impl Out {
    fn send(&self, event: Event) {
        if self.events.send(event).is_ok() {
            (self.notify)();
        }
    }
}

struct Worker {
    source: Box<dyn DiskSource>,
    snap: Arc<Snapshot>,
    read_once: bool,
    /// Jobs of the model's own, shown beside the source's.
    local: Local,
    tx: Sender<Msg>,
    out: Out,
}

impl Worker {
    fn run(mut self, rx: Receiver<Msg>) {
        self.read();
        let tx = self.tx.clone();
        let wake: Wake = Arc::new(move || tx.send(Msg::Wake).is_ok());
        self.source.watch(wake);
        // Set by a wake: when to read. Nothing ticks without one.
        let mut due: Option<Instant> = None;
        loop {
            let msg = match due {
                Some(at) => match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                    Ok(msg) => Some(msg),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match rx.recv() {
                    Ok(msg) => Some(msg),
                    Err(_) => return,
                },
            };
            match msg {
                None | Some(Msg::Refresh) => {
                    due = None;
                    self.read();
                }
                Some(Msg::Wake) => {
                    due.get_or_insert_with(|| Instant::now() + COALESCE);
                }
                Some(Msg::Run(id, op)) => self.start_op(id, op),
                Some(Msg::Job(u)) => {
                    if self.local.apply(u) {
                        self.emit();
                    }
                }
                Some(Msg::Ended(answer)) => {
                    due = None;
                    self.read();
                    self.out.send(answer);
                }
                Some(Msg::Stop) => return,
            }
        }
    }

    fn read(&mut self) {
        match self.source.read() {
            Ok(snap) => {
                if !self.read_once || *self.snap != snap {
                    self.read_once = true;
                    self.snap = Arc::new(snap);
                    self.emit();
                }
            }
            Err(err) => {
                tracing::warn!(%err, "cannot read the disks");
                self.out.send(Event::Unavailable(err));
            }
        }
    }

    /// Sends the snapshot with the local jobs after the source's.
    fn emit(&mut self) {
        let snap = if self.local.is_empty() {
            self.snap.clone()
        } else {
            let mut s = (*self.snap).clone();
            s.jobs.extend(self.local.jobs().cloned());
            Arc::new(s)
        };
        self.out.send(Event::Snapshot(snap));
    }

    /// Plans `op` against the latest snapshot and runs its steps on a
    /// thread of its own; when it ends, the disks are read again before
    /// its answer is sent.
    fn start_op(&mut self, id: OpId, op: Op) {
        if let Op::CancelJob { job } = &op {
            if self.local.cancel(job) {
                return self.out.send(Event::Done { id, outcome: Outcome::Done });
            }
        }
        let plan = match steps(&op, &self.snap) {
            Ok(plan) => plan,
            Err(error) => return self.out.send(Event::Failed { id, error }),
        };
        let mut runner = self.source.runner();
        let snap = self.snap.clone();
        let out = self.out.clone();
        let tx = self.tx.clone();
        let jobs = self.tx.clone();
        let tracker = Tracker::new(id, Arc::new(move |u| drop(jobs.send(Msg::Job(u)))));
        let spawned = std::thread::Builder::new().name(format!("nova-disks op {id}")).spawn(move || {
            let mut result = Ok(Outcome::Done);
            let mut plan = plan.into_iter();
            while let Some(step) = plan.next() {
                out.send(Event::Step { id, step: step.clone() });
                match runner.run_tracked(&step, &snap, &tracker) {
                    // Mounting back what the operation unmounted keeps its outcome.
                    Ok(_) if remount(&op, &step) => {}
                    Ok(outcome) => result = Ok(outcome),
                    Err(error) => {
                        // A failed check or label changed nothing on the volume:
                        // what was unmounted for it is mounted back, and the
                        // step's error stays the answer.
                        if let (Op::Check { .. } | Op::SetLabel { .. }, Some(mount)) = (&step, plan.find(|s| remount(&op, s))) {
                            out.send(Event::Step { id, step: mount.clone() });
                            if let Err(err) = runner.run_tracked(&mount, &snap, &tracker) {
                                tracing::warn!(%err, "cannot mount back after a failed {}", if matches!(step, Op::Check { .. }) { "check" } else { "label" });
                            }
                        }
                        result = Err(error);
                        break;
                    }
                }
            }
            let answer = match result {
                Ok(outcome) => Event::Done { id, outcome },
                Err(error) => Event::Failed { id, error },
            };
            // The worker reads the disks and then answers; once it has
            // stopped, the answer goes out as it is.
            if let Err(mpsc::SendError(Msg::Ended(answer))) = tx.send(Msg::Ended(answer)) {
                out.send(answer);
            }
        });
        if let Err(err) = spawned {
            self.out.send(Event::Failed { id, error: OpError::Failed(format!("cannot start: {err}")) });
        }
    }
}

/// Whether `step` of `op` mounts back what the steps unmounted for it.
fn remount(op: &Op, step: &Op) -> bool {
    matches!(step, Op::Mount { .. }) && !matches!(op, Op::Mount { .. })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::Fake;
    use crate::model::ObjectId;
    use crate::source::OpRunner;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    const WAIT: Duration = Duration::from_secs(5);

    fn next_snapshot(rx: &Receiver<Event>) -> Arc<Snapshot> {
        loop {
            if let Event::Snapshot(s) = rx.recv_timeout(WAIT).expect("an event") {
                return s;
            }
        }
    }

    #[test]
    fn a_check_reports_its_finding_and_leaves_the_volume_mounted() {
        let (disks, rx) = Disks::start(Box::new(Fake::new()), || {});
        next_snapshot(&rx);
        let sda1 = ObjectId::new("/org/freedesktop/UDisks2/block_devices/sda1");
        let id = disks.run(Op::Check { volume: sda1.clone() });
        let (mut steps, mut mounted) = (Vec::new(), None);
        let mut seen = |e: Event, steps: &mut Vec<Op>| match e {
            Event::Step { step, .. } => steps.push(step),
            Event::Snapshot(s) => mounted = Some(s.volume(&sda1).unwrap().is_mounted()),
            Event::Failed { error, .. } => panic!("{error}"),
            _ => {}
        };
        let outcome = loop {
            match rx.recv_timeout(WAIT).expect("an event") {
                Event::Done { id: got, outcome } if got == id => break outcome,
                e => seen(e, &mut steps),
            }
        };
        assert_eq!(outcome, Outcome::Checked { clean: true }, "the remount does not hide the finding");
        assert_eq!(steps, [Op::Unmount { volume: sda1.clone() }, Op::Check { volume: sda1.clone() }, Op::Mount { volume: sda1.clone() }]);
        // The snapshot read after the operation came before its answer.
        assert_eq!(mounted, Some(true), "mounted again after the check");
    }

    /// The fake, whose filesystem check fails.
    struct FailingCheck(Fake);

    struct FailingCheckRunner(Box<dyn OpRunner>);

    impl OpRunner for FailingCheckRunner {
        fn run(&mut self, op: &Op, snap: &Snapshot) -> Result<Outcome, OpError> {
            match op {
                Op::Check { .. } => Err(OpError::Failed("e2fsck: device busy".into())),
                _ => self.0.run(op, snap),
            }
        }
    }

    impl DiskSource for FailingCheck {
        fn read(&mut self) -> Result<Snapshot, OpError> {
            self.0.read()
        }
        fn watch(&mut self, wake: Wake) {
            self.0.watch(wake)
        }
        fn runner(&self) -> Box<dyn OpRunner> {
            Box::new(FailingCheckRunner(self.0.runner()))
        }
    }

    /// A check that fails still mounts back the volume it unmounted, and
    /// its error stays the answer.
    #[test]
    fn a_failed_check_mounts_the_volume_back() {
        let (disks, rx) = Disks::start(Box::new(FailingCheck(Fake::new())), || {});
        next_snapshot(&rx);
        let sda1 = ObjectId::new("/org/freedesktop/UDisks2/block_devices/sda1");
        let id = disks.run(Op::Check { volume: sda1.clone() });
        let (mut steps, mut mounted) = (Vec::new(), None);
        let error = loop {
            match rx.recv_timeout(WAIT).expect("an event") {
                Event::Failed { id: got, error } if got == id => break error,
                Event::Done { id: got, outcome } if got == id => panic!("the check failed, yet {outcome:?}"),
                Event::Step { step, .. } => steps.push(step),
                Event::Snapshot(s) => mounted = Some(s.volume(&sda1).unwrap().is_mounted()),
                _ => {}
            }
        };
        assert_eq!(error, OpError::Failed("e2fsck: device busy".into()));
        assert_eq!(steps, [Op::Unmount { volume: sda1.clone() }, Op::Check { volume: sda1.clone() }, Op::Mount { volume: sda1.clone() }]);
        assert_eq!(mounted, Some(true), "mounted again after the failed check");
    }

    /// The fake whose `SetLabel` fails, as `xfs_admin` does on a bad label.
    struct FailingLabel(Fake);

    struct FailingLabelRunner(Box<dyn OpRunner>);

    impl OpRunner for FailingLabelRunner {
        fn run(&mut self, op: &Op, snap: &Snapshot) -> Result<Outcome, OpError> {
            match op {
                Op::SetLabel { .. } => Err(OpError::Failed("xfs_admin: label failed".into())),
                _ => self.0.run(op, snap),
            }
        }
    }

    impl DiskSource for FailingLabel {
        fn read(&mut self) -> Result<Snapshot, OpError> {
            self.0.read()
        }
        fn watch(&mut self, wake: Wake) {
            self.0.watch(wake)
        }
        fn runner(&self) -> Box<dyn OpRunner> {
            Box::new(FailingLabelRunner(self.0.runner()))
        }
    }

    /// XFS takes no label mounted: it is unmounted for one, and a label that
    /// fails leaves it mounted again (docs/DISKS.md, «и после монтирует обратно»).
    #[test]
    fn a_failed_label_mounts_the_volume_back() {
        let mut snap = crate::fake::server();
        if let crate::model::Content::Filesystem { kind, .. } = &mut snap.drives[1].volumes[0].content {
            *kind = "xfs".into();
        }
        let sda1 = snap.drives[1].volumes[0].id.clone();
        let (disks, rx) = Disks::start(Box::new(FailingLabel(Fake::with(snap, Duration::ZERO))), || {});
        next_snapshot(&rx);
        let label = Op::SetLabel { volume: sda1.clone(), label: "Archive".into() };
        let id = disks.run(label.clone());
        let (mut steps, mut mounted) = (Vec::new(), None);
        let error = loop {
            match rx.recv_timeout(WAIT).expect("an event") {
                Event::Failed { id: got, error } if got == id => break error,
                Event::Done { id: got, outcome } if got == id => panic!("the label failed, yet {outcome:?}"),
                Event::Step { step, .. } => steps.push(step),
                Event::Snapshot(s) => mounted = Some(s.volume(&sda1).unwrap().is_mounted()),
                _ => {}
            }
        };
        assert_eq!(error, OpError::Failed("xfs_admin: label failed".into()));
        assert_eq!(steps, [Op::Unmount { volume: sda1.clone() }, label, Op::Mount { volume: sda1.clone() }]);
        assert_eq!(mounted, Some(true), "mounted again after the failed label");
    }

    #[test]
    fn runs_an_operation_and_reports_it() {
        // `notify` comes after its event is queued: the test can see the
        // last event before its notify ran, so it waits for each notify.
        let (rang, notified) = mpsc::channel();
        let (disks, rx) = Disks::start(Box::new(Fake::new()), move || {
            let _ = rang.send(());
        });
        let first = next_snapshot(&rx);
        assert_eq!(first.drives.len(), 4);
        let sda1 = ObjectId::new("/org/freedesktop/UDisks2/block_devices/sda1");
        let id = disks.run(Op::SetLabel { volume: sda1.clone(), label: "Archive".into() });
        let mut done = false;
        let mut relabelled = false;
        while !(done && relabelled) {
            match rx.recv_timeout(WAIT).expect("an event") {
                Event::Done { id: got, outcome } => {
                    assert_eq!((got, outcome), (id, Outcome::Done));
                    assert!(relabelled, "the answer comes after the snapshot that shows it");
                    done = true;
                }
                Event::Snapshot(s) => relabelled = s.volume(&sda1).unwrap().label == "Archive",
                Event::Step { id: got, step } => assert_eq!((got, step), (id, Op::SetLabel { volume: sda1.clone(), label: "Archive".into() })),
                other => panic!("{other:?}"),
            }
        }
        for i in 0..3 {
            notified.recv_timeout(WAIT).unwrap_or_else(|_| panic!("notify {i} after its event"));
        }
    }

    #[test]
    fn refused_plans_fail_at_once() {
        let (disks, rx) = Disks::start(Box::new(Fake::new()), || {});
        next_snapshot(&rx);
        let id = disks.run(Op::Unmount { volume: ObjectId::new("gone") });
        match rx.recv_timeout(WAIT).unwrap() {
            Event::Failed { id: got, error: OpError::NotFound(_) } => assert_eq!(got, id),
            other => panic!("{other:?}"),
        }
    }

    /// Counts reads; hands its wake to the test.
    struct Counting {
        reads: Arc<AtomicUsize>,
        wake: Arc<Mutex<Option<Wake>>>,
    }

    impl DiskSource for Counting {
        fn read(&mut self) -> Result<Snapshot, OpError> {
            let n = self.reads.fetch_add(1, Ordering::Relaxed);
            // A different snapshot each time, so each read is reported.
            Ok(Snapshot { encryption: vec![n.to_string()], ..Snapshot::default() })
        }
        fn watch(&mut self, wake: Wake) {
            *self.wake.lock().unwrap() = Some(wake);
        }
        fn runner(&self) -> Box<dyn OpRunner> {
            unreachable!()
        }
    }

    #[test]
    fn bursts_of_signals_make_one_read() {
        let reads = Arc::new(AtomicUsize::new(0));
        let wake = Arc::new(Mutex::new(None));
        let (disks, rx) = Disks::start(Box::new(Counting { reads: reads.clone(), wake: wake.clone() }), || {});
        next_snapshot(&rx);
        let w: Wake = loop {
            if let Some(w) = wake.lock().unwrap().clone() {
                break w;
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        for _ in 0..100 {
            assert!(w());
        }
        next_snapshot(&rx);
        // Nothing more without a signal.
        assert!(rx.recv_timeout(COALESCE * 3).is_err());
        assert_eq!(reads.load(Ordering::Relaxed), 2);
        disks.refresh();
        next_snapshot(&rx);
        assert_eq!(reads.load(Ordering::Relaxed), 3);
        drop(disks);
        // Once the service is gone, the wake says so.
        let deadline = Instant::now() + WAIT;
        while w() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Its runner does local work: a job that moves until it is stopped.
    struct Copying;

    struct CopyRunner;

    impl OpRunner for CopyRunner {
        fn run(&mut self, _: &Op, _: &Snapshot) -> Result<Outcome, OpError> {
            unreachable!("runs tracked")
        }
        fn run_tracked(&mut self, _: &Op, _: &Snapshot, job: &Tracker) -> Result<Outcome, OpError> {
            let mut p = job.start("image-create", vec![ObjectId::new("sda")], 100);
            let mut n = 0;
            while p.update(n) {
                n += 1;
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(OpError::Cancelled)
        }
    }

    impl DiskSource for Copying {
        fn read(&mut self) -> Result<Snapshot, OpError> {
            Ok(Snapshot { drives: vec![crate::model::Drive { id: ObjectId::new("sda"), ..Default::default() }], ..Snapshot::default() })
        }
        fn watch(&mut self, _: Wake) {}
        fn runner(&self) -> Box<dyn OpRunner> {
            Box::new(CopyRunner)
        }
    }

    #[test]
    fn local_jobs_show_beside_the_sources_and_cancel() {
        let (disks, rx) = Disks::start(Box::new(Copying), || {});
        next_snapshot(&rx);
        let id = disks.run(Op::Image(crate::op::ImageOp::Create { source: ObjectId::new("sda"), file: "/x.img".into() }));
        let job = loop {
            if let Some(j) = next_snapshot(&rx).jobs.first().cloned() {
                break j;
            }
        };
        assert_eq!((job.operation.as_str(), job.cancelable, job.objects.clone()), ("image-create", true, vec![ObjectId::new("sda")]));
        let cancel = disks.run(Op::CancelJob { job: job.id.clone() });
        let (mut cancelled, mut failed, mut cleared) = (false, false, false);
        while !(cancelled && failed && cleared) {
            match rx.recv_timeout(WAIT).expect("an event") {
                Event::Done { id: got, .. } => cancelled |= got == cancel,
                Event::Failed { id: got, error } => failed |= got == id && error == OpError::Cancelled,
                Event::Snapshot(s) => cleared |= s.jobs.is_empty(),
                _ => {}
            }
        }
    }
}
