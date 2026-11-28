// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The lock outlives a crash of NovaOS.
//!
//! While the session is locked a file next to the control socket says so
//! and holds the locker's command line (`comp.locked` for the desktop's
//! socket). A NovaOS that starts and finds it (nova-hold restarted it
//! after a crash) comes up locked before anything is drawn, under its own
//! «заблокировано» screen, and starts that locker again, so the user
//! unlocks as before; windows that come back meanwhile (terminals of
//! `nova-term --restore`) stay hidden. The unlock removes the file.
//! `scripts/nova-session` reads it too: a NovaOS that cannot come back
//! while locked logs the console out rather than leave it on a shell.

use std::{
    ffi::{OsStr, OsString},
    io,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::PathBuf,
};

#[derive(Default)]
pub struct Mark {
    path: Option<PathBuf>,
}

impl Mark {
    /// The mark of the compositor on Wayland socket `socket`, next to its
    /// control socket.
    pub fn for_socket(socket: &OsStr) -> Self {
        Self { path: Some(nova_ipc::socket_path_for(Some(socket)).with_extension("locked")) }
    }

    /// The session is locked by a locker started as `argv` (empty: unknown).
    pub fn set(&self, argv: &[OsString]) {
        let Some(path) = &self.path else { return };
        let body: Vec<u8> = argv.iter().flat_map(|a| a.as_bytes().iter().copied().chain([0])).collect();
        // Written whole or not at all: a crash halfway leaves no torn file.
        if let Err(err) = nova_paths::file::write_private(path, &body) {
            tracing::warn!(%err, path = %path.display(), "cannot mark the session locked: a crash would come back unlocked");
        }
    }

    /// The session is unlocked.
    pub fn clear(&self) {
        let Some(path) = &self.path else { return };
        match std::fs::remove_file(path) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => {
                tracing::warn!(%err, path = %path.display(), "cannot remove the lock mark: the next start comes up locked");
            }
            _ => {}
        }
    }

    /// The locker's command line if the last NovaOS on this socket left
    /// the session locked (empty when it did not know the locker).
    pub fn read(&self) -> Option<Vec<OsString>> {
        std::fs::read(self.path.as_ref()?).ok().map(|body| args(&body))
    }
}

/// The command line of process `pid` (a locker).
pub fn cmdline(pid: i32) -> Vec<OsString> {
    std::fs::read(format!("/proc/{pid}/cmdline")).map(|body| args(&body)).unwrap_or_default()
}

/// NUL-separated arguments, as in `/proc/<pid>/cmdline`.
fn args(body: &[u8]) -> Vec<OsString> {
    body.split(|b| *b == 0).filter(|a| !a.is_empty()).map(|a| OsString::from_vec(a.to_vec())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_mark(name: &str) -> Mark {
        let dir = std::env::temp_dir().join(format!("nova-mark-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Mark { path: Some(dir.join("comp.locked")) }
    }

    #[test]
    fn a_lock_is_remembered_until_the_unlock() {
        let mark = temp_mark("cycle");
        assert_eq!(mark.read(), None, "not locked");
        let argv: Vec<OsString> = ["swaylock", "-c", "000000", "--image", "/a b.png"].map(OsString::from).to_vec();
        mark.set(&argv);
        assert_eq!(mark.read(), Some(argv), "arguments with spaces come back whole");
        mark.clear();
        assert_eq!(mark.read(), None);
        mark.clear();
    }

    #[test]
    fn an_unknown_locker_still_marks_the_lock() {
        let mark = temp_mark("unknown");
        mark.set(&[]);
        assert_eq!(mark.read(), Some(Vec::new()));
        mark.clear();
    }

    #[test]
    fn our_own_command_line_is_read() {
        assert_eq!(cmdline(std::process::id() as i32), std::env::args_os().collect::<Vec<_>>());
        assert_eq!(cmdline(-1), Vec::<OsString>::new(), "no such process");
    }

    #[test]
    fn the_desktop_mark_sits_next_to_its_control_socket() {
        let mark = Mark::for_socket(OsStr::new("wayland-nova"));
        let path = mark.path.unwrap();
        assert_eq!(path.with_extension("sock"), nova_ipc::socket_path_for(Some(OsStr::new("wayland-nova"))));
    }
}
