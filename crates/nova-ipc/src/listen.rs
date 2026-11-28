// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Owning the control socket: private to the user, one compositor per socket.

use std::{
    fs::{self, DirBuilder, Permissions},
    io,
    os::{
        fd::{AsFd, BorrowedFd},
        unix::{
            fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
};

/// The compositor's end of the control socket, non-blocking. Dropping it
/// removes the socket file.
#[derive(Debug)]
pub struct Listener {
    listener: UnixListener,
    path: PathBuf,
    /// Device and inode of the socket file we bound, to remove only our own.
    file: (u64, u64),
}

impl Listener {
    /// Listen on `path`; the socket is 0600. NovaOS's own folder (`…/nova`)
    /// is made if missing and kept private (0700, ours); a folder named by
    /// `NOVA_COMP_SOCKET` is the user's choice and left as it is. A socket
    /// left by a compositor that died is replaced; one that still accepts
    /// connections belongs to a running compositor and is never taken over.
    pub fn bind(path: &Path) -> io::Result<Listener> {
        let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        if dir.file_name().is_some_and(|n| n == "nova") {
            private_dir(dir)?;
        }
        match fs::symlink_metadata(path) {
            Ok(meta) if !meta.file_type().is_socket() => {
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} is not a socket", path.display())));
            }
            Ok(_) if UnixStream::connect(path).is_ok() => {
                return Err(io::Error::new(io::ErrorKind::AddrInUse, format!("another compositor listens on {}", path.display())));
            }
            Ok(_) => fs::remove_file(path)?,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        let listener = UnixListener::bind(path)?;
        fs::set_permissions(path, Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let meta = fs::symlink_metadata(path)?;
        Ok(Listener { listener, path: path.to_owned(), file: (meta.dev(), meta.ino()) })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A waiting client, non-blocking like the listener; `WouldBlock` when
    /// there is none.
    pub fn accept(&self) -> io::Result<UnixStream> {
        let (stream, _) = self.listener.accept()?;
        stream.set_nonblocking(true)?;
        Ok(stream)
    }
}

impl AsFd for Listener {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.listener.as_fd()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // Only our own file: never one another compositor bound since.
        if fs::symlink_metadata(&self.path).is_ok_and(|m| (m.dev(), m.ino()) == self.file) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Make `dir` and every folder from NovaOS's own (`…/nova`, the nearest
/// above it so named) down to it private, as [`Listener::bind`] keeps
/// `nova`: made if missing, ours, 0700. Without `nova` above it, `dir`
/// alone. The agent folder (`crate::agent_dir_in`) is made this way.
pub fn private_dirs(dir: &Path) -> io::Result<()> {
    let chain: Vec<&Path> = dir.ancestors().collect();
    let top = chain.iter().position(|d| d.file_name().is_some_and(|n| n == "nova")).unwrap_or(0);
    chain[..=top].iter().rev().try_for_each(|d| private_dir(d))
}

/// `dir` exists, is ours and only ours.
fn private_dir(dir: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let meta = fs::metadata(dir)?;
    if crate::path::own_uid().is_some_and(|uid| uid != meta.uid()) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} belongs to another user", dir.display())));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        fs::set_permissions(dir, Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-ipc-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn socket_and_folder_are_private() {
        let dir = scratch("private");
        let path = dir.join("nova/comp.sock");
        let listener = Listener::bind(&path).unwrap();
        assert_eq!(mode(&dir.join("nova")), 0o700);
        assert_eq!(mode(&path), 0o600);
        assert!(matches!(listener.accept(), Err(e) if e.kind() == io::ErrorKind::WouldBlock), "never blocks");
        let _client = UnixStream::connect(&path).unwrap();
        assert!(listener.accept().is_ok());
        drop(listener);
        assert!(!path.exists(), "the socket goes with the compositor");
        // A folder someone left open is closed again.
        fs::set_permissions(dir.join("nova"), Permissions::from_mode(0o755)).unwrap();
        let _listener = Listener::bind(&path).unwrap();
        assert_eq!(mode(&dir.join("nova")), 0o700);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_agent_folder_and_those_above_it_are_private() {
        let dir = scratch("agent");
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, Permissions::from_mode(0o755)).unwrap();
        let desk = dir.join("nova/agent/desk");
        private_dirs(&desk).unwrap();
        for d in ["nova", "nova/agent", "nova/agent/desk"] {
            assert_eq!(mode(&dir.join(d)), 0o700, "{d}");
        }
        assert_eq!(mode(&dir), 0o755, "above nova: the user's");
        // A folder someone opened up is closed again.
        fs::set_permissions(dir.join("nova/agent"), Permissions::from_mode(0o755)).unwrap();
        private_dirs(&desk).unwrap();
        assert_eq!(mode(&dir.join("nova/agent")), 0o700);
        // Without NovaOS's folder above it, only the folder itself.
        let plain = dir.join("plain/one");
        fs::create_dir_all(dir.join("plain")).unwrap();
        fs::set_permissions(dir.join("plain"), Permissions::from_mode(0o755)).unwrap();
        private_dirs(&plain).unwrap();
        assert_eq!((mode(&dir.join("plain")), mode(&plain)), (0o755, 0o700));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_socket_is_replaced_live_one_is_not() {
        let dir = scratch("stale");
        let path = dir.join("nova/comp.sock");
        let first = Listener::bind(&path).unwrap();
        let err = Listener::bind(&path).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AddrInUse, "a running compositor keeps its socket");
        assert!(UnixStream::connect(&path).is_ok());
        drop(first);
        // A compositor that crashed leaves its file behind, with nobody listening.
        drop(UnixListener::bind(&path).unwrap());
        assert!(path.exists() && UnixStream::connect(&path).is_err());
        let second = Listener::bind(&path).unwrap();
        assert!(UnixStream::connect(&path).is_ok());
        drop(second);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_of_the_users_choice_keeps_its_mode() {
        let dir = scratch("override");
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, Permissions::from_mode(0o755)).unwrap();
        let path = dir.join("my.sock");
        let _listener = Listener::bind(&path).unwrap();
        assert_eq!((mode(&dir), mode(&path)), (0o755, 0o600));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn other_files_are_left_alone() {
        let dir = scratch("file");
        let path = dir.join("nova/comp.sock");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "not a socket").unwrap();
        assert_eq!(Listener::bind(&path).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&path).unwrap(), "not a socket");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_replaced_socket_is_not_removed() {
        let dir = scratch("replaced");
        let path = dir.join("nova/comp.sock");
        let old = Listener::bind(&path).unwrap();
        // Someone removed our file and bound their own in its place.
        fs::remove_file(&path).unwrap();
        let new = Listener::bind(&path).unwrap();
        drop(old);
        assert!(path.exists(), "the newer socket stays");
        drop(new);
        assert!(!path.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
