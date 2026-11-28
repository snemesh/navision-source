// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's own X display: its lock file, sockets and cookie, and the
//! `DISPLAY` it announces to the session.

use super::auth::XAuth;
use std::{
    io::{self, Read, Write},
    os::{
        linux::net::SocketAddrExt,
        unix::net::{SocketAddr, UnixListener},
    },
    path::{Path, PathBuf},
};

/// Display numbers tried for NovaOS's X display, from the first free one.
pub(super) const DISPLAYS: std::ops::Range<u32> = 0..33;

/// The X display NovaOS serves: its lock file and its sockets, held for as
/// long as the compositor runs.
pub(super) struct XDisplay {
    pub(super) number: u32,
    /// Listening: the abstract socket (which X clients try first) and the
    /// one in `.X11-unix` (for clients in another network namespace).
    pub(super) sockets: Vec<UnixListener>,
    lock: PathBuf,
    path: PathBuf,
    /// The real Xwayland.
    pub(super) xwayland: PathBuf,
    /// Who may connect ([`super::auth`]).
    pub(super) auth: XAuth,
}

impl XDisplay {
    /// The first display in `numbers` that no X server holds, under `root`
    /// (`/tmp` but in tests): its lock file as X servers make it, then its
    /// sockets, then its cookie in `runtime` (the session's runtime folder).
    pub(super) fn bind(root: &Path, numbers: std::ops::Range<u32>, xwayland: PathBuf, runtime: &Path) -> io::Result<Self> {
        let dir = root.join(".X11-unix");
        for number in numbers {
            let lock = root.join(format!(".X{number}-lock"));
            if !take_lock(&lock)? {
                continue;
            }
            let path = dir.join(format!("X{number}"));
            match listen(&path) {
                Ok(sockets) => {
                    let auth = XAuth::create(runtime, number).inspect_err(|_| {
                        let _ = std::fs::remove_file(&path);
                        let _ = std::fs::remove_file(&lock);
                    })?;
                    return Ok(Self { number, sockets, lock, path, xwayland, auth });
                }
                Err(err) => {
                    tracing::debug!(%err, number, "X display is taken");
                    let _ = std::fs::remove_file(&lock);
                }
            }
        }
        Err(io::Error::new(io::ErrorKind::AddrInUse, "every X display is taken"))
    }

    /// Accept and close every client waiting, so it fails now instead of
    /// waiting for an Xwayland that does not come.
    pub(super) fn refuse_waiting(&self) {
        for socket in &self.sockets {
            while socket.accept().is_ok() {}
        }
    }
}

impl Drop for XDisplay {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_file(&self.lock);
    }
}

/// Take an X lock file, as X servers do: create it with our pid, or take
/// it over from a process that no longer exists. `false`: held by another.
fn take_lock(lock: &Path) -> io::Result<bool> {
    for _ in 0..2 {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(lock) {
            Ok(mut file) => {
                file.write_all(format!("{:>10}\n", std::process::id()).as_bytes())?;
                return Ok(true);
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                let mut pid = String::new();
                let owner = std::fs::File::open(lock).and_then(|mut f| f.read_to_string(&mut pid)).ok().and(pid.trim().parse::<i32>().ok());
                let alive = owner.is_some_and(|pid| Path::new(&format!("/proc/{pid}")).exists());
                if alive || owner.is_none() || std::fs::remove_file(lock).is_err() {
                    return Ok(false);
                }
            }
            Err(err) => return Err(err),
        }
    }
    Ok(false)
}

/// The sockets of a display whose lock we hold: abstract and at `path`.
fn listen(path: &Path) -> io::Result<Vec<UnixListener>> {
    let name = path.as_os_str().as_encoded_bytes();
    let abstract_socket = UnixListener::bind_addr(&SocketAddr::from_abstract_name(name)?)?;
    let mut sockets = vec![abstract_socket];
    // A socket left by a server that died; the lock says it is ours now.
    let _ = std::fs::remove_file(path);
    match UnixListener::bind(path) {
        Ok(socket) => sockets.push(socket),
        Err(err) => tracing::warn!(%err, path = %path.display(), "X11 apps reach this display only through its abstract socket"),
    }
    for socket in &sockets {
        socket.set_nonblocking(true)?;
    }
    Ok(sockets)
}

/// Put `DISPLAY` and `XAUTHORITY` into the user's systemd and D-Bus
/// activation environment, for apps those start (the same way the scripts
/// export `WAYLAND_DISPLAY`).
pub(super) fn export_display(name: &str, xauthority: &Path) {
    crate::programs::launch::export_to_session(&[format!("DISPLAY={name}"), format!("XAUTHORITY={}", xauthority.display())]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-x11-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".X11-unix")).unwrap();
        dir
    }

    #[test]
    fn a_display_is_taken_from_the_first_free_number_and_given_back() {
        let root = root("bind");
        // :0 is held by a live process (this one); :1 by one that is gone.
        std::fs::write(root.join(".X0-lock"), format!("{:>10}\n", std::process::id())).unwrap();
        std::fs::write(root.join(".X1-lock"), format!("{:>10}\n", i32::MAX)).unwrap();
        let display = XDisplay::bind(&root, 0..4, "Xwayland".into(), &root).unwrap();
        assert_eq!(display.number, 1, "a stale lock is taken over");
        assert_eq!(display.sockets.len(), 2, "abstract and in .X11-unix");
        assert!(root.join(".X11-unix/X1").exists());
        assert!(root.join("nova/xauth/X1").exists(), "with its cookie");
        let lock = std::fs::read_to_string(root.join(".X1-lock")).unwrap();
        assert_eq!(lock.trim().parse::<u32>().unwrap(), std::process::id());
        let next = XDisplay::bind(&root, 0..4, "Xwayland".into(), &root).unwrap();
        assert_eq!(next.number, 2);
        drop(display);
        assert!(!root.join(".X1-lock").exists() && !root.join(".X11-unix/X1").exists(), "given back on drop");
        assert!(!root.join("nova/xauth/X1").exists() && root.join("nova/xauth/X2").exists());
        drop(next);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn waiting_clients_are_refused_when_xwayland_fails() {
        let root = root("refuse");
        let display = XDisplay::bind(&root, 0..1, "Xwayland".into(), &root).unwrap();
        let mut client = std::os::unix::net::UnixStream::connect(root.join(".X11-unix/X0")).unwrap();
        display.refuse_waiting();
        let mut buf = [0u8; 1];
        assert_eq!(client.read(&mut buf).unwrap(), 0, "the client sees the connection end");
        drop(display);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
