// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sessions' folder and sockets: where they are, and that they are the
//! user's own. Attaching hands a session the terminal's tty and gets its
//! PTY back, so a folder another user made first (without
//! `XDG_RUNTIME_DIR` it lies in the shared /tmp) is refused, and so is a
//! socket whose other end runs as another user.

use std::{
    ffi::{CString, OsString},
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::{ffi::OsStrExt, net::UnixStream},
    },
    path::{Path, PathBuf},
};

/// Where the sessions' sockets are: `$NOVA_KEEP_DIR` (tests, the agent
/// desk), else `$XDG_RUNTIME_DIR/nova/keep`, which lives as long as the
/// user's login, else `/tmp/nova-<uid>/nova/keep`. Not checked: see
/// [`make_dir`] and [`checked_dir`].
pub fn dir() -> PathBuf {
    here().path()
}

/// The folder, its missing levels made closed to everyone else; an error
/// when a level of ours is not the user's own. For the session that
/// listens in it.
pub fn make_dir() -> io::Result<PathBuf> {
    here().open(uid(), true)
}

/// The folder, checked as [`make_dir`] checks it but never made: for a
/// client, before it connects.
pub fn checked_dir() -> io::Result<PathBuf> {
    here().open(uid(), false)
}

/// Connect to session `id` in `dir`; a listener of another user is refused.
pub fn connect(dir: &Path, id: u32) -> io::Result<UnixStream> {
    let conn = UnixStream::connect(crate::socket(dir, id))?;
    if !trusted(peer_uid(&conn)?) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("session {id}: its socket is another user's")));
    }
    Ok(conn)
}

/// The user of the process at the other end of `conn` (`SO_PEERCRED`).
pub fn peer_uid(conn: &UnixStream) -> io::Result<u32> {
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `cred` and `len` describe a writable `ucred` of its own size.
    let ret = unsafe { libc::getsockopt(conn.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len) };
    if ret < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(cred.uid)
}

/// A peer this user may deal with: itself, or root (who can anyway).
pub fn trusted(peer: u32) -> bool {
    peer == uid() || peer == 0
}

fn uid() -> u32 {
    // SAFETY: getuid(2) cannot fail.
    unsafe { libc::getuid() }
}

/// A folder taken as it is, and the levels below it that are ours.
#[derive(Debug, PartialEq)]
struct Place {
    root: PathBuf,
    ours: Vec<OsString>,
}

fn here() -> Place {
    place(std::env::var_os("NOVA_KEEP_DIR"), std::env::var_os("XDG_RUNTIME_DIR"), &std::env::temp_dir(), uid())
}

fn place(keep: Option<OsString>, runtime: Option<OsString>, tmp: &Path, uid: u32) -> Place {
    if let Some(keep) = keep.filter(|k| !k.is_empty()).map(PathBuf::from) {
        // Whoever named it chose where it lies; the folder itself is ours.
        return match keep.file_name() {
            Some(name) => Place { root: keep.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf(), ours: vec![name.to_os_string()] },
            None => Place { root: keep, ours: Vec::new() },
        };
    }
    match runtime.filter(|r| !r.is_empty()) {
        // The login's own folder, closed to everyone else by the system.
        Some(runtime) => Place { root: runtime.into(), ours: vec!["nova".into(), "keep".into()] },
        None => Place { root: tmp.to_path_buf(), ours: vec![format!("nova-{uid}").into(), "nova".into(), "keep".into()] },
    }
}

impl Place {
    fn path(&self) -> PathBuf {
        let mut path = self.root.clone();
        path.extend(&self.ours);
        path
    }

    /// Go down from the root one level at a time, each opened in the one
    /// above without following links, so no level can be swapped on the
    /// way. Every level of ours must be a folder of `uid` that nobody else
    /// can write in; missing ones are made (0700) when `make`.
    fn open(&self, uid: u32, make: bool) -> io::Result<PathBuf> {
        let at = |path: &Path, e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", path.display()));
        if make {
            std::fs::create_dir_all(&self.root).map_err(|e| at(&self.root, e))?;
        }
        let mut fd = open_at(libc::AT_FDCWD, &self.root, libc::O_DIRECTORY).map_err(|e| at(&self.root, e))?;
        let mut path = self.root.clone();
        for name in &self.ours {
            path.push(name);
            if make {
                let c = cstr(Path::new(name))?;
                // SAFETY: `fd` is an open folder and `c` a name in it.
                if unsafe { libc::mkdirat(fd.as_raw_fd(), c.as_ptr(), 0o700) } < 0 {
                    let e = io::Error::last_os_error();
                    if e.kind() != io::ErrorKind::AlreadyExists {
                        return Err(at(&path, e));
                    }
                }
            }
            fd = match open_at(fd.as_raw_fd(), Path::new(name), libc::O_DIRECTORY | libc::O_NOFOLLOW) {
                Ok(next) => next,
                Err(e) if matches!(e.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR)) => return Err(refused(&path, "is not a folder (a link or a file)")),
                Err(e) => return Err(at(&path, e)),
            };
            let st = fstat(fd.as_raw_fd())?;
            if st.st_uid != uid {
                return Err(refused(&path, &format!("belongs to another user (uid {})", st.st_uid)));
            }
            if st.st_mode & 0o022 != 0 {
                return Err(refused(&path, "can be written by other users"));
            }
        }
        if make && !self.ours.is_empty() {
            // The sockets' own folder: closed to everyone else.
            // SAFETY: `fd` is the open folder of ours, checked above.
            if unsafe { libc::fchmod(fd.as_raw_fd(), 0o700) } < 0 {
                return Err(at(&path, io::Error::last_os_error()));
            }
        }
        Ok(path)
    }
}

fn refused(path: &Path, why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, format!("{} {why}: terminal sessions are not kept there (remove it, or set XDG_RUNTIME_DIR)", path.display()))
}

fn cstr(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_bytes()).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))
}

fn open_at(dir: RawFd, path: &Path, flags: libc::c_int) -> io::Result<OwnedFd> {
    let c = cstr(path)?;
    // SAFETY: `c` is a valid C string; the descriptor returned is ours.
    let fd = unsafe { libc::openat(dir, c.as_ptr(), flags | libc::O_RDONLY | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn fstat(fd: RawFd) -> io::Result<libc::stat> {
    // SAFETY: an all-zero `stat` is valid, and fstat(2) fills it.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd, &mut st) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(st)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    /// A root of its own for one test (tests run side by side).
    fn root(test: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("nova-keep-folder-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir(&root).unwrap();
        root
    }

    fn ours(root: &Path) -> Place {
        Place { root: root.to_path_buf(), ours: vec!["nova-1000".into(), "nova".into(), "keep".into()] }
    }

    #[test]
    fn the_folder_is_where_the_environment_says() {
        let tmp = Path::new("/tmp");
        let p = |keep: Option<&str>, runtime: Option<&str>| place(keep.map(Into::into), runtime.map(Into::into), tmp, 1000);
        assert_eq!(p(None, Some("/run/user/1000")).path(), Path::new("/run/user/1000/nova/keep"));
        assert_eq!(p(None, None).path(), Path::new("/tmp/nova-1000/nova/keep"));
        assert_eq!(p(None, None).ours.len(), 3, "in /tmp every level is ours to check");
        assert_eq!(p(None, Some("")).path(), Path::new("/tmp/nova-1000/nova/keep"), "an empty runtime folder is none");
        assert_eq!(p(Some("/run/user/1000/nova/keep-agent"), Some("/x")), Place { root: "/run/user/1000/nova".into(), ours: vec!["keep-agent".into()] });
        assert_eq!(p(Some("keep"), None).path(), Path::new("./keep"));
    }

    #[test]
    fn levels_are_made_closed_and_taken_again() {
        let root = root("made");
        let place = ours(&root);
        let me = uid();
        assert_eq!(place.open(me, false).unwrap_err().kind(), io::ErrorKind::NotFound, "a client makes nothing");
        assert_eq!(place.open(me, true).unwrap(), root.join("nova-1000/nova/keep"));
        for level in ["nova-1000", "nova-1000/nova", "nova-1000/nova/keep"] {
            assert_eq!(std::fs::metadata(root.join(level)).unwrap().mode() & 0o777, 0o700, "{level}");
        }
        place.open(me, true).expect("made before by us: taken");
        place.open(me, false).expect("and a client takes it");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_level_others_can_write_in_is_refused() {
        let root = root("open");
        std::fs::create_dir(root.join("nova-1000")).unwrap();
        std::fs::set_permissions(root.join("nova-1000"), std::fs::Permissions::from_mode(0o777)).unwrap();
        let place = ours(&root);
        for make in [true, false] {
            let e = place.open(uid(), make).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
            assert!(e.to_string().contains("can be written by other users"), "{e}");
        }
        assert!(!root.join("nova-1000/nova").exists(), "nothing is made in it");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_level_of_another_user_is_refused() {
        let root = root("foreign");
        let place = ours(&root);
        place.open(uid(), true).unwrap();
        // As another user sees the folders this one made.
        let e = place.open(uid() + 1, false).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        assert!(e.to_string().contains("belongs to another user"), "{e}");
        assert!(e.to_string().contains("nova-1000"), "the first level that is not ours is named: {e}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_link_is_refused_even_to_a_folder_of_ours() {
        let root = root("link");
        std::fs::create_dir(root.join("elsewhere")).unwrap();
        std::os::unix::fs::symlink(root.join("elsewhere"), root.join("nova-1000")).unwrap();
        let e = ours(&root).open(uid(), true).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        assert!(e.to_string().contains("is not a folder"), "{e}");
        assert!(!root.join("elsewhere/nova").exists(), "nothing is made through it");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_peer_is_known_by_its_user() {
        let (a, _b) = UnixStream::pair().unwrap();
        assert_eq!(peer_uid(&a).unwrap(), uid());
        assert!(trusted(uid()) && trusted(0));
        assert!(!trusted(uid() + 1));
    }
}
