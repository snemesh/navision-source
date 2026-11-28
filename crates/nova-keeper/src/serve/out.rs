// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The way to the attached terminal: the programs' output goes to foot's
//! tty without ever blocking the pump. What foot has not taken yet waits
//! here (one read of the PTY at most, or a redraw); the pump reads no more
//! until it has gone, so the programs still go at foot's own speed. A
//! terminal that takes nothing for a while is stalled, and given up.

use crate::sys;
use std::{
    io,
    os::fd::{AsRawFd, OwnedFd, RawFd},
    time::{Duration, Instant},
};

pub struct Out {
    tty: OwnedFd,
    pending: Vec<u8>,
    /// Given up when nothing more is taken by then; set while bytes wait.
    stall_by: Option<Instant>,
    stall: Duration,
}

impl Out {
    /// Writes to `tty` that never wait: through an open of its own, else
    /// (no /proc) through `tty` itself made non-blocking.
    pub fn new(tty: OwnedFd, stall: Duration) -> io::Result<Self> {
        let tty = match sys::reopen_nonblocking(tty.as_raw_fd()) {
            Ok(own) => own,
            Err(_) => {
                sys::set_nonblocking(tty.as_raw_fd())?;
                tty
            }
        };
        Ok(Self { tty, pending: Vec::new(), stall_by: None, stall })
    }

    pub fn fd(&self) -> RawFd {
        self.tty.as_raw_fd()
    }

    /// Bytes are waiting for the terminal to take them.
    pub fn waiting(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn stall_by(&self) -> Option<Instant> {
        self.stall_by
    }

    /// The terminal has taken nothing for too long.
    pub fn stalled(&self, now: Instant) -> bool {
        self.stall_by.is_some_and(|t| now >= t)
    }

    /// Pass `bytes` on after what is waiting; an error when the terminal
    /// is gone.
    pub fn send(&mut self, bytes: &[u8], now: Instant) -> io::Result<()> {
        if self.pending.is_empty() {
            let n = write_some(self.fd(), bytes)?;
            if n < bytes.len() {
                self.pending.extend_from_slice(&bytes[n..]);
                self.stall_by = Some(now + self.stall);
            }
            return Ok(());
        }
        self.pending.extend_from_slice(bytes);
        self.flush(now)
    }

    /// Write what is waiting, as much as the terminal takes now.
    pub fn flush(&mut self, now: Instant) -> io::Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let n = write_some(self.fd(), &self.pending)?;
        if n == 0 {
            return Ok(());
        }
        self.pending.drain(..n);
        // It took something: the terminal is slow, not stalled.
        self.stall_by = (!self.pending.is_empty()).then(|| now + self.stall);
        Ok(())
    }
}

/// Write as much of `bytes` as `fd` takes now.
fn write_some(fd: RawFd, mut bytes: &[u8]) -> io::Result<usize> {
    let total = bytes.len();
    while !bytes.is_empty() {
        match sys::write(fd, bytes) {
            Ok(0) => break,
            Ok(n) => bytes = &bytes[n..],
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
            Err(e) => return Err(e),
        }
    }
    Ok(total - bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A terminal: the test holds foot's end (`master`), `Out` the tty.
    fn terminal(stall: Duration) -> (OwnedFd, OwnedFd, Out) {
        let (master, slave) = crate::serve::child::open_pty().unwrap();
        sys::set_nonblocking(master.as_raw_fd()).unwrap();
        let out = Out::new(slave.try_clone().unwrap(), stall).unwrap();
        (master, slave, out)
    }

    fn take(master: &OwnedFd) -> usize {
        let mut buf = [0; 4096];
        let mut n = 0;
        while let Ok(k @ 1..) = sys::read(master.as_raw_fd(), &mut buf) {
            n += k;
        }
        n
    }

    #[test]
    fn foots_own_descriptor_keeps_blocking() {
        let (_master, slave, out) = terminal(Duration::from_secs(5));
        let flags = |fd| unsafe { libc::fcntl(fd, libc::F_GETFL) };
        assert_eq!(flags(slave.as_raw_fd()) & libc::O_NONBLOCK, 0, "the descriptor foot's side shares");
        assert_ne!(flags(out.fd()) & libc::O_NONBLOCK, 0);
    }

    #[test]
    fn a_terminal_that_takes_nothing_never_blocks_and_stalls() {
        let (master, _slave, mut out) = terminal(Duration::from_millis(200));
        let t0 = Instant::now();
        let flood = vec![b'x'; 1 << 20];
        out.send(&flood, t0).unwrap();
        assert!(t0.elapsed() < Duration::from_millis(100), "a full tty does not hold the pump");
        assert!(out.waiting(), "more than a tty holds: the rest waits");
        assert!(!out.stalled(t0));
        assert!(out.stalled(t0 + Duration::from_millis(200)));
        // The kernel moves a little on inside the PTY for a moment; once it
        // is full, flushing makes no progress and the deadline stays.
        std::thread::sleep(Duration::from_millis(50));
        out.flush(t0).unwrap();
        let by = out.stall_by();
        out.flush(t0 + Duration::from_millis(100)).unwrap();
        assert_eq!(out.stall_by(), by);

        // foot reads again: every byte comes, in order, and nothing waits.
        let mut got = take(&master);
        let mut now = t0;
        while out.waiting() {
            now += Duration::from_millis(1);
            out.flush(now).unwrap();
            assert!(!out.stalled(now), "taking something puts the deadline off");
            got += take(&master);
        }
        got += take(&master);
        assert_eq!(got, flood.len());
        assert_eq!(out.stall_by(), None);
    }

    #[test]
    fn a_closed_terminal_is_an_error() {
        let (master, _slave, mut out) = terminal(Duration::from_secs(5));
        drop(master);
        // A child another test of this binary forks at that moment holds a
        // copy of foot's end until it execs: the terminal is gone once that
        // copy is too.
        let deadline = Instant::now() + Duration::from_secs(5);
        while out.send(b"hello", Instant::now()).is_ok() {
            assert!(Instant::now() < deadline, "a closed terminal still takes bytes");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
