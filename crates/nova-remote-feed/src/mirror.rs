// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A window's pixels in shared memory: a `memfd` the compositor writes and
//! `nova-remoted` maps read-only. Who may touch it when is the protocol's
//! rule, not a lock: the compositor writes only between the daemon's
//! [`crate::ToCompositor::Read`] and its next [`crate::ToDaemon::Commit`],
//! the daemon reads only between that commit and its `Read`. So the
//! compositor never waits on the daemon and the daemon never sees half a
//! commit. A new size is a new memory, so a resize never races a read.

use rustix::{
    fs::{ftruncate, fstat, memfd_create, MemfdFlags},
    mm::{mmap, munmap, MapFlags, ProtFlags},
};
use std::{
    io,
    os::fd::{AsFd, BorrowedFd, OwnedFd},
    ptr::NonNull,
};

/// A mapped window buffer: `width` × `height` BGRA pixels, rows without
/// padding.
#[derive(Debug)]
pub struct Mirror {
    fd: OwnedFd,
    ptr: NonNull<u8>,
    len: usize,
    writable: bool,
    pub width: u32,
    pub height: u32,
}

// SAFETY: the mapping is plain memory owned by this value; who reads and
// who writes it when is the protocol's rule (module documentation), and a
// `Mirror` is used by one thread at a time (moved, never shared).
unsafe impl Send for Mirror {}

impl Mirror {
    /// A new shared memory for a `width` × `height` window, writable.
    pub fn create(width: u32, height: u32) -> io::Result<Self> {
        let len = Self::bytes(width, height)?;
        let fd = memfd_create("nova-remote-window", MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING)?;
        ftruncate(&fd, len as u64)?;
        Self::map(fd, width, height, true)
    }

    /// The daemon's side: map what the compositor sent, read-only. The
    /// file must be as big as the window says (a smaller one would fault
    /// on the first read past its end).
    pub fn open(fd: OwnedFd, width: u32, height: u32) -> io::Result<Self> {
        let len = Self::bytes(width, height)?;
        if (fstat(&fd)?.st_size as u64) < len as u64 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "shared window memory smaller than the window"));
        }
        Self::map(fd, width, height, false)
    }

    fn bytes(width: u32, height: u32) -> io::Result<usize> {
        let len = (width as usize).checked_mul(height as usize).and_then(|p| p.checked_mul(4));
        match len {
            Some(len) if len > 0 => Ok(len),
            _ => Err(io::Error::new(io::ErrorKind::InvalidInput, format!("no window memory for {width}x{height}"))),
        }
    }

    fn map(fd: OwnedFd, width: u32, height: u32, writable: bool) -> io::Result<Self> {
        let len = Self::bytes(width, height)?;
        let prot = if writable { ProtFlags::READ | ProtFlags::WRITE } else { ProtFlags::READ };
        // SAFETY: a new shared mapping of a file of at least `len` bytes,
        // at an address the kernel picks; unmapped once, on drop.
        let ptr = unsafe { mmap(std::ptr::null_mut(), len, prot, MapFlags::SHARED, &fd, 0)? };
        let ptr = NonNull::new(ptr.cast::<u8>()).ok_or_else(|| io::Error::other("mmap gave a null address"))?;
        Ok(Self { fd, ptr, len, writable, width, height })
    }

    pub fn fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }

    /// The pixels. The protocol says when the other side does not write
    /// them (module documentation).
    pub fn pixels(&self) -> &[u8] {
        // SAFETY: the mapping is `len` bytes and lives as long as `self`.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }

    /// The pixels to write: the compositor's side only (a read-only
    /// mapping panics here rather than fault).
    pub fn pixels_mut(&mut self) -> &mut [u8] {
        assert!(self.writable, "the daemon's mapping of window memory is read-only");
        // SAFETY: as `pixels`; `&mut self` keeps this the only borrow here.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for Mirror {
    fn drop(&mut self) {
        // SAFETY: the mapping made in `map`, unmapped once.
        if let Err(err) = unsafe { munmap(self.ptr.as_ptr().cast(), self.len) } {
            eprintln!("nova-remote-feed: unmapping window memory: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_other_side_sees_what_was_written() {
        let mut mine = Mirror::create(3, 2).unwrap();
        mine.pixels_mut().copy_from_slice(&[7; 24]);
        let theirs = Mirror::open(mine.fd().try_clone_to_owned().unwrap(), 3, 2).unwrap();
        assert_eq!(theirs.pixels(), &[7; 24]);
        mine.pixels_mut()[0] = 1;
        assert_eq!(theirs.pixels()[0], 1);
    }

    #[test]
    fn a_short_or_empty_memory_is_refused() {
        let small = Mirror::create(2, 2).unwrap();
        assert!(Mirror::open(small.fd().try_clone_to_owned().unwrap(), 3, 3).is_err());
        assert!(Mirror::create(0, 5).is_err());
    }
}
