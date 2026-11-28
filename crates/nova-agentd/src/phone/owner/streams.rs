// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The `Streams` port on real sockets (P5): each admitted connection's byte stream (the owner's end of the relay's
//! socketpair, `docs/phone/b2-relay.md`) is registered under its binding THROUGH the gate, every write of it goes
//! through the gate one nonblocking `send` at a time, and a cut shuts the covered sockets down. Order of a revoke:
//! `Cutoff::apply` marks the cut under the view's lock (every token of the binding fails from then on, so no send
//! starts after it) → `Sockets::cut` shuts the sockets down (a writer waiting for room in `poll` wakes, asks the gate
//! again and is refused) → settled → acknowledged. Registration through the gate closes the other window: a stream
//! registered with a token from before the cut is refused, so no socket escapes the shutdown.
use super::{cutoff::{CutFailed, Streams}, feed::Cut, gate::{Gate, Release}};
use nova_phone::app::Binding;
use std::{collections::BTreeMap, io, net::Shutdown, os::{fd::AsRawFd, unix::net::UnixStream}, sync::{Arc, Mutex}};

/// The live streams by binding: what a cut has to end.
#[derive(Clone, Default)]
pub(crate) struct Sockets(Arc<Mutex<BTreeMap<Binding, Live>>>);

/// The live streams of one binding by connection id.
type Live = BTreeMap<u64, Arc<UnixStream>>;

#[derive(Debug)]
pub(crate) enum WriteError {
    /// The gate refused: the binding was cut (or the view is stale) since the release.
    Refused,
    Io(io::Error),
}

impl std::fmt::Display for WriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Refused => f.write_str("refused: the binding was cut"), Self::Io(e) => write!(f, "stream: {e}") }
    }
}

impl Sockets {
    /// Registers connection `id` of `release`'s binding, under the gate: refused if the binding was cut since.
    pub fn register(&self, gate: &Gate, release: &Release, id: u64, socket: Arc<UnixStream>) -> Result<Writer, WriteError> {
        // An id already live is refused, never replaced: a replaced socket would escape the cut's shutdown while its
        // writer still waits in poll (review 584).
        let added = gate.send(release, || self.0.lock().map(|mut all| {
            let live = all.entry(release.binding().clone()).or_default();
            match live.entry(id) {
                std::collections::btree_map::Entry::Occupied(_) => false,
                std::collections::btree_map::Entry::Vacant(slot) => { slot.insert(socket.clone()); true }
            }
        })).map_err(|_| WriteError::Refused)?.map_err(|_| WriteError::Io(io::Error::other("sockets poisoned")))?;
        if !added { return Err(WriteError::Io(io::Error::other(format!("connection {id} is already live")))); }
        Ok(Writer { gate: gate.clone(), release: release.clone(), id, socket, #[cfg(test)] blocked: None })
    }

    /// `writer`'s connection ended by itself: removes exactly its socket, never another registered under the same id.
    pub fn gone(&self, writer: &Writer) {
        if let Ok(mut all) = self.0.lock() {
            let binding = writer.release.binding();
            if let Some(live) = all.get_mut(binding) {
                if live.get(&writer.id).is_some_and(|s| Arc::ptr_eq(s, &writer.socket)) { live.remove(&writer.id); }
                if live.is_empty() { all.remove(binding); }
            }
        }
    }

    /// Live streams (for the owner's log and the tests).
    pub fn count(&self) -> usize { self.0.lock().map_or(0, |all| all.values().map(Live::len).sum()) }
}

impl Streams for Sockets {
    /// Shuts every covered socket down. A socket that cannot be shut down stays registered and the cut stays owed.
    fn cut(&mut self, cut: &Cut) -> Result<(), CutFailed> {
        let mut all = self.0.lock().map_err(|_| CutFailed)?;
        let mut failed = false;
        for (_, of) in all.iter_mut().filter(|(b, _)| cut.covers(b)) {
            of.retain(|id, socket| match socket.shutdown(Shutdown::Both) {
                Ok(()) => false,
                Err(e) if e.kind() == io::ErrorKind::NotConnected => false,
                Err(e) => { tracing::warn!("phone owner: shutdown of stream {id} of a cut binding failed: {e}"); failed = true; true }
            });
        }
        all.retain(|_, of| !of.is_empty());
        if failed { Err(CutFailed) } else { Ok(()) }
    }
}

/// Writes one stream: each `send` is one effect under the gate (`MSG_DONTWAIT`); room is awaited in `poll` OUTSIDE it.
pub(crate) struct Writer {
    gate: Gate,
    release: Release,
    id: u64,
    socket: Arc<UnixStream>,
    /// Test signal: the writer met EAGAIN and is about to wait outside the gate.
    #[cfg(test)]
    pub(super) blocked: Option<std::sync::mpsc::Sender<()>>,
}

impl Writer {
    /// Writes all of `bytes`, continuing a partial send from its offset. Ends refused the moment the binding is cut.
    pub fn write(&mut self, mut bytes: &[u8]) -> Result<(), WriteError> {
        while !bytes.is_empty() {
            let fd = self.socket.as_raw_fd();
            let sent = self.gate.send(&self.release, || {
                // SAFETY: a live socket and a valid borrowed slice; the flags affect only this call, which never blocks.
                let n = unsafe { libc::send(fd, bytes.as_ptr().cast(), bytes.len(), libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL) };
                if n < 0 { Err(io::Error::last_os_error()) } else { Ok(n as usize) }
            }).map_err(|_| WriteError::Refused)?;
            match sent {
                Ok(0) => return Err(WriteError::Io(io::ErrorKind::WriteZero.into())),
                Ok(n) => bytes = &bytes[n..],
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    #[cfg(test)]
                    if let Some(signal) = self.blocked.take() { let _ = signal.send(()); }
                    self.wait_writable()?;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(WriteError::Io(e)),
            }
        }
        Ok(())
    }

    /// Waits for room without a deadline: the reader's progress or a cut's shutdown wakes it — a slow phone is not an
    /// error, and a revoke never waits for this writer (the gate already refuses it).
    fn wait_writable(&self) -> Result<(), WriteError> {
        let mut fd = libc::pollfd { fd: self.socket.as_raw_fd(), events: libc::POLLOUT, revents: 0 };
        // SAFETY: one initialized pollfd.
        if unsafe { libc::poll(&mut fd, 1, -1) } < 0 {
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::Interrupted { return Err(WriteError::Io(e)); }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "streams_tests.rs"]
mod tests;
