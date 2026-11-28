// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Writing a file so that a save never leaves half of it: the text goes
//! to a hidden file beside it (a free name, so one left by a crash is no
//! obstacle; only its owner may read it until it is in place), is
//! flushed to the disk, takes the old file's permissions, group and
//! extended attributes (`keep`) and then its place, and the folder is
//! flushed so the new name lasts. Where that would change what the file
//! is — another owner, hard links, a group or attributes that do not
//! carry over — or the folder takes no new files, the file is written
//! over in place instead (`in_place`). A file without write permission
//! is not saved over. A link is followed, one to a file not there yet
//! too: the file it points to is saved.

use super::keep::{self, Attrs};
use super::{in_place, stamp::Stamp};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// Names tried for the hidden file before giving up. Why a bound: each
/// name taken is a file someone left beside this one (a crash of this
/// editor makes one); as many as this means something else is wrong with
/// the folder, and the save says so (the file itself is not touched)
/// rather than walking the names on.
const TRIES: u32 = 64;
/// The longest file name (bytes) Linux file systems take.
const NAME_MAX: usize = 255;
/// Links followed one after another before the save gives up (the
/// kernel's own bound).
const LINKS: u32 = 40;

/// Write `bytes` as the file at `path`; the stamp of the file written.
pub fn save(path: &Path, bytes: &[u8]) -> io::Result<Stamp> {
    let target = resolve(path)?;
    let old = fs::metadata(&target).ok();
    let own = own_uid(&target);
    if let Some(m) = &old {
        // Its owner took the right to write it away: not saved over behind
        // the owner's back (a new file in its place would get round it).
        if m.uid() == own && m.mode() & 0o200 == 0 {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "файл защищён от записи"));
        }
    }
    let in_place = old.as_ref().is_some_and(|m| m.nlink() > 1 || m.uid() != own);
    if !in_place {
        match replace(&target, bytes, old.as_ref()) {
            Ok(Some(stamp)) => return Ok(stamp),
            Ok(None) => {}
            // A folder that takes no new files may still let the file be written.
            Err(e) if old.is_some() && e.kind() == io::ErrorKind::PermissionDenied => {}
            Err(e) => return Err(e),
        }
    }
    in_place::write(&target, bytes)
}

/// The file `path` is: links followed, one to a file not there yet too
/// (saving makes the file it points to, not a plain file in its place).
fn resolve(path: &Path) -> io::Result<PathBuf> {
    let mut p = path.to_path_buf();
    for _ in 0..LINKS {
        match fs::symlink_metadata(&p) {
            Ok(m) if m.file_type().is_symlink() => {
                let to = fs::read_link(&p)?;
                p = folder(&p).join(to);
            }
            _ => return Ok(fs::canonicalize(&p).unwrap_or(p)),
        }
    }
    Err(io::Error::from_raw_os_error(libc::ELOOP))
}

/// The folder of `target`.
fn folder(target: &Path) -> &Path {
    target.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

/// The name of the hidden file: `.name.nova-PID~` (`tag`), the name cut
/// short so the whole fits in a file name.
fn hidden_name(target: &Path, tag: &str) -> OsString {
    let name = target.file_name().map(|n| n.as_bytes()).unwrap_or_default();
    let room = NAME_MAX.saturating_sub(1 + tag.len());
    let mut out = b".".to_vec();
    out.extend_from_slice(&name[..name.len().min(room)]);
    out.extend_from_slice(tag.as_bytes());
    OsString::from_vec(out)
}

/// A hidden file beside `target` nobody has: `.name.nova-PID~`, then
/// with a number. `private`: only its owner may read it (the old file's
/// permissions come once its text is written).
fn hidden(target: &Path, private: bool) -> io::Result<(PathBuf, File)> {
    let pid = std::process::id();
    for n in 0..TRIES {
        let tag = if n == 0 { format!(".nova-{pid}~") } else { format!(".nova-{pid}-{n}~") };
        let tmp = folder(target).join(hidden_name(target, &tag));
        match OpenOptions::new().write(true).create_new(true).mode(if private { 0o600 } else { 0o666 }).open(&tmp) {
            Ok(f) => return Ok((tmp, f)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("рядом с файлом заняты {TRIES} имён для временного файла")))
}

/// A new file beside `target` takes its place. None: the new file could
/// not be made what the old one is (its group, its attributes), and
/// nothing was done.
fn replace(target: &Path, bytes: &[u8], old: Option<&fs::Metadata>) -> io::Result<Option<Stamp>> {
    let attrs = match old {
        Some(_) => Some(Attrs::of(target)?),
        None => None,
    };
    let (tmp, mut f) = hidden(target, old.is_some())?;
    let written = (|| {
        f.write_all(bytes)?;
        f.sync_all()?;
        if let (Some(m), Some(attrs)) = (old, &attrs) {
            if let Err(err) = keep::carry(&f, m, attrs) {
                tracing::debug!(%err, "editor: the file is written in place, its group or attributes do not carry over");
                return Ok(None);
            }
        }
        let stamp = Stamp::of(&f.metadata()?);
        fs::rename(&tmp, target)?;
        Ok(Some(stamp))
    })();
    if !matches!(written, Ok(Some(_))) {
        let _ = fs::remove_file(&tmp);
        return written;
    }
    // The rename is in the folder: flushed, it survives a power cut. The
    // file is in place either way, so a folder that cannot be flushed
    // (some network file systems) is no failure.
    if let Err(err) = File::open(folder(target)).and_then(|d| d.sync_all()) {
        tracing::debug!(%err, "editor: the folder was not flushed after a save");
    }
    written
}

/// Whose files this process makes: the owner of `/proc/self` is the
/// process's own user (no libc needed for it).
fn own_uid(target: &Path) -> u32 {
    fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or_else(|_| fs::metadata(target).map(|m| m.uid()).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-editor-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_save_keeps_the_mode_and_follows_links() {
        let d = dir("save");
        let file = d.join("run.sh");
        fs::write(&file, "old").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o750)).unwrap();
        let stamp = save(&file, b"#!/bin/sh\n").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"#!/bin/sh\n");
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o750);
        assert_eq!(Stamp::read(&file).unwrap(), Some(stamp), "the stamp is the file's as it landed");
        let link = d.join("link.sh");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        save(&link, b"new").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "the link stays a link");
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 2, "no hidden file is left");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_hidden_file_left_behind_is_no_obstacle() {
        let d = dir("left");
        let file = d.join("a.txt");
        fs::write(&file, "1").unwrap();
        let pid = std::process::id();
        let left = [d.join(format!(".a.txt.nova-{pid}~")), d.join(format!(".a.txt.nova-{pid}-1~"))];
        for l in &left {
            fs::write(l, "crash").unwrap();
        }
        save(&file, b"2").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"2");
        assert!(left.iter().all(|l| fs::read(l).unwrap() == b"crash"), "others' files are not touched");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 3);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn hard_links_are_written_in_place_and_new_files_made() {
        let d = dir("links");
        let (a, b) = (d.join("a.txt"), d.join("b.txt"));
        fs::write(&a, "1").unwrap();
        fs::hard_link(&a, &b).unwrap();
        let stamp = save(&a, b"2").unwrap();
        assert_eq!(fs::read(&b).unwrap(), b"2", "both names see it");
        assert_eq!(Stamp::read(&a).unwrap(), Some(stamp));
        let new = d.join("new.md");
        save(&new, b"# hi").unwrap();
        assert_eq!(fs::read(&new).unwrap(), b"# hi");
        assert!(save(&d.join("missing/x"), b"x").is_err());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_link_to_no_file_yet_makes_the_file_and_stays_a_link() {
        let d = dir("dangling");
        let link = d.join("a.txt");
        std::os::unix::fs::symlink("nowhere.txt", &link).unwrap();
        save(&link, b"hi").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(fs::read(d.join("nowhere.txt")).unwrap(), b"hi");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_file_without_write_permission_is_not_saved_over() {
        let d = dir("ro");
        let file = d.join("a.txt");
        fs::write(&file, "old").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o444)).unwrap();
        assert_eq!(save(&file, b"new").unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read(&file).unwrap(), b"old");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_very_long_name_saves() {
        let d = dir("long");
        let file = d.join(format!("{}.txt", "я".repeat(125)));
        fs::write(&file, "old").unwrap();
        save(&file, b"new").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1, "no hidden file is left");
        assert!(hidden_name(&file, ".nova-1-63~").len() <= NAME_MAX);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_hidden_file_is_private_until_it_takes_the_place() {
        let d = dir("private");
        let file = d.join(".env");
        fs::write(&file, "old").unwrap();
        let (tmp, _f) = hidden(&file, true).unwrap();
        assert_eq!(fs::metadata(&tmp).unwrap().permissions().mode() & 0o077, 0, "nobody else may read it");
        fs::remove_file(tmp).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        save(&file, b"SECRET=1").unwrap();
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o640, "and the file keeps its own");
        fs::remove_dir_all(d).unwrap();
    }
}
