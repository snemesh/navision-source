// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the user can do to a program: ask it to end, kill it, wait until
//! it is gone, restart its user service. Only the user's own processes:
//! the kernel refuses the rest, and the window says that root is needed.

use std::{io, process::Command, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// Ask it to end (SIGTERM): it saves and closes.
    End,
    /// End it now (SIGKILL): what it did not save is lost.
    Kill,
}

/// Send `signal` to each of `pids`; how many took it.
pub fn signal(pids: &[u32], signal: Signal) -> usize {
    let sig = match signal {
        Signal::End => libc::SIGTERM,
        Signal::Kill => libc::SIGKILL,
    };
    // Safety: kill(2) with a pid and a signal number.
    pids.iter().filter(|&&pid| pid > 1 && unsafe { libc::kill(pid as libc::pid_t, sig) } == 0).count()
}

/// Block until process `pid` is gone (a pidfd becomes readable when it
/// exits). It waits as long as the process lives: a program that does not
/// end on SIGTERM keeps the caller's thread, and the window offers to kill it.
pub fn wait_gone(pid: u32) -> io::Result<()> {
    // Safety: pidfd_open(2) with a pid and no flags.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
    if fd < 0 {
        let err = io::Error::last_os_error();
        // Already gone.
        return if err.raw_os_error() == Some(libc::ESRCH) { Ok(()) } else { Err(err) };
    }
    let fd = fd as libc::c_int;
    let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    let r = loop {
        // Safety: one pollfd; -1 waits until it is ready.
        let r = unsafe { libc::poll(&mut p, 1, -1) };
        if r >= 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            break r;
        }
    };
    // Safety: the fd is ours.
    unsafe { libc::close(fd) };
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// How long `systemctl --user restart --no-block` may take to answer. Why:
/// with `--no-block` it only queues the job, which systemd acknowledges
/// at once. What it cuts: a user manager that does not answer; the window
/// says the restart was not confirmed and shows the program as it is.
pub const SYSTEMCTL_WAIT: Duration = Duration::from_secs(10);

/// Queue a restart of the user's `unit`.
pub fn restart_user_unit(unit: &str) -> Result<(), String> {
    let mut c = Command::new("systemctl");
    c.args(["--user", "restart", "--no-block", "--"]).arg(unit);
    let out = nova_child::probe::output(c, SYSTEMCTL_WAIT).map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ends_a_child_and_sees_it_gone() {
        let mut child = Command::new("sleep").arg("30").spawn().expect("sleep");
        let pid = child.id();
        assert_eq!(signal(&[pid], Signal::End), 1);
        // Reaping is the parent's; pidfd says it exited before that.
        wait_gone(pid).expect("gone");
        let _ = child.wait();
        assert_eq!(signal(&[0, 1], Signal::Kill), 0, "never the whole group or init");
    }
}
