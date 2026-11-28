// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The watcher's thread: it sleeps in `poll` on inotify, on the eventfd the
//! caller kicks with a new set of targets, and on the mount table, and on
//! nothing else. The only timeout is the moment changes are gathered for,
//! and it is set only after a change came.

use crate::{
    sys::{self, Inotify, Kick, Mounts},
    table::Table,
    Error, Event, Target, Watch,
};
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender, TryRecvError},
        Arc,
    },
    time::{Duration, Instant},
};

/// How long changes are gathered before they are reported: long enough
/// that a build or `git checkout` writing thousands of files is a few
/// reports, short enough that a save shows up at once to a person.
const SETTLE: Duration = Duration::from_millis(300);

/// Watches on its own thread and hands what happened to a sink.
pub struct Watcher {
    tx: Sender<Vec<Target>>,
    kick: Arc<Kick>,
    counts: Arc<Counts>,
}

#[derive(Default)]
struct Counts {
    wakeups: AtomicU64,
    applied: AtomicU64,
    /// Wakeups by the mount table: any mount or unmount on the machine
    /// (a disk, a snap, a container) wakes the thread, whatever it watches.
    mount_wakeups: AtomicU64,
}

impl Watcher {
    /// Start the thread. `sink` is called on it with each report; it should
    /// only pass the events on (a channel and a wake of the caller's loop).
    pub fn new(sink: impl FnMut(Vec<Event>) + Send + 'static) -> Result<Self, Error> {
        let ino = Inotify::new().map_err(|e| Error::from_io(&e, true))?;
        let kick = Arc::new(Kick::new().map_err(|e| Error::from_io(&e, false))?);
        // Without it a disk mounted again is only seen at the next change
        // nearby; everything else works.
        let mounts = Mounts::open().map_err(|e| tracing::warn!(%e, "watch: no mount table, mounts are not followed")).ok();
        let (tx, rx) = mpsc::channel();
        let counts = Arc::new(Counts::default());
        let (k, c) = (kick.clone(), counts.clone());
        std::thread::Builder::new()
            .name("nova-watch".into())
            .spawn(move || run(&ino, &k, mounts.as_ref(), &rx, sink, &c))
            .map_err(|e| Error::Other(format!("поток наблюдения не запустился: {e}")))?;
        Ok(Self { tx, kick, counts })
    }

    /// How many times the thread has woken up so far.
    pub fn wakeups(&self) -> u64 {
        self.counts.wakeups.load(Ordering::Relaxed)
    }

    /// How many of [`Watcher::wakeups`] the mount table caused, each with
    /// at most one more for the changes it gathered ([`SETTLE`]).
    pub fn mount_wakeups(&self) -> u64 {
        self.counts.mount_wakeups.load(Ordering::Relaxed)
    }

    /// How many sets of targets the thread has taken in: after the n-th
    /// `watch`, once this is n, changes to those targets are heard.
    pub fn applied(&self) -> u64 {
        self.counts.applied.load(Ordering::Relaxed)
    }
}

impl Watch for Watcher {
    fn watch(&self, targets: Vec<Target>) {
        if self.tx.send(targets).is_ok() {
            self.kick.kick();
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // The thread wakes up, finds the channel closed and ends. It is not
        // waited for: a look at a hung network folder must not hold the
        // caller.
        drop(std::mem::replace(&mut self.tx, mpsc::channel().0));
        self.kick.kick();
    }
}

fn run(ino: &Inotify, kick: &Kick, mounts: Option<&Mounts>, rx: &Receiver<Vec<Target>>, mut sink: impl FnMut(Vec<Event>), counts: &Counts) {
    let mut table = Table::default();
    let mut settle: Option<Instant> = None;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let timeout = settle.map_or(-1, |t| {
            let left = t.saturating_duration_since(Instant::now());
            // Rounded up, so the wait never ends just before the moment.
            i32::try_from(left.as_micros().div_ceil(1000)).unwrap_or(i32::MAX)
        });
        let pollfd = |fd, events| libc::pollfd { fd, events, revents: 0 };
        let mut fds = vec![pollfd(ino.fd(), libc::POLLIN), pollfd(kick.fd(), libc::POLLIN)];
        if let Some(m) = mounts.filter(|_| table.has_targets()) {
            fds.push(pollfd(m.fd(), libc::POLLPRI));
        }
        sys::poll(&mut fds, timeout);
        counts.wakeups.fetch_add(1, Ordering::Relaxed);
        if fds[1].revents != 0 {
            kick.drain();
            let mut latest = None;
            loop {
                match rx.try_recv() {
                    Ok(t) => latest = Some(t),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
            if let Some(targets) = latest {
                let failed = table.set(ino, targets);
                counts.applied.fetch_add(1, Ordering::Relaxed);
                if !failed.is_empty() {
                    sink(failed);
                }
            }
        }
        let mut changed = false;
        if fds[0].revents != 0 {
            for raw in ino.read(&mut buf) {
                changed |= table.note(&raw);
            }
        }
        if fds.get(2).is_some_and(|f| f.revents & (libc::POLLPRI | libc::POLLERR) != 0) {
            counts.mount_wakeups.fetch_add(1, Ordering::Relaxed);
            table.mounts_changed();
            changed = true;
        }
        if changed {
            settle.get_or_insert_with(|| Instant::now() + SETTLE);
        }
        if settle.is_some_and(|t| Instant::now() >= t) {
            settle = None;
            let events = table.flush(ino);
            if !events.is_empty() {
                sink(events);
            }
        }
    }
}
