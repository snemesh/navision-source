// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Writing a file over in place, for when a new file may not take its
//! place: room for the new text is taken on the disk before a byte is
//! changed, and if the write fails anyway, the old text is put back, so
//! a full disk never leaves the file cut short.

use super::stamp::Stamp;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::path::Path;

/// Write `bytes` over the file at `target` (made if it is not there).
pub fn write(target: &Path, bytes: &[u8]) -> io::Result<Stamp> {
    // The old text, to put back; a file that may be written but not read
    // (rare) is written without that net.
    let (mut f, old) = match OpenOptions::new().read(true).write(true).create(true).truncate(false).open(target) {
        Ok(mut f) => {
            let mut old = Vec::new();
            f.read_to_end(&mut old)?;
            (f, Some(old))
        }
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => (OpenOptions::new().write(true).open(target)?, None),
        Err(e) => return Err(e),
    };
    reserve(&f, bytes.len())?;
    if let Err(e) = put(&mut f, bytes) {
        if let Some(old) = old {
            if let Err(back) = put(&mut f, &old) {
                tracing::warn!(%back, path = %target.display(), "editor: the old text was not put back after a failed save");
            }
        }
        return Err(e);
    }
    Ok(Stamp::of(&f.metadata()?))
}

/// `bytes` as the whole of `f`, flushed to the disk.
fn put(f: &mut File, bytes: &[u8]) -> io::Result<()> {
    f.seek(SeekFrom::Start(0))?;
    f.write_all(bytes)?;
    f.set_len(bytes.len() as u64)?;
    f.sync_all()
}

/// Take room for `len` bytes on the disk: a full disk fails here, while
/// the file is still whole. A file system that cannot say so ahead is
/// no failure: the write finds out, and the old text goes back.
fn reserve(f: &File, len: usize) -> io::Result<()> {
    let len = libc::off_t::try_from(len).map_err(io::Error::other)?;
    // posix_fallocate gives the error back rather than in errno.
    match unsafe { libc::posix_fallocate(f.as_raw_fd(), 0, len) } {
        0 | libc::EOPNOTSUPP | libc::EINVAL | libc::ENODEV | libc::ESPIPE => Ok(()),
        e => Err(io::Error::from_raw_os_error(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn written_over_whole_shorter_or_longer() {
        let d = std::env::temp_dir().join(format!("nova-editor-inplace-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let f = d.join("a.txt");
        fs::write(&f, "a long old text").unwrap();
        let stamp = write(&f, b"short").unwrap();
        assert_eq!(fs::read(&f).unwrap(), b"short");
        assert_eq!(Stamp::read(&f).unwrap(), Some(stamp));
        write(&f, b"a text longer than before").unwrap();
        assert_eq!(fs::read(&f).unwrap(), b"a text longer than before");
        write(&d.join("new"), b"x").unwrap();
        assert_eq!(fs::read(d.join("new")).unwrap(), b"x");
        fs::remove_dir_all(d).unwrap();
    }

    /// No room for the new text: said before the file is touched.
    #[test]
    fn no_room_is_found_before_the_file_is_touched() {
        let d = std::env::temp_dir().join(format!("nova-editor-inplace-room-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let f = d.join("a.txt");
        fs::write(&f, "old").unwrap();
        assert!(reserve(&File::options().write(true).open(&f).unwrap(), 1 << 62).is_err(), "no disk has 4 EiB free");
        assert_eq!(fs::read(&f).unwrap(), b"old");
        fs::remove_dir_all(d).unwrap();
    }
}
