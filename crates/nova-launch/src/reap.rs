// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Children nobody else waits for, reaped by one thread so none lingers as
//! a zombie. Each child is watched through its pidfd: the thread, started
//! with the first child, sleeps in `poll` until one exits or another comes.
//! A thread per child kept one thread for every app running, and
//! `std::thread::spawn` panics — taking the compositor down — when the
//! system has no thread left to give.

use std::{
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::net::UnixStream,
    },
    process::Child,
    sync::{
        mpsc::{self, Receiver, Sender, TryRecvError},
        Mutex, OnceLock,
    },
};

struct Reaper {
    children: Sender<Child>,
    /// One byte here wakes the thread from `poll` for a new child.
    wake: UnixStream,
}

fn reaper() -> Option<&'static Mutex<Reaper>> {
    static REAPER: OnceLock<Option<Mutex<Reaper>>> = OnceLock::new();
    REAPER
        .get_or_init(|| match start() {
            Ok((reaper, _)) => Some(Mutex::new(reaper)),
            Err(err) => {
                tracing::warn!(%err, "no reaper: programs that exit stay zombies until NovaOS does");
                None
            }
        })
        .as_ref()
}

fn start() -> io::Result<(Reaper, std::thread::JoinHandle<()>)> {
    let (wake, woken) = UnixStream::pair()?;
    wake.set_nonblocking(true)?;
    woken.set_nonblocking(true)?;
    let (children, queue) = mpsc::channel();
    let thread = std::thread::Builder::new().name("nova-reaper".into()).spawn(move || run(&queue, woken))?;
    Ok((Reaper { children, wake }, thread))
}

/// Wait for `child` off this thread, so it is reaped once it exits.
pub fn reap(child: Child) {
    match reaper() {
        Some(reaper) => reaper.lock().unwrap_or_else(|e| e.into_inner()).send(child),
        // Kept, not dropped: a dropped `Child` is not waited for either.
        None => std::mem::forget(child),
    }
}

impl Reaper {
    fn send(&self, child: Child) {
        if self.children.send(child).is_ok() {
            // A full socket has a byte waiting already: enough to wake it.
            let _ = (&self.wake).write(&[1]);
        }
    }
}

/// A descriptor that turns readable when process `pid` exits.
#[cfg(target_os = "linux")]
pub fn pidfd(pid: u32) -> io::Result<OwnedFd> {
    use std::os::fd::FromRawFd;
    // SAFETY: pidfd_open takes a pid and flags and returns a new descriptor.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the descriptor is new and ours alone.
    Ok(unsafe { OwnedFd::from_raw_fd(fd as i32) })
}

/// No pidfd outside Linux: nothing is started there (the crate builds on
/// macOS only for the types the Remote Navision client shares).
#[cfg(not(target_os = "linux"))]
pub fn pidfd(_pid: u32) -> io::Result<OwnedFd> {
    Err(io::ErrorKind::Unsupported.into())
}

/// The reaper's thread: until every sender is gone and no child is left,
/// it takes children and sleeps until one exits or another comes.
fn run(queue: &Receiver<Child>, mut woken: UnixStream) {
    let mut watched: Vec<(OwnedFd, Child)> = Vec::new();
    let mut senders = true;
    loop {
        loop {
            match queue.try_recv() {
                Ok(child) => watch(child, &mut watched),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    senders = false;
                    break;
                }
            }
        }
        // An exited child is reaped here; a running one stays.
        watched.retain_mut(|(_, child)| matches!(child.try_wait(), Ok(None)));
        if !senders && watched.is_empty() {
            return;
        }
        let mut fds: Vec<libc::pollfd> = Vec::with_capacity(watched.len() + 1);
        if senders {
            fds.push(libc::pollfd { fd: woken.as_raw_fd(), events: libc::POLLIN, revents: 0 });
        }
        fds.extend(watched.iter().map(|(fd, _)| libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 }));
        // SAFETY: `fds` is a live array of `fds.len()` pollfds.
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) } < 0 {
            let err = io::Error::last_os_error();
            if err.kind() != io::ErrorKind::Interrupted {
                tracing::warn!(%err, "reaper: poll failed");
                return;
            }
        }
        if senders {
            let mut drained = [0u8; 64];
            loop {
                match woken.read(&mut drained) {
                    Ok(0) => {
                        // Every waker is gone: the queue will say so too.
                        senders = false;
                        break;
                    }
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        }
    }
}

/// Watch `child` through its pidfd; without one (a kernel before 5.3), wait
/// for it on a thread of its own, and if there is none to give, leave it.
fn watch(child: Child, watched: &mut Vec<(OwnedFd, Child)>) {
    match pidfd(child.id()) {
        Ok(fd) => watched.push((fd, child)),
        Err(err) => {
            tracing::debug!(%err, pid = child.id(), "no pidfd: waited for on a thread");
            let mut child = child;
            if let Err(err) = std::thread::Builder::new().name("nova-reap".into()).spawn(move || child.wait()) {
                tracing::warn!(%err, "cannot wait for a program: it stays a zombie once it exits");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        process::Command,
        time::{Duration, Instant},
    };

    /// Whether process `pid` is gone, zombie included, within a second.
    fn gone(pid: u32) -> bool {
        let until = Instant::now() + Duration::from_secs(1);
        while Instant::now() < until {
            if std::fs::metadata(format!("/proc/{pid}")).is_err() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn children_that_exit_leave_no_zombie_while_others_run() {
        let (reaper, thread) = start().unwrap();
        let long = Command::new("sleep").arg("30").spawn().unwrap();
        let long_pid = long.id();
        reaper.send(long);
        let quick = Command::new("sh").args(["-c", "exit 3"]).spawn().unwrap();
        let later = Command::new("sleep").arg("0.2").spawn().unwrap();
        let (quick_pid, later_pid) = (quick.id(), later.id());
        reaper.send(quick);
        reaper.send(later);
        assert!(gone(quick_pid), "a child that exits at once is reaped");
        assert!(gone(later_pid), "and one that exits while the reaper sleeps");
        assert!(!gone(long_pid), "a running one is left alone");
        // SAFETY: a signal to a child the reaper has not reaped yet.
        unsafe { libc::kill(long_pid as libc::pid_t, libc::SIGKILL) };
        assert!(gone(long_pid), "until it ends too");
        drop(reaper);
        thread.join().unwrap();
    }
}
