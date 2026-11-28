// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The two copy directions of one connection, and how each ends.
//!
//! Client → owner: a plain copy; the client's end of stream reaches the owner
//! as a half-close, an error cuts the connection.
//!
//! Owner → client: the owner may end the connection while the client does not
//! read (TCP backpressure), so a write to TCP must never be the only thing the
//! thread waits on. TCP is written without blocking; when it is full the thread
//! waits in `poll` for room on TCP *or* for the owner's end hanging up both ways
//! (`POLLHUP`: the owner closed its end or shut it down both ways — refusal,
//! revoke, abort). Then the connection is cut at once and the unsent rest is
//! dropped. No write timeout: a slow client that keeps reading is served for as
//! long as it reads. The owner's orderly end is `shutdown(Write)` on its end:
//! the rest is delivered, then the connection is cut and the owner's end sees
//! the hang-up. (If the client half-closed first, the relay's side of the pair
//! is already shut for writing, so the owner's `shutdown(Write)` is a full
//! hang-up too and counts as an abort while the client is not reading.)

use std::{
    io::{self, Read},
    net::TcpStream,
    os::{fd::AsRawFd, unix::net::UnixStream},
};

/// One read from the owner's end: 16 KiB, the size of a TLS record plus room.
const CHUNK: usize = 16 * 1024;

/// How the owner → client direction ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    /// The owner's end of stream after everything was written.
    Delivered,
    /// The owner hung up while the client was not taking bytes, or an error.
    Cut,
}

/// Copy owner → client until the owner's end ends or the owner hangs up.
pub fn outward(local: &UnixStream, tcp: &TcpStream) -> Ended {
    let mut buf = vec![0; CHUNK];
    loop {
        let n = match (&*local).read(&mut buf) {
            Ok(0) => return Ended::Delivered,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Ended::Cut,
        };
        let mut rest = &buf[..n];
        while !rest.is_empty() {
            // SAFETY: send from a live buffer on a socket the caller owns.
            let r = unsafe {
                libc::send(tcp.as_raw_fd(), rest.as_ptr().cast(), rest.len(), libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL)
            };
            if r >= 0 {
                rest = &rest[r as usize..];
                continue;
            }
            match io::Error::last_os_error().kind() {
                io::ErrorKind::Interrupted => {}
                io::ErrorKind::WouldBlock => {
                    if !room_or_hangup(tcp, local) {
                        return Ended::Cut;
                    }
                }
                _ => return Ended::Cut,
            }
        }
    }
}

/// Sleeps until TCP has room (true) or the owner hung up both ways (false).
/// Room wins when both are true: what can still be written is written.
fn room_or_hangup(tcp: &TcpStream, local: &UnixStream) -> bool {
    let mut fds = [
        libc::pollfd { fd: tcp.as_raw_fd(), events: libc::POLLOUT, revents: 0 },
        // No events asked: POLLHUP and POLLERR are always reported.
        libc::pollfd { fd: local.as_raw_fd(), events: 0, revents: 0 },
    ];
    loop {
        // SAFETY: two pollfds for descriptors the caller owns; no timeout — the
        // thread sleeps until one of them changes.
        let r = unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
        if r < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return false;
        }
        // Room, or TCP itself failed (the next send says so).
        if fds[0].revents != 0 {
            return true;
        }
        if fds[1].revents & (libc::POLLHUP | libc::POLLERR) != 0 {
            return false;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{
        io::Write,
        net::{Shutdown, TcpListener},
        time::Duration,
    };

    /// A connected TCP pair on loopback whose receiver does not read.
    fn tcp_pair() -> (TcpStream, TcpStream) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let a = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (b, _) = l.accept().unwrap();
        (a, b)
    }

    /// How long a full socket may stay without room before the reader on the
    /// other side counts as stalled: the pump moves bytes in microseconds, so
    /// a quarter second without room means it is blocked, not slow.
    const STALLED: Duration = Duration::from_millis(250);

    /// Write from `w` until the reader stalls: the kernel refuses more and no
    /// room comes back within [`STALLED`]. Returns the bytes written.
    pub(crate) fn fill_until_stalled(w: &UnixStream) -> usize {
        w.set_nonblocking(true).unwrap();
        let (mut total, chunk) = (0, [7u8; 65536]);
        loop {
            match (&*w).write(&chunk) {
                Ok(n) => total += n,
                Err(_) => {
                    let mut fds = [libc::pollfd { fd: w.as_raw_fd(), events: libc::POLLOUT, revents: 0 }];
                    // SAFETY: one pollfd for a socket the test owns.
                    if unsafe { libc::poll(fds.as_mut_ptr(), 1, STALLED.as_millis() as libc::c_int) } == 0 {
                        break;
                    }
                }
            }
        }
        w.set_nonblocking(false).unwrap();
        total
    }

    #[test]
    fn owner_hangup_ends_a_blocked_write_at_once() {
        let (tcp, _client_not_reading) = tcp_pair();
        let (local, owner) = UnixStream::pair().unwrap();
        let (tx, ended) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send(outward(&local, &tcp)));
        // Until every buffer on the way is full: the pump is blocked on TCP.
        assert!(fill_until_stalled(&owner) > 0);
        assert!(ended.try_recv().is_err(), "the pump is still blocked");
        drop(owner);
        // Long safety margin only: the hang-up wakes the pump at once.
        assert_eq!(ended.recv_timeout(Duration::from_secs(20)).expect("the pump stayed blocked on TCP"), Ended::Cut);
    }

    #[test]
    fn owner_orderly_end_delivers_the_rest_to_a_slow_client() {
        let (tcp, mut client) = tcp_pair();
        let (local, mut owner) = UnixStream::pair().unwrap();
        let data: Vec<u8> = (0..4_000_000u32).map(|i| (i % 251) as u8).collect();
        let sent = data.clone();
        let feeder = std::thread::spawn(move || {
            owner.write_all(&sent).unwrap();
            owner.shutdown(Shutdown::Write).unwrap();
            owner // kept open: an orderly end, not a hang-up
        });
        let pump = std::thread::spawn(move || {
            let ended = outward(&local, &tcp);
            tcp.shutdown(Shutdown::Write).unwrap();
            ended
        });
        std::thread::sleep(Duration::from_millis(300)); // not a wait: the client is late on purpose, buffers fill
        let mut got = Vec::new();
        client.read_to_end(&mut got).unwrap();
        assert_eq!(got, data);
        assert_eq!(pump.join().unwrap(), Ended::Delivered);
        drop(feeder.join().unwrap());
    }
}
