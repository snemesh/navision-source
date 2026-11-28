// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Reaching a directory by an absolute path without trusting its names: one component at a time from `/`, none of
//! them a symlink, each owned by root or by us and changeable by nobody else (sticky directories excepted).
use std::{ffi::CString, fs::File, io, os::{fd::{AsRawFd, FromRawFd, OwnedFd}, unix::{ffi::OsStrExt, fs::MetadataExt}},
    path::{Component, Path}};

pub(crate) fn refused(why: &str) -> io::Error { io::Error::new(io::ErrorKind::PermissionDenied, why.to_string()) }

pub(crate) fn cstr(name: &[u8]) -> io::Result<CString> {
    CString::new(name).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "a name with NUL"))
}

/// The raw result of a libc call: negative is the OS error.
pub(crate) fn sys(result: libc::c_int) -> io::Result<libc::c_int> {
    if result < 0 { Err(io::Error::last_os_error()) } else { Ok(result) }
}

pub(crate) fn euid() -> u32 {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() }
}

/// `openat` relative to `at` that never follows a symlink in the last component and never leaks across `exec`.
pub(crate) fn open_at(at: &OwnedFd, name: &[u8], flags: libc::c_int, mode: libc::mode_t) -> io::Result<OwnedFd> {
    let name = cstr(name)?;
    let flags = flags | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // SAFETY: a live descriptor and a NUL-terminated name; the result is checked before it is owned.
    let fd = sys(unsafe { libc::openat(at.as_raw_fd(), name.as_ptr(), flags, libc::c_uint::from(mode)) })?;
    // SAFETY: `fd` was just returned by openat and belongs to nobody else.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

pub(crate) fn open_dir_at(at: &OwnedFd, name: &[u8]) -> io::Result<OwnedFd> {
    open_at(at, name, libc::O_RDONLY | libc::O_DIRECTORY, 0)
}

pub(crate) fn metadata(fd: &OwnedFd) -> io::Result<std::fs::Metadata> { File::from(fd.try_clone()?).metadata() }

/// Nobody but root and us can rename or replace what is inside: owned by one of the two, and writable by group or
/// others only with the sticky bit (then only the owner of an entry may move it, and the next step checks that).
fn safe_ancestor(fd: &OwnedFd) -> io::Result<()> {
    let meta = metadata(fd)?;
    if meta.uid() != 0 && meta.uid() != euid() { return Err(refused("the path crosses another user's directory")); }
    if meta.mode() & 0o022 != 0 && meta.mode() & libc::S_ISVTX == 0 { return Err(refused("the path crosses a directory others may write")); }
    Ok(())
}

/// The directory `path` itself, every step checked as above.
pub(crate) fn walk(path: &Path) -> io::Result<OwnedFd> {
    if !path.is_absolute() { return Err(io::Error::new(io::ErrorKind::InvalidInput, "an absolute path is required")); }
    let slash = cstr(b"/")?;
    // SAFETY: a NUL-terminated name; the result is checked before it is owned.
    let fd = sys(unsafe { libc::open(slash.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC) })?;
    // SAFETY: a fresh descriptor nobody else holds.
    let mut here = unsafe { OwnedFd::from_raw_fd(fd) };
    safe_ancestor(&here)?;
    for step in path.components() {
        match step {
            Component::RootDir => {}
            Component::Normal(name) => {
                here = open_dir_at(&here, name.as_bytes())?;
                safe_ancestor(&here)?;
            }
            _ => return Err(io::Error::new(io::ErrorKind::InvalidInput, "the path must have no `.` or `..`")),
        }
    }
    Ok(here)
}
