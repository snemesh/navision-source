// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The copy at the heart of disk images: bytes from a source to a sink in
//! big aligned blocks, all-zero runs left as holes when the sink keeps
//! them, progress after every block and a stop when asked. Pure over
//! `Read` and a small [`Sink`] trait, so it is tested on regular files.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};

/// Bytes read at a time.
pub const BLOCK: usize = 4 << 20;
/// Holes are found at this grain: the block size of common filesystems.
pub const GRAIN: usize = 4096;
/// Buffers start at this alignment, which block devices like.
const ALIGN: usize = 4096;

/// Where the bytes go.
pub trait Sink {
    fn write_all(&mut self, buf: &[u8]) -> io::Result<()>;
    /// Moves on `n` bytes without writing them; only called when
    /// [`Sink::holes`] says the sink keeps holes.
    fn skip(&mut self, n: u64) -> io::Result<()>;
    /// Called once at the end, `len` bytes in: sets the length (a trailing
    /// hole) and flushes everything to the disk.
    fn finish(&mut self, len: u64) -> io::Result<()>;
    /// All-zero runs may be skipped: a new sparse file, not a device whose
    /// old bytes must be overwritten.
    fn holes(&self) -> bool {
        false
    }
}

/// A new regular file: zeros become holes.
pub struct SparseFile(pub File);

impl Sink for SparseFile {
    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        self.0.write_all(buf)
    }
    fn skip(&mut self, n: u64) -> io::Result<()> {
        self.0.seek(SeekFrom::Current(n as i64)).map(|_| ())
    }
    fn finish(&mut self, len: u64) -> io::Result<()> {
        self.0.set_len(len)?;
        self.0.sync_all()
    }
    fn holes(&self) -> bool {
        true
    }
}

/// A device (or anything) written byte for byte, zeros included.
pub struct Dense<W: Write>(pub W, pub fn(&mut W) -> io::Result<()>);

impl Dense<File> {
    /// A block device: flushed with fsync at the end.
    pub fn device(file: File) -> Dense<File> {
        Dense(file, |f| f.sync_all())
    }
}

impl<W: Write> Sink for Dense<W> {
    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        self.0.write_all(buf)
    }
    fn skip(&mut self, _: u64) -> io::Result<()> {
        Err(io::Error::other("a dense sink keeps no holes"))
    }
    fn finish(&mut self, _: u64) -> io::Result<()> {
        self.0.flush()?;
        (self.1)(&mut self.0)
    }
}

/// What the progress callback says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Go,
    Stop,
}

/// A finished copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Copied {
    /// Bytes read from the source.
    pub bytes: u64,
    /// Bytes written; the rest are holes.
    pub written: u64,
}

/// Why a copy ended early.
#[derive(Debug)]
pub enum CopyError {
    /// The progress callback said stop.
    Stopped,
    Read(io::Error),
    Write(io::Error),
}

/// A buffer of `len` bytes starting at an [`ALIGN`] boundary.
struct Aligned {
    raw: Vec<u8>,
    at: usize,
    len: usize,
}

impl Aligned {
    fn new(len: usize) -> Aligned {
        let raw = vec![0u8; len + ALIGN];
        let at = raw.as_ptr().align_offset(ALIGN).min(ALIGN);
        Aligned { raw, at, len }
    }
    fn get(&mut self) -> &mut [u8] {
        &mut self.raw[self.at..self.at + self.len]
    }
}

/// Reads until `buf` is full or the source ends; short reads and
/// interruptions are read past.
fn fill(src: &mut dyn Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match src.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// Whether every byte of `b` is zero, sixteen at a time.
pub fn is_zero(b: &[u8]) -> bool {
    let (chunks, tail) = b.as_chunks::<16>();
    tail.iter().all(|&x| x == 0) && chunks.iter().fold(0u128, |acc, c| acc | u128::from_ne_bytes(*c)) == 0
}

/// Copies up to `limit` bytes of `src` into `dst`, calling `progress`
/// with the bytes done after every block (and once before the first);
/// all-zero grains become holes when the sink keeps them. Ends at `limit`
/// or where the source ends, then finishes the sink.
pub fn copy(src: &mut dyn Read, dst: &mut dyn Sink, limit: u64, progress: &mut dyn FnMut(u64) -> Flow) -> Result<Copied, CopyError> {
    let holes = dst.holes();
    let mut buf = Aligned::new(BLOCK);
    let mut done = Copied { bytes: 0, written: 0 };
    if progress(0) == Flow::Stop {
        return Err(CopyError::Stopped);
    }
    while done.bytes < limit {
        let want = (limit - done.bytes).min(BLOCK as u64) as usize;
        let block = &mut buf.get()[..want];
        let n = fill(src, block).map_err(CopyError::Read)?;
        if n == 0 {
            break;
        }
        let block = &block[..n];
        if holes {
            done.written += write_sparse(dst, block).map_err(CopyError::Write)?;
        } else {
            dst.write_all(block).map_err(CopyError::Write)?;
            done.written += n as u64;
        }
        done.bytes += n as u64;
        if progress(done.bytes) == Flow::Stop {
            return Err(CopyError::Stopped);
        }
        if n < want {
            break;
        }
    }
    dst.finish(done.bytes).map_err(CopyError::Write)?;
    Ok(done)
}

/// Writes runs of data grains of `block`, skips runs of zero grains;
/// returns the bytes written.
fn write_sparse(dst: &mut dyn Sink, block: &[u8]) -> io::Result<u64> {
    let mut written = 0;
    let mut at = 0;
    while at < block.len() {
        let zero = is_zero(&block[at..(at + GRAIN).min(block.len())]);
        let mut end = at;
        while end < block.len() && is_zero(&block[end..(end + GRAIN).min(block.len())]) == zero {
            end = (end + GRAIN).min(block.len());
        }
        if zero {
            dst.skip((end - at) as u64)?;
        } else {
            dst.write_all(&block[at..end])?;
            written += (end - at) as u64;
        }
        at = end;
    }
    Ok(written)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Cursor;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::MetadataExt;
    use std::path::PathBuf;

    const MIB: usize = 1 << 20;

    /// A fresh path in the temporary folder, removed when dropped.
    pub(crate) struct Temp(pub PathBuf);

    impl Temp {
        pub(crate) fn new(name: &str) -> Temp {
            use std::sync::atomic::{AtomicU32, Ordering};
            static N: AtomicU32 = AtomicU32::new(0);
            let n = N.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("nova-disks-test-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir.join(name))
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            if let Some(dir) = self.0.parent() {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }

    /// 1 MiB of data, 5 MiB of zeros, 3 bytes of data, 2 MiB of zeros,
    /// 100 bytes of data at the very end: 8 MiB + 103 bytes.
    pub(crate) fn pattern() -> Vec<u8> {
        let mut v = vec![0u8; 8 * MIB + 103];
        for (i, b) in v[..MIB].iter_mut().enumerate() {
            *b = (i % 251) as u8 + 1;
        }
        v[6 * MIB..6 * MIB + 3].copy_from_slice(b"abc");
        let n = v.len();
        v[n - 100..].fill(7);
        v
    }

    /// Reads at most `n` bytes at a time, and is interrupted every other call.
    struct Dribble<R> {
        inner: R,
        n: usize,
        calls: u32,
    }

    impl<R: Read> Read for Dribble<R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.calls += 1;
            if self.calls.is_multiple_of(2) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let n = buf.len().min(self.n);
            self.inner.read(&mut buf[..n])
        }
    }

    fn seek_data(f: &File, from: i64) -> i64 {
        // SAFETY: lseek on an open descriptor only moves its offset.
        unsafe { libc::lseek(f.as_raw_fd(), from, libc::SEEK_DATA) }
    }

    #[test]
    fn zeros_become_holes_and_the_bytes_stay_the_same() {
        let data = pattern();
        let t = Temp::new("a.img");
        let file = File::create(&t.0).unwrap();
        let mut calls = Vec::new();
        let done = copy(&mut Cursor::new(&data), &mut SparseFile(file), u64::MAX, &mut |n| {
            calls.push(n);
            Flow::Go
        })
        .unwrap();
        assert_eq!(done.bytes, data.len() as u64);
        assert_eq!(done.written, (MIB + GRAIN + 103) as u64, "the 3 bytes take a grain, the short last block is written whole");
        assert_eq!(std::fs::read(&t.0).unwrap(), data);
        let f = File::open(&t.0).unwrap();
        let meta = f.metadata().unwrap();
        assert!(meta.blocks() * 512 < 2 * MIB as u64, "{} blocks for {} bytes", meta.blocks(), meta.len());
        // Where filesystems tell holes apart, the 5 MiB of zeros is one.
        let next = seek_data(&f, MIB as i64 + 4096);
        if next >= 0 {
            assert!(next >= 6 * MIB as i64 - GRAIN as i64, "data next at {next}");
        }
        assert_eq!(calls.first(), Some(&0));
        assert_eq!(calls.last(), Some(&(data.len() as u64)));
        assert!(calls.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn short_reads_and_interruptions_change_nothing() {
        let data = pattern();
        let mut out = Vec::new();
        let mut src = Dribble { inner: Cursor::new(&data), n: 1000, calls: 0 };
        let done = copy(&mut src, &mut Dense(&mut out, |_| Ok(())), u64::MAX, &mut |_| Flow::Go).unwrap();
        assert_eq!(done, Copied { bytes: data.len() as u64, written: data.len() as u64 });
        assert_eq!(out, data, "a dense sink gets the zeros too");
    }

    #[test]
    fn a_limit_stops_the_copy() {
        let data = pattern();
        let mut out = Vec::new();
        let done = copy(&mut Cursor::new(&data), &mut Dense(&mut out, |_| Ok(())), 5 * MIB as u64 + 7, &mut |_| Flow::Go).unwrap();
        assert_eq!(done.bytes, 5 * MIB as u64 + 7);
        assert_eq!(out, data[..5 * MIB + 7]);
    }

    #[test]
    fn a_stop_ends_it_at_once() {
        let data = pattern();
        let mut out = Vec::new();
        let mut seen = 0;
        let r = copy(&mut Cursor::new(&data), &mut Dense(&mut out, |_| Ok(())), u64::MAX, &mut |n| {
            seen += 1;
            if n > 0 { Flow::Stop } else { Flow::Go }
        });
        assert!(matches!(r, Err(CopyError::Stopped)));
        assert_eq!((seen, out.len()), (2, BLOCK), "one block, then the stop");
    }

    #[test]
    fn errors_say_which_side() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("bad sector"))
            }
        }
        let mut out = Vec::new();
        assert!(matches!(copy(&mut Broken, &mut Dense(&mut out, |_| Ok(())), 10, &mut |_| Flow::Go), Err(CopyError::Read(_))));
        let mut full = [0u8; 10];
        let mut sink = Dense(&mut full[..], |_| Ok(()));
        assert!(matches!(copy(&mut Cursor::new(vec![1u8; 100]), &mut sink, 100, &mut |_| Flow::Go), Err(CopyError::Write(_))));
    }

    #[test]
    fn zero_check() {
        assert!(is_zero(&[0; 37]) && is_zero(&[]));
        let mut b = [0u8; 37];
        b[36] = 1;
        assert!(!is_zero(&b));
        b[36] = 0;
        b[3] = 9;
        assert!(!is_zero(&b));
        assert_eq!(Aligned::new(8192).get().as_ptr() as usize % ALIGN, 0);
    }
}
