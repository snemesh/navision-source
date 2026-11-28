// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a file is beyond its bytes, carried to the new file that takes
//! its place on a save: its permissions, its group and its extended
//! attributes (ACLs are among them). What cannot be carried says so, and
//! the save writes the old file over in place instead, so nothing of it
//! is lost.

use std::ffi::{CStr, CString};
use std::fs::{File, Metadata};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// The extended attributes of a file: names and values.
pub struct Attrs(Vec<(CString, Vec<u8>)>);

impl Attrs {
    /// Those of the file at `path`; none where the file system keeps none.
    pub fn of(path: &Path) -> io::Result<Self> {
        let c = CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other)?;
        let names = match grow(|buf| unsafe { libc::listxattr(c.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) }) {
            Ok(n) => n,
            Err(e) if e.raw_os_error() == Some(libc::ENOTSUP) => return Ok(Self(Vec::new())),
            Err(e) => return Err(e),
        };
        let mut out = Vec::new();
        for name in names.split(|&b| b == 0).filter(|n| !n.is_empty()) {
            let name = CString::new(name).map_err(io::Error::other)?;
            match grow(|buf| unsafe { libc::getxattr(c.as_ptr(), name.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) }) {
                Ok(value) => out.push((name, value)),
                // Gone between the list and the read.
                Err(e) if e.raw_os_error() == Some(libc::ENODATA) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(Self(out))
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Make `f`, the new file, what `old` is: its permissions, its group and
/// `attrs`. An error: it cannot be, and the new file is not to be used.
pub fn carry(f: &File, old: &Metadata, attrs: &Attrs) -> io::Result<()> {
    if f.metadata()?.gid() != old.gid() {
        std::os::unix::fs::fchown(f, None, Some(old.gid()))?;
    }
    for (name, value) in &attrs.0 {
        match set(f, name, value) {
            Ok(()) => {}
            // A security label is the system's to give the new file.
            Err(_) if name.to_bytes().starts_with(b"security.") => {}
            Err(e) => return Err(e),
        }
    }
    // Last: a group change clears the set-group-ID bit.
    f.set_permissions(old.permissions())
}

fn set(f: &File, name: &CStr, value: &[u8]) -> io::Result<()> {
    let r = unsafe { libc::fsetxattr(f.as_raw_fd(), name.as_ptr(), value.as_ptr().cast(), value.len(), 0) };
    if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// The bytes a `*xattr` call gives: asked for the size first, then read
/// into a buffer that big (again if it grew meanwhile).
fn grow(mut call: impl FnMut(&mut [u8]) -> libc::ssize_t) -> io::Result<Vec<u8>> {
    loop {
        let n = call(&mut []);
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut buf = vec![0u8; n as usize];
        let got = call(&mut buf);
        if got >= 0 {
            buf.truncate(got as usize);
            return Ok(buf);
        }
        let e = io::Error::last_os_error();
        if e.raw_os_error() != Some(libc::ERANGE) {
            return Err(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn attributes_mode_and_group_go_to_the_new_file() {
        let d = std::env::temp_dir().join(format!("nova-editor-keep-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let (old, new) = (d.join("old"), d.join("new"));
        fs::write(&old, "1").unwrap();
        fs::set_permissions(&old, fs::Permissions::from_mode(0o640)).unwrap();
        let name = CString::new("user.nova.test").unwrap();
        let had = set(&File::open(&old).unwrap(), &name, b"v").is_ok();
        let attrs = Attrs::of(&old).unwrap();
        assert_eq!(attrs.is_empty(), !had, "read back what was set (when the file system keeps them)");
        let f = File::create(&new).unwrap();
        carry(&f, &fs::metadata(&old).unwrap(), &attrs).unwrap();
        assert_eq!(fs::metadata(&new).unwrap().permissions().mode() & 0o7777, 0o640);
        if had {
            let copy = Attrs::of(&new).unwrap();
            assert!(copy.0.iter().any(|(n, v)| n.as_c_str() == name.as_c_str() && v == b"v"));
        }
        fs::remove_dir_all(d).unwrap();
    }
}
