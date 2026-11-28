// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The kernel's side, as safe calls: an inotify descriptor, the eventfd that
//! wakes the watcher's thread, the mount table that tells when a disk comes
//! or goes, and `poll` over them. Nothing here decides anything.

use std::{
    ffi::{CString, OsString},
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::ffi::{OsStrExt, OsStringExt},
    },
    path::Path,
};

/// One event as inotify reported it.
#[derive(Debug, Clone)]
pub(crate) struct Raw {
    pub wd: i32,
    pub mask: u32,
    pub cookie: u32,
    /// The entry inside the watched folder; None for the folder itself.
    pub name: Option<OsString>,
}

pub(crate) struct Inotify(OwnedFd);

impl Inotify {
    pub fn new() -> io::Result<Self> {
        // Safety: a plain syscall; the result is checked and owned below.
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // Safety: the descriptor was just created and is owned here only.
        Ok(Self(unsafe { OwnedFd::from_raw_fd(fd) }))
    }

    /// Watch the folder at `dir` with `mask` (replacing the mask it had);
    /// the same folder through another path gives the same watch.
    pub fn add(&self, dir: &Path, mask: u32) -> io::Result<i32> {
        let c = CString::new(dir.as_os_str().as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        // Safety: a valid C string and our own inotify descriptor.
        let wd = unsafe { libc::inotify_add_watch(self.0.as_raw_fd(), c.as_ptr(), mask) };
        if wd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(wd)
    }

    pub fn remove(&self, wd: i32) {
        // Safety: removes a watch of our own inotify descriptor. A watch the
        // kernel already dropped (its folder is gone) fails harmlessly.
        unsafe { libc::inotify_rm_watch(self.0.as_raw_fd(), wd) };
    }

    /// Every event waiting now, in order.
    pub fn read(&self, buf: &mut [u8]) -> Vec<Raw> {
        let mut out = Vec::new();
        loop {
            // Safety: reads into a valid buffer of `buf.len()` bytes.
            let n = unsafe { libc::read(self.0.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            let Ok(n) = usize::try_from(n) else { return out };
            if n == 0 {
                return out;
            }
            parse(&buf[..n], &mut out);
        }
    }

    pub fn fd(&self) -> i32 {
        self.0.as_raw_fd()
    }
}

/// The events in one buffer that `read` filled.
fn parse(buf: &[u8], out: &mut Vec<Raw>) {
    let head = std::mem::size_of::<libc::inotify_event>();
    let mut at = 0;
    while at + head <= buf.len() {
        // Safety: a whole event header lies at `at`; read unaligned.
        let ev: libc::inotify_event = unsafe { std::ptr::read_unaligned(buf.as_ptr().add(at).cast()) };
        let len = ev.len as usize;
        let name = buf.get(at + head..at + head + len).map(|n| {
            let end = n.iter().position(|&b| b == 0).unwrap_or(n.len());
            OsString::from_vec(n[..end].to_vec())
        });
        out.push(Raw { wd: ev.wd, mask: ev.mask, cookie: ev.cookie, name: name.filter(|n| !n.is_empty()) });
        at += head + len;
    }
}

/// Wakes the watcher's thread from another one.
pub(crate) struct Kick(OwnedFd);

impl Kick {
    pub fn new() -> io::Result<Self> {
        // Safety: a plain syscall; the result is checked and owned below.
        let fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // Safety: the descriptor was just created and is owned here only.
        Ok(Self(unsafe { OwnedFd::from_raw_fd(fd) }))
    }

    pub fn kick(&self) {
        let one = 1u64.to_ne_bytes();
        // Safety: writes 8 bytes from a valid buffer to an eventfd.
        unsafe { libc::write(self.0.as_raw_fd(), one.as_ptr().cast(), one.len()) };
    }

    pub fn drain(&self) {
        let mut n = [0u8; 8];
        // Safety: reads 8 bytes into a valid buffer.
        unsafe { libc::read(self.0.as_raw_fd(), n.as_mut_ptr().cast(), n.len()) };
    }

    pub fn fd(&self) -> i32 {
        self.0.as_raw_fd()
    }
}

/// `/proc/self/mountinfo`: poll reports POLLPRI when something is mounted
/// or unmounted in this namespace. inotify says nothing about mounts.
pub(crate) struct Mounts(std::fs::File);

impl Mounts {
    pub fn open() -> io::Result<Self> {
        std::fs::File::open("/proc/self/mountinfo").map(Self)
    }

    pub fn fd(&self) -> i32 {
        self.0.as_raw_fd()
    }
}

/// Wait until one of `fds` is ready or `timeout_ms` passes (-1: no limit).
/// Interrupted waits return with nothing ready.
pub(crate) fn poll(fds: &mut [libc::pollfd], timeout_ms: i32) {
    // Safety: `fds` is a valid array of `fds.len()` pollfd.
    unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout_ms) };
}

/// The kernel's limit on watches per user, for the error message.
pub(crate) fn max_user_watches() -> Option<u64> {
    std::fs::read_to_string("/proc/sys/fs/inotify/max_user_watches").ok()?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(wd: i32, mask: u32, name: &[u8]) -> Vec<u8> {
        let len = name.len().div_ceil(16) * 16;
        let ev = libc::inotify_event { wd, mask, cookie: 7, len: len as u32 };
        let mut b = Vec::new();
        // Safety: views a plain C struct as its bytes.
        b.extend_from_slice(unsafe { std::slice::from_raw_parts((&ev as *const libc::inotify_event).cast::<u8>(), std::mem::size_of_val(&ev)) });
        let mut n = name.to_vec();
        n.resize(len, 0);
        b.extend(n);
        b
    }

    #[test]
    fn events_with_and_without_names_are_read_in_order() {
        let mut buf = event(1, libc::IN_CREATE, b"a.txt");
        buf.extend(event(2, libc::IN_DELETE_SELF, b""));
        let mut out = Vec::new();
        parse(&buf, &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].name.as_deref(), Some(std::ffi::OsStr::new("a.txt")));
        assert_eq!((out[0].wd, out[0].cookie), (1, 7));
        assert_eq!(out[1].name, None);
        assert_eq!(out[1].mask, libc::IN_DELETE_SELF);
    }

    #[test]
    fn the_same_folder_through_a_link_is_one_watch() {
        let d = std::env::temp_dir().join(format!("nova-watch-sys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("real")).expect("temp folder");
        std::os::unix::fs::symlink(d.join("real"), d.join("link")).expect("link");
        let i = Inotify::new().expect("inotify");
        let a = i.add(&d.join("real"), libc::IN_CREATE).expect("watch");
        let b = i.add(&d.join("link"), libc::IN_CREATE).expect("watch");
        assert_eq!(a, b);
        assert_eq!(i.add(&d.join("none"), libc::IN_CREATE).map_err(|e| e.kind()), Err(io::ErrorKind::NotFound));
        let _ = std::fs::remove_dir_all(d);
    }
}
