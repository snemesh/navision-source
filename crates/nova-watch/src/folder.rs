// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One blocking wait on one folder, for a caller that looks at what it
//! waits for itself: a file of a name appearing in it (a service's socket,
//! [`Folder::appeared`]), or any change in it until a condition holds (a
//! browser writing its port file, letting go of its profile,
//! [`Folder::until`]). inotify wakes the wait; nothing polls. Without it
//! (no watches left, no such folder) [`Folder::until`] checks every
//! [`FALLBACK`], still bounded, and [`Folder::appeared`] says it cannot.
//!
//! [`crate::Watcher`] follows many things on a thread of its own and
//! through deletions and mounts; this is the small wait on the caller's
//! thread.

use crate::sys::{self, Inotify};
use std::{
    ffi::OsStr,
    io,
    path::Path,
    time::{Duration, Instant},
};

/// How often [`Folder::until`] checks its condition when inotify is not
/// to be had: only while a caller waits, and never past its limit.
pub const FALLBACK: Duration = Duration::from_millis(100);

/// What of a folder wakes the wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Changes {
    /// A file made or moved into it.
    Appear,
    /// That, a file written and closed, one removed, the folder itself
    /// removed or moved.
    Any,
}

impl Changes {
    fn mask(self) -> u32 {
        match self {
            Changes::Appear => libc::IN_CREATE | libc::IN_MOVED_TO,
            Changes::Any => libc::IN_CREATE | libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_DELETE | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF,
        }
    }
}

/// Changes in one folder.
pub struct Folder {
    inotify: Option<Inotify>,
}

impl Folder {
    /// Watch `dir` for `changes` from now on, so nothing after this call is
    /// missed; an error when inotify cannot watch it.
    pub fn open(dir: &Path, changes: Changes) -> io::Result<Folder> {
        let inotify = Inotify::new()?;
        inotify.add(dir, changes.mask())?;
        Ok(Folder { inotify: Some(inotify) })
    }

    /// Watch `dir` for any change from now on; without inotify,
    /// [`Folder::until`] checks every [`FALLBACK`].
    pub fn watch(dir: &Path) -> Folder {
        Folder::open(dir, Changes::Any).unwrap_or(Folder { inotify: None })
    }

    /// No folder to watch: [`Folder::until`] checks every [`FALLBACK`]
    /// (a process's end where the kernel has no pidfds).
    pub fn checks() -> Folder {
        Folder { inotify: None }
    }

    /// Whether inotify wakes the wait, not checks.
    pub fn has_events(&self) -> bool {
        self.inotify.is_some()
    }

    /// Check `ready` now and after every change in the folder until it
    /// gives something or `limit` passes.
    pub fn until<T>(&self, limit: Duration, mut ready: impl FnMut() -> Option<T>) -> Option<T> {
        let deadline = Instant::now().checked_add(limit);
        loop {
            if let Some(v) = ready() {
                return Some(v);
            }
            let left = deadline.map_or(Duration::MAX, |d| d.saturating_duration_since(Instant::now()));
            if left.is_zero() {
                return None;
            }
            match &self.inotify {
                Some(inotify) => drop(next(inotify, Some(left))),
                None => std::thread::sleep(left.min(FALLBACK)),
            }
        }
    }

    /// Block until a file named `name` appears, at most `limit` (`None`:
    /// for as long as it takes): whether it did. An error without inotify.
    pub fn appeared(&self, name: &OsStr, limit: Option<Duration>) -> io::Result<bool> {
        let Some(inotify) = &self.inotify else { return Err(io::Error::new(io::ErrorKind::Unsupported, "no inotify on this folder")) };
        let deadline = limit.and_then(|l| Instant::now().checked_add(l));
        loop {
            let left = deadline.map(|d| d.saturating_duration_since(Instant::now()));
            if left.is_some_and(|l| l.is_zero()) {
                return Ok(false);
            }
            if next(inotify, left).iter().any(|e| e.name.as_deref() == Some(name)) {
                return Ok(true);
            }
        }
    }
}

/// Sleep until the folder changes or `left` passes (`None`: no limit),
/// then take the events waiting. Interrupted, it returns with none.
fn next(inotify: &Inotify, left: Option<Duration>) -> Vec<sys::Raw> {
    let ms = left.map_or(-1, |l| l.as_millis().clamp(1, i32::MAX as u128) as i32);
    let mut fds = [libc::pollfd { fd: inotify.fd(), events: libc::POLLIN, revents: 0 }];
    sys::poll(&mut fds, ms);
    let mut buf = [0u8; 4096];
    inotify.read(&mut buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("nova-watch-folder-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn later(path: std::path::PathBuf, text: &'static str) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            std::fs::write(path, text).unwrap();
        })
    }

    #[test]
    fn a_file_written_later_wakes_the_wait() {
        let d = dir("later");
        let f = Folder::watch(&d);
        assert!(f.has_events());
        let file = d.join("DevToolsActivePort");
        let writer = later(file.clone(), "9222\n/devtools/browser/x\n");
        let start = Instant::now();
        let got = f.until(Duration::from_secs(5), || std::fs::read_to_string(&file).ok().filter(|t| t.lines().count() == 2));
        writer.join().unwrap();
        assert!(got.is_some());
        assert!(start.elapsed() < Duration::from_secs(2), "woken by the change, not the deadline");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_wait_ends_at_the_deadline() {
        let d = dir("deadline");
        let start = Instant::now();
        let got: Option<()> = Folder::watch(&d).until(Duration::from_millis(80), || None);
        assert!(got.is_none());
        assert!(start.elapsed() >= Duration::from_millis(80));
        // Without inotify (a folder that is not there), the same, by checks.
        let start = Instant::now();
        let f = Folder::watch(&d.join("missing"));
        assert!(!f.has_events());
        assert!(f.until(Duration::from_millis(50), || None::<()>).is_none());
        assert!(start.elapsed() >= Duration::from_millis(50));
        assert!(f.appeared(OsStr::new("x"), Some(Duration::ZERO)).is_err(), "a name cannot be waited for by checks");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn only_the_named_file_ends_the_wait_for_it() {
        let d = dir("named");
        let f = Folder::open(&d, Changes::Appear).unwrap();
        let other = later(d.join("other.sock"), "");
        assert!(!f.appeared(OsStr::new("agent.sock"), Some(Duration::from_millis(200))).unwrap(), "another file is not it");
        other.join().unwrap();
        let mine = later(d.join("agent.sock"), "");
        let start = Instant::now();
        assert!(f.appeared(OsStr::new("agent.sock"), None).unwrap());
        assert!(start.elapsed() < Duration::from_secs(2));
        mine.join().unwrap();
        std::fs::remove_dir_all(&d).unwrap();
    }
}
