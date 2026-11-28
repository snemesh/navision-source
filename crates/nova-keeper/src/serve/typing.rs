// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where a session hears «Печать по буквам» change: it reads the choice
//! from `settings.json` when it starts and again whenever the compositor
//! replaces the file (inotify on its folder, a descriptor in the pump's
//! `poll`), so open terminals start or stop typing at once. Nothing is
//! polled; a folder that cannot be watched leaves the choice as it was read.

use crate::sys;
use nova_keep::typing::{self, Typing};
use std::{
    ffi::CString,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::ffi::OsStrExt,
    },
    path::PathBuf,
};

pub struct Choice {
    path: PathBuf,
    /// The inotify watch on the settings' folder, when there is one.
    watch: Option<OwnedFd>,
}

impl Choice {
    /// Watch the compositor's `settings.json`; the typing chosen there now.
    pub fn new() -> (Self, Option<Typing>) {
        Self::at(nova_paths::xdg::settings())
    }

    fn at(path: PathBuf) -> (Self, Option<Typing>) {
        let watch = path.parent().and_then(|dir| match watch(dir) {
            Ok(fd) => Some(fd),
            Err(e) => {
                eprintln!("nova-keeper: cannot watch {} for the terminal's typing: {e}", dir.display());
                None
            }
        });
        let choice = Self { path, watch };
        let typing = choice.read();
        (choice, typing)
    }

    /// For `poll`; -1 when nothing is watched.
    pub fn fd(&self) -> RawFd {
        self.watch.as_ref().map_or(-1, |w| w.as_raw_fd())
    }

    /// The folder changed: the typing now chosen, when `settings.json` was
    /// among what changed.
    pub fn changed(&self) -> Option<Option<Typing>> {
        let fd = self.watch.as_ref()?.as_raw_fd();
        let name = self.path.file_name()?.as_bytes();
        let mut ours = false;
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = sys::read(fd, &mut buf) {
            ours |= names(&buf[..n]).any(|n| n == name);
        }
        ours.then(|| self.read())
    }

    fn read(&self) -> Option<Typing> {
        typing::from_settings(&std::fs::read(&self.path).ok()?)
    }
}

/// An inotify descriptor told when a file in `dir` is written or put in place.
fn watch(dir: &std::path::Path) -> std::io::Result<OwnedFd> {
    let fd = sys::cvt(unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) })?;
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let dir = CString::new(dir.as_os_str().as_bytes()).map_err(std::io::Error::other)?;
    sys::cvt(unsafe { libc::inotify_add_watch(fd.as_raw_fd(), dir.as_ptr(), libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO) })?;
    Ok(fd)
}

/// The file names of the inotify events in `buf`.
fn names(buf: &[u8]) -> impl Iterator<Item = &[u8]> {
    const HEAD: usize = std::mem::size_of::<libc::inotify_event>();
    let mut at = 0;
    std::iter::from_fn(move || {
        let head = buf.get(at..at + HEAD)?;
        let len = u32::from_ne_bytes(head[HEAD - 4..].try_into().ok()?) as usize;
        let name = buf.get(at + HEAD..at + HEAD + len)?;
        at += HEAD + len;
        Some(name.split(|&b| b == 0).next().unwrap_or_default())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_keep::typing::SPEEDS;
    use std::time::{Duration, Instant};

    #[test]
    fn a_new_choice_is_heard_at_once() {
        let dir = std::env::temp_dir().join(format!("nova-keeper-typing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, br#"{"terminal":{"typing":true,"typing_speed":2}}"#).unwrap();
        let (choice, typing) = Choice::at(path.clone());
        assert_eq!(typing, Some(SPEEDS[2]));
        assert!(choice.fd() >= 0);

        let heard = |choice: &Choice| {
            let until = Instant::now() + Duration::from_secs(5);
            loop {
                let mut fds = [sys::pollfd(choice.fd(), libc::POLLIN)];
                sys::poll(&mut fds, 5000).unwrap();
                if let Some(t) = choice.changed() {
                    return t;
                }
                assert!(Instant::now() < until, "never heard");
            }
        };
        // Another file of the folder is not a change of the choice.
        std::fs::write(dir.join("terminal.ini"), b"[main]\n").unwrap();
        // The compositor writes a new file beside and puts it in place.
        std::fs::write(dir.join(".settings.json.new"), br#"{"terminal":{"typing":false}}"#).unwrap();
        std::fs::rename(dir.join(".settings.json.new"), &path).unwrap();
        assert_eq!(heard(&choice), None, "off");
        std::fs::write(&path, br#"{"terminal":{"typing":true}}"#).unwrap();
        assert_eq!(heard(&choice), Some(SPEEDS[1]), "written in place");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_folder_no_watch_and_no_typing() {
        let (choice, typing) = Choice::at("/nonexistent/nova/settings.json".into());
        assert_eq!((choice.fd(), typing), (-1, None));
        assert_eq!(choice.changed(), None);
    }
}
