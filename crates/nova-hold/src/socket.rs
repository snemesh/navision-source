// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The session's Wayland socket, held for the whole session: made once,
//! as libwayland makes it (a `<name>.lock` file under `flock`, then the
//! socket, a stale one left by a dead compositor removed first), and handed
//! to every compositor this session starts. While one compositor is gone
//! and the next not yet up, clients that connect wait in the kernel's
//! queue instead of being refused — what `kwin_wayland_wrapper` does for
//! KWin (and `wl-restart` for wlroots compositors).

use std::{
    fs::{File, OpenOptions},
    io,
    os::{
        fd::{AsRawFd, RawFd},
        unix::net::UnixListener,
    },
    path::{Path, PathBuf},
};

/// A held socket: listening, and locked against a second holder.
#[derive(Debug)]
pub struct Held {
    listener: UnixListener,
    path: PathBuf,
    lock_path: PathBuf,
    /// The lock lasts as long as the file is open.
    _lock: File,
}

impl Held {
    /// Hold `name` in the runtime folder `dir`. Fails when another process
    /// holds it (a compositor of another session on the same name).
    pub fn new(dir: &Path, name: &str) -> io::Result<Self> {
        let path = dir.join(name);
        let lock_path = dir.join(format!("{name}.lock"));
        let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&lock_path)?;
        lock.try_lock().map_err(|err| io::Error::new(io::ErrorKind::AddrInUse, format!("{} is held by another process: {err}", lock_path.display())))?;
        // Ours now: a socket there is a dead compositor's.
        match std::fs::remove_file(&path) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
            _ => {}
        }
        let listener = UnixListener::bind(&path)?;
        Ok(Self { listener, path, lock_path, _lock: lock })
    }

    /// The listening socket's descriptor, for the compositor to accept on.
    pub fn fd(&self) -> RawFd {
        self.listener.as_raw_fd()
    }

    #[cfg(test)]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Held {
    /// The session is over: the socket and its lock go, as libwayland
    /// removes them when a display ends.
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_file(&self.lock_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-hold-socket-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_held_socket_takes_clients_while_nobody_accepts() {
        let d = dir("queue");
        let held = Held::new(&d, "wayland-t").unwrap();
        // Nothing accepts: the kernel keeps the connection until someone does.
        let client = UnixStream::connect(held.path());
        assert!(client.is_ok(), "{client:?}");
        drop(held);
        assert!(!d.join("wayland-t").exists() && !d.join("wayland-t.lock").exists(), "gone with the session");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn one_holder_at_a_time_and_a_dead_ones_socket_is_replaced() {
        let d = dir("lock");
        // A socket file nobody listens on, as a killed compositor leaves it.
        drop(UnixListener::bind(d.join("wayland-t")).unwrap());
        let held = Held::new(&d, "wayland-t").expect("a stale socket is no holder");
        let again = Held::new(&d, "wayland-t");
        assert_eq!(again.map(|_| ()).unwrap_err().kind(), io::ErrorKind::AddrInUse);
        assert!(UnixStream::connect(held.path()).is_ok(), "the second try left the socket alone");
        drop(held);
        let _ = std::fs::remove_dir_all(&d);
    }
}
