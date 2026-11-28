// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A file's tags on the disk: read and written in its `user.xdg.tags`
//! attribute. Links are followed (the tags are the target's, as Finder
//! shows them). Blocking: called on the worker threads only.

use super::XATTR;
use std::{
    ffi::CString,
    io,
    os::unix::ffi::OsStrExt,
    path::Path,
};

fn c_path(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
}

fn name() -> CString {
    CString::new(XATTR).expect("no NUL in the attribute's name")
}

/// No tags rather than an error: the attribute is not there, the disk
/// cannot keep attributes, or the item is gone.
fn none(err: &io::Error) -> bool {
    matches!(err.raw_os_error(), Some(libc::ENODATA | libc::ENOTSUP | libc::ENOENT | libc::ENOTDIR | libc::EACCES | libc::ELOOP | libc::EPERM))
}

/// The tags of `path`; none when it has none or cannot have any.
pub fn read(path: &Path) -> Vec<String> {
    match value(path) {
        Ok(v) => super::parse(&v),
        Err(err) if none(&err) => Vec::new(),
        Err(err) => {
            tracing::debug!(path = %path.display(), %err, "files: tags not read");
            Vec::new()
        }
    }
}

fn value(path: &Path) -> io::Result<Vec<u8>> {
    let (p, n) = (c_path(path)?, name());
    // SAFETY: valid C strings; an empty buffer asks for the size.
    let size = unsafe { libc::getxattr(p.as_ptr(), n.as_ptr(), std::ptr::null_mut(), 0) };
    let size = usize::try_from(size).map_err(|_| io::Error::last_os_error())?;
    let mut buf = vec![0u8; size];
    // SAFETY: the buffer is `size` bytes long.
    let got = unsafe { libc::getxattr(p.as_ptr(), n.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
    let got = usize::try_from(got).map_err(|_| io::Error::last_os_error())?;
    buf.truncate(got);
    Ok(buf)
}

/// Put `tags` on `path` (none: the attribute is removed). The error says
/// why in the person's words when the disk cannot keep tags.
pub fn write(path: &Path, tags: &[String]) -> io::Result<()> {
    let (p, n) = (c_path(path)?, name());
    let value = super::format(tags);
    // SAFETY: valid C strings and a buffer of the stated length.
    let rc = if value.is_empty() {
        unsafe { libc::removexattr(p.as_ptr(), n.as_ptr()) }
    } else {
        unsafe { libc::setxattr(p.as_ptr(), n.as_ptr(), value.as_ptr().cast(), value.len(), 0) }
    };
    if rc == 0 {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    match err.raw_os_error() {
        Some(libc::ENODATA) if value.is_empty() => Ok(()),
        Some(libc::ENOTSUP) => Err(io::Error::other("этот диск не хранит теги")),
        Some(libc::EACCES | libc::EPERM) => Err(io::Error::other("нет прав менять этот объект")),
        Some(libc::EROFS) => Err(io::Error::other("диск только для чтения")),
        Some(libc::ENOENT) => Err(io::Error::other("его больше нет")),
        _ => Err(err),
    }
}

/// Whether the disk under `dir` keeps attributes at all (tests).
#[cfg(test)]
pub(crate) fn supported(dir: &Path) -> bool {
    let probe = dir.join(".nova-tags-probe");
    let _ = std::fs::write(&probe, b"");
    let ok = write(&probe, &["x".into()]).is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_kept_in_the_file_and_taken_off() {
        let d = std::env::temp_dir().join(format!("nova-files-tags-attr-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        if !supported(&d) {
            eprintln!("skipped: the temp disk keeps no user attributes");
            return;
        }
        let f = d.join("смета.xlsx");
        std::fs::write(&f, b"x").unwrap();
        assert!(read(&f).is_empty());
        write(&f, &["Красный".into(), "Работа".into()]).unwrap();
        assert_eq!(read(&f), ["Красный", "Работа"]);
        // A folder keeps them as well, and a link shows its target's.
        let sub = d.join("Проекты");
        std::fs::create_dir(&sub).unwrap();
        write(&sub, &["Зелёный".into()]).unwrap();
        std::os::unix::fs::symlink(&sub, d.join("ссылка")).unwrap();
        assert_eq!(read(&d.join("ссылка")), ["Зелёный"]);
        write(&f, &[]).unwrap();
        write(&f, &[]).unwrap();
        assert!(read(&f).is_empty(), "taken off, and taking none off again is no error");
        assert!(read(&d.join("нет такого")).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
