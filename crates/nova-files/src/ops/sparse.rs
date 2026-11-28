// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Copying a file with holes (a VM disk, a database, `truncate -s`) so the
//! copy keeps them, like `cp --sparse=auto`: only the data ranges the source
//! reports through `lseek(SEEK_DATA / SEEK_HOLE)` are copied, and the length
//! is set last, so a hole at the end stays a hole.
//!
//! Progress: a hole counts as done the moment it is passed, so the bytes
//! shown still add up to the file's length, as with a plain copy.

use super::*;
use std::io::{Seek, SeekFrom};
use std::os::fd::AsRawFd;

/// Smaller files are copied plainly: their holes save little.
const SMALL: u64 = 128 << 10;

/// Worth copying hole by hole: a big file taking fewer blocks than its length.
pub(super) fn has_holes(len: u64, blocks: u64) -> bool {
    len >= SMALL && blocks.saturating_mul(512) < len
}

/// Where the next data (`SEEK_DATA`) or hole (`SEEK_HOLE`) at or after `at`
/// starts; None when there is none (ENXIO: past the last data, or past the end).
fn next(f: &fs::File, at: u64, whence: libc::c_int) -> io::Result<Option<u64>> {
    let at = libc::off_t::try_from(at).map_err(|_| invalid("смещение вне файла"))?;
    // Safety: lseek only moves the offset of a descriptor we hold open.
    let r = unsafe { libc::lseek(f.as_raw_fd(), at, whence) };
    if let Ok(r) = u64::try_from(r) {
        return Ok(Some(r));
    }
    let e = io::Error::last_os_error();
    if e.raw_os_error() == Some(libc::ENXIO) {
        Ok(None)
    } else {
        Err(e)
    }
}

/// Copy `from` (`len` bytes long) into the new, empty `to`, keeping its holes,
/// `chunk` bytes at a time. Ok(false) when the file system cannot tell where
/// the holes are (lseek: EINVAL): nothing was written, the caller copies plainly.
pub(super) fn copy_sparse(from: &fs::File, to: &fs::File, len: u64, chunk: u64, p: &Progress) -> io::Result<bool> {
    let mut at = 0;
    let mut first = true;
    while at < len {
        p.check()?;
        let data = match next(from, at, libc::SEEK_DATA) {
            Ok(d) => d.unwrap_or(len).min(len),
            Err(e) if first && matches!(e.raw_os_error(), Some(libc::EINVAL | libc::EOPNOTSUPP)) => return Ok(false),
            Err(e) => return Err(e),
        };
        first = false;
        // The hole passed counts as copied.
        if data > at {
            p.add_bytes(data - at);
        }
        at = data;
        if at >= len {
            break;
        }
        // No hole after data that exists: the file shrank under us.
        let Some(hole) = next(from, at, libc::SEEK_HOLE)? else { break };
        let hole = hole.min(len);
        (&*from).seek(SeekFrom::Start(at))?;
        (&*to).seek(SeekFrom::Start(at))?;
        while at < hole {
            p.check()?;
            let n = io::copy(&mut io::Read::take(from, (hole - at).min(chunk)), &mut &*to)?;
            if n == 0 {
                // Shrank under us: the copy ends where the source did.
                return to.set_len(at).map(|()| true);
            }
            p.add_bytes(n);
            at += n;
        }
    }
    // Up to `len`, without writing: a hole at the end stays a hole.
    to.set_len(at)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::fs::FileExt;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-sparse-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// 16 MiB: data at the start, at 3 MiB and at 9 MiB, a hole at the end.
    fn holey(path: &Path) -> u64 {
        let f = fs::File::create(path).unwrap();
        let len = 16 << 20;
        f.set_len(len).unwrap();
        f.write_all_at(&[1u8; 4096], 0).unwrap();
        f.write_all_at(&[2u8; 5000], 3 << 20).unwrap();
        f.write_all_at(&[3u8; 4096], 9 << 20).unwrap();
        len
    }

    fn holes(path: &Path) -> bool {
        let m = fs::metadata(path).unwrap();
        has_holes(m.len(), m.blocks())
    }

    fn used(path: &Path) -> u64 {
        fs::metadata(path).unwrap().blocks() * 512
    }

    #[test]
    fn a_copy_keeps_the_holes_and_every_byte() {
        let d = tmp("keep");
        let len = holey(&d.join("src"));
        fs::create_dir(d.join("dest")).unwrap();
        let p = Progress::default();
        let r = copy_into(&[d.join("src")], &d.join("dest"), &p);
        assert_eq!(r.done, [d.join("dest/src")]);
        let copy = d.join("dest/src");
        assert!(fs::read(&copy).unwrap() == fs::read(d.join("src")).unwrap(), "byte for byte");
        assert_eq!(p.bytes(), len, "holes count toward progress: it reaches the length");
        if holes(&d.join("src")) {
            assert!(used(&copy) < len / 2, "still sparse: {} of {len}", used(&copy));
        }
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_move_across_disks_keeps_the_holes() {
        let d = tmp("move");
        let len = holey(&d.join("src"));
        let want = fs::read(d.join("src")).unwrap();
        let sparse = holes(&d.join("src"));
        let moved = d.join("moved");
        assert!(super::super::copy::copy_then_remove(&d.join("src"), &moved, &Progress::default(), &mut Report::default()).unwrap());
        assert!(!d.join("src").exists() && fs::read(&moved).unwrap() == want);
        if sparse {
            assert!(used(&moved) < len / 2, "still sparse: {} of {len}", used(&moved));
        }
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_trailing_hole_keeps_the_length() {
        let d = tmp("tail");
        let src = d.join("src");
        let f = fs::File::create(&src).unwrap();
        (&f).write_all(&[9u8; 4096]).unwrap();
        f.set_len(8 << 20).unwrap();
        let to = fs::File::create(d.join("dst")).unwrap();
        let done = copy_sparse(&fs::File::open(&src).unwrap(), &to, 8 << 20, 1 << 20, &Progress::default()).unwrap();
        drop(to);
        let copy = fs::read(d.join("dst")).unwrap();
        assert_eq!(copy.len(), 8 << 20, "length kept ({done})");
        assert!(copy[..4096].iter().all(|&b| b == 9) && copy[4096..].iter().all(|&b| b == 0));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_file_all_hole_copies_to_nothing_but_its_length() {
        let d = tmp("empty");
        let f = fs::File::create(d.join("src")).unwrap();
        f.set_len(4 << 20).unwrap();
        let to = fs::File::create(d.join("dst")).unwrap();
        copy_sparse(&fs::File::open(d.join("src")).unwrap(), &to, 4 << 20, 1 << 20, &Progress::default()).unwrap();
        assert_eq!(fs::metadata(d.join("dst")).unwrap().len(), 4 << 20);
        assert!(fs::read(d.join("dst")).unwrap().iter().all(|&b| b == 0));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn cancelled_half_way_leaves_nothing_behind() {
        let d = tmp("cancel");
        holey(&d.join("src"));
        fs::create_dir(d.join("dest")).unwrap();
        // Cancels on the first progress it hears of: after the first piece.
        let me = std::sync::Arc::new(std::sync::OnceLock::<std::sync::Weak<Progress>>::new());
        let wake = {
            let me = me.clone();
            std::sync::Arc::new(move || {
                if let Some(p) = me.get().and_then(std::sync::Weak::upgrade) {
                    p.cancel();
                }
            })
        };
        let p = std::sync::Arc::new(Progress::new(Some(wake)));
        me.set(std::sync::Arc::downgrade(&p)).unwrap();
        let r = copy_into(&[d.join("src")], &d.join("dest"), &p);
        assert!(p.bytes() > 0, "it had started");
        assert!(r.cancelled && r.done.is_empty());
        assert_eq!(fs::read_dir(d.join("dest")).unwrap().count(), 0, "no half copy");
        fs::remove_dir_all(&d).unwrap();
    }
}
