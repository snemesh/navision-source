// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-keeper attach ID`: what runs in foot. It gives the session its tty
//! (the session writes the programs' output straight to it), gets the PTY
//! in return and writes the keys there itself, tells the session when foot
//! changes size, and ends with the program's status, which closes the
//! window. It sleeps in `poll` between keys. A new window's keys wait until
//! its size is the PTY's ([`SETTLE`]): a command typed at once runs at the
//! window's width, not at the one the session had before.

use crate::{
    serve::SETTLE,
    sys::{self, pollfd},
};
use nova_keep::{encode, Reply, Request};
use std::{
    io::{self, Write},
    os::{
        fd::{AsRawFd, OwnedFd, RawFd},
        unix::net::UnixStream,
    },
    sync::atomic::{AtomicI32, Ordering},
    time::Instant,
};

/// The exit status for this process.
pub fn run(id: u32) -> i32 {
    match attach(id) {
        Ok(status) => status,
        Err(e) => {
            eprintln!("nova-keeper: session {id}: {e}");
            1
        }
    }
}

fn attach(id: u32) -> io::Result<i32> {
    let tty = 0;
    if unsafe { libc::isatty(tty) } != 1 {
        return Err(io::Error::other("attach needs a terminal"));
    }
    // The session gets this terminal: only a session of this user's.
    let conn = nova_keep::connect(&nova_keep::checked_dir()?, id)?;
    let winch = winch_pipe()?;
    let _raw = sys::Raw::new(tty)?;
    sys::send_fd(&conn, &encode(&Request::Attach), tty)?;
    let mut said = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    let master = loop {
        let (n, fd) = sys::recv_fd(&conn, &mut buf)?;
        if n == 0 {
            return Err(io::Error::other("the session closed"));
        }
        said.extend_from_slice(&buf[..n]);
        if said.contains(&b'\n') {
            match fd {
                Some(fd) => break fd,
                None => return Err(io::Error::other(reply_text(&said))),
            }
        }
    };
    let first = said.iter().position(|&b| b == b'\n').unwrap_or(0);
    said.drain(..=first);
    conn.set_nonblocking(true)?;
    if let Some(status) = ending(&mut said) {
        return Ok(status);
    }
    keys(&conn, &master, &winch, &mut said, &mut buf)
}

/// Forward the keys until the session says the end.
fn keys(conn: &UnixStream, master: &OwnedFd, winch: &OwnedFd, said: &mut Vec<u8>, buf: &mut [u8]) -> io::Result<i32> {
    let mut sock = conn;
    // The PTY keeps the size of the window before until the session settles
    // this one's, and foot may have set it before our SIGWINCH handler was
    // there to hear it (#1310): keys wait in foot's tty until a size comes
    // or the session's settle time is over, then the PTY gets this one.
    let mut hold = Some(Instant::now() + SETTLE);
    loop {
        let keys_fd = if hold.is_some() { -1 } else { 0 };
        let mut fds = [pollfd(keys_fd, libc::POLLIN), pollfd(conn.as_raw_fd(), libc::POLLIN), pollfd(winch.as_raw_fd(), libc::POLLIN)];
        let timeout = hold.map_or(-1, |t| t.saturating_duration_since(Instant::now()).as_millis() as i32 + 1);
        sys::poll(&mut fds, timeout)?;
        // A new size before the keys that came with it: the session's PTY
        // takes it here (the programs get SIGWINCH at once), since the
        // session reads `Resize` in its own time and a key written first
        // would find the program at the old size. The pipe is read even
        // when poll did not say so: a resize just before the keys may wake
        // poll for the keys and run the handler only on its way out.
        let mut drain = [0u8; 64];
        let mut winched = false;
        while matches!(sys::read(winch.as_raw_fd(), &mut drain), Ok(n) if n > 0) {
            winched = true;
        }
        if winched {
            take_size(0, master);
            let _ = sock.write_all(&encode(&Request::Resize));
            hold = None;
        }
        if hold.is_some_and(|t| Instant::now() >= t) {
            take_size(0, master);
            hold = None;
        }
        if fds[0].revents != 0 {
            match sys::read(0, buf) {
                // foot is gone.
                Ok(0) => return Ok(0),
                Ok(n) => sys::write_all(master.as_raw_fd(), &buf[..n])?,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => return Ok(0),
            }
        }
        if fds[1].revents != 0 {
            match sys::read(conn.as_raw_fd(), buf) {
                // The session died without a word: nothing to show any more.
                Ok(0) => return Ok(1),
                Ok(n) => said.extend_from_slice(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => return Ok(1),
            }
            if let Some(status) = ending(said) {
                return Ok(status);
            }
        }
    }
}

/// The session's PTY takes the size of foot's `tty`, unless foot has none
/// yet (the session then keeps its own).
fn take_size(tty: RawFd, master: &OwnedFd) {
    match sys::winsize(tty) {
        Ok(ws) if ws.ws_col > 0 && ws.ws_row > 0 => {
            let _ = sys::set_winsize(master.as_raw_fd(), &ws);
        }
        _ => {}
    }
}

/// The status to leave with once the session says it is over.
fn ending(said: &mut Vec<u8>) -> Option<i32> {
    while let Some(end) = said.iter().position(|&b| b == b'\n') {
        let line: Vec<u8> = said.drain(..=end).collect();
        match nova_keep::decode::<Reply>(&line) {
            Ok(Reply::Exited { status }) => return Some(status),
            Ok(Reply::Detached) => return Some(0),
            _ => {}
        }
    }
    None
}

fn reply_text(line: &[u8]) -> String {
    match nova_keep::decode::<Reply>(line.split(|&b| b == b'\n').next().unwrap_or_default()) {
        Ok(Reply::Error { message }) => message,
        _ => String::from_utf8_lossy(line).trim().to_owned(),
    }
}

static WINCH: AtomicI32 = AtomicI32::new(-1);

extern "C" fn on_winch(_: libc::c_int) {
    let fd = WINCH.load(Ordering::Relaxed);
    if fd >= 0 {
        unsafe { libc::write(fd, b"!".as_ptr().cast(), 1) };
    }
}

/// A pipe that becomes readable when foot changes size (SIGWINCH).
fn winch_pipe() -> io::Result<OwnedFd> {
    let (r, w) = sys::pipe()?;
    let w: RawFd = std::os::fd::IntoRawFd::into_raw_fd(w);
    WINCH.store(w, Ordering::Relaxed);
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = on_winch as *const () as usize;
        sa.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut sa.sa_mask);
        sys::cvt(libc::sigaction(libc::SIGWINCH, &sa, std::ptr::null_mut()))?;
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_is_the_exit_or_another_terminal() {
        let mut said = b"{\"reply\":\"attached\"}\n{\"reply\":\"exited\",\"status\":5}\n".to_vec();
        assert_eq!(ending(&mut said), Some(5));
        assert_eq!(ending(&mut b"{\"reply\":\"detached\"}\n".to_vec()), Some(0));
        let mut half = b"{\"reply\":\"exi".to_vec();
        assert_eq!(ending(&mut half), None, "half a line waits for the rest");
        assert_eq!(half, b"{\"reply\":\"exi");
        assert_eq!(reply_text(b"{\"reply\":\"error\",\"message\":\"no such program\"}\n"), "no such program");
    }

    #[test]
    fn the_session_takes_the_windows_size_unless_it_has_none() {
        let size = |fd: &OwnedFd| sys::winsize(fd.as_raw_fd()).map(|w| (w.ws_row, w.ws_col)).unwrap();
        let ws = |ws_row, ws_col| libc::winsize { ws_row, ws_col, ws_xpixel: 0, ws_ypixel: 0 };
        let (foot, foot_tty) = crate::serve::child::open_pty().unwrap();
        let (session, _programs) = crate::serve::child::open_pty().unwrap();
        sys::set_winsize(session.as_raw_fd(), &ws(22, 64)).unwrap();
        sys::set_winsize(foot.as_raw_fd(), &ws(0, 0)).unwrap();
        take_size(foot_tty.as_raw_fd(), &session);
        assert_eq!(size(&session), (22, 64), "a window with no size yet leaves the session's");
        sys::set_winsize(foot.as_raw_fd(), &ws(27, 139)).unwrap();
        take_size(foot_tty.as_raw_fd(), &session);
        assert_eq!(size(&session), (27, 139), "the window's grid");
    }
}
