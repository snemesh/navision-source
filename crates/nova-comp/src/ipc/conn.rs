// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One client of the control socket: its non-blocking socket and the
//! buffers that let it be as slow as it likes without holding up a frame.

use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    rc::Rc,
};

/// Replies and events a client may leave unread before it is dropped; the
/// unsent rest of a large reply it is reading is not among them.
const MAX_BACKLOG: usize = 1024 * 1024;
/// What a client may send in one go: a script pipes a few requests, not
/// megabytes. More is a flood and drops it.
const MAX_BURST: usize = 1024 * 1024;

pub struct Conn {
    /// Shared with the event source that watches it.
    stream: Rc<UnixStream>,
    /// Bytes of a line not finished yet.
    input: Vec<u8>,
    /// Bytes not sent yet start at `sent`.
    output: Vec<u8>,
    sent: usize,
    /// Where in `output` the last large reply lies: what of it is not
    /// sent yet is being read, not left unread.
    large: std::ops::Range<usize>,
    /// The client shut its side: answer what it sent, then close.
    pub eof: bool,
}

/// Why a client is dropped.
#[derive(Debug)]
pub enum Fault {
    LineTooLong,
    Flood,
    /// It does not read what it is sent.
    Backlog,
    /// It piles up requests behind one that waits for a screenshot.
    Queued,
    Io(io::Error),
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fault::LineTooLong => write!(f, "request line over {} bytes", nova_ipc::MAX_LINE),
            Fault::Flood => write!(f, "over {MAX_BURST} bytes at once"),
            Fault::Backlog => write!(f, "over {MAX_BACKLOG} bytes left unread"),
            Fault::Queued => write!(f, "too many requests waiting for a screenshot"),
            Fault::Io(err) => err.fmt(f),
        }
    }
}

impl Conn {
    /// `stream` must be non-blocking.
    pub fn new(stream: Rc<UnixStream>) -> Conn {
        Conn { stream, input: Vec::new(), output: Vec::new(), sent: 0, large: 0..0, eof: false }
    }

    /// Read everything the client has sent: the complete lines, without
    /// newlines and blank ones. The source is edge-triggered, so this reads
    /// until the socket is empty.
    pub fn read(&mut self) -> Result<Vec<Vec<u8>>, Fault> {
        let mut lines = Vec::new();
        let mut buf = [0u8; 16 * 1024];
        let mut burst = 0;
        while !self.eof {
            let n = match (&*self.stream).read(&mut buf) {
                Ok(0) => {
                    self.eof = true;
                    break;
                }
                Ok(n) => n,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(Fault::Io(err)),
            };
            burst += n;
            if burst > MAX_BURST {
                return Err(Fault::Flood);
            }
            self.input.extend_from_slice(&buf[..n]);
            let mut start = 0;
            while let Some(end) = self.input[start..].iter().position(|b| *b == b'\n') {
                let line = &self.input[start..start + end];
                if line.iter().any(|b| !b.is_ascii_whitespace()) {
                    lines.push(line.to_vec());
                }
                start += end + 1;
            }
            self.input.drain(..start);
            if self.input.len() > nova_ipc::MAX_LINE {
                return Err(Fault::LineTooLong);
            }
        }
        Ok(lines)
    }

    /// Queue `bytes` (whole lines) and send what the socket takes now.
    pub fn send(&mut self, bytes: &[u8]) -> Result<(), Fault> {
        if self.owed() + bytes.len() > MAX_BACKLOG {
            return Err(Fault::Backlog);
        }
        self.output.extend_from_slice(bytes);
        self.flush()
    }

    /// Queue a reply the client asked for however big it is — a
    /// screenshot's PNG runs to megabytes; only what it left unread
    /// before counts against the backlog. While the client reads it, the
    /// replies and events after it are capped by the backlog as ever; a
    /// next large one waits until little of this one is left, so a client
    /// holds at most one large reply and the backlog.
    pub fn send_large(&mut self, bytes: &[u8]) -> Result<(), Fault> {
        if self.pending() > MAX_BACKLOG {
            return Err(Fault::Backlog);
        }
        let start = self.output.len();
        self.output.extend_from_slice(bytes);
        self.large = start..self.output.len();
        self.flush()
    }

    /// Send queued bytes until the socket is full; the source tells us when
    /// it takes more.
    pub fn flush(&mut self) -> Result<(), Fault> {
        while self.sent < self.output.len() {
            match (&*self.stream).write(&self.output[self.sent..]) {
                Ok(0) => return Err(Fault::Io(io::ErrorKind::WriteZero.into())),
                Ok(n) => self.sent += n,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(Fault::Io(err)),
            }
        }
        if self.sent == self.output.len() {
            self.output.clear();
            self.sent = 0;
            self.large = 0..0;
        } else if self.sent > 64 * 1024 {
            self.output.drain(..self.sent);
            self.large = self.large.start.saturating_sub(self.sent)..self.large.end.saturating_sub(self.sent);
            self.sent = 0;
        }
        Ok(())
    }

    pub fn pending(&self) -> usize {
        self.output.len() - self.sent
    }

    /// What the client left unread: the pending bytes but the unsent rest
    /// of the large reply.
    fn owed(&self) -> usize {
        let reading = self.large.end.saturating_sub(self.sent.max(self.large.start));
        self.pending() - reading
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (Conn, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        (Conn::new(Rc::new(ours)), theirs)
    }

    #[test]
    fn lines_are_cut_where_they_end() {
        let (mut conn, mut client) = pair();
        assert!(conn.read().unwrap().is_empty(), "nothing sent, nothing blocks");
        client.write_all(b"{\"op\":\"windows\"}\n\n  \r\n{\"op\":").unwrap();
        assert_eq!(conn.read().unwrap(), vec![b"{\"op\":\"windows\"}".to_vec()]);
        client.write_all(b"\"version\"}\n").unwrap();
        assert_eq!(conn.read().unwrap(), vec![b"{\"op\":\"version\"}".to_vec()]);
        assert!(!conn.eof);
        // A script that writes its requests and shuts its side still gets answers.
        client.write_all(b"{\"op\":\"outputs\"}\n").unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        assert_eq!(conn.read().unwrap().len(), 1);
        assert!(conn.eof);
        conn.send(b"{\"kind\":\"ok\"}\n").unwrap();
        assert_eq!(conn.pending(), 0);
        drop(conn);
        let mut got = String::new();
        client.read_to_string(&mut got).unwrap();
        assert_eq!(got, "{\"kind\":\"ok\"}\n");
    }

    #[test]
    fn an_endless_line_drops_the_client() {
        let (mut conn, mut client) = pair();
        let junk = vec![b'x'; nova_ipc::MAX_LINE + 1];
        client.write_all(&junk).unwrap();
        assert!(matches!(conn.read(), Err(Fault::LineTooLong)));
    }

    #[test]
    fn a_client_that_stops_reading_is_dropped_not_waited_for() {
        let (mut conn, client) = pair();
        let line = [b'e'; 1000];
        let mut sent = 0;
        let fault = loop {
            match conn.send(&line) {
                Ok(()) => sent += line.len(),
                Err(fault) => break fault,
            }
            assert!(sent <= 4 * MAX_BACKLOG, "the backlog must be capped");
        };
        assert!(matches!(fault, Fault::Backlog));
        assert!(conn.pending() > 0, "the socket filled up first: sending never blocked");
        // Once the client reads, the rest goes out.
        let mut client = client;
        client.set_nonblocking(true).unwrap();
        let mut buf = vec![0; 64 * 1024];
        let mut received = 0;
        while conn.pending() > 0 {
            match client.read(&mut buf) {
                Ok(n) => received += n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) => panic!("{e}"),
            }
            conn.flush().unwrap();
        }
        while let Ok(n) = client.read(&mut buf) {
            if n == 0 {
                break;
            }
            received += n;
        }
        assert_eq!(received, sent);
    }

    #[test]
    fn a_screenshot_may_be_larger_than_the_backlog() {
        let (mut conn, client) = pair();
        let shot = vec![b's'; 3 * MAX_BACKLOG];
        assert!(matches!(conn.send(&shot), Err(Fault::Backlog)), "not as an ordinary line");
        conn.send_large(&shot).unwrap();
        assert!(conn.pending() > MAX_BACKLOG, "the socket took only part of it");
        assert!(matches!(conn.send_large(&shot), Err(Fault::Backlog)), "but not while the last one is still unread");
        drop(client);
    }

    #[test]
    fn a_reply_behind_a_screenshot_keeps_a_client_that_reads() {
        // A script pipes {"op":"screenshot"} and {"op":"version"}: ipc_reply
        // queues the PNG and answers the next request at once.
        let (mut conn, mut client) = pair();
        // It starts reading once both are queued: the socket holds only part of the PNG.
        let (go, start) = std::sync::mpsc::channel::<()>();
        let reader = std::thread::spawn(move || {
            start.recv().unwrap();
            let mut all = Vec::new();
            client.read_to_end(&mut all).unwrap();
            all.len()
        });
        let shot = vec![b's'; 2 * MAX_BACKLOG];
        conn.send_large(&shot).unwrap();
        let next = b"{\"kind\":\"version\"}\n";
        let sent = conn.send(next);
        assert!(sent.is_ok(), "a client still reading its screenshot was dropped: {sent:?}");
        go.send(()).unwrap();
        while conn.pending() > 0 {
            conn.flush().unwrap();
        }
        drop(conn);
        assert_eq!(reader.join().unwrap(), shot.len() + next.len(), "both replies reach the client");
    }

    #[test]
    fn a_client_that_stops_reading_behind_a_screenshot_is_still_dropped() {
        let (mut conn, client) = pair();
        conn.send_large(&vec![b's'; 3 * MAX_BACKLOG]).unwrap();
        let line = [b'e'; 1000];
        let mut sent = 0;
        let fault = loop {
            match conn.send(&line) {
                Ok(()) => sent += line.len(),
                Err(fault) => break fault,
            }
            assert!(sent <= MAX_BACKLOG, "events behind the screenshot are capped as any others");
        };
        assert!(matches!(fault, Fault::Backlog));
        drop(client);
    }

    #[test]
    fn a_vanished_client_is_an_error() {
        let (mut conn, client) = pair();
        drop(client);
        assert!(conn.read().unwrap().is_empty());
        assert!(conn.eof);
        assert!(matches!(conn.send(b"{\"kind\":\"ok\"}\n"), Err(Fault::Io(_))));
    }
}
