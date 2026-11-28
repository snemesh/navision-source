// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Waiting, with a deadline, for a process to exit (the browser, before
//! its profile is removed): a pidfd wakes the wait when it exits; nothing
//! polls. Without pidfds (an old kernel) it checks every
//! [`nova_watch::folder::FALLBACK`], still bounded. A folder's changes
//! (the browser writing its `DevToolsActivePort`, letting go of its
//! profile) are waited for with [`nova_watch::folder::Folder`].

use nova_watch::folder::Folder;
use std::{
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    path::Path,
    time::{Duration, Instant},
};

/// Wait until process `pid` exits or `limit` passes → it is gone. A pidfd
/// wakes the wait when it exits; without pidfds (old kernels), checks every
/// [`nova_watch::folder::FALLBACK`].
pub fn exited(pid: u32, limit: Duration) -> bool {
    let alive = || Path::new(&format!("/proc/{pid}")).exists();
    // SAFETY: a plain syscall; the descriptor is owned from here on.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
    if fd < 0 {
        return match io::Error::last_os_error().raw_os_error() {
            Some(libc::ESRCH) => true,
            _ => Folder::checks().until(limit, || (!alive()).then_some(())).is_some(),
        };
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
    let mut pfd = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    let deadline = Instant::now() + limit;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let ms = left.as_millis().min(i32::MAX as u128) as i32;
        // SAFETY: one valid pollfd.
        match unsafe { libc::poll(&mut pfd, 1, ms) } {
            n if n > 0 => return true,
            0 => return !alive(),
            _ if left.is_zero() => return !alive(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_that_exits_wakes_the_wait() {
        let mut child = std::process::Command::new("sleep").arg("0.1").spawn().unwrap();
        let pid = child.id();
        let start = Instant::now();
        // The child is a zombie until reaped: reap it on the side.
        let reaper = std::thread::spawn(move || child.wait());
        assert!(exited(pid, Duration::from_secs(5)));
        assert!(start.elapsed() < Duration::from_secs(2));
        reaper.join().unwrap().unwrap();
        assert!(exited(pid, Duration::ZERO), "gone already");
        let mut long = std::process::Command::new("sleep").arg("5").spawn().unwrap();
        assert!(!exited(long.id(), Duration::from_millis(50)));
        long.kill().unwrap();
        long.wait().unwrap();
    }
}
