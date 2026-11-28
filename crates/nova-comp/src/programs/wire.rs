// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A Wayland client's connection as NovaOS keeps it: how many unsent events
//! it may hold for a client that reads late, and who was cut off and why.
//!
//! `wayland-backend` (the Rust server, as Smithay uses it) keeps a client's
//! unsent events in a buffer of 4 KiB by default. When the client's socket is
//! full and the buffer too, the next event cannot be written and the client is
//! killed (`DisconnectReason::ConnectionClosed`) — the same reason as a client
//! that hung up. Under a 1000 Hz mouse a client that misses ~0.3 s of reading
//! lost its connection, silently (#2095). [`limit`] raises the buffer as Mutter
//! and KWin do; [`Wire`] tells, when a client goes, whether it hung up or
//! NovaOS cut it while it still held the socket.

use smithay::reexports::wayland_server::{
    backend::{ClientId, DisconnectReason},
    Client, DisplayHandle,
};
use std::{
    os::{
        fd::{AsFd, AsRawFd, OwnedFd},
        unix::net::UnixStream,
    },
    sync::{Arc, Mutex},
};

/// The most unsent events NovaOS keeps for one client: 1 MiB.
///
/// Mutter 47 (`wl_display_set_default_max_buffer_size`, MR 3693) and KWin 6.2
/// (MR 5984) chose the same after clients were dropped at the 4 KiB default.
/// A pointer motion with its frame is ~28 bytes, so 1 MiB is ~37 000 events:
/// over 30 s of a 1000 Hz mouse, while one frame of a busy client is a few
/// hundred ms. The buffer grows only while a client lags (it starts at 4 KiB
/// and doubles), so a client that reads costs nothing more; a client that
/// stops reading for good still meets the limit and is cut off, its memory
/// bounded (CLAUDE.md, rule 2).
pub(crate) const CLIENT_BUFFER_MAX: usize = 1 << 20;

/// Every client inserted from now on may hold [`CLIENT_BUFFER_MAX`] of events,
/// Xwayland's and the sandboxes' too. Called once, before the first client.
pub(crate) fn limit(dh: &DisplayHandle) {
    // The Rust backend's buffer, not libwayland's: the `libwayland_1_23`
    // feature only unlocks the method (no libwayland-server is linked).
    dh.backend_handle().set_default_max_buffer_size(CLIENT_BUFFER_MAX);
}

/// Insert a client on `stream` with `data`, keeping a copy of its socket in
/// `data`'s [`Wire`] so its going can be told apart.
pub(crate) fn insert(dh: &mut DisplayHandle, stream: UnixStream, data: crate::state::ClientState) -> std::io::Result<Client> {
    let copy = stream.as_fd().try_clone_to_owned().ok();
    *data.wire.socket.lock().unwrap_or_else(|e| e.into_inner()) = copy;
    dh.insert_client(stream, Arc::new(data))
}

/// What NovaOS remembers of a client's connection to say who went and why.
#[derive(Default)]
pub struct Wire {
    /// A copy of the client's socket (taken at [`insert`]): the peer's pid,
    /// and whether the peer hung up. Closed as the client goes.
    socket: Mutex<Option<OwnedFd>>,
    /// The client's latest window app id, for the journal.
    app_id: Mutex<Option<String>>,
}

/// How a client's connection ended.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Ending {
    /// The program closed its socket (it quit or dropped the connection).
    HungUp,
    /// NovaOS closed it while the program still held its socket: its unsent
    /// events overflowed [`CLIENT_BUFFER_MAX`], or writing to it failed.
    Cut,
    /// The program broke the protocol.
    ProtocolError(String),
    /// Not known: no copy of the socket (a client NovaOS did not insert itself).
    Unknown,
}

impl Wire {
    /// The client named a window `app_id`.
    pub(crate) fn named(&self, app_id: &str) {
        *self.app_id.lock().unwrap_or_else(|e| e.into_inner()) = Some(app_id.to_owned());
    }

    /// The client went: say how in the journal, and close the copy of its socket.
    pub(crate) fn gone(&self, id: &ClientId, reason: &DisconnectReason) {
        let socket = self.socket.lock().unwrap_or_else(|e| e.into_inner()).take();
        let ending = ending(socket.as_ref(), reason);
        let pid = socket.as_ref().and_then(peer_pid);
        let program = pid.and_then(|pid| std::fs::read_to_string(format!("/proc/{pid}/comm")).ok());
        let program = program.as_deref().map(str::trim);
        let app_id = self.app_id.lock().unwrap_or_else(|e| e.into_inner()).clone();
        match ending {
            Ending::HungUp => tracing::debug!(client = ?id, ?pid, ?program, ?app_id, "client hung up"),
            Ending::Unknown => tracing::debug!(client = ?id, ?pid, ?program, ?app_id, "client disconnected"),
            Ending::Cut => tracing::warn!(
                client = ?id, ?pid, ?program, ?app_id, limit = CLIENT_BUFFER_MAX,
                "cut off a client that still holds its socket: it did not read its events (buffer full) or writing to it failed"
            ),
            Ending::ProtocolError(error) => tracing::warn!(client = ?id, ?pid, ?program, ?app_id, %error, "cut off a client: protocol error"),
        }
    }
}

/// How the connection on `socket` (NovaOS's copy) ended for `reason`.
fn ending(socket: Option<&OwnedFd>, reason: &DisconnectReason) -> Ending {
    if let DisconnectReason::ProtocolError(error) = reason {
        return Ending::ProtocolError(error.to_string());
    }
    let Some(socket) = socket else { return Ending::Unknown };
    if peer_hung_up(socket) { Ending::HungUp } else { Ending::Cut }
}

/// The peer closed its end: `POLLRDHUP`/`POLLHUP` on our copy, seen at once
/// (no wait) even with unread requests still queued.
fn peer_hung_up(socket: &OwnedFd) -> bool {
    let mut fd = libc::pollfd { fd: socket.as_raw_fd(), events: libc::POLLRDHUP, revents: 0 };
    // Safety: one valid pollfd, zero timeout.
    let ready = unsafe { libc::poll(&mut fd, 1, 0) };
    ready > 0 && fd.revents & (libc::POLLRDHUP | libc::POLLHUP | libc::POLLERR) != 0
}

/// The pid of the process at the other end of `socket` (`SO_PEERCRED`).
fn peer_pid(socket: &OwnedFd) -> Option<i32> {
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // Safety: `cred` is a ucred and `len` its size.
    let ok = unsafe { libc::getsockopt(socket.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut cred).cast(), &mut len) };
    (ok == 0 && cred.pid > 0).then_some(cred.pid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::reexports::wayland_server::Display;
    use std::io::{Read, Write};

    /// `wl_display.sync(new_id)` on the wire: object 1, opcode 0, 12 bytes.
    fn sync(new_id: u32) -> [u8; 12] {
        let mut msg = [0u8; 12];
        msg[0..4].copy_from_slice(&1u32.to_ne_bytes());
        msg[4..8].copy_from_slice(&(12u32 << 16).to_ne_bytes()); // size 12, opcode 0
        msg[8..12].copy_from_slice(&new_id.to_ne_bytes());
        msg
    }

    /// A client that sends requests but does not read for a while, as a
    /// window whose frame takes long, under events flushed every loop pass:
    /// each `wl_display.sync` answers with `wl_callback.done` and
    /// `wl_display.delete_id` (24 bytes), the size of a pointer motion and
    /// its frame. Returns whether the compositor kept the client.
    fn lagging_client_survives(limited: bool, passes: usize) -> bool {
        let mut display = Display::<()>::new().unwrap();
        if limited {
            limit(&display.handle());
        }
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        let mut dh = display.handle();
        let client = insert(&mut dh, ours, crate::state::ClientState::default()).unwrap();
        // Requests in small batches with a flush after each, as `after_dispatch`
        // flushes every pass: many small writes fill the socket long before
        // its byte count (each costs a whole skb), ~278 of them (#2095).
        for new_id in (2u32..).take(passes) {
            let msg = sync(new_id);
            if theirs.write_all(&msg).is_err() {
                return false;
            }
            display.dispatch_clients(&mut ()).unwrap();
            display.flush_clients().unwrap();
        }
        let alive = client.get_credentials(&display.handle()).is_ok();
        // A dead client's socket reads to its end; a live one still has events.
        theirs.set_nonblocking(true).unwrap();
        let mut buf = [0u8; 64];
        alive && !matches!(theirs.read(&mut buf), Ok(0))
    }

    #[test]
    fn a_client_that_reads_late_keeps_its_connection() {
        // ~1 s of a 1000 Hz pointer, a pass for each motion: over the 4 KiB
        // default plus what the socket takes, well under the limit.
        assert!(
            !lagging_client_survives(false, 1000),
            "the scenario must overflow wayland-backend's 4 KiB default, or it proves nothing"
        );
        assert!(
            lagging_client_survives(true, 1000),
            "a client that did not read for ~1 s of pointer motion lost its connection: \
             the compositor's buffer for a client is too small (#2095)"
        );
    }

    #[test]
    fn a_cut_client_is_told_from_one_that_hung_up() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let copy: OwnedFd = ours.into();
        assert_eq!(ending(Some(&copy), &DisconnectReason::ConnectionClosed), Ending::Cut, "the peer still holds its socket");
        assert_eq!(peer_pid(&copy), Some(std::process::id() as i32));
        drop(theirs);
        assert_eq!(ending(Some(&copy), &DisconnectReason::ConnectionClosed), Ending::HungUp, "the peer closed its socket");
        assert_eq!(ending(None, &DisconnectReason::ConnectionClosed), Ending::Unknown);
    }
}
