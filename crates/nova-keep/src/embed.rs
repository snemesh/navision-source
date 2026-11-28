// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A terminal drawn inside an app (Помощник's «Терминал») as a client of a
//! session, in foot's place: it makes a PTY of its own, hands the session
//! its slave as the terminal's tty — so the session writes the programs'
//! output there unchanged, exactly as to foot — and reads the master. The
//! session's own PTY comes back for the keys. The protocol is foot's
//! (`Attach`, `Resize`, `Exited`, `Detached`): nothing in the keeper knows
//! the difference.

use crate::{decode, encode, fds, Reply, Request, ANSWER_WAIT};
use std::{
    ffi::OsString,
    io::{self, Write},
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::net::UnixStream,
    },
    path::Path,
    process::{Command, Stdio},
};

/// A session shown by this process.
pub struct Attached {
    /// The session's socket: it says `Exited` or `Detached` here, the
    /// client says `Resize`.
    pub conn: UnixStream,
    /// The master of this client's own PTY: the programs' output comes
    /// out of it. It reads EOF/EIO once the session lets the client go.
    pub screen: OwnedFd,
    /// The session's PTY: keys and the terminal's answers go in here.
    pub keys: OwnedFd,
}

/// Show session `id` of `dir` in a terminal of `cols`×`rows`.
pub fn attach(dir: &Path, id: u32, cols: u16, rows: u16) -> io::Result<Attached> {
    let (screen, tty) = fds::open_pty()?;
    raw(&tty)?;
    set_size(&screen, cols, rows)?;
    let conn = crate::connect(dir, id)?;
    // The session answers an attach at once (its pump takes it): silence
    // this long means it hangs, and the caller says so.
    conn.set_read_timeout(Some(ANSWER_WAIT))?;
    fds::send_fd(&conn, &encode(&Request::Attach), tty.as_raw_fd())?;
    // The session keeps its own open of the tty; ours closes, so the
    // master reads the end once the session lets this client go.
    drop(tty);
    let mut said = Vec::new();
    let mut buf = [0u8; 1024];
    let keys = loop {
        let (n, fd) = fds::recv_fd(&conn, &mut buf).map_err(|e| match e.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => io::Error::new(io::ErrorKind::TimedOut, format!("terminal session {id} did not answer the attach in {} s", ANSWER_WAIT.as_secs())),
            _ => e,
        })?;
        if n == 0 {
            return Err(io::Error::other(format!("terminal session {id} closed")));
        }
        said.extend_from_slice(&buf[..n]);
        if let Some(end) = said.iter().position(|&b| b == b'\n') {
            match (decode::<Reply>(&said[..end]), fd) {
                (Ok(Reply::Attached), Some(fd)) => break fd,
                (Ok(Reply::Error { message }), _) => return Err(io::Error::other(message)),
                (other, _) => return Err(io::Error::other(format!("terminal session {id}: unexpected answer {other:?}"))),
            }
        }
    };
    // Attached: from now on the socket carries the session's output, which
    // may be silent for hours (a quiet shell), so it blocks again — the
    // [`ANSWER_WAIT`] above was for the attach answer only.
    conn.set_read_timeout(None)?;
    Ok(Attached { conn, screen, keys })
}

impl Attached {
    /// The terminal is `cols`×`rows` now. The session's PTY takes the size
    /// here, before the next key (the programs get SIGWINCH at once): the
    /// session reads `Resize` in its own time, and a key that went straight
    /// to [`Self::keys`] would find the program at the old size. The
    /// session then resizes its copy of the screen.
    pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        set_size(&self.screen, cols, rows)?;
        set_size(&self.keys, cols, rows)?;
        (&self.conn).write_all(&encode(&Request::Resize))
    }
}

/// What the session said on its socket, line by line: the status when it
/// is over (`Exited`), `Some(None)` when another terminal took it.
pub fn ending(said: &mut Vec<u8>) -> Option<Option<i32>> {
    while let Some(end) = said.iter().position(|&b| b == b'\n') {
        let line: Vec<u8> = said.drain(..=end).collect();
        match decode::<Reply>(&line) {
            Ok(Reply::Exited { status }) => return Some(Some(status)),
            Ok(Reply::Detached) => return Some(None),
            _ => {}
        }
    }
    None
}

/// Start a session of `owner` in the sessions' folder `dir`, running
/// `argv` (a login shell when empty) in `cwd` with the keeper at `exe`;
/// its id. Waits for the keeper to say the session listens, which it does
/// at once; a keeper that cannot start it says why.
pub fn spawn(exe: &Path, dir: &Path, owner: &str, cwd: &Path, argv: &[OsString]) -> io::Result<u32> {
    let mut cmd = Command::new(exe);
    cmd.env("NOVA_KEEP_DIR", dir).env_remove(crate::SESSION_ENV).arg("new").arg("--owner").arg(owner).arg("--cwd").arg(cwd);
    if !argv.is_empty() {
        cmd.arg("--").args(argv);
    }
    let out = cmd.stdin(Stdio::null()).stderr(Stdio::piped()).output()?;
    let text = String::from_utf8_lossy(&out.stdout);
    match text.trim().parse() {
        Ok(id) if out.status.success() => Ok(id),
        _ => Err(io::Error::other(format!("{}: {}", exe.display(), String::from_utf8_lossy(&out.stderr).trim()))),
    }
}

/// The terminal's tty in raw mode: the session's bytes pass it unchanged
/// (no CR added to LF, no echo of what the session writes back).
fn raw(tty: &OwnedFd) -> io::Result<()> {
    // SAFETY: termios calls on a descriptor this function borrows.
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(tty.as_raw_fd(), &mut t) < 0 {
            return Err(io::Error::last_os_error());
        }
        libc::cfmakeraw(&mut t);
        if libc::tcsetattr(tty.as_raw_fd(), libc::TCSANOW, &t) < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

fn set_size(master: &OwnedFd, cols: u16, rows: u16) -> io::Result<()> {
    let ws = libc::winsize { ws_row: rows.max(1), ws_col: cols.max(1), ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: TIOCSWINSZ reads a winsize this function owns.
    if unsafe { libc::ioctl(master.as_raw_fd(), libc::TIOCSWINSZ, &ws) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_is_the_exit_or_another_terminal() {
        let mut said = b"{\"reply\":\"exited\",\"status\":5}\n".to_vec();
        assert_eq!(ending(&mut said), Some(Some(5)));
        assert_eq!(ending(&mut b"{\"reply\":\"detached\"}\n".to_vec()), Some(None));
        let mut half = b"{\"reply\":\"exi".to_vec();
        assert_eq!(ending(&mut half), None, "half a line waits for the rest");
        assert_eq!(half, b"{\"reply\":\"exi");
    }

    #[test]
    fn the_tty_passes_bytes_unchanged() {
        use std::io::Read;
        let (master, tty) = fds::open_pty().unwrap();
        raw(&tty).unwrap();
        std::fs::File::from(tty.try_clone().unwrap()).write_all(b"a\nb\x1b[31m").unwrap();
        let mut got = [0u8; 8];
        std::fs::File::from(master).read_exact(&mut got).unwrap();
        assert_eq!(&got, b"a\nb\x1b[31m", "no CR before the LF");
    }
}
