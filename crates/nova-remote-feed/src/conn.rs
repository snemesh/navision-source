// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The socket's two directions, non-blocking: [`Outbox`] queues frames
//! (each with a file descriptor or none) and writes what the socket takes;
//! [`Inbox`] reads what arrived and gives whole messages, each with the
//! file descriptor that came with it. The compositor's main loop uses them on a
//! non-blocking socket and is never held by a slow daemon; a daemon on
//! tokio calls them when its socket is ready.

use nova_remote_protocol::wire;
use rustix::net::{
    recvmsg, sendmsg, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer, SendAncillaryMessage, SendFlags,
};
use serde::{de::DeserializeOwned, Serialize};
use std::{
    collections::VecDeque,
    io::{self, IoSlice, IoSliceMut},
    mem::MaybeUninit,
    os::fd::{AsFd, BorrowedFd, OwnedFd},
};

/// Bytes read from the socket at a time.
const READ: usize = 64 << 10;

/// One frame waiting to go, and the descriptor that goes with its first byte.
struct Out {
    bytes: Vec<u8>,
    sent: usize,
    fd: Option<OwnedFd>,
}

/// Frames waiting for the socket. What it holds is bounded by what its
/// owner sends: the compositor sends a window's commit only after the
/// daemon read the one before, so the queue holds a few small messages
/// per window, and the model a frame per screen.
#[derive(Default)]
pub struct Outbox {
    queue: VecDeque<Out>,
}

impl Outbox {
    /// Queue `msg`, with `fd` going along if there is one.
    pub fn push<T: Serialize>(&mut self, msg: &T, fd: Option<OwnedFd>) -> Result<(), wire::Error> {
        self.queue.push_back(Out { bytes: wire::frame(msg)?, sent: 0, fd });
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// The bytes that wait for the socket.
    pub fn waiting(&self) -> usize {
        self.queue.iter().map(|out| out.bytes.len() - out.sent).sum()
    }

    /// Write what the socket takes; `Ok(true)` when everything went.
    /// `WouldBlock` is not an error here: the rest waits for the socket.
    pub fn flush(&mut self, socket: BorrowedFd<'_>) -> io::Result<bool> {
        while let Some(out) = self.queue.front_mut() {
            let mut space = [MaybeUninit::<u8>::uninit(); rustix::cmsg_space!(ScmRights(1))];
            let mut control = SendAncillaryBuffer::new(&mut space);
            let fds;
            if out.sent == 0 {
                if let Some(fd) = &out.fd {
                    fds = [fd.as_fd()];
                    control.push(SendAncillaryMessage::ScmRights(&fds));
                }
            }
            match sendmsg(socket, &[IoSlice::new(&out.bytes[out.sent..])], &mut control, SendFlags::DONTWAIT | SendFlags::NOSIGNAL) {
                Ok(n) => {
                    out.sent += n;
                    // The descriptor went with the first bytes.
                    out.fd = None;
                    if out.sent == out.bytes.len() {
                        self.queue.pop_front();
                    }
                }
                Err(rustix::io::Errno::AGAIN) => return Ok(false),
                Err(rustix::io::Errno::INTR) => continue,
                Err(err) => return Err(err.into()),
            }
        }
        Ok(true)
    }
}

/// A descriptor that arrived, and the bytes of the stream that came with
/// it, `from..to`: the read that brought it. The kernel ends a read with
/// the data that carried descriptors, and [`Outbox`] sends one with a
/// frame's first byte, so its frame is the last one that starts in that read.
struct Arrived {
    from: u64,
    to: u64,
    fd: OwnedFd,
}

/// What arrived from the socket and is not read yet. A descriptor is kept
/// only until the message after the one it came with is read: one sent
/// with a message its reader takes none for is closed then, so a peer
/// cannot fill the reader's descriptor table, nor hand the next message
/// that carries one a stale one.
pub struct Inbox {
    frames: Frames,
    fds: VecDeque<Arrived>,
    buf: Vec<u8>,
    /// Bytes read from the socket so far.
    received: u64,
    /// Where the message just read starts and ends in the stream.
    read_at: Option<Span>,
    /// Descriptors closed because no reader took them.
    strays: usize,
}

impl Default for Inbox {
    fn default() -> Self {
        Self { frames: Frames::default(), fds: VecDeque::new(), buf: vec![0; READ], received: 0, read_at: None, strays: 0 }
    }
}

/// Where a frame starts and ends in the stream.
type Span = (u64, u64);

/// Bytes of the length in front of every frame (as `wire::frame` writes it).
const LEN: usize = 4;

/// Whole frames off the socket, as [`wire::Frames`] reads them, but given
/// as their bytes: a reader that weighs a message before it reads it (the
/// daemon, a program's frame) takes them as they are.
#[derive(Default)]
struct Frames {
    buf: Vec<u8>,
    /// Where the next frame starts in `buf`.
    start: usize,
    /// Where `buf` starts in the stream.
    base: u64,
    /// A length over [`wire::MAX_FRAME`] came: the stream cannot go on.
    broken: Option<usize>,
}

impl Frames {
    fn push(&mut self, bytes: &[u8]) {
        if self.broken.is_some() {
            return;
        }
        if self.start > 0 && self.start >= self.buf.len() / 2 {
            self.buf.drain(..self.start);
            self.base += self.start as u64;
            self.start = 0;
        }
        self.buf.extend_from_slice(bytes);
    }

    /// The next whole frame's body and where the frame starts in the
    /// stream, if it has arrived; a length over [`wire::MAX_FRAME`] is
    /// refused before its body is kept, and every call after returns it again.
    fn next(&mut self) -> Option<Result<(Span, &[u8]), wire::Error>> {
        if let Some(len) = self.broken {
            return Some(Err(wire::Error::TooLong(len)));
        }
        let rest = &self.buf[self.start..];
        let head: [u8; LEN] = rest.get(..LEN)?.try_into().ok()?;
        let len = u32::from_le_bytes(head) as usize;
        if len > wire::MAX_FRAME {
            self.broken = Some(len);
            self.buf = Vec::new();
            self.start = 0;
            return Some(Err(wire::Error::TooLong(len)));
        }
        rest.get(LEN..LEN + len)?;
        let from = self.base + self.start as u64;
        let at = self.start + LEN;
        self.start = at + len;
        Some(Ok(((from, self.base + self.start as u64), &self.buf[at..at + len])))
    }
}

/// What one read of the socket brought.
#[derive(Debug, PartialEq, Eq)]
pub enum Filled {
    Bytes(usize),
    /// The other side closed the socket.
    Closed,
}

impl Inbox {
    /// Read what the socket has (`WouldBlock` when nothing yet).
    pub fn fill(&mut self, socket: BorrowedFd<'_>) -> io::Result<Filled> {
        // Up to four descriptors per read: one comes per window message,
        // and a read may take several messages at once.
        let mut space = [MaybeUninit::<u8>::uninit(); rustix::cmsg_space!(ScmRights(4))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let got = loop {
            match recvmsg(socket, &mut [IoSliceMut::new(&mut self.buf)], &mut control, RecvFlags::DONTWAIT | RecvFlags::CMSG_CLOEXEC) {
                Ok(got) => break got,
                Err(rustix::io::Errno::INTR) => continue,
                Err(err) => return Err(err.into()),
            }
        };
        let (from, to) = (self.received, self.received + got.bytes as u64);
        for msg in control.drain() {
            if let RecvAncillaryMessage::ScmRights(fds) = msg {
                self.fds.extend(fds.map(|fd| Arrived { from, to, fd }));
            }
        }
        if got.bytes == 0 {
            return Ok(Filled::Closed);
        }
        self.received = to;
        self.frames.push(&self.buf[..got.bytes]);
        Ok(Filled::Bytes(got.bytes))
    }

    /// The next whole message (see [`wire::Frames::read`]).
    pub fn read<T: DeserializeOwned>(&mut self) -> Option<Result<T, wire::Error>> {
        let read = match self.frames.next()? {
            Ok((from, body)) => {
                self.read_at = Some(from);
                wire::decode(body)
            }
            Err(err) => Err(err),
        };
        self.close_strays();
        Some(read)
    }

    /// The next whole message as its CBOR, not read: for a reader that
    /// weighs it first. `Some(Err)` only for a length over
    /// [`wire::MAX_FRAME`], after which the stream is over.
    pub fn read_bytes(&mut self) -> Option<Result<Vec<u8>, wire::Error>> {
        let read = match self.frames.next()? {
            Ok((from, body)) => {
                self.read_at = Some(from);
                Ok(body.to_vec())
            }
            Err(err) => Err(err),
        };
        self.close_strays();
        Some(read)
    }

    /// The descriptor that came with the message just read, if one did.
    pub fn take_fd(&mut self) -> Option<OwnedFd> {
        let (at, end) = self.read_at?;
        let first = self.fds.front()?;
        (first.from <= at && at < first.to && end >= first.to).then(|| self.fds.pop_front().map(|a| a.fd)).flatten()
    }

    /// Descriptors closed so far because the message they came with was
    /// read and none was taken for it: what a test of a sender counts.
    pub fn strays(&self) -> usize {
        self.strays
    }

    /// Close the descriptors that came before the message just read.
    fn close_strays(&mut self) {
        let Some((at, _)) = self.read_at else { return };
        while self.fds.front().is_some_and(|a| a.to <= at) {
            self.fds.pop_front();
            self.strays += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Mirror, ToDaemon};
    use nova_remote_protocol::surface::SurfaceId;
    use std::os::unix::net::UnixStream;

    #[test]
    fn frames_and_descriptors_arrive_in_order() {
        let (a, b) = UnixStream::pair().unwrap();
        a.set_nonblocking(true).unwrap();
        b.set_nonblocking(true).unwrap();
        let mut window = Mirror::create(2, 2).unwrap();
        window.pixels_mut().fill(9);
        let mut out = Outbox::default();
        let surface = ToDaemon::Surface { id: SurfaceId(1), width: 2, height: 2, scale: 1.0, opaque: false };
        out.push(&ToDaemon::Gone { id: SurfaceId(5) }, None).unwrap();
        out.push(&surface, Some(window.fd().try_clone_to_owned().unwrap())).unwrap();
        // A big message after, which the socket takes in parts.
        let model = ToDaemon::Model(vec![3; 1 << 20]);
        out.push(&model, None).unwrap();
        let mut inbox = Inbox::default();
        let mut got = Vec::new();
        while got.len() < 3 {
            out.flush(a.as_fd()).unwrap();
            match inbox.fill(b.as_fd()) {
                Ok(Filled::Bytes(_)) => {}
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                other => panic!("{other:?}"),
            }
            while let Some(msg) = inbox.read::<ToDaemon>() {
                let fd = inbox.take_fd();
                got.push((msg.unwrap(), fd));
            }
        }
        assert!(out.is_empty());
        let kinds: Vec<_> = got.iter().map(|(msg, fd)| (msg.clone(), fd.is_some())).collect();
        assert_eq!(kinds, [(ToDaemon::Gone { id: SurfaceId(5) }, false), (surface, true), (model, false)]);
        let theirs = Mirror::open(got[1].1.take().expect("the window's memory"), 2, 2).unwrap();
        assert_eq!(theirs.pixels(), &[9; 16]);
        assert!(inbox.take_fd().is_none());
        assert_eq!(inbox.strays(), 0);
        drop(a);
        assert_eq!(inbox.fill(b.as_fd()).unwrap(), Filled::Closed);
    }
}
