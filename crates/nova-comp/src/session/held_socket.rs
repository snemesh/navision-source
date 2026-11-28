// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Wayland socket the session's holder (`nova-hold`) handed over: a
//! listening socket it made once and keeps open across restarts, so that
//! clients coming back between one compositor and the next wait in the
//! kernel's queue rather than being refused. The compositor only accepts on
//! it; it neither binds nor removes the socket file, which is the holder's.
//!
//! Taken only from our own parent (`NOVA_HOLD_PID`): a nested NovaOS (the
//! «Стенд», a headless check) inherits the session's environment but not
//! the descriptor, and binds a socket of its own.

use smithay::reexports::rustix::{
    fs::{fstat, FileType},
    io::{fcntl_setfd, FdFlags},
    net::sockopt,
};
use std::os::{
    fd::{BorrowedFd, FromRawFd, RawFd},
    unix::net::UnixListener,
};

/// The descriptor the holder named, if our parent is that holder.
fn named(fd: Option<&str>, holder: Option<&str>, parent: u32) -> Option<RawFd> {
    let holder: u32 = holder?.parse().ok()?;
    let fd: RawFd = fd?.parse().ok()?;
    (holder == parent && fd > 2).then_some(fd)
}

/// The held socket, ready to accept on without blocking; `None` without a
/// holder, or when what it names is not a listening socket.
pub fn take() -> Option<UnixListener> {
    let parent = std::os::unix::process::parent_id();
    let fd = named(std::env::var("NOVA_WAYLAND_FD").ok().as_deref(), std::env::var("NOVA_HOLD_PID").ok().as_deref(), parent)?;
    // SAFETY: only looked at here; owned below once it proves a listening socket.
    let borrowed = unsafe { BorrowedFd::borrow_raw(fd) };
    let socket = fstat(borrowed).is_ok_and(|st| FileType::from_raw_mode(st.st_mode) == FileType::Socket);
    if !socket || !sockopt::socket_acceptconn(borrowed).unwrap_or(false) {
        tracing::warn!(fd, "the holder's socket is not a listening socket: binding one of our own");
        return None;
    }
    // What this compositor starts must not inherit the session's socket.
    if let Err(err) = fcntl_setfd(borrowed, FdFlags::CLOEXEC) {
        tracing::warn!(%err, "cannot keep the held socket from children");
    }
    // SAFETY: a listening socket the holder handed to us alone; nothing else owns it.
    let listener = unsafe { UnixListener::from_raw_fd(fd) };
    if let Err(err) = listener.set_nonblocking(true) {
        tracing::warn!(%err, "the held socket cannot be made non-blocking: binding one of our own");
        return None;
    }
    Some(listener)
}

#[cfg(test)]
mod tests {
    use super::named;

    #[test]
    fn only_our_own_holder_hands_a_socket() {
        assert_eq!(named(Some("5"), Some("100"), 100), Some(5));
        assert_eq!(named(Some("5"), Some("100"), 200), None, "a nested NovaOS sees the session's variables, not its socket");
        assert_eq!(named(Some("5"), None, 100), None);
        assert_eq!(named(None, Some("100"), 100), None);
        assert_eq!(named(Some("x"), Some("100"), 100), None);
        assert_eq!(named(Some("1"), Some("100"), 100), None, "never stdin, stdout or stderr");
    }
}
