// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Writing a file whole or not at all: the bytes go to a hidden file
//! beside it, reach the disk, and that file is renamed over the old one
//! (or given a name that must be free), so a crash or a reader at the
//! wrong moment never sees half a file.
//! Blocks: call it off the main thread.

use std::{
    fs::{DirBuilder, OpenOptions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// Serialize a read-modify-write transaction across processes. The lock lives on
/// a sibling inode because publishing the data replaces the data file itself.
pub fn lock_sibling(path: &Path) -> io::Result<std::fs::File> {
    let mut name = path.as_os_str().to_owned();
    name.push(".lock");
    let lock = PathBuf::from(name);
    if let Some(parent) = lock.parent().filter(|p| !p.as_os_str().is_empty()) {
        DirBuilder::new().recursive(true).mode(0o700).create(parent)?;
    }
    let file = std::fs::File::options().create(true).truncate(false).write(true).open(lock)?;
    file.lock()?;
    Ok(file)
}

/// Puts `bytes` at `path`, making its folder if need be.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write(path, bytes, 0o666, 0o777)
}

/// [`write_atomic`] for what only the user may read (keys, tokens): the
/// file is 0600 and a folder made for it 0700.
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write(path, bytes, 0o600, 0o700)
}

/// [`write_atomic`] to a name that must be free: the file appears whole
/// under `path` or not at all, and never over another file (then
/// `AlreadyExists`, nothing changed). The finished file takes the name in
/// one step the kernel checks: a rename that never replaces
/// (`RENAME_NOREPLACE`), else, on a file system without that flag, a hard
/// link. One that has neither (some SMB and FUSE mounts) gets
/// `Unsupported` and nothing is written — never a check followed by a
/// rename, which another writer can slip between, and never bytes written
/// straight under the name, where a reader or a crash finds half a file.
pub fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_new_by(path, bytes, &Kernel)
}

fn write_new_by(path: &Path, bytes: &[u8], namer: &impl Namer) -> io::Result<()> {
    let tmp = written(path, bytes, 0o666, 0o777)?;
    // Not placed: `tmp` is still ours and goes. Placed, it is not touched —
    // its name may be another process's by then.
    place_new(&tmp, path, namer).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// The two ways the kernel gives a file a name only when it is free.
trait Namer {
    /// `rename` that fails with `EEXIST` rather than replace.
    fn rename_noreplace(&self, from: &Path, to: &Path) -> io::Result<()>;
    fn hard_link(&self, from: &Path, to: &Path) -> io::Result<()>;
}

struct Kernel;

impl Namer for Kernel {
    fn rename_noreplace(&self, from: &Path, to: &Path) -> io::Result<()> {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        let c = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput));
        let (from, to) = (c(from)?, c(to)?);
        let done = |r: libc::c_int| if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) };
        // Safety (both calls): two valid C strings, resolved against the working folder as rename(2) does.
        #[cfg(any(target_os = "linux", target_os = "android"))]
        return done(unsafe { libc::renameat2(libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), libc::RENAME_NOREPLACE) });
        // The Mac's own (the remote client builds there): EEXIST, or ENOTSUP where the volume has no such rename.
        #[cfg(target_vendor = "apple")]
        return done(unsafe { libc::renameatx_np(libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), libc::RENAME_EXCL) });
        // Elsewhere no such rename: a hard link instead.
        #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
        {
            let _ = (from, to, done);
            Err(io::Error::from_raw_os_error(libc::ENOSYS))
        }
    }

    fn hard_link(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::hard_link(from, to)
    }
}

/// `tmp` under the free name `path` by `namer`, never over another file.
/// Placed, nothing is left at `tmp` (a link's other name goes); not
/// placed, `tmp` stays for the caller.
fn place_new(tmp: &Path, path: &Path, namer: &impl Namer) -> io::Result<()> {
    let err = match namer.rename_noreplace(tmp, path) {
        Ok(()) => return Ok(()),
        Err(err) => err,
    };
    // EINVAL/ENOSYS (Linux), ENOTSUP (the Mac): this file system (or kernel) has no such rename.
    if !matches!(err.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS | libc::ENOTSUP)) {
        return Err(err);
    }
    namer.hard_link(tmp, path).map(|()| {
        // Linked an instant ago by us: `tmp` is still ours.
        let _ = std::fs::remove_file(tmp);
    }).map_err(|link| match link.kind() {
        io::ErrorKind::AlreadyExists => link,
        _ => io::Error::new(
            io::ErrorKind::Unsupported,
            format!("{}: this file system can take a new name neither by a rename that never replaces nor by a link ({link})", path.display()),
        ),
    })
}

fn write(path: &Path, bytes: &[u8], mode: u32, dir_mode: u32) -> io::Result<()> {
    let tmp = written(path, bytes, mode, dir_mode)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// `bytes` on the disk in a hidden file beside `path` (its folder made):
/// that file, or nothing of it left.
fn written(path: &Path, bytes: &[u8], mode: u32, dir_mode: u32) -> io::Result<PathBuf> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        DirBuilder::new().recursive(true).mode(dir_mode).create(dir)?;
    }
    let tmp = beside(path);
    // Nothing of ours to clean up until the file is made: a name taken
    // would be someone else's.
    let mut file = create(&tmp, mode)?;
    if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(tmp)
}

/// A new file at `tmp`. One there already was left by a process of this
/// pid that died mid-write (pids repeat, in a sandbox's own numbering
/// most of all): it goes, or no write to this file would pass again.
fn create(tmp: &Path, mode: u32) -> io::Result<std::fs::File> {
    let open = || OpenOptions::new().write(true).create_new(true).mode(mode).open(tmp);
    match open() {
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            std::fs::remove_file(tmp)?;
            open()
        }
        other => other,
    }
}

/// The longest name a file may have (Linux's NAME_MAX, in bytes).
const NAME_MAX: usize = 255;

/// `.<name>.<pid>.<n>.tmp` in the same folder: the same disk, so the
/// rename is atomic; hidden; no two processes share it, and no two writes
/// of this process either (`n` counts them), so threads writing one file
/// at once do not take each other's. A legal name near NAME_MAX would
/// make it too long (ENAMETOOLONG), so `<name>` is cut, on a letter's
/// boundary, to what fits: the tail alone keeps it unique.
fn beside(path: &Path) -> PathBuf {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tail = format!(".{}.{}.tmp", std::process::id(), WRITES.fetch_add(1, Ordering::Relaxed));
    let mut fits = name.len().min(NAME_MAX.saturating_sub(1 + tail.len()));
    while !name.is_char_boundary(fits) {
        fits -= 1;
    }
    path.with_file_name(format!(".{}{tail}", &name[..fits]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-paths-file-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_file_is_replaced_whole_and_its_folder_made() {
        let d = dir("whole");
        let path = d.join("sub/settings.json");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(d.join("sub")).unwrap().count(), 1, "no temporary file is left");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn threads_writing_one_file_at_once_all_succeed() {
        let d = dir("threads");
        let path = d.join("settings.json");
        let writers: Vec<_> = (0..8u8)
            .map(|n| {
                let path = path.clone();
                std::thread::spawn(move || (0..50).try_for_each(|_| write_atomic(&path, &[b'a' + n; 4096])))
            })
            .collect();
        for w in writers {
            w.join().unwrap().expect("no write takes another's temporary file");
        }
        let kept = std::fs::read(&path).unwrap();
        assert!(kept.len() == 4096 && kept.iter().all(|b| *b == kept[0]), "one writer's bytes, whole");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "no temporary file is left");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_temporary_file_left_by_a_dead_process_does_not_stop_the_next_write() {
        let d = dir("stale");
        std::fs::create_dir_all(&d).unwrap();
        let tmp = d.join(".settings.json.2.0.tmp");
        std::fs::write(&tmp, b"half").unwrap();
        create(&tmp, 0o600).unwrap().write_all(b"whole").unwrap();
        assert_eq!(std::fs::read(&tmp).unwrap(), b"whole");
        std::fs::remove_dir_all(d).unwrap();
    }

    /// A name may be 255 bytes; the hidden file beside it is longer by its
    /// dot and tail, so its name is cut to fit (on a letter's boundary).
    #[test]
    fn a_long_legal_name_is_written() {
        let d = dir("long");
        std::fs::create_dir_all(&d).unwrap();
        for name in [format!("{}.png", "я".repeat(120)), "x".repeat(255), format!("a{}", "я".repeat(127))] {
            assert!(name.len() <= 255, "{} bytes: a legal name", name.len());
            let path = d.join(&name);
            std::fs::write(&path, b"old").expect("the file system takes this name");
            write_atomic(&path, b"new").expect("written over a file whose name is legal");
            assert_eq!(std::fs::read(&path).unwrap(), b"new");
            std::fs::remove_file(&path).unwrap();
            write_new(&path, b"first").expect("a new file under a long legal name");
            let tmp = beside(&path);
            let tmp = tmp.file_name().unwrap().to_str().expect("cut on a letter's boundary");
            assert!(tmp.len() <= 255 && tmp.starts_with('.') && tmp.ends_with(".tmp"), "{tmp}");
        }
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 3, "no temporary file is left");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn private_files_are_the_users_alone() {
        let d = dir("private");
        let path = d.join("keys/token");
        write_private(&path, b"secret").unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(d.join("keys")).unwrap().permissions().mode() & 0o777, 0o700);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_new_file_never_takes_the_place_of_another() {
        let d = dir("new");
        let path = d.join("sub/Снимок.png");
        write_new(&path, b"first").unwrap();
        let err = write_new(&path, b"second").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&path).unwrap(), b"first", "the file that was there stays");
        assert_eq!(std::fs::read_dir(d.join("sub")).unwrap().count(), 1, "no temporary file is left");
        std::fs::remove_dir_all(d).unwrap();
    }

    /// A file system with neither `RENAME_NOREPLACE` nor hard links, or
    /// with links only: what was at the name stays, nothing else is left.
    struct Fs {
        noreplace: bool,
        links: bool,
    }

    impl Namer for Fs {
        fn rename_noreplace(&self, from: &Path, to: &Path) -> io::Result<()> {
            if !self.noreplace {
                return Err(io::Error::from_raw_os_error(libc::EINVAL));
            }
            Kernel.rename_noreplace(from, to)
        }

        fn hard_link(&self, from: &Path, to: &Path) -> io::Result<()> {
            if !self.links {
                return Err(io::Error::from_raw_os_error(libc::EPERM));
            }
            std::fs::hard_link(from, to)
        }
    }

    #[test]
    fn a_file_system_without_either_way_refuses_and_replaces_nothing() {
        let d = dir("namers");
        std::fs::create_dir_all(&d).unwrap();
        let (tmp, path) = (d.join(".x.tmp"), d.join("x.png"));
        for (noreplace, links) in [(true, false), (false, true)] {
            let fs = Fs { noreplace, links };
            std::fs::write(&tmp, b"new").unwrap();
            assert!(place_new(&tmp, &path, &fs).is_ok(), "{noreplace} {links}: a free name is taken");
            assert_eq!(std::fs::read(&path).unwrap(), b"new");
            assert!(!tmp.exists(), "{noreplace} {links}: nothing left at the temporary name");
            // Someone else's file appears at the name: it is never replaced.
            std::fs::write(&path, b"theirs").unwrap();
            std::fs::write(&tmp, b"ours").unwrap();
            let err = place_new(&tmp, &path, &fs).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::AlreadyExists, "{noreplace} {links}: {err}");
            assert_eq!(std::fs::read(&path).unwrap(), b"theirs");
            std::fs::remove_file(&path).unwrap();
            let _ = std::fs::remove_file(&tmp);
        }
        // Neither way: a free name stays free, an error says why.
        std::fs::write(&tmp, b"new").unwrap();
        let err = place_new(&tmp, &path, &Fs { noreplace: false, links: false }).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Unsupported, "{err}");
        assert!(!path.exists(), "nothing at the name");
        std::fs::write(&path, b"theirs").unwrap();
        assert!(place_new(&tmp, &path, &Fs { noreplace: false, links: false }).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"theirs", "never a check and a rename over it");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn write_new_without_either_way_refuses_and_leaves_nothing() {
        let d = dir("refuse");
        let path = d.join("x.png");
        let none = Fs { noreplace: false, links: false };
        let err = write_new_by(&path, b"new", &none).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Unsupported, "{err}");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0, "nothing at the name, no temporary file");
        std::fs::write(&path, b"theirs").unwrap();
        assert!(write_new_by(&path, b"new", &none).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"theirs");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "no temporary file");
        // A name taken, with either way: AlreadyExists, the file stays, nothing left.
        for fs in [Fs { noreplace: true, links: false }, Fs { noreplace: false, links: true }] {
            assert_eq!(write_new_by(&path, b"new", &fs).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
            assert_eq!(std::fs::read(&path).unwrap(), b"theirs");
            assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_failed_write_leaves_the_old_file() {
        let d = dir("fail");
        let path = d.join("x");
        write_atomic(&path, b"old").unwrap();
        // A folder where the file goes: the rename fails.
        assert!(write_atomic(&d, b"new").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        std::fs::remove_dir_all(d).unwrap();
    }
}
