// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A private state directory of one owner: reached from `/` without following symlinks, ours and not wider than
//! 0700, pinned by its descriptor (every later operation is relative to it, so a rename of the path changes nothing)
//! and locked with `flock` on its own inode for the owner's life — no lock file whose name could be swapped. Files in
//! it are written whole: `replace` brackets each write with a `pending` marker, and an open that finds the marker
//! refuses to guess which version is right (recovery is a person's decision).
//!
//! For state that must survive a crash and must not be reachable by another user: the phone authority's key and
//! registry (root, `/var/lib/novaos/phone`), an owner's ledger in the user's state. The process's own uid is trusted:
//! it can copy or restore the files anyway.
mod walk;

use std::{fs::File, io::{self, Read, Write}, os::{fd::{AsRawFd, OwnedFd}, unix::{ffi::OsStrExt, fs::MetadataExt}}, path::Path};
use walk::{cstr, euid, metadata, open_at, open_dir_at, refused, sys};

/// How long a busy lock is retried before the answer is «held by another owner». The lock belongs to an open file
/// description, and `fork` copies it: a child another thread of this process (or of the last owner) forked holds the
/// description until its `exec` (`O_CLOEXEC`) or exit, a fraction of a millisecond, after the owner itself closed it.
/// A real second owner holds the lock for its whole life, so half a second tells the two apart with room for a loaded
/// machine; it is spent only when the lock is busy.
const LOCK_PATIENCE: std::time::Duration = std::time::Duration::from_millis(500);
/// The pause between two tries within [`LOCK_PATIENCE`].
const LOCK_STEP: std::time::Duration = std::time::Duration::from_millis(5);

/// The exclusive lock on `fd`, retried within [`LOCK_PATIENCE`] while it is busy.
fn lock(fd: &OwnedFd) -> io::Result<()> {
    let start = std::time::Instant::now();
    loop {
        // SAFETY: a live descriptor; the lock is released when its description is closed everywhere.
        match sys(unsafe { libc::flock(fd.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) }) {
            Ok(_) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock && start.elapsed() < LOCK_PATIENCE => std::thread::sleep(LOCK_STEP),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                return Err(refused(&format!("the directory is held by another owner (still after {} ms)", LOCK_PATIENCE.as_millis())));
            }
            Err(e) => return Err(e),
        }
    }
}

/// The marker of an unfinished `replace`.
pub const PENDING: &str = "pending";

/// The steps of one `replace`. `AfterAll`: everything is durable and the write still reports failure (its outcome
/// unknown to the caller).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step { Marker, Write, Rename, Unmark, AfterAll }

pub struct PrivateDir {
    /// The directory, `flock`ed exclusively while this value lives.
    fd: OwnedFd,
    /// A step at which writes fail; set only through the `faults` feature, for tests.
    fault: Option<Step>,
}

impl std::fmt::Debug for PrivateDir {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("PrivateDir") }
}

impl PrivateDir {
    /// `init` makes the directory, 0700 (it must not exist yet); otherwise it must exist. Either way it must be ours,
    /// not wider than 0700, not locked by another owner, and hold no unfinished write.
    pub fn open(path: &Path, init: bool) -> io::Result<Self> {
        let name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the path has no name"))?;
        let parent = walk::walk(path.parent().unwrap_or(Path::new("/")))?;
        if init {
            let c_name = cstr(name.as_bytes())?;
            // SAFETY: a live descriptor and a NUL-terminated name; mkdirat never follows a symlink in the last part.
            sys(unsafe { libc::mkdirat(parent.as_raw_fd(), c_name.as_ptr(), 0o700) })?;
            File::from(parent.try_clone()?).sync_all()?;
        }
        let fd = open_dir_at(&parent, name.as_bytes())?;
        let meta = metadata(&fd)?;
        if meta.uid() != euid() { return Err(refused("the directory is not ours")); }
        if meta.mode() & 0o077 != 0 { return Err(refused("the directory is wider than 0700")); }
        lock(&fd)?;
        let dir = Self { fd, fault: None };
        if dir.has(PENDING)? { return Err(refused("an unfinished write is in the directory; recovery is a person's decision")); }
        Ok(dir)
    }

    /// Whether `name` exists (a symlink counts and is never followed).
    pub fn has(&self, name: &str) -> io::Result<bool> {
        let c_name = cstr(name.as_bytes())?;
        let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
        // SAFETY: a live descriptor, a NUL-terminated name and a buffer of the right type.
        match sys(unsafe { libc::fstatat(self.fd.as_raw_fd(), c_name.as_ptr(), stat.as_mut_ptr(), libc::AT_SYMLINK_NOFOLLOW) }) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// The whole file `name`, or `None` if there is none. It must be a regular file of ours, not wider than 0600, and
    /// at most `max` bytes.
    pub fn read(&self, name: &str, max: u64) -> io::Result<Option<Vec<u8>>> {
        let file = match open_at(&self.fd, name.as_bytes(), libc::O_RDONLY, 0) {
            Ok(fd) => File::from(fd),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let meta = file.metadata()?;
        if !meta.is_file() { return Err(refused("not a regular file")); }
        if meta.uid() != euid() || meta.mode() & 0o077 != 0 { return Err(refused("the file is not ours alone")); }
        let mut bytes = vec![];
        file.take(max.saturating_add(1)).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max { return Err(io::Error::new(io::ErrorKind::InvalidData, "the file is over its budget")); }
        Ok(Some(bytes))
    }

    /// A new file `name`, 0600, durable (file and directory synced) before return. Fails if it exists.
    pub fn create(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let mut file = File::from(open_at(&self.fd, name.as_bytes(), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL, 0o600)?);
        file.write_all(bytes)?;
        file.sync_all()?;
        self.sync()
    }

    /// `name` replaced by `bytes` whole, durable before return. A crash or an error between the first and the last
    /// step leaves the marker, and the next `open` refuses.
    pub fn replace(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let new = format!("{name}.new");
        self.fail(Step::Marker)?;
        let mut marker = File::from(open_at(&self.fd, PENDING.as_bytes(), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL, 0o600)?);
        marker.write_all(name.as_bytes())?;
        marker.sync_all()?;
        self.sync()?;
        if self.has(&new)? { self.unlink(&new)?; }
        self.fail(Step::Write)?;
        let mut file = File::from(open_at(&self.fd, new.as_bytes(), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL, 0o600)?);
        file.write_all(bytes)?;
        file.sync_all()?;
        self.fail(Step::Rename)?;
        let (from, to) = (cstr(new.as_bytes())?, cstr(name.as_bytes())?);
        let fd = self.fd.as_raw_fd();
        // SAFETY: a live descriptor and NUL-terminated names; renameat replaces the entry and follows no symlink.
        sys(unsafe { libc::renameat(fd, from.as_ptr(), fd, to.as_ptr()) })?;
        self.sync()?;
        self.fail(Step::Unmark)?;
        self.unlink(PENDING)?;
        self.sync()?;
        self.fail(Step::AfterAll)
    }

    fn unlink(&self, name: &str) -> io::Result<()> {
        let c_name = cstr(name.as_bytes())?;
        // SAFETY: a live descriptor and a NUL-terminated name; unlinkat never follows a symlink.
        sys(unsafe { libc::unlinkat(self.fd.as_raw_fd(), c_name.as_ptr(), 0) }).map(drop)
    }

    fn sync(&self) -> io::Result<()> { File::from(self.fd.try_clone()?).sync_all() }

    fn fail(&self, step: Step) -> io::Result<()> {
        if self.fault == Some(step) { Err(io::Error::other(format!("injected failure at {step:?}"))) } else { Ok(()) }
    }

    /// Makes every later `replace` fail at `step` (`None`: no more failures). Tests only.
    #[cfg(any(test, feature = "faults"))]
    pub fn fail_at(&mut self, step: Option<Step>) { self.fault = step; }
}

#[cfg(test)]
mod tests;
