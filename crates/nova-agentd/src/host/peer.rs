// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Who is on the other end of the host door: the process that connected,
//! as the kernel says (`SO_PEERCRED`, never the client's word), and its
//! ancestors from `/proc`, up to some session's CLI. A pidfd of it
//! (`SO_PEERPIDFD`) tells afterwards that the process is still the one
//! that connected, so a pid reused meanwhile is not taken for it.

use std::{
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::net::UnixStream,
    },
};

/// `SO_PEERPIDFD` (Linux 6.5), not in every libc yet.
const SO_PEERPIDFD: libc::c_int = 77;
/// Ancestors read at most: deeper is no agent's.
const DEPTH: usize = 64;

pub struct Peer {
    pub pid: u32,
    pidfd: Option<OwnedFd>,
}

/// The process at the other end of `stream`: one of this user's.
pub fn of(stream: &UnixStream) -> io::Result<Peer> {
    let fd = stream.as_raw_fd();
    // SAFETY: getsockopt(2) writes at most `len` bytes into `cred`.
    let cred = unsafe {
        let mut cred: libc::ucred = std::mem::zeroed();
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        if libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len) != 0 {
            return Err(io::Error::last_os_error());
        }
        cred
    };
    // SAFETY: getuid(2) cannot fail.
    if cred.uid != unsafe { libc::getuid() } || cred.pid <= 0 {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "another user's process"));
    }
    // SAFETY: as above, into one int; the descriptor is ours to own.
    let pidfd = unsafe {
        let mut pidfd: libc::c_int = -1;
        let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        let ok = libc::getsockopt(fd, libc::SOL_SOCKET, SO_PEERPIDFD, (&mut pidfd as *mut libc::c_int).cast(), &mut len) == 0;
        (ok && pidfd >= 0).then(|| OwnedFd::from_raw_fd(pidfd))
    };
    Ok(Peer { pid: cred.pid as u32, pidfd })
}

impl Peer {
    /// Its process and its ancestors', nearest first.
    pub fn chain(&self) -> Vec<u32> {
        chain_of(self.pid)
    }

    /// Whether the process that connected still runs under its pid (on a
    /// kernel without pidfds of peers: taken as so).
    pub fn still_there(&self) -> bool {
        let Some(pidfd) = &self.pidfd else { return true };
        let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", pidfd.as_raw_fd())).unwrap_or_default();
        pidfd_pid(&info) == Some(i64::from(self.pid))
    }
}

/// Process `pid` and its ancestors, nearest first, as `/proc` says now.
pub fn chain_of(pid: u32) -> Vec<u32> {
    chain(pid, |pid| std::fs::read_to_string(format!("/proc/{pid}/status")).ok().and_then(|s| parent(&s)))
}

/// `pid` and its ancestors by `parent`, nearest first, up to init.
fn chain(pid: u32, parent: impl Fn(u32) -> Option<u32>) -> Vec<u32> {
    let mut chain = vec![pid];
    while chain.len() < DEPTH {
        match parent(*chain.last().unwrap_or(&0)) {
            Some(p) if p > 0 && !chain.contains(&p) => chain.push(p),
            _ => break,
        }
    }
    chain
}

/// `PPid:` of a `/proc/PID/status`.
fn parent(status: &str) -> Option<u32> {
    status.lines().find_map(|l| l.strip_prefix("PPid:")).and_then(|v| v.trim().parse().ok())
}

/// `Pid:` of a pidfd's fdinfo: -1 once the process has exited.
fn pidfd_pid(info: &str) -> Option<i64> {
    info.lines().find_map(|l| l.strip_prefix("Pid:")).and_then(|v| v.trim().parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chain_goes_up_to_init() {
        let parents = |pid| match pid {
            900 => Some(850),
            850 => Some(500),
            500 => Some(1),
            1 => Some(0),
            _ => None,
        };
        assert_eq!(chain(900, parents), [900, 850, 500, 1]);
        assert_eq!(chain(7, |_| Some(7)), [7], "a loop ends");
        assert_eq!(parent("Name:\tsh\nPid:\t9\nPPid:\t4\n"), Some(4));
        assert_eq!(pidfd_pid("pos:\t0\nPid:\t-1\n"), Some(-1));
    }

    #[test]
    fn the_kernel_names_the_peer() {
        let (a, b) = UnixStream::pair().unwrap();
        let peer = of(&a).unwrap();
        assert_eq!(peer.pid, std::process::id());
        assert!(peer.still_there());
        assert!(peer.chain().len() > 1 && peer.chain()[0] == std::process::id());
        drop(b);
    }
}
