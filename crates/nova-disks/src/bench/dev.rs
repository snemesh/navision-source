// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the speed test reads and writes: a block-like device behind a
//! small trait, and its adapter over a file descriptor — the one udisks
//! hands out (`Block.OpenForBenchmark`, already O_DIRECT) or a regular
//! file opened here, with O_DIRECT where the filesystem allows it.

use std::fs::{File, OpenOptions};
use std::io::{self, Seek, SeekFrom};
use std::os::fd::OwnedFd;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Buffers, offsets and lengths are multiples of this: a page, which
/// covers 512-byte and 4 KiB sectors alike.
pub const ALIGN: usize = 4096;

/// A device to measure. Offsets and lengths the engine passes are
/// multiples of [`ALIGN`], and buffers start at one.
pub trait BlockDev: Send {
    /// Its size in bytes.
    fn size(&self) -> u64;
    /// Fills `buf` from `offset`, all of it or an error.
    fn read_at(&mut self, buf: &mut [u8], offset: u64) -> io::Result<()>;
    /// Writes all of `buf` at `offset` and waits until it is on the device.
    fn write_at(&mut self, buf: &[u8], offset: u64) -> io::Result<()>;
    /// Transfers bypass the page cache.
    fn direct(&self) -> bool;
    /// A monotonic clock for timing transfers; a simulated device keeps
    /// its own.
    fn now(&self) -> Duration {
        static START: OnceLock<Instant> = OnceLock::new();
        START.get_or_init(Instant::now).elapsed()
    }
}

/// A device on a file descriptor.
pub struct FdDev {
    file: File,
    size: u64,
    direct: bool,
}

impl FdDev {
    /// Over `fd` (a block device or a file); `direct`: it was opened with
    /// O_DIRECT. Its size is where its end is.
    pub fn from_fd(fd: OwnedFd, direct: bool) -> io::Result<FdDev> {
        let mut file = File::from(fd);
        let size = file.seek(SeekFrom::End(0))?;
        Ok(FdDev { file, size, direct })
    }

    /// Opens `path` itself, with O_DIRECT unless its filesystem refuses it
    /// (tmpfs answers EINVAL): then without, and [`BlockDev::direct`] says so.
    pub fn open(path: &Path, writable: bool) -> io::Result<FdDev> {
        let open = |flags: i32| OpenOptions::new().read(true).write(writable).custom_flags(flags | libc::O_CLOEXEC).open(path);
        match open(libc::O_DIRECT) {
            Ok(f) => FdDev::from_fd(f.into(), true),
            Err(e) if e.raw_os_error() == Some(libc::EINVAL) => FdDev::from_fd(open(0)?.into(), false),
            Err(e) => Err(e),
        }
    }

    /// Drops cached pages of the range so a buffered read reaches the disk;
    /// best effort, only without O_DIRECT.
    fn uncache(&self, offset: u64, len: usize) {
        if !self.direct {
            use std::os::fd::AsRawFd;
            // SAFETY: a plain advice call on a descriptor we own.
            unsafe { libc::posix_fadvise(self.file.as_raw_fd(), offset as libc::off_t, len as libc::off_t, libc::POSIX_FADV_DONTNEED) };
        }
    }
}

impl BlockDev for FdDev {
    fn size(&self) -> u64 {
        self.size
    }

    fn read_at(&mut self, buf: &mut [u8], offset: u64) -> io::Result<()> {
        self.uncache(offset, buf.len());
        self.file.read_exact_at(buf, offset)
    }

    fn write_at(&mut self, buf: &[u8], offset: u64) -> io::Result<()> {
        self.file.write_all_at(buf, offset)?;
        self.file.sync_data()
    }

    fn direct(&self) -> bool {
        self.direct
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::AlignedBuf;

    #[test]
    fn a_regular_file_reads_and_writes_aligned() {
        let dir = std::env::temp_dir().join(format!("nova-bench-dev-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("disk.img");
        let data: Vec<u8> = (0..64 * 1024u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&path, &data).unwrap();
        let mut dev = FdDev::open(&path, true).unwrap();
        assert_eq!(dev.size(), data.len() as u64);
        let mut buf = AlignedBuf::new(ALIGN, ALIGN).unwrap();
        dev.read_at(&mut buf, 8192).unwrap();
        assert_eq!(&buf[..], &data[8192..8192 + ALIGN]);
        dev.write_at(&buf, 8192).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), data, "the same bytes went back");
        // Past the end: an error, not a short read.
        assert!(dev.read_at(&mut buf, data.len() as u64 - 1024).is_err());
        let t = dev.now();
        assert!(dev.now() >= t);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_files_fail() {
        assert!(FdDev::open(Path::new("/nonexistent/nova-bench"), false).is_err());
    }
}
