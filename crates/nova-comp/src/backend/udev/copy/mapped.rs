// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The CPU copy done off the event loop ([`super::Shadows::job`]): the
//! renderer's buffer and the display's own are reached through the kernel
//! alone — the buffer's dma-buf mapped for reading (`DMA_BUF_IOCTL_SYNC`
//! around the reads), the dumb buffer mapped through the display's device
//! (`DRM_IOCTL_MODE_MAP_DUMB`) — so a worker thread may copy while the
//! loop goes on: no GBM, no EGL, nothing of the loop's is touched. Each job
//! owns duplicates of the file descriptors and maps what it copies itself,
//! so a monitor that goes meanwhile takes nothing from under it.

use super::{copy_rect, Place, BPP};
use std::{
    io,
    os::fd::{AsRawFd, OwnedFd},
    time::{Duration, Instant},
};

/// `DMA_BUF_IOCTL_SYNC`: `_IOW('b', 0, struct dma_buf_sync)` (linux/dma-buf.h).
const DMA_BUF_IOCTL_SYNC: libc::c_ulong = 0x4008_6200;
const DMA_BUF_SYNC_READ: u64 = 1;
const DMA_BUF_SYNC_START: u64 = 0;
const DMA_BUF_SYNC_END: u64 = 4;
/// `DRM_IOCTL_MODE_MAP_DUMB`: `DRM_IOWR(0xB3, struct drm_mode_map_dumb)` (drm.h).
const DRM_IOCTL_MODE_MAP_DUMB: libc::c_ulong = 0xC010_64B3;

#[repr(C)]
struct MapDumb {
    handle: u32,
    pad: u32,
    offset: u64,
}

/// The renderer's buffer, as its dma-buf: where its picture starts and how
/// far apart its rows are.
#[derive(Debug)]
pub(in crate::backend::udev) struct Source {
    pub fd: OwnedFd,
    pub offset: usize,
    pub stride: usize,
    pub height: usize,
}

/// The display's own buffer: its device, its handle there, its rows.
#[derive(Debug)]
pub(in crate::backend::udev) struct Target {
    pub drm: OwnedFd,
    pub handle: u32,
    pub pitch: usize,
    pub height: usize,
}

/// One frame's copy: the rectangles that changed, from `source` to `target`.
#[derive(Debug)]
pub(in crate::backend::udev) struct Copy {
    pub source: Source,
    pub target: Target,
    pub rects: Vec<Place>,
}

impl Copy {
    /// Pixels it copies.
    pub fn pixels(&self) -> u64 {
        self.rects.iter().map(|r| (r.w * r.h) as u64).sum()
    }

    /// Does the copy; what it took. An error: a mapping the kernel refused
    /// (a driver whose dma-bufs cannot be mapped), the copy not made.
    pub fn run(&self) -> io::Result<Duration> {
        let at = Instant::now();
        let src = Mapping::new(&self.source.fd, 0, self.source.offset + self.source.stride * self.source.height, libc::PROT_READ)?;
        let mut map = MapDumb { handle: self.target.handle, pad: 0, offset: 0 };
        // SAFETY: the ioctl writes the struct it is given, of the kernel's layout.
        if unsafe { libc::ioctl(self.target.drm.as_raw_fd(), DRM_IOCTL_MODE_MAP_DUMB, &mut map) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut dst = Mapping::new(&self.target.drm, map.offset as libc::off_t, self.target.pitch * self.target.height, libc::PROT_READ | libc::PROT_WRITE)?;
        sync(&self.source.fd, DMA_BUF_SYNC_START | DMA_BUF_SYNC_READ)?;
        let whole = src.bytes();
        for r in &self.rects {
            if r.w == 0 || r.h == 0 {
                continue;
            }
            let from = self.source.offset + r.y * self.source.stride + r.x * BPP;
            if let Some(rows) = whole.get(from..) {
                copy_rect(rows, self.source.stride, dst.bytes_mut(), self.target.pitch, *r);
            }
        }
        // The end of the reads, whatever came of them.
        sync(&self.source.fd, DMA_BUF_SYNC_END | DMA_BUF_SYNC_READ)?;
        Ok(at.elapsed())
    }
}

fn sync(fd: &OwnedFd, flags: u64) -> io::Result<()> {
    // SAFETY: `struct dma_buf_sync { __u64 flags; }`, read by the kernel.
    loop {
        if unsafe { libc::ioctl(fd.as_raw_fd(), DMA_BUF_IOCTL_SYNC, &flags) } == 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if !matches!(err.raw_os_error(), Some(libc::EINTR) | Some(libc::EAGAIN)) {
            return Err(err);
        }
    }
}

/// A shared mapping of `len` bytes of `fd` at `offset`, unmapped when dropped.
struct Mapping {
    ptr: *mut libc::c_void,
    len: usize,
}

impl Mapping {
    fn new(fd: &OwnedFd, offset: libc::off_t, len: usize, prot: libc::c_int) -> io::Result<Self> {
        if len == 0 {
            return Err(io::Error::other("nothing to map"));
        }
        // SAFETY: a fresh mapping of a file descriptor we own; checked below.
        let ptr = unsafe { libc::mmap(std::ptr::null_mut(), len, prot, libc::MAP_SHARED, fd.as_raw_fd(), offset) };
        if ptr == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { ptr, len })
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: `len` bytes mapped at `ptr` for as long as `self` lives.
        unsafe { std::slice::from_raw_parts(self.ptr as *const u8, self.len) }
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as `bytes`, mapped writable where it is written.
        unsafe { std::slice::from_raw_parts_mut(self.ptr as *mut u8, self.len) }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: the mapping made in `new`, unmapped once.
        unsafe { libc::munmap(self.ptr, self.len) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, os::fd::FromRawFd};

    /// A file of `bytes` in memory, as the renderer's buffer stands in.
    fn memfd(bytes: &[u8]) -> OwnedFd {
        // SAFETY: a new descriptor, owned at once.
        let fd = unsafe { libc::memfd_create(c"mapped-test".as_ptr(), 0) };
        assert!(fd >= 0, "memfd_create");
        let mut f = unsafe { std::fs::File::from_raw_fd(fd) };
        f.write_all(bytes).unwrap();
        f.into()
    }

    /// A file as the renderer's buffer: mapping and the copy's arithmetic
    /// as on a dma-buf (its sync ioctl is refused on a plain file).
    #[test]
    fn a_mapping_reads_what_the_file_holds() {
        let fd = memfd(&[7u8; 64]);
        let m = Mapping::new(&fd, 0, 64, libc::PROT_READ).unwrap();
        assert_eq!(m.bytes(), &[7u8; 64][..]);
        assert!(sync(&fd, DMA_BUF_SYNC_START | DMA_BUF_SYNC_READ).is_err(), "a plain file is no dma-buf");
    }

    #[test]
    fn nothing_to_map_is_an_error_not_a_mapping() {
        let fd = memfd(&[]);
        assert!(Mapping::new(&fd, 0, 0, libc::PROT_READ).is_err());
    }

    #[test]
    fn its_pixels_are_its_rectangles_areas() {
        let fd = || memfd(&[]);
        let copy = Copy {
            source: Source { fd: fd(), offset: 0, stride: 16, height: 4 },
            target: Target { drm: fd(), handle: 1, pitch: 16, height: 4 },
            rects: vec![Place { x: 0, y: 0, w: 2, h: 2 }, Place { x: 1, y: 1, w: 3, h: 1 }],
        };
        assert_eq!(copy.pixels(), 7);
    }
}
