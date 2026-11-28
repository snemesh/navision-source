// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The delivery ledger's store: one snapshot file in a private directory of the owner's state, through the shared
//! `nova-private-dir` — reached from `/` without symlinks over ancestors only root or we can change, ours and not
//! wider than 0700, pinned by its descriptor and `flock`ed for the owner's life, each write bracketed by a `pending`
//! marker the next open refuses to guess past. Our own uid is trusted: it can copy or restore the files anyway.
use super::delivery::Store;
use nova_private_dir::PrivateDir;
#[cfg(test)]
pub(crate) use nova_private_dir::Step;
use std::path::PathBuf;

/// Largest snapshot file read back (the ledger refuses larger ones too).
const MAX_FILE: u64 = 1024 * 1024;
const SNAPSHOT: &str = "snapshot";

/// The ledger's private directory (`nova-private-dir`: the walk, the lock, the marked whole-file writes).
pub(crate) struct Dir(PrivateDir);

impl Dir {
    /// `init` creates the directory 0700 (it must not exist); otherwise it must exist, be ours, not wider than 0700,
    /// and hold no unfinished write.
    pub fn open(path: PathBuf, init: bool) -> std::io::Result<Self> { PrivateDir::open(&path, init).map(Self) }

    /// Makes every later write fail at `step`.
    #[cfg(test)]
    pub(super) fn fail_at(&mut self, step: Option<Step>) { self.0.fail_at(step); }
}

impl Store for Dir {
    fn load(&mut self) -> std::io::Result<Option<Vec<u8>>> { self.0.read(SNAPSHOT, MAX_FILE) }
    fn save(&mut self, bytes: &[u8]) -> std::io::Result<()> { self.0.replace(SNAPSHOT, bytes) }
}

#[cfg(test)]
#[path = "delivery_store_tests.rs"]
mod tests;
