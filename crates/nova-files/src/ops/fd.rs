// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Folders held open by descriptor. A tree is walked from the folder
//! above with `openat`, `fstatat`, `mkdirat`, `unlinkat` — never by path
//! again — and nothing inside is opened through a link (`O_NOFOLLOW`), so
//! a folder swapped for a link mid-walk leads nowhere else. Only the way
//! in, the folder the user chose (`~/Музыка -> /data/music`), is followed
//! to where it leads, as `cp` and `rm` follow the folders of their
//! arguments; the item itself is still never followed (#1747). This is how
//! `fts(3)` under GNU `cp`/`rm`, uutils and Rust's own `remove_dir_all`
//! walk trees. A walk holds one descriptor per level on each side; the
//! soft limit on descriptors is raised to the hard one once, as systemd
//! advises programs that never use `select()` (and as Go does at start).

use super::*;
use std::{
    ffi::{CStr, CString},
    os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
};

/// What a name in a folder is, from `fstatat` without following links.
#[derive(Clone, Copy)]
pub(super) struct Stat {
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub size: u64,
    pub blocks: u64,
    pub nlink: libc::nlink_t,
    pub dev: u64,
    pub ino: u64,
    pub atime: libc::timespec,
    pub mtime: libc::timespec,
}

impl Stat {
    fn from(st: &libc::stat) -> Self {
        Stat {
            mode: st.st_mode,
            uid: st.st_uid,
            gid: st.st_gid,
            size: st.st_size as u64,
            blocks: st.st_blocks as u64,
            nlink: st.st_nlink,
            dev: st.st_dev,
            ino: st.st_ino,
            atime: libc::timespec { tv_sec: st.st_atime, tv_nsec: st.st_atime_nsec },
            mtime: libc::timespec { tv_sec: st.st_mtime, tv_nsec: st.st_mtime_nsec },
        }
    }

    fn of(fd: RawFd) -> io::Result<Self> {
        // SAFETY: an out-parameter of the right size for fstat.
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        cvt(unsafe { libc::fstat(fd, &mut st) })?;
        Ok(Stat::from(&st))
    }

    fn fmt(&self) -> u32 {
        self.mode & libc::S_IFMT
    }

    pub fn is_dir(&self) -> bool {
        self.fmt() == libc::S_IFDIR
    }

    pub fn is_file(&self) -> bool {
        self.fmt() == libc::S_IFREG
    }

    pub fn is_link(&self) -> bool {
        self.fmt() == libc::S_IFLNK
    }

    /// Permission bits with setuid, setgid and sticky.
    pub fn perms(&self) -> u32 {
        self.mode & 0o7777
    }
}

pub(super) fn cvt(r: libc::c_int) -> io::Result<libc::c_int> {
    if r < 0 { Err(io::Error::last_os_error()) } else { Ok(r) }
}

pub(super) fn cstr(name: &OsStr) -> io::Result<CString> {
    CString::new(name.as_bytes()).map_err(|_| invalid("в имени нулевой байт"))
}

/// An open folder.
pub(super) struct Dir(OwnedFd);

/// A folder inside a walk: never through a link.
const DIR_FLAGS: libc::c_int = ENTRY_FLAGS | libc::O_NOFOLLOW;

/// The folder a walk starts from: a link to a folder leads into it.
const ENTRY_FLAGS: libc::c_int = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC;

impl Dir {
    /// The folder at `path`, the way into a walk: links are followed all
    /// the way, `path` itself too — a folder chosen as `~/Музыка ->
    /// /data/music` is the one it leads to. Below it, [`Dir::open_at`]
    /// follows none.
    pub fn open(path: &Path) -> io::Result<Dir> {
        raise_fd_limit();
        let c = cstr(path.as_os_str())?;
        // SAFETY: a valid C string; the descriptor is owned below.
        let fd = cvt(unsafe { libc::open(c.as_ptr(), ENTRY_FLAGS) })?;
        Ok(Dir(unsafe { OwnedFd::from_raw_fd(fd) }))
    }

    /// The folder holding `path` (followed as [`Dir::open`] does) and the
    /// name of `path` in it, which is never followed: a link given as the
    /// item is the link.
    pub fn parent_of(path: &Path) -> io::Result<(Dir, CString)> {
        let name = path.file_name().ok_or_else(|| invalid("нет имени"))?;
        let parent = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        Ok((Dir::open(parent)?, cstr(name)?))
    }

    pub fn fd(&self) -> RawFd {
        self.0.as_raw_fd()
    }

    /// The folder `name` in this one, never through a link.
    pub fn open_at(&self, name: &CStr) -> io::Result<Dir> {
        // SAFETY: our descriptor and a valid C string; owned below.
        let fd = cvt(unsafe { libc::openat(self.fd(), name.as_ptr(), DIR_FLAGS) })?;
        Ok(Dir(unsafe { OwnedFd::from_raw_fd(fd) }))
    }

    pub fn stat(&self) -> io::Result<Stat> {
        Stat::of(self.fd())
    }

    pub fn stat_at(&self, name: &CStr) -> io::Result<Stat> {
        // SAFETY: our descriptor, a valid C string, an out-parameter of the right size.
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        cvt(unsafe { libc::fstatat(self.fd(), name.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) })?;
        Ok(Stat::from(&st))
    }

    /// Whether another file system is mounted at the folder `name` here (a
    /// disk, sshfs, a bind mount): `statx`'s `STATX_ATTR_MOUNT_ROOT`, as
    /// `findmnt` tells — a btrfs subvolume, another device but no mount, is
    /// not one. A kernel that does not say (before 5.8) is asked for the
    /// device instead: another one than this folder's is taken for a mount.
    pub fn mount_at(&self, name: &CStr, st: &Stat) -> io::Result<bool> {
        // SAFETY: our descriptor, a valid C string, an out-parameter of the right size.
        let mut stx: libc::statx = unsafe { std::mem::zeroed() };
        let flags = libc::AT_SYMLINK_NOFOLLOW | libc::AT_NO_AUTOMOUNT;
        cvt(unsafe { libc::statx(self.fd(), name.as_ptr(), flags, 0, &mut stx) })?;
        let root = libc::STATX_ATTR_MOUNT_ROOT as u64;
        if stx.stx_attributes_mask & root != 0 {
            return Ok(stx.stx_attributes & root != 0);
        }
        Ok(self.stat()?.dev != st.dev)
    }

    /// Every name in the folder but `.` and `..`, read at once so the walk
    /// holds no directory stream open while it goes deeper.
    pub fn names(&self) -> io::Result<Vec<CString>> {
        // SAFETY: fdopendir takes over a duplicate of our descriptor and
        // closedir releases it; readdir's entries are read before the next call.
        unsafe {
            let dup = cvt(libc::fcntl(self.fd(), libc::F_DUPFD_CLOEXEC, 0))?;
            let stream = libc::fdopendir(dup);
            if stream.is_null() {
                let e = io::Error::last_os_error();
                libc::close(dup);
                return Err(e);
            }
            let mut out = Vec::new();
            let result = loop {
                *libc::__errno_location() = 0;
                let ent = libc::readdir64(stream);
                if ent.is_null() {
                    let errno = *libc::__errno_location();
                    break if errno == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(errno)) };
                }
                let name = CStr::from_ptr((*ent).d_name.as_ptr());
                if name.to_bytes() != b"." && name.to_bytes() != b".." {
                    out.push(name.to_owned());
                }
            };
            libc::closedir(stream);
            result.map(|()| out)
        }
    }

    /// The regular file `name` opened for reading, never through a link and
    /// never blocking: a pipe put there meanwhile is not waited on.
    pub fn open_file(&self, name: &CStr) -> io::Result<(fs::File, Stat)> {
        let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY | libc::O_CLOEXEC;
        // SAFETY: our descriptor and a valid C string; owned below.
        let fd = cvt(unsafe { libc::openat(self.fd(), name.as_ptr(), flags) })?;
        let file = fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) });
        let st = Stat::of(file.as_raw_fd())?;
        if !st.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "не обычный файл"));
        }
        Ok((file, st))
    }

    /// A new file `name` with `mode`; fails if anything has that name.
    pub fn create_file(&self, name: &CStr, mode: u32) -> io::Result<fs::File> {
        let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        // SAFETY: our descriptor and a valid C string; owned below.
        let fd = cvt(unsafe { libc::openat(self.fd(), name.as_ptr(), flags, mode as libc::c_uint) })?;
        Ok(fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) }))
    }

    pub fn mkdir_at(&self, name: &CStr, mode: u32) -> io::Result<()> {
        // SAFETY: our descriptor and a valid C string.
        cvt(unsafe { libc::mkdirat(self.fd(), name.as_ptr(), mode) }).map(drop)
    }

    pub fn read_link(&self, name: &CStr) -> io::Result<CString> {
        let mut buf = vec![0u8; 256];
        loop {
            // SAFETY: our descriptor, a valid C string and a buffer of `buf.len()` bytes.
            let n = unsafe { libc::readlinkat(self.fd(), name.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
            let n = usize::try_from(n).map_err(|_| io::Error::last_os_error())?;
            if n < buf.len() {
                buf.truncate(n);
                return CString::new(buf).map_err(|_| invalid("в ссылке нулевой байт"));
            }
            buf.resize(buf.len() * 2, 0);
        }
    }

    pub fn symlink_at(&self, target: &CStr, name: &CStr) -> io::Result<()> {
        // SAFETY: valid C strings and our descriptor.
        cvt(unsafe { libc::symlinkat(target.as_ptr(), self.fd(), name.as_ptr()) }).map(drop)
    }

    /// A hard link `name` here to the file at `first`.
    pub fn link_at(&self, first: &Path, name: &CStr) -> io::Result<()> {
        let f = cstr(first.as_os_str())?;
        // SAFETY: valid C strings and our descriptor; links are not followed.
        cvt(unsafe { libc::linkat(libc::AT_FDCWD, f.as_ptr(), self.fd(), name.as_ptr(), 0) }).map(drop)
    }

    /// Remove `name`: a folder (it must be empty) when `dir`, else anything else.
    pub fn unlink_at(&self, name: &CStr, dir: bool) -> io::Result<()> {
        let flag = if dir { libc::AT_REMOVEDIR } else { 0 };
        // SAFETY: our descriptor and a valid C string.
        cvt(unsafe { libc::unlinkat(self.fd(), name.as_ptr(), flag) }).map(drop)
    }

    /// Change the mode of the folder `name`, never through a link.
    pub fn chmod_at(&self, name: &CStr, mode: u32) -> io::Result<()> {
        // SAFETY: our descriptor and a valid C string.
        let r = cvt(unsafe { libc::fchmodat(self.fd(), name.as_ptr(), mode, libc::AT_SYMLINK_NOFOLLOW) });
        match r {
            // Before Linux 6.6 glibc does the no-follow through /proc, which
            // a cage may lack (ENOTSUP), and a folder without read permission
            // cannot be opened to fchmod it. So chmod it by name, once it is
            // seen to be a folder still, not a link put there meanwhile.
            Err(e) if e.raw_os_error() == Some(libc::ENOTSUP) && self.stat_at(name)?.is_dir() => {
                // SAFETY: our descriptor and a valid C string.
                cvt(unsafe { libc::fchmodat(self.fd(), name.as_ptr(), mode, 0) }).map(drop)
            }
            r => r.map(drop),
        }
    }

    /// Change this folder's own mode.
    pub fn chmod(&self, mode: u32) -> io::Result<()> {
        // SAFETY: our descriptor.
        cvt(unsafe { libc::fchmod(self.fd(), mode) }).map(drop)
    }

    /// Write out everything of the file system this folder is on
    /// (`syncfs`), as the last step before a move deletes its original.
    pub fn sync_fs(&self) -> io::Result<()> {
        // SAFETY: our descriptor.
        cvt(unsafe { libc::syncfs(self.fd()) }).map(drop)
    }

    /// Write out this folder's own entries (`fsync` on the folder).
    pub fn sync(&self) -> io::Result<()> {
        // SAFETY: our descriptor.
        cvt(unsafe { libc::fsync(self.fd()) }).map(drop)
    }
}

/// The name `name` as a path part.
pub(super) fn os(name: &CStr) -> &OsStr {
    OsStr::from_bytes(name.to_bytes())
}

/// Raise the soft limit on open descriptors to the hard one, once: a deep
/// tree takes two per level, and the default soft limit (1024) exists only
/// for programs that still use `select()`.
fn raise_fd_limit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: an out-parameter of the right size, then the same struct back.
        unsafe {
            let mut lim: libc::rlimit = std::mem::zeroed();
            if libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) == 0 && lim.rlim_cur < lim.rlim_max {
                lim.rlim_cur = lim.rlim_max;
                libc::setrlimit(libc::RLIMIT_NOFILE, &lim);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-fd-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn c(s: &str) -> CString {
        CString::new(s).unwrap()
    }

    #[test]
    fn a_folder_lists_its_names_and_never_opens_through_a_link() {
        let d = tmp("walk");
        fs::create_dir(d.join("sub")).unwrap();
        fs::write(d.join("f"), "x").unwrap();
        fs::write(d.join(OsStr::from_bytes(b"caf\xe9")), "y").unwrap();
        std::os::unix::fs::symlink(d.join("sub"), d.join("link")).unwrap();
        let dir = Dir::open(&d).unwrap();
        let mut names: Vec<Vec<u8>> = dir.names().unwrap().into_iter().map(|n| n.into_bytes()).collect();
        names.sort();
        assert_eq!(names, [b"caf\xe9".to_vec(), b"f".to_vec(), b"link".to_vec(), b"sub".to_vec()], "bytes kept, no . or ..");
        assert!(dir.open_at(&c("sub")).is_ok());
        let refused = dir.open_at(&c("link")).err().and_then(|e| e.raw_os_error());
        assert!(matches!(refused, Some(libc::ELOOP | libc::ENOTDIR)), "a link is not a way in: {refused:?}");
        assert!(dir.stat_at(&c("link")).unwrap().is_link());
        assert!(dir.open_file(&c("link")).is_err() && dir.open_file(&c("f")).is_ok());
        assert!(dir.stat_at(&c("sub")).unwrap().is_dir());
        // The way in is followed: a folder chosen through a link is its target.
        let top = Dir::open(&d.join("link")).unwrap().stat().unwrap();
        assert_eq!(top.ino, dir.stat_at(&c("sub")).unwrap().ino, "the top is followed");
        let (parent, name) = Dir::parent_of(&d.join("link")).unwrap();
        assert!(parent.stat_at(&name).unwrap().is_link(), "but the item itself stays a link");
        let (parent, name) = Dir::parent_of(&d.join("link").join("inner")).unwrap();
        assert_eq!((parent.stat().unwrap().ino, name.as_bytes()), (top.ino, &b"inner"[..]));
        assert_eq!(dir.read_link(&c("link")).unwrap().as_bytes(), d.join("sub").as_os_str().as_bytes());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_pipe_is_never_waited_on() {
        let d = tmp("fifo");
        let p = cstr(d.join("pipe").as_os_str()).unwrap();
        // SAFETY: a valid C string.
        assert_eq!(unsafe { libc::mkfifo(p.as_ptr(), 0o644) }, 0);
        let Err(err) = Dir::open(&d).unwrap().open_file(&c("pipe")) else { panic!("a pipe opened as a file") };
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        fs::remove_dir_all(&d).unwrap();
    }
}
