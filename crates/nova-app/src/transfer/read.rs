// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Reading what another program writes into a pipe (a paste, a drop) in a
//! thread of its own: at most a limit, and not forever if the writer stalls.

use std::{
    fs::File,
    io::{self, Read},
    os::fd::{AsRawFd, OwnedFd},
    time::Duration,
};

/// How long a writer may stay silent before the read gives up.
pub(crate) const IDLE: Duration = Duration::from_secs(10);

/// What was read: at most `limit` bytes, and whether there was more.
#[derive(Debug)]
pub(crate) struct Got {
    pub bytes: Vec<u8>,
    pub overflow: bool,
}

/// Read `fd` to its end in a new thread, then call `done` there with the
/// result. The thread lives for one transfer only.
pub(crate) fn spawn(fd: OwnedFd, limit: usize, done: impl FnOnce(io::Result<Got>) + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new().name("nova-app-receive".into()).spawn(move || done(read_capped(fd, limit, IDLE))).map(drop)
}

/// Read `fd` until it closes, keeping `limit` bytes; stops early once
/// there is more than that. Blocks: never on the event loop.
pub(crate) fn read_capped(fd: OwnedFd, limit: usize, idle: Duration) -> io::Result<Got> {
    let mut file = File::from(fd);
    let mut bytes = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        wait_readable(&file, idle)?;
        match file.read(&mut buf) {
            Ok(0) => return Ok(Got { bytes, overflow: false }),
            Ok(n) => {
                let room = limit - bytes.len();
                bytes.extend_from_slice(&buf[..n.min(room)]);
                if n > room {
                    return Ok(Got { bytes, overflow: true });
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// Wait until `file` has something (or its end) to read, at most `idle`.
fn wait_readable(file: &File, idle: Duration) -> io::Result<()> {
    let ms = idle.as_millis().min(i32::MAX as u128) as i32;
    loop {
        let mut pfd = libc::pollfd { fd: file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // Safety: one valid pollfd for the duration of the call.
        match unsafe { libc::poll(&mut pfd, 1, ms) } {
            0 => return Err(io::Error::new(io::ErrorKind::TimedOut, "the other program stopped writing")),
            n if n > 0 => return Ok(()),
            _ => {
                let e = io::Error::last_os_error();
                if e.kind() != io::ErrorKind::Interrupted {
                    return Err(e);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn pipe() -> (OwnedFd, File) {
        let (r, w) = io::pipe().unwrap();
        (r.into(), File::from(OwnedFd::from(w)))
    }

    #[test]
    fn reads_to_the_end() {
        let (r, mut w) = pipe();
        let writer = std::thread::spawn(move || w.write_all(&vec![7u8; 300_000]).unwrap());
        let got = read_capped(r, 1 << 20, IDLE).unwrap();
        writer.join().unwrap();
        assert_eq!((got.bytes.len(), got.overflow), (300_000, false));
    }

    #[test]
    fn stops_past_the_limit() {
        let (r, mut w) = pipe();
        let writer = std::thread::spawn(move || {
            let _ = w.write_all(&vec![1u8; 200_000]);
        });
        let got = read_capped(r, 100_000, IDLE).unwrap();
        writer.join().unwrap();
        assert_eq!((got.bytes.len(), got.overflow), (100_000, true));
    }

    #[test]
    fn exactly_the_limit_is_not_too_much() {
        let (r, mut w) = pipe();
        w.write_all(b"12345").unwrap();
        drop(w);
        let got = read_capped(r, 5, IDLE).unwrap();
        assert_eq!((got.bytes, got.overflow), (b"12345".to_vec(), false));
    }

    #[test]
    fn a_silent_writer_times_out() {
        let (r, w) = pipe();
        let err = read_capped(r, 10, Duration::from_millis(50)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        drop(w);
    }

    #[test]
    fn the_thread_reports_back() {
        let (r, mut w) = pipe();
        let (tx, rx) = std::sync::mpsc::channel();
        spawn(r, 10, move |got| tx.send(got.map(|g| g.bytes)).unwrap()).unwrap();
        w.write_all(b"hi").unwrap();
        drop(w);
        assert_eq!(rx.recv().unwrap().unwrap(), b"hi");
    }
}
