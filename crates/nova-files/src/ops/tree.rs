// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Copying a whole tree: folders walked by descriptor ([`fd`]) with a
//! stack of open folders rather than recursion, so neither a deep tree nor
//! a folder swapped for a link mid-copy leads anywhere unexpected. Each
//! file is cloned when the disk can share its blocks (`FICLONE` on btrfs,
//! XFS, bcachefs — `cp --reflink=auto`, the default since coreutils 9.0),
//! else copied hole by hole ([`sparse`]) or in pieces by the kernel
//! (`copy_file_range`, which falls back to read/write by itself).

use super::copy::Left;
use super::fd::{os, Dir, Stat};
use super::meta::Keep;
use super::remove::remove_at_forced;
use super::sparse;
use super::*;
use std::{
    ffi::{CStr, CString},
    os::fd::AsRawFd,
};

/// Pieces a file is copied in, so a big one can be cancelled midway and
/// shows progress: 8 MiB takes well under a second even on a slow stick.
const CHUNK: u64 = 8 << 20;

/// A folder being copied: both sides open, the names still to go.
struct Frame {
    src: Dir,
    dst: Dir,
    names: std::vec::IntoIter<CString>,
    st: Stat,
    from: PathBuf,
    to: PathBuf,
}

/// Why one item failed: what a copy may step over and name (an original
/// it may not read, a link the target disk cannot hold) or anything else,
/// which stops it.
enum Fail {
    Skip(io::Error),
    Other(io::Error),
}

/// Reading the original failed: no access may be stepped over, anything
/// else (a failing disk) stops the copy.
fn unread(e: io::Error) -> Fail {
    if e.kind() == io::ErrorKind::PermissionDenied { Fail::Skip(e) } else { Fail::Other(e) }
}

impl From<io::Error> for Fail {
    fn from(e: io::Error) -> Self {
        Fail::Other(e)
    }
}

impl Fail {
    fn into_inner(self) -> io::Error {
        match self {
            Fail::Skip(e) | Fail::Other(e) => e,
        }
    }
}

/// Copy `src` to the free name `dst`. `made` turns true once `dst` itself
/// exists: from then on cleaning up after a failure is the caller's job.
/// `keep`: how much of the metadata goes along ([`Keep`]).
/// `left`: what it leaves out, and whether it may ([`Left`]).
pub(super) fn copy_tree(src: &Path, dst: &Path, p: &Progress, left: &mut Left, made: &mut bool, keep: &mut Keep) -> io::Result<()> {
    p.check()?;
    let (sdir, sname) = Dir::parent_of(src)?;
    let (ddir, dname) = Dir::parent_of(dst)?;
    let mut walk = Walk { p, left, keep };
    let top = walk.item(&sdir, &sname, &ddir, &dname, src, dst, made).map_err(Fail::into_inner)?;
    let Some(top) = top else { return Ok(()) };
    let mut stack = vec![top];
    while let Some(f) = stack.last_mut() {
        p.check()?;
        let Some(name) = f.names.next() else {
            // Permissions and times last: a read-only folder must still
            // receive its contents, and receiving them changes its time.
            let f = stack.pop().expect("a frame was there");
            walk.keep.finish(f.dst.fd(), f.src.fd(), &f.st);
            continue;
        };
        let (from, to) = (f.from.join(os(&name)), f.to.join(os(&name)));
        // Inside a folder this copy made: removed together with it.
        match walk.item(&f.src, &name, &f.dst, &name, &from, &to, &mut true) {
            Ok(Some(inner)) => stack.push(inner),
            Ok(None) => {}
            // Only what it may not read: a full disk or a cancel still
            // stops the whole copy.
            Err(Fail::Skip(err)) if walk.left.tolerant => {
                let _ = remove_at_forced(&f.dst, &name);
                walk.left.unread.push((from, err));
            }
            Err(e) => return Err(e.into_inner()),
        }
    }
    Ok(())
}

struct Walk<'a> {
    p: &'a Progress,
    left: &'a mut Left,
    keep: &'a mut Keep,
}

impl Walk<'_> {
    /// Copy `sname` in `sdir` to `dname` in `ddir` (paths `from`, `to` for
    /// reports and links); a folder comes back as a frame to walk.
    #[allow(clippy::too_many_arguments)] // two sides, each a folder, a name and a path, plus `made`
    fn item(&mut self, sdir: &Dir, sname: &CStr, ddir: &Dir, dname: &CStr, from: &Path, to: &Path, made: &mut bool) -> Result<Option<Frame>, Fail> {
        let st = sdir.stat_at(sname).map_err(unread)?;
        if st.is_link() {
            let target = sdir.read_link(sname).map_err(unread)?;
            ddir.symlink_at(&target, dname).map_err(no_links)?;
            *made = true;
            self.keep.finish_link(ddir, dname, &st, from, to);
            Ok(None)
        } else if st.is_dir() {
            let src = sdir.open_at(sname).map_err(unread)?;
            let names = src.names().map_err(unread)?;
            // Only its owner may reach into it while it is being filled.
            ddir.mkdir_at(dname, 0o700)?;
            *made = true;
            let dst = ddir.open_at(dname)?;
            let st = src.stat()?;
            Ok(Some(Frame { src, dst, names: names.into_iter(), st, from: from.to_owned(), to: to.to_owned() }))
        } else if st.is_file() {
            let (file, st) = match sdir.open_file(sname) {
                Ok(f) => f,
                // Became a pipe or a device since it was looked at.
                Err(e) if e.kind() == io::ErrorKind::InvalidInput => {
                    self.left.special += 1;
                    return Ok(None);
                }
                Err(e) => return Err(unread(e)),
            };
            if self.keep.linked(&st, ddir, dname, to)? {
                *made = true;
                self.p.add_bytes(st.size);
                return Ok(None);
            }
            copy_file(&file, &st, ddir, dname, self.p, made, self.keep)?;
            Ok(None)
        } else {
            // Pipe, socket or device: reading one blocks or never ends.
            self.left.special += 1;
            Ok(None)
        }
    }
}

/// FAT and exFAT hold no links (EPERM), some FUSE disks none either.
fn no_links(e: io::Error) -> Fail {
    match e.raw_os_error() {
        Some(libc::EPERM | libc::ENOTSUP | libc::ENOSYS) => Fail::Skip(io::Error::new(io::ErrorKind::Unsupported, "этот диск не хранит ссылки (FAT, exFAT)")),
        _ => Fail::Other(e),
    }
}

/// Copy the open file `from` (`st`) to the new `name` in `dir`. The target
/// is created exclusively: an existing file or a dangling link at that
/// name is never written through.
fn copy_file(from: &fs::File, st: &Stat, dir: &Dir, name: &CStr, p: &Progress, made: &mut bool, keep: &Keep) -> io::Result<()> {
    use std::io::Read;
    let mut to = dir.create_file(name, keep.mode(st))?;
    *made = true;
    if clone(from, &to) {
        p.add_bytes(st.size);
    } else if !(sparse::has_holes(st.size, st.blocks) && sparse::copy_sparse(from, &to, st.size, CHUNK, p)?) {
        loop {
            p.check()?;
            // `io::copy` between files uses the kernel copy (copy_file_range).
            let n = io::copy(&mut from.take(CHUNK), &mut to)?;
            if n == 0 {
                break;
            }
            p.add_bytes(n);
        }
    }
    keep.finish(to.as_raw_fd(), from.as_raw_fd(), st);
    Ok(())
}

/// `FICLONE` from `<linux/fs.h>`: `_IOW(0x94, 9, int)`.
const FICLONE: libc::c_ulong = 0x4004_9409;

/// Share all of `from`'s blocks with the empty `to` (a reflink): instant
/// and taking no space until either changes. False where the disk cannot
/// (ext4, another disk, FAT): nothing was written, the caller copies.
fn clone(from: &fs::File, to: &fs::File) -> bool {
    // SAFETY: two descriptors we hold open; FICLONE takes the source's as its argument.
    unsafe { libc::ioctl(to.as_raw_fd(), FICLONE, from.as_raw_fd()) == 0 }
}

/// `path` as a C string (tests).
#[cfg(test)]
pub(super) fn c(path: &Path) -> CString {
    super::fd::cstr(path.as_os_str()).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-tree-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_tree_deeper_than_the_descriptor_limit_copies() {
        let d = tmp("deep");
        // Deeper than a default soft limit of 1024 descriptors would allow
        // at two per level, and past PATH_MAX in full paths.
        let mut deep = d.join("src");
        fs::create_dir(&deep).unwrap();
        let mut dir = Dir::open(&deep).unwrap();
        for _ in 0..600 {
            dir.mkdir_at(&c(Path::new("dddddddd")), 0o755).unwrap();
            dir = dir.open_at(&c(Path::new("dddddddd"))).unwrap();
            deep.push("dddddddd");
        }
        drop(dir.create_file(&c(Path::new("leaf")), 0o644).unwrap());
        let p = Progress::default();
        copy_tree(&d.join("src"), &d.join("copy"), &p, &mut Left::copy(), &mut false, &mut Keep::copy()).unwrap();
        let mut dir = Dir::open(&d.join("copy")).unwrap();
        for _ in 0..600 {
            dir = dir.open_at(&c(Path::new("dddddddd"))).unwrap();
        }
        assert!(dir.stat_at(&c(Path::new("leaf"))).unwrap().is_file(), "the deepest file arrived");
        for top in ["src", "copy"] {
            super::super::remove::remove_tree_forced(&d.join(top)).unwrap();
        }
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn links_inside_are_copied_as_links_and_never_followed() {
        let d = tmp("links");
        let outside = d.join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("secret"), "s").unwrap();
        fs::create_dir(d.join("src")).unwrap();
        std::os::unix::fs::symlink(&outside, d.join("src/out")).unwrap();
        copy_tree(&d.join("src"), &d.join("copy"), &Progress::default(), &mut Left::copy(), &mut false, &mut Keep::copy()).unwrap();
        assert_eq!(fs::read_link(d.join("copy/out")).unwrap(), outside);
        assert!(fs::symlink_metadata(d.join("copy/out")).unwrap().file_type().is_symlink());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn names_that_are_not_utf8_copy_byte_for_byte() {
        let d = tmp("bytes");
        let odd = OsStr::from_bytes(b"\xff\xfe-\xd0");
        fs::create_dir_all(d.join("src").join(odd)).unwrap();
        fs::write(d.join("src").join(odd).join(odd), "x").unwrap();
        copy_tree(&d.join("src"), &d.join("copy"), &Progress::default(), &mut Left::copy(), &mut false, &mut Keep::copy()).unwrap();
        assert_eq!(fs::read(d.join("copy").join(odd).join(odd)).unwrap(), b"x");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_clone_or_a_copy_gives_the_same_bytes() {
        let d = tmp("clone");
        let data: Vec<u8> = (0..3 * CHUNK as usize / 2).map(|i| (i % 251) as u8).collect();
        fs::write(d.join("big"), &data).unwrap();
        let p = Progress::default();
        copy_tree(&d.join("big"), &d.join("copy"), &p, &mut Left::copy(), &mut false, &mut Keep::copy()).unwrap();
        assert!(fs::read(d.join("copy")).unwrap() == data);
        assert_eq!(p.bytes(), data.len() as u64, "progress reaches the length, cloned or copied");
        fs::remove_dir_all(&d).unwrap();
    }

    /// Copies and moves onto real disks of other kinds, when given:
    /// `NOVA_FILES_TEST_DISKS=/mnt/fat:/mnt/exfat:/mnt/ntfs:/mnt/btrfs`
    /// (folders on mounted disks, writable by this user). Skipped without.
    #[test]
    fn copies_onto_disks_of_other_kinds() {
        let Some(disks) = std::env::var_os("NOVA_FILES_TEST_DISKS") else { return };
        let d = tmp("kinds");
        let src = d.join("project");
        fs::create_dir_all(src.join("ro")).unwrap();
        fs::write(src.join("notes.txt"), "заметки").unwrap();
        fs::write(src.join("ro/inner.txt"), "inner").unwrap();
        let big: Vec<u8> = (0..20 << 20).map(|i: u32| (i % 253) as u8).collect();
        fs::write(src.join("big.bin"), &big).unwrap();
        std::os::unix::fs::symlink("notes.txt", src.join("link")).unwrap();
        fs::set_permissions(src.join("notes.txt"), fs::Permissions::from_mode(0o640)).unwrap();
        fs::set_permissions(src.join("ro"), fs::Permissions::from_mode(0o555)).unwrap();
        for disk in std::env::split_paths(&disks) {
            let dest = disk.join(format!("nova-kinds-{}", std::process::id()));
            let _ = super::super::remove::remove_tree_forced(&dest);
            fs::create_dir(&dest).unwrap();
            let r = copy_into(std::slice::from_ref(&src), &dest, &Progress::default());
            assert_eq!(r.done, [dest.join("project")], "{}: {:?}", disk.display(), r.failed);
            let copy = dest.join("project");
            assert!(fs::read(copy.join("big.bin")).unwrap() == big, "{}: every byte", disk.display());
            assert_eq!(fs::read_to_string(copy.join("ro/inner.txt")).unwrap(), "inner");
            // A disk without links names the one it left out.
            let link_kept = fs::symlink_metadata(copy.join("link")).is_ok_and(|m| m.file_type().is_symlink());
            assert!(link_kept || r.failed.iter().any(|(p, _)| p.ends_with("link")), "{}: {:?}", disk.display(), r.failed);
            // A move of a file across disks: the original goes once the copy is on the disk.
            let moved_src = d.join("move-me.txt");
            fs::write(&moved_src, "move").unwrap();
            let r = move_into(std::slice::from_ref(&moved_src), &dest, &Progress::default());
            assert!(r.failed.is_empty(), "{}: {:?}", disk.display(), r.failed);
            assert!(!moved_src.exists() && fs::read_to_string(dest.join("move-me.txt")).unwrap() == "move");
            super::super::remove::remove_tree_forced(&dest).unwrap();
        }
        fs::set_permissions(src.join("ro"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir_all(&d).unwrap();
    }
}
