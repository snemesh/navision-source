// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the disks come from: the traits every backend implements (udisks2,
//! the in-memory fake), and how to pick one.

use crate::model::Snapshot;
use crate::op::{Op, OpError, Outcome};
use std::sync::Arc;

/// Tells the service that the disks may have changed. Returns false once
/// the service is gone, so a watcher thread may stop.
pub type Wake = Arc<dyn Fn() -> bool + Send + Sync>;

/// The disks behind an adapter. The service owns it on a worker thread of
/// its own, so a source may block (D-Bus calls, statvfs on a slow mount).
pub trait DiskSource: Send + 'static {
    /// Reads every drive, volume and job now, usage of mounted filesystems
    /// included; may block.
    fn read(&mut self) -> Result<Snapshot, OpError>;

    /// Starts whatever tells it the disks changed (signal subscriptions),
    /// each calling `wake`. Called once; a source that cannot tell starts
    /// nothing and is read again only after operations and on request.
    fn watch(&mut self, wake: Wake);

    /// Something to run operations with, moved to a thread of its own for
    /// each operation, so a long one (a format with erase, a check) holds up
    /// neither reads nor other operations.
    fn runner(&self) -> Box<dyn OpRunner>;

    /// What opens drives for a speed test ([`crate::bench`]); a source that
    /// cannot measure keeps this default.
    fn bench(&self) -> Arc<dyn crate::bench::DevOpener> {
        Arc::new(crate::bench::Unsupported)
    }

    /// What lets a speed test free its drive beside the service: a fresh
    /// read and runners ([`crate::bench::DiskOps`]); `None` (the default):
    /// write tests never unmount anything here.
    fn ops(&self) -> Option<Arc<dyn crate::bench::DiskOps>> {
        None
    }
}

/// Runs single operations: one step from [`crate::op::steps`] at a time.
pub trait OpRunner: Send + 'static {
    /// Runs `op`; blocks until it is done. `snap` is the snapshot the steps
    /// were made from (which interface a drive has, the table of a partition).
    fn run(&mut self, op: &Op, snap: &Snapshot) -> Result<Outcome, OpError>;

    /// Runs `op`, reporting long work done here rather than in the disk
    /// service (copying a disk image) through `job`. Most operations need
    /// no such thing.
    fn run_tracked(&mut self, op: &Op, snap: &Snapshot, job: &crate::jobs::Tracker) -> Result<Outcome, OpError> {
        let _ = job;
        self.run(op, snap)
    }
}

/// The environment variable that swaps udisks2 for the fake server.
pub const FAKE_ENV: &str = "NOVA_DISKS_FAKE";

/// The source to use: the fake server when `NOVA_DISKS_FAKE` is set (to
/// anything but `0` or empty; `instant` skips the simulated job progress),
/// udisks2 on the system bus otherwise.
pub fn open() -> Box<dyn DiskSource> {
    match std::env::var(FAKE_ENV).ok().as_deref() {
        None | Some("") | Some("0") => Box::new(crate::udisks::Udisks::new()),
        Some("instant") => Box::new(crate::fake::Fake::new()),
        Some(_) => Box::new(crate::fake::Fake::slow(std::time::Duration::from_millis(60))),
    }
}
