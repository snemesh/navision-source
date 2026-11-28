// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a copy carries along besides the bytes. A move across disks is a
//! copy and then a delete, so it keeps all a rename would have kept, as
//! `mv` does: owner, permissions with setuid and setgid, access and change
//! times of files, folders and links, extended attributes (ACLs among
//! them), and hard links as links. A plain copy, as `cp` without `-p`,
//! keeps only the permissions (without setuid and setgid, which belong to
//! the original's owner), a file's modification time and the tags of a
//! file or folder (`user.xdg.tags`, [`crate::tags`]): a tag is what the
//! person put on it, as Finder's copy keeps it; other attributes are not
//! copied (an ACL or a security label belongs to where it was). What the target
//! disk cannot hold (attributes on FAT, an owner only root may give) is
//! left out: the bytes are what a copy must not lose.

use super::fd::{cstr, Dir, Stat};
use super::*;
use std::{
    ffi::{CStr, CString},
    os::fd::RawFd,
};

/// How much of the original a copy keeps, and the hard links it made.
pub(super) struct Keep {
    whole: bool,
    /// Files with more than one name, by device and inode: where the
    /// first name was copied to.
    links: HashMap<(u64, u64), PathBuf>,
    /// The target disk holds no hard links (FAT, exFAT): every name is
    /// copied as a file of its own, as a plain copy does (#490 п.3).
    no_links: bool,
}

impl Keep {
    /// A copy, as `cp`.
    pub(super) fn copy() -> Self {
        Self { whole: false, links: HashMap::new(), no_links: false }
    }

    /// The copy of a move: all of it, as `mv`.
    pub(super) fn moving() -> Self {
        Self { whole: true, links: HashMap::new(), no_links: false }
    }

    /// The mode a new file is made with.
    pub(super) fn mode(&self, st: &Stat) -> u32 {
        st.perms() & if self.whole { 0o7777 } else { 0o777 }
    }

    /// A file with another name copied already becomes a hard link to that
    /// copy, `name` in `dir`: true when it was made so. `to` is where this
    /// name goes, remembered for the next names. A disk that holds no
    /// links gets the name as a copy of its own (false) rather than the
    /// whole move failing.
    pub(super) fn linked(&mut self, st: &Stat, dir: &Dir, name: &CStr, to: &Path) -> io::Result<bool> {
        if !self.whole || self.no_links || st.nlink < 2 {
            return Ok(false);
        }
        let key = (st.dev, st.ino);
        if let Some(first) = self.links.get(&key) {
            return match dir.link_at(first, name) {
                Ok(()) => Ok(true),
                Err(e) if no_hard_links(&e) => {
                    self.no_links = true;
                    Ok(false)
                }
                Err(e) => Err(e),
            };
        }
        self.links.insert(key, to.to_owned());
        Ok(false)
    }

    /// The file or folder `dst` (open) has all its contents: give it what
    /// this copy keeps of `src` (open, metadata `st`). Permissions come
    /// after the owner (giving a file away clears setuid) and after a
    /// folder's contents (a read-only folder must still take them in);
    /// times come last, as writing changes them.
    ///
    /// Only the bytes are a must: a disk that cannot hold a mode (FAT,
    /// exFAT, NTFS through FUSE) or an owner gets the copy without it, as
    /// GNU `cp` and `mv` go on when preserving was not asked for.
    pub(super) fn finish(&self, dst: RawFd, src: RawFd, st: &Stat) {
        if self.whole {
            // SAFETY: two descriptors we hold open.
            unsafe { libc::fchown(dst, st.uid, st.gid) };
            copy_xattrs(&Fd(src), &Fd(dst));
        } else {
            copy_tags(&Fd(src), &Fd(dst));
        }
        // SAFETY: a descriptor we hold open.
        unsafe { libc::fchmod(dst, self.mode(st)) };
        let omit = libc::timespec { tv_sec: 0, tv_nsec: libc::UTIME_OMIT };
        let times = if self.whole {
            [st.atime, st.mtime]
        } else if st.is_file() {
            [omit, st.mtime]
        } else {
            return;
        };
        // SAFETY: a descriptor we hold open and two timespecs.
        unsafe { libc::futimens(dst, times.as_ptr()) };
    }

    /// The link `name` in `dir` was made from the link at `src` (`st`).
    /// A link has no mode of its own; with a move it keeps its owner,
    /// attributes and times.
    pub(super) fn finish_link(&self, dir: &Dir, name: &CStr, st: &Stat, src: &Path, dst: &Path) {
        if !self.whole {
            return;
        }
        // SAFETY: our descriptor and a valid C string; the link itself.
        unsafe { libc::fchownat(dir.fd(), name.as_ptr(), st.uid, st.gid, libc::AT_SYMLINK_NOFOLLOW) };
        // No *at calls for attributes before Linux 6.13: by path, not following.
        if let (Ok(s), Ok(d)) = (cstr(src.as_os_str()), cstr(dst.as_os_str())) {
            copy_xattrs(&Link(s), &Link(d));
        }
        let times = [st.atime, st.mtime];
        // SAFETY: our descriptor, a valid C string, two timespecs.
        unsafe { libc::utimensat(dir.fd(), name.as_ptr(), times.as_ptr(), libc::AT_SYMLINK_NOFOLLOW) };
    }
}

/// The error of a disk that holds no hard links: FAT and exFAT (EPERM),
/// some FUSE ones (ENOTSUP, ENOSYS), or one whose file has as many names
/// as it may (EMLINK).
fn no_hard_links(e: &io::Error) -> bool {
    matches!(e.raw_os_error(), Some(libc::EPERM | libc::ENOTSUP | libc::ENOSYS | libc::EMLINK))
}

/// Where extended attributes are read and written: an open file or
/// folder, or a link by path.
trait Attrs {
    fn list(&self, buf: &mut [u8]) -> isize;
    fn get(&self, name: &CStr, buf: &mut [u8]) -> isize;
    fn set(&self, name: &CStr, value: &[u8]) -> libc::c_int;
}

struct Fd(RawFd);
struct Link(CString);

// SAFETY (all below): our descriptors or valid C strings, and buffers of the stated length.
impl Attrs for Fd {
    fn list(&self, buf: &mut [u8]) -> isize {
        unsafe { libc::flistxattr(self.0, buf.as_mut_ptr().cast(), buf.len()) }
    }
    fn get(&self, name: &CStr, buf: &mut [u8]) -> isize {
        unsafe { libc::fgetxattr(self.0, name.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) }
    }
    fn set(&self, name: &CStr, value: &[u8]) -> libc::c_int {
        unsafe { libc::fsetxattr(self.0, name.as_ptr(), value.as_ptr().cast(), value.len(), 0) }
    }
}

impl Attrs for Link {
    fn list(&self, buf: &mut [u8]) -> isize {
        unsafe { libc::llistxattr(self.0.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) }
    }
    fn get(&self, name: &CStr, buf: &mut [u8]) -> isize {
        unsafe { libc::lgetxattr(self.0.as_ptr(), name.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) }
    }
    fn set(&self, name: &CStr, value: &[u8]) -> libc::c_int {
        unsafe { libc::lsetxattr(self.0.as_ptr(), name.as_ptr(), value.as_ptr().cast(), value.len(), 0) }
    }
}

/// Read into a buffer sized by asking first (an empty buffer asks for the size).
fn sized(read: impl Fn(&mut [u8]) -> isize) -> Option<Vec<u8>> {
    let size = usize::try_from(read(&mut [])).ok()?;
    let mut buf = vec![0u8; size];
    let got = usize::try_from(read(&mut buf)).ok()?;
    buf.truncate(got);
    Some(buf)
}

/// Every extended attribute of `src` onto `dst`; one the target disk or
/// our rights refuse is left out.
fn copy_xattrs(src: &impl Attrs, dst: &impl Attrs) {
    let Some(names) = sized(|b| src.list(b)) else { return };
    for name in names.split(|b| *b == 0).filter(|n| !n.is_empty()).filter_map(|n| CString::new(n).ok()) {
        if let Some(value) = sized(|b| src.get(&name, b)) {
            dst.set(&name, &value);
        }
    }
}

/// The tags of `src` onto `dst`, the one attribute a plain copy keeps;
/// a disk without user attributes (ENOTSUP) on either side copies without.
fn copy_tags(src: &impl Attrs, dst: &impl Attrs) {
    let Ok(name) = CString::new(crate::tags::XATTR) else { return };
    if let Some(value) = sized(|b| src.get(&name, b)) {
        dst.set(&name, &value);
    }
}

/// The value of attribute `name` on the open file `f` (tests).
#[cfg(test)]
pub(super) fn xattr_of(f: &impl std::os::fd::AsRawFd, name: &str) -> Option<Vec<u8>> {
    let name = CString::new(name).ok()?;
    sized(|b| Fd(f.as_raw_fd()).get(&name, b))
}

#[cfg(test)]
mod tests {
    use super::super::copy::{copy_tree, Left};
    use super::*;
    use std::time::UNIX_EPOCH;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-meta-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn set_xattr(p: &Path, name: &str, value: &[u8]) -> bool {
        let (c, n) = (cstr(p.as_os_str()).unwrap(), CString::new(name).unwrap());
        // SAFETY: valid C strings and buffer.
        unsafe { libc::lsetxattr(c.as_ptr(), n.as_ptr(), value.as_ptr().cast(), value.len(), 0) == 0 }
    }

    #[test]
    fn a_move_to_a_disk_without_links_copies_each_name() {
        // #490 п.3: on FAT and exFAT linkat fails with EPERM and the whole move failed.
        let d = tmp("nolinks");
        let src = d.join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a"), b"a").unwrap();
        fs::hard_link(src.join("a"), src.join("sub/b")).unwrap();
        // Linking to a folder fails with EPERM, as on FAT: the first name "was copied" there.
        let m = fs::metadata(src.join("a")).unwrap();
        let mut keep = Keep::moving();
        keep.links.insert((m.dev(), m.ino()), d.clone());
        let moved = d.join("moved");
        copy_tree(&src, &moved, &Progress::default(), &mut Left::moving(), &mut false, &mut keep).unwrap();
        assert_eq!(fs::read(moved.join("a")).unwrap(), b"a");
        assert_eq!(fs::read(moved.join("sub/b")).unwrap(), b"a", "every name arrives, as a file of its own");
        assert!(keep.no_links);
        for e in [libc::EPERM, libc::ENOTSUP, libc::ENOSYS, libc::EMLINK] {
            assert!(no_hard_links(&io::Error::from_raw_os_error(e)), "{e}");
        }
        assert!(!no_hard_links(&io::Error::from_raw_os_error(libc::ENOSPC)), "a full disk stays an error");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_move_keeps_times_attributes_and_hard_links_a_copy_does_not() {
        let d = tmp("keep");
        let src = d.join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a"), b"a").unwrap();
        fs::hard_link(src.join("a"), src.join("sub/b")).unwrap();
        fs::set_permissions(src.join("a"), fs::Permissions::from_mode(0o4755)).unwrap();
        let xattrs = set_xattr(&src.join("a"), "user.nova", b"kept");
        let old = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        for p in [src.join("a"), src.join("sub")] {
            let f = fs::File::open(&p).unwrap();
            f.set_times(fs::FileTimes::new().set_accessed(old).set_modified(old)).unwrap();
        }
        let p = Progress::default();
        // The move's copy.
        let moved = d.join("moved");
        copy_tree(&src, &moved, &p, &mut Left::moving(), &mut false, &mut Keep::moving()).unwrap();
        let (a, b) = (fs::metadata(moved.join("a")).unwrap(), fs::metadata(moved.join("sub/b")).unwrap());
        assert_eq!((a.dev(), a.ino()), (b.dev(), b.ino()), "two names of one file stay one file");
        assert_eq!(a.permissions().mode() & 0o7777, 0o4755, "setuid stays with a move");
        assert_eq!(fs::metadata(moved.join("sub")).unwrap().modified().unwrap(), old, "a folder keeps its time");
        assert_eq!(a.accessed().unwrap(), old, "and a file its access time");
        if xattrs {
            assert_eq!(xattr_of(&fs::File::open(moved.join("a")).unwrap(), "user.nova").as_deref(), Some(&b"kept"[..]));
        }
        // A copy.
        let copied = d.join("copied");
        copy_tree(&src, &copied, &p, &mut Left::copy(), &mut false, &mut Keep::copy()).unwrap();
        let (a, b) = (fs::metadata(copied.join("a")).unwrap(), fs::metadata(copied.join("sub/b")).unwrap());
        assert_ne!(a.ino(), b.ino(), "a copy makes two files");
        assert_eq!(a.permissions().mode() & 0o7777, 0o755, "a copy drops setuid, as cp does");
        assert_eq!(a.modified().unwrap(), old, "but keeps a file's time");
        fs::remove_dir_all(&d).unwrap();
    }

    /// A copy (paste, ⌘D: `copy_into` → `Keep::copy`) keeps the tags of a
    /// file and of a folder and what is in it, and no other attribute.
    #[test]
    fn a_copy_keeps_the_tags_and_only_them() {
        let d = tmp("tags");
        let (src, dest) = (d.join("src"), d.join("dest"));
        fs::create_dir_all(src.join("folder/inner")).unwrap();
        fs::create_dir_all(&dest).unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();
        fs::write(src.join("folder/inner/b.txt"), "b").unwrap();
        let tags = vec!["Красный".to_owned(), "Отпуск".to_owned()];
        let tagged = [src.join("a.txt"), src.join("folder"), src.join("folder/inner/b.txt")];
        if tagged.iter().any(|p| crate::tags::attr::write(p, &tags).is_err()) || !set_xattr(&src.join("a.txt"), "user.nova", b"x") {
            eprintln!("no user xattrs on this disk: skipped");
            return fs::remove_dir_all(&d).unwrap();
        }
        let r = super::super::copy_into(&[src.join("a.txt"), src.join("folder")], &dest, &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        for p in ["a.txt", "folder", "folder/inner/b.txt"] {
            assert_eq!(crate::tags::attr::read(&dest.join(p)), tags, "the copy of {p} keeps its tags");
        }
        assert_eq!(crate::tags::attr::read(&dest.join("folder/inner")), Vec::<String>::new(), "an untagged folder stays so");
        assert_eq!(xattr_of(&fs::File::open(dest.join("a.txt")).unwrap(), "user.nova"), None, "other attributes stay behind, as with cp");
        fs::remove_dir_all(&d).unwrap();
    }

    /// Attributes that refuse: the source's disk has none, or the target's
    /// takes none (ENOTSUP) — the tags are left out, nothing else happens.
    #[test]
    fn tags_a_disk_cannot_hold_are_left_out() {
        use std::cell::Cell;
        struct Fake {
            value: Option<&'static [u8]>,
            set: Cell<usize>,
        }
        impl Attrs for Fake {
            fn list(&self, _: &mut [u8]) -> isize {
                -1
            }
            fn get(&self, _: &CStr, buf: &mut [u8]) -> isize {
                let Some(v) = self.value else { return -1 };
                let n = v.len().min(buf.len());
                buf[..n].copy_from_slice(&v[..n]);
                v.len() as isize
            }
            fn set(&self, _: &CStr, _: &[u8]) -> libc::c_int {
                self.set.set(self.set.get() + 1);
                -1
            }
        }
        let none = Fake { value: None, set: Cell::new(0) };
        let some = Fake { value: Some(b"Red"), set: Cell::new(0) };
        let refusing = Fake { value: None, set: Cell::new(0) };
        copy_tags(&none, &refusing);
        assert_eq!(refusing.set.get(), 0, "nothing to copy from a disk without attributes");
        copy_tags(&some, &refusing);
        assert_eq!(refusing.set.get(), 1, "tried once; the refusal is not an error");
    }
}
