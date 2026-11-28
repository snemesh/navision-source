// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Knowing when someone else — an agent, `git checkout`, another editor —
//! changes an open file on the disk. The window depends on the narrow
//! [`FileWatch`] only; today's adapter is `inotify` (one thread on
//! inotify, events only, no polling), and NovaOS's shared watcher of
//! files and folders takes its place once it lands, as another
//! implementation of the same trait.
//!
//! A watch only says *that* a file may have changed. Whether it did is
//! decided by the file's version (`disk::Stamp`) on the disk worker, and
//! a save checks that version itself before writing, watch or no watch:
//! a lost or late event costs a question at the save, never data.

mod inotify;

pub use inotify::Inotify;
use std::path::PathBuf;

/// Watching a set of files for changes made by others.
pub trait FileWatch {
    /// Watch exactly `files` (paths as the tabs name them) from now on.
    /// An empty set watches nothing, and nothing runs for it.
    fn set(&mut self, files: Vec<PathBuf>);
    /// The files reported changed since the last call, each once. The
    /// implementation wakes the window (its `Waker`) when there are some.
    fn changed(&mut self) -> Vec<PathBuf>;
}
