// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Watching folders and files for changes made by other programs, by kernel
//! events only: nothing wakes while nothing changes.
//!
//! A caller says what it shows ([`Watch::watch`], the whole set each time)
//! and gets [`Event`]s, gathered for a moment so a build writing thousands
//! of files is a few reports, not thousands. What is watched may go away
//! and come back — `rm -rf build && mkdir build`, `git checkout`, a save
//! through a temporary file and `rename`, a disk unmounted and mounted
//! again: the nearest folder that exists is watched for the missing part
//! to appear, and the mount table for disks, so no timer looks again.
//!
//! Why our own code on inotify and not the `notify` crate: see
//! `docs/shell/apps.md`, «Слежение за файлами».

pub mod folder;
mod sys;
mod table;
mod thread;

#[cfg(test)]
mod scenarios;

use std::{fmt, path::PathBuf};

pub use thread::Watcher;

/// Something to watch.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Target {
    /// Absolute; a relative path is taken from the current folder.
    pub path: PathBuf,
    pub kind: Kind,
}

impl Target {
    /// A folder: its entries appearing, going and changing.
    pub fn dir(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), kind: Kind::Dir }
    }

    /// A file: its content written (a writer closed it), its attributes, it
    /// being replaced, removed or renamed.
    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), kind: Kind::File }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Dir,
    File,
}

/// What happened to a watched path while changes were gathered. The path
/// is the target's, as given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// It was there and still is, and something changed: an entry of the
    /// folder, the file's content or attributes, or what is at the path was
    /// replaced (a new folder of that name, a file saved by rename). Also
    /// sent for every present target when the kernel lost events.
    Changed(PathBuf),
    /// It was not there and now is.
    Appeared(PathBuf),
    /// It was there and now is not, and where it went is not known (removed,
    /// moved to a folder nobody watches, its disk unmounted).
    Gone(PathBuf),
    /// The file was renamed to `to` and nothing took its place. A file that
    /// is back at its path when the report is made (an editor that moves
    /// the old file to a backup and writes a new one) is `Changed` instead.
    /// Seen when `to` is in a folder this watcher watches — the file's own
    /// folder always is.
    Renamed { from: PathBuf, to: PathBuf },
    /// The path cannot be watched; nothing is reported for it until the
    /// set of targets changes or something else makes it be looked at again.
    Failed { path: PathBuf, error: Error },
}

impl Event {
    /// The target this is about.
    pub fn path(&self) -> &std::path::Path {
        match self {
            Event::Changed(p) | Event::Appeared(p) | Event::Gone(p) => p,
            Event::Renamed { from, .. } => from,
            Event::Failed { path, .. } => path,
        }
    }
}

/// Why something cannot be watched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The kernel's limit on watches per user (`fs.inotify.max_user_watches`,
    /// when it could be read) is used up, by this and other programs.
    TooManyWatches { max: Option<u64> },
    /// The limit on inotify instances per user (`fs.inotify.max_user_instances`).
    TooManyWatchers,
    /// No permission to look into a folder on the way.
    Denied,
    /// Anything else the kernel said.
    Other(String),
}

impl Error {
    fn from_io(e: &std::io::Error, instances: bool) -> Self {
        match e.raw_os_error() {
            Some(libc::ENOSPC) => Error::TooManyWatches { max: sys::max_user_watches() },
            Some(libc::EMFILE) if instances => Error::TooManyWatchers,
            Some(libc::EACCES) => Error::Denied,
            _ => Error::Other(e.to_string()),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::TooManyWatches { max } => {
                let max = max.map(|m| format!(" ({m})")).unwrap_or_default();
                write!(f, "исчерпан предел наблюдений за папками fs.inotify.max_user_watches{max}; поднять: sudo sysctl fs.inotify.max_user_watches=524288")
            }
            Error::TooManyWatchers => write!(f, "исчерпан предел наблюдателей fs.inotify.max_user_instances; поднять: sudo sysctl fs.inotify.max_user_instances=1024"),
            Error::Denied => write!(f, "нет прав заглянуть в папку"),
            Error::Other(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

/// What callers depend on: say what to watch. The events go where the
/// implementation was told when it was made ([`Watcher::new`]'s sink).
pub trait Watch: Send {
    /// Watch exactly these from now on; the previous set is forgotten. No
    /// event is sent for how things are now, only for what changes later.
    fn watch(&self, targets: Vec<Target>);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_says_how_to_raise_it() {
        let e = Error::from_io(&std::io::Error::from_raw_os_error(libc::ENOSPC), false);
        assert!(matches!(e, Error::TooManyWatches { .. }));
        assert!(e.to_string().contains("max_user_watches"));
        assert_eq!(Error::from_io(&std::io::Error::from_raw_os_error(libc::EMFILE), true), Error::TooManyWatchers);
        assert_eq!(Error::from_io(&std::io::Error::from_raw_os_error(libc::EACCES), false), Error::Denied);
    }
}
