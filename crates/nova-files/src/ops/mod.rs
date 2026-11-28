// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! File system operations: listing, copy, move, trash, rename, new files
//! and folders, properties, permissions, archives.
//!
//! Parts: reading folders (`list`, `stream`), copying and moving (`copy`,
//! with `tree`, `meta` and `sparse`), walking trees by descriptor (`fd`,
//! `remove`), the trash and restoring from it (`trash`, which items of
//! those cross to another disk — `far`),
//! deleting for good (`delete`), new files and folders (`create`),
//! "Свойства" (`info`), permissions (`perms`), zip and tar archives
//! (`archive`), a job's progress (`progress`), counting its work and
//! checking its room before it starts (`scan`), the disks mounted for the
//! user (`volumes`), free names for copies (`name`). This file holds what
//! they share: the report, renames that never overwrite.
//!
//! Everything here blocks. The window never calls it directly: listings and
//! sizes run on the worker pools of [`crate::io`], and every copy, move or
//! trash runs on a job thread (one queue per disk), reporting into a
//! [`Progress`] and stopping when it is cancelled. Code here runs on those threads, and
//! a panic on them ends the app (`nova_panic`), so it must never panic.

mod archive;
mod clash;
mod copy;
mod create;
mod delete;
mod far;
mod fd;
mod info;
mod list;
mod meta;
mod name;
mod open_with;
mod perms;
mod picture;
pub mod thumb;
mod place;
mod progress;
mod remove;
mod scan;
mod sparse;
mod stream;
mod trash;
mod tree;
mod volumes;

pub use archive::{compress, extract, is_archive};
pub use clash::{wait_answer, Answer, Asker, Choice, ClashKind, Policy, Question, Reply};
pub use copy::{copy_into, copy_into_with, move_into, move_into_with};
pub use create::{new_file, new_folder, new_folder_named, save_new, templates};
pub use delete::delete;
pub use far::{restore_far, trash_far, Far};
pub use info::{info, mode_text, Info};
pub use name::free_name;
use name::{at_free_name, has_ext, suffixed, with_tail, NAME_MAX};
pub use list::{dir_size, disk_space, free_space, list, Space, natural_cmp, recent, text_head};
pub(crate) use list::listing;
pub use open_with::{choose_program, open_with, OpenWith};
pub use perms::chmod;
pub use picture::{picture_head, Picture};
pub use progress::{Progress, Stage, Total};
pub use scan::{may_share_blocks, no_space, room, scan, Count, NoSpace};
pub(crate) use stream::list_in_batches;
pub use trash::{empty_trash, in_trash, restore, trash, trash_dir, trash_roots, within_trash};
pub use volumes::{media_roots, volumes, Volume};

use crate::entry::{Entry, Kind};
use std::{
    collections::{HashMap, HashSet},
    ffi::{OsStr, OsString},
    fs,
    io::{self, Write},
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::{Duration, Instant, SystemTime},
};

/// What a job did: every item either succeeded or failed on its own, so one
/// unreadable file never hides the others.
#[derive(Debug, Default)]
pub struct Report {
    /// Resulting paths (the new names for copy, move and rename).
    pub done: Vec<PathBuf>,
    /// What each of `done` came from, in the same order (for Undo): the
    /// original of a copy, the old place of a moved or trashed item.
    pub sources: Vec<PathBuf>,
    pub failed: Vec<(PathBuf, io::Error)>,
    /// Items left out on purpose: pipes, sockets and devices (not copied or
    /// zipped), links (permissions never change through them), archive
    /// entries not extracted (twice the same name, a link leading out).
    pub skipped: usize,
    pub cancelled: bool,
    /// The old holders of names a «Заменить» took: (the name, where in the
    /// trash it is now), so ⌘Z brings them back (#490 п.6). Those deleted
    /// for good, there being no trash on their disk, are not here.
    pub replaced: Vec<(PathBuf, PathBuf)>,
}

impl Report {
    fn fail(path: &Path, err: io::Error) -> Self {
        Self { failed: vec![(path.to_owned(), err)], ..Default::default() }
    }

    /// `source` became `result`.
    fn did(&mut self, source: &Path, result: PathBuf) {
        self.sources.push(source.to_owned());
        self.done.push(result);
    }
}

pub(super) fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg.to_owned())
}

/// Something (a file, folder or link, even a dangling one) has this name.
pub(super) fn taken(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

pub(super) fn is_cross_device(err: &io::Error) -> bool {
    err.raw_os_error() == Some(libc::EXDEV)
}

/// Rename that never replaces anything: the kernel checks that `to` is free
/// in the same step (RENAME_NOREPLACE), so a file that appeared at that name
/// in the meantime is never overwritten — AlreadyExists instead. File
/// systems without the flag get a check right before a plain rename.
pub(super) fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    use std::ffi::CString;
    let c = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(|_| invalid("в имени нулевой байт"));
    let (from_c, to_c) = (c(from)?, c(to)?);
    // Safety: two valid C strings, resolved against the working folder like rename(2).
    if unsafe { libc::renameat2(libc::AT_FDCWD, from_c.as_ptr(), libc::AT_FDCWD, to_c.as_ptr(), libc::RENAME_NOREPLACE) } == 0 {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    match err.raw_os_error() {
        Some(libc::EINVAL | libc::ENOSYS) if taken(to) => Err(io::Error::from_raw_os_error(libc::EEXIST)),
        Some(libc::EINVAL | libc::ENOSYS) => fs::rename(from, to),
        _ => Err(err),
    }
}

/// `path` with its folder resolved but the last part kept as is: a link
/// stays the link, never becomes its target.
pub(super) fn real(path: &Path) -> PathBuf {
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) if !parent.as_os_str().is_empty() => fs::canonicalize(parent).map(|p| p.join(name)).unwrap_or_else(|_| path.to_owned()),
        _ => path.to_owned(),
    }
}

/// Rename in place; refuses names with "/" and never replaces what has the
/// new name, even if it appeared a moment ago.
pub fn rename(path: &Path, new_name: &str) -> io::Result<PathBuf> {
    rename_to(path, OsStr::new(new_name.trim()))
}

/// [`rename`] to exactly `new_name`, which need not be text: the name a
/// rename is taken back to is the one the file had, byte for byte.
pub fn rename_to(path: &Path, new_name: &OsStr) -> io::Result<PathBuf> {
    let bytes = new_name.as_bytes();
    if bytes.is_empty() || bytes.contains(&b'/') || bytes == b"." || bytes == b".." {
        return Err(invalid("недопустимое имя"));
    }
    let target = path.with_file_name(new_name);
    if target == path {
        return Ok(target);
    }
    match rename_noreplace(path, &target) {
        Ok(()) => Ok(target),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && only_case(path, &target) => rename_case(path, &target).map(|()| target),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(io::Error::new(io::ErrorKind::AlreadyExists, "такое имя уже есть")),
        Err(e) => Err(e),
    }
}

/// `to` differs from `from` only in case and is the same file: a disk
/// that ignores case (FAT, exFAT) finds the new name taken by the item
/// itself (#490 п.10).
fn only_case(from: &Path, to: &Path) -> bool {
    let lower = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase());
    let id = |p: &Path| fs::symlink_metadata(p).ok().map(|m| (m.dev(), m.ino()));
    lower(from) == lower(to) && id(from).is_some() && id(from) == id(to)
}

/// Change only the case of a name, through a free name in between: such
/// a disk takes `photo.JPG` → `photo.jpg` as a rename onto itself, which
/// rename(2) leaves as it was. Should the second step fail, the old name
/// comes back.
fn rename_case(from: &Path, to: &Path) -> io::Result<()> {
    let (Some(dir), Some(name)) = (from.parent(), from.file_name()) else { return Err(invalid("нет имени")) };
    let mut hidden = OsString::from(".");
    hidden.push(name);
    hidden.push(".переименовывается");
    let between = free_name(dir, &hidden, "копия", true); // the tag stays whole, the name is cut to NAME_MAX
    rename_noreplace(from, &between)?;
    rename_noreplace(&between, to).inspect_err(|_| {
        let _ = rename_noreplace(&between, from);
    })
}

/// Create folders (and their parents).
pub fn make_dirs(dirs: &[PathBuf]) -> Report {
    let mut report = Report::default();
    for d in dirs {
        match fs::create_dir_all(d) {
            Ok(()) => report.did(d, d.clone()),
            Err(e) => report.failed.push((d.clone(), e)),
        }
    }
    report
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{copy::*, trash::*, *};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// One trash for every test of the process (tests run in parallel).
    pub(crate) fn test_trash() -> PathBuf {
        static ONCE: std::sync::Once = std::sync::Once::new();
        let data = std::env::temp_dir().join(format!("nova-files-data-{}", std::process::id()));
        ONCE.call_once(|| std::env::set_var("XDG_DATA_HOME", &data));
        data.join("Trash")
    }

    fn mkfifo(p: &Path) {
        let c = std::ffi::CString::new(p.as_os_str().as_bytes()).unwrap();
        // Safety: valid C string.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o644) }, 0);
    }

    #[test]
    fn natural_order_puts_folders_first() {
        let d = tmp("order");
        for f in ["file10.txt", "file2.txt", "B.txt", "a.txt"] {
            fs::write(d.join(f), "x").unwrap();
        }
        fs::create_dir(d.join("zeta")).unwrap();
        let names: Vec<String> = list(&d).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["zeta", "a.txt", "B.txt", "file2.txt", "file10.txt"]);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn copy_move_rename_and_trash() {
        let d = tmp("ops");
        let trash_root = test_trash();
        let p = Progress::default();
        let a = d.join("a");
        fs::create_dir_all(a.join("sub")).unwrap();
        fs::write(a.join("sub/x.txt"), "hello").unwrap();
        let b = new_folder(&d).unwrap();
        assert_eq!(b.file_name().unwrap(), "Новая папка");
        let copied = copy_into(&[a.join("sub")], &b, &p).done;
        assert_eq!(fs::read_to_string(copied[0].join("x.txt")).unwrap(), "hello");
        let again = copy_into(&[a.join("sub")], &b, &p).done;
        assert_eq!(again[0].file_name().unwrap(), "sub копия");
        assert!(!copy_into(std::slice::from_ref(&a), &a.join("sub"), &p).failed.is_empty(), "no copying into itself");
        let moved = move_into(&[again[0].clone()], &a, &p).done;
        assert!(moved[0].exists() && !again[0].exists());
        let renamed = rename(&moved[0], "notes").unwrap();
        assert_eq!(renamed.file_name().unwrap(), "notes");
        assert!(rename(&renamed, "sub").is_err(), "name taken");
        assert!(trash(std::slice::from_ref(&renamed), &p).failed.is_empty());
        assert!(!renamed.exists());
        let info = fs::read_to_string(trash_root.join("info/notes.trashinfo")).unwrap();
        assert!(info.contains("Path=/") && info.contains("DeletionDate="));
        assert_eq!(dir_size(&b, 1000, &|| true), Some(5));
        assert!(free_space(&d).unwrap() > 0);
        let space = disk_space(&d).unwrap();
        assert!(space.total >= space.free && space.used() >= 0.0 && space.used() <= 1.0);
        assert_eq!(Space { free: 0, total: 0 }.used(), 0.0, "an empty file system is not full");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn trashing_a_link_keeps_its_target() {
        let d = tmp("trashlink");
        test_trash();
        let real_dir = d.join("project");
        fs::create_dir(&real_dir).unwrap();
        fs::write(real_dir.join("main.rs"), "fn main() {}").unwrap();
        let link = d.join("link");
        std::os::unix::fs::symlink(&real_dir, &link).unwrap();
        let r = trash(std::slice::from_ref(&link), &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert!(!taken(&link), "the link went to the trash");
        assert!(real_dir.join("main.rs").exists(), "its target stayed");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn read_only_folders_and_pipes_copy() {
        let d = tmp("ro");
        let src = d.join("ro");
        fs::create_dir(&src).unwrap();
        fs::write(src.join("f"), "x").unwrap();
        mkfifo(&src.join("pipe"));
        fs::set_permissions(&src, fs::Permissions::from_mode(0o555)).unwrap();
        let dest = d.join("dest");
        fs::create_dir(&dest).unwrap();
        let r = copy_into(std::slice::from_ref(&src), &dest, &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!(r.skipped, 1, "the pipe is skipped, not read");
        assert_eq!(fs::read_to_string(dest.join("ro/f")).unwrap(), "x");
        assert_eq!(fs::metadata(dest.join("ro")).unwrap().permissions().mode() & 0o777, 0o555);
        // A pipe is never opened for a preview.
        assert_eq!(text_head(&src.join("pipe"), 5), None);
        for p in [&src, &dest.join("ro")] {
            fs::set_permissions(p, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn no_copying_into_itself_through_a_link() {
        let d = tmp("selflink");
        fs::create_dir_all(d.join("a/b")).unwrap();
        std::os::unix::fs::symlink(d.join("a/b"), d.join("into-b")).unwrap();
        let r = copy_into(&[d.join("a")], &d.join("into-b"), &Progress::default());
        assert!(r.done.is_empty() && r.failed.len() == 1);
        assert!(!d.join("a/b/a").exists());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn cancelled_copy_leaves_nothing_behind() {
        let d = tmp("cancel");
        fs::write(d.join("f"), vec![7u8; 1 << 20]).unwrap();
        fs::create_dir(d.join("dest")).unwrap();
        let p = Progress::default();
        p.cancel();
        let r = copy_into(&[d.join("f")], &d.join("dest"), &p);
        assert!(r.cancelled && r.done.is_empty());
        assert_eq!(fs::read_dir(d.join("dest")).unwrap().count(), 0);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn concurrent_moves_never_overwrite() {
        let d = tmp("race");
        let dest = d.join("dest");
        fs::create_dir(&dest).unwrap();
        const N: usize = 32;
        let barrier = std::sync::Barrier::new(N);
        std::thread::scope(|s| {
            for i in 0..N {
                let (d, dest, barrier) = (&d, &dest, &barrier);
                s.spawn(move || {
                    let src = d.join(format!("src{i}"));
                    fs::create_dir(&src).unwrap();
                    fs::write(src.join("same.txt"), i.to_string()).unwrap();
                    barrier.wait();
                    let r = move_into(&[src.join("same.txt")], dest, &Progress::default());
                    assert!(r.failed.is_empty(), "{:?}", r.failed);
                });
            }
        });
        let mut got: Vec<usize> = fs::read_dir(&dest).unwrap().map(|e| fs::read_to_string(e.unwrap().path()).unwrap().parse().unwrap()).collect();
        got.sort();
        assert_eq!(got, (0..N).collect::<Vec<_>>(), "every file arrived, none replaced another");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_taken_name_is_never_overwritten_or_removed() {
        let d = tmp("taken");
        let (src, theirs) = (d.join("mine.txt"), d.join("theirs.txt"));
        fs::write(&src, "mine").unwrap();
        fs::write(&theirs, "theirs").unwrap();
        // As if `theirs.txt` appeared right after its name was found free.
        assert!(!put(&src, &theirs, &Progress::default(), &mut Report::default()).unwrap(), "taken: nothing done");
        assert!(!copy_new(&src, &theirs, &Progress::default(), &mut Left::copy()).unwrap());
        assert_eq!(rename(&src, "theirs.txt").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&theirs).unwrap(), "theirs", "neither replaced nor cleaned up as a half copy");
        assert_eq!(fs::read_to_string(&src).unwrap(), "mine");
        // A plain rename(2) silently replaces an empty folder.
        let (dir, empty) = (d.join("dir"), d.join("empty"));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(&empty).unwrap();
        assert!(!put(&dir, &empty, &Progress::default(), &mut Report::default()).unwrap());
        assert!(dir.is_dir() && empty.is_dir());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn emptying_the_trash_removes_read_only_folders() {
        let d = tmp("emptyro");
        let root = d.join("Trash");
        // Like a Go module cache: read-only folders and files inside.
        let item = d.join("mod");
        fs::create_dir_all(item.join("pkg@v1")).unwrap();
        fs::write(item.join("pkg@v1/a.go"), "package a").unwrap();
        fs::set_permissions(item.join("pkg@v1/a.go"), fs::Permissions::from_mode(0o444)).unwrap();
        fs::set_permissions(item.join("pkg@v1"), fs::Permissions::from_mode(0o555)).unwrap();
        trash_one(&item, Some(&root), &Progress::default(), &mut Report::default()).unwrap();
        fs::write(root.join("info/gone.trashinfo"), "[Trash Info]\n").unwrap();
        let mut r = Report::default();
        empty_trash_at(&root, &Progress::default(), &mut r);
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!(fs::read_dir(root.join("files")).unwrap().count(), 0);
        assert_eq!(fs::read_dir(root.join("info")).unwrap().count(), 0, "records go with their items");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn only_safe_disk_trashes_are_used() {
        let d = tmp("roots");
        let uid = uid();
        let mode = |p: &Path, m: u32| fs::set_permissions(p, fs::Permissions::from_mode(m)).unwrap();
        let top = |name: &str| {
            let t = d.join(name);
            fs::create_dir(&t).unwrap();
            t
        };
        let good = top("good");
        let good_trash = make_trash(&good.join(format!(".Trash-{uid}")));
        let open = top("open");
        mode(&make_trash(&open.join(format!(".Trash-{uid}"))), 0o777);
        let linked = top("linked");
        std::os::unix::fs::symlink(&good_trash, linked.join(format!(".Trash-{uid}"))).unwrap();
        let shared = top("shared");
        fs::create_dir(shared.join(".Trash")).unwrap();
        mode(&shared.join(".Trash"), 0o1777);
        let shared_trash = make_trash(&shared.join(".Trash").join(uid.to_string()));
        let plain = top("plain");
        fs::create_dir(plain.join(".Trash")).unwrap();
        make_trash(&plain.join(".Trash").join(uid.to_string()));
        let spaced = top("my disk");
        let spaced_trash = make_trash(&spaced.join(format!(".Trash-{uid}")));
        let auto = top("auto");
        make_trash(&auto.join(format!(".Trash-{uid}")));
        let net = top("net");
        make_trash(&net.join(format!(".Trash-{uid}")));
        let line = |t: &Path, kind: &str| format!("dev {} {kind} rw 0 0\n", t.display().to_string().replace(' ', "\\040"));
        let mounts: String = [line(&good, "ext4"), line(&open, "tmpfs"), line(&linked, "tmpfs"), line(&shared, "vfat"), line(&plain, "vfat"), line(&spaced, "ext4"), line(&auto, "autofs"), line(&net, "nfs4")].concat();
        let roots = trash_roots_in(None, &mounts, uid);
        assert_eq!(roots, [good_trash, shared_trash, spaced_trash], "no trash anyone can write to, no links, no unsticky .Trash, no automounts or network disks");
        fs::remove_dir_all(d).unwrap();
    }

    /// A trash folder of this user, with its `files` and `info`.
    fn make_trash(t: &Path) -> PathBuf {
        for s in ["files", "info"] {
            fs::create_dir_all(t.join(s)).unwrap();
        }
        fs::set_permissions(t, fs::Permissions::from_mode(0o700)).unwrap();
        t.to_owned()
    }

    #[test]
    fn emptying_never_follows_a_files_link() {
        let d = tmp("trap");
        let home = d.join("Documents");
        fs::create_dir(&home).unwrap();
        fs::write(home.join("thesis.md"), "years of work").unwrap();
        let trap = d.join(".Trash-trap");
        fs::create_dir_all(trap.join("info")).unwrap();
        std::os::unix::fs::symlink(&home, trap.join("files")).unwrap();
        let mut r = Report::default();
        empty_trash_at(&trap, &Progress::default(), &mut r);
        assert!(r.done.is_empty() && r.failed.is_empty());
        assert_eq!(fs::read_to_string(home.join("thesis.md")).unwrap(), "years of work");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn moving_out_of_the_trash_takes_the_record_along() {
        let d = tmp("restore");
        let root = test_trash();
        fs::write(d.join("restore-me.txt"), "x").unwrap();
        let in_trash = trash(&[d.join("restore-me.txt")], &Progress::default()).done[0].clone();
        let mut record = in_trash.file_name().unwrap().to_owned();
        record.push(".trashinfo");
        let record = root.join("info").join(record);
        assert!(record.exists());
        let back = move_into(&[in_trash], &d, &Progress::default());
        assert!(back.failed.is_empty(), "{:?}", back.failed);
        assert!(d.join("restore-me.txt").exists());
        assert!(!record.exists(), "no record of something no longer in the trash");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn hard_links_count_once_in_a_folder_size() {
        let d = tmp("hardlinks");
        fs::write(d.join("a"), "hello").unwrap();
        fs::hard_link(d.join("a"), d.join("b")).unwrap();
        fs::create_dir(d.join("sub")).unwrap();
        fs::hard_link(d.join("a"), d.join("sub/c")).unwrap();
        fs::write(d.join("sub/other"), "abc").unwrap();
        assert_eq!(dir_size(&d, 1000, &|| true), Some(8), "5 bytes under three names + 3");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_move_across_disks_refuses_a_source_it_could_not_delete() {
        if uid() == 0 {
            return; // root may delete anything
        }
        let d = tmp("xdev");
        let src = d.join("proj");
        fs::create_dir_all(src.join("ro")).unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();
        fs::write(src.join("ro/f.txt"), "f").unwrap();
        fs::set_permissions(src.join("ro"), fs::Permissions::from_mode(0o555)).unwrap();
        let dst = d.join("moved");
        // The path a move to another disk takes, called directly: the test runs on one disk.
        let err = copy_then_remove(&src, &dst, &Progress::default(), &mut Report::default()).unwrap_err();
        assert!(err.to_string().contains("«ro»"), "{err}");
        assert!(!taken(&dst), "nothing was copied");
        assert!(src.join("a.txt").exists() && src.join("ro/f.txt").exists(), "the original is whole");
        fs::set_permissions(src.join("ro"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn long_names_fit_in_the_trash_and_get_copies() {
        let d = tmp("longname");
        let root = d.join("Trash");
        // 246 bytes: "<name>.trashinfo" would be over the 255-byte limit.
        let long = format!("{}.pdf", "я".repeat(121));
        fs::write(d.join(&long), "x").unwrap();
        let target = trash_one(&d.join(&long), Some(&root), &Progress::default(), &mut Report::default()).unwrap();
        let name = target.file_name().unwrap().to_str().expect("cut between characters");
        assert!(name.len() + ".trashinfo".len() <= NAME_MAX && name.ends_with(".pdf"), "{name}");
        let record = fs::read_to_string(root.join("info").join(format!("{name}.trashinfo"))).unwrap();
        assert!(record.contains(&nova_paths::uri::percent_encode(d.join(&long).as_os_str().as_bytes())), "the record keeps the full original path");
        // 250 bytes: " копия" would be over the limit.
        let long = format!("{}.txt", "ж".repeat(123));
        fs::write(d.join(&long), "y").unwrap();
        let r = copy_into(&[d.join(&long)], &d, &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        let copy = r.done[0].file_name().unwrap().to_str().expect("cut between characters");
        assert!(copy.len() <= NAME_MAX && copy.ends_with(" копия.txt"), "{copy}");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn free_names_skip_dangling_links_and_keep_bytes() {
        let d = tmp("names");
        std::os::unix::fs::symlink(d.join("nowhere"), d.join("a.txt")).unwrap();
        assert_eq!(free_name(&d, OsStr::new("a.txt"), "копия", true), d.join("a копия.txt"));
        let odd = OsStr::from_bytes(b"caf\xe9.txt");
        fs::write(d.join(odd), "x").unwrap();
        let mut want = b"caf\xe9".to_vec();
        want.extend_from_slice(" копия.txt".as_bytes());
        assert_eq!(free_name(&d, odd, "копия", true).file_name().unwrap().as_bytes(), &want[..]);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn only_the_case_of_a_name_changes() {
        // #490 п.10: on FAT the new name is the item itself. Here the disk
        // tells case apart, so the step in between is tried directly.
        let d = tmp("case");
        fs::write(d.join("photo.JPG"), "x").unwrap();
        fs::write(d.join("other.jpg"), "y").unwrap();
        assert!(!only_case(&d.join("photo.JPG"), &d.join("other.jpg")), "another name");
        assert!(!only_case(&d.join("photo.JPG"), &d.join("photo.jpg")), "here photo.jpg is not the same file");
        rename_case(&d.join("photo.JPG"), &d.join("photo.jpg")).unwrap();
        assert_eq!(fs::read_to_string(d.join("photo.jpg")).unwrap(), "x");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 2, "nothing left in between");
        // Taken meanwhile: the old name comes back.
        assert!(rename_case(&d.join("photo.jpg"), &d.join("other.jpg")).is_err());
        assert_eq!(fs::read_to_string(d.join("photo.jpg")).unwrap(), "x");
        assert_eq!(fs::read_to_string(d.join("other.jpg")).unwrap(), "y");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_folder_merged_out_of_the_trash_takes_its_record_along() {
        // #490 п.8: the record stayed with nothing in the trash.
        let d = tmp("merge-trash");
        let root = test_trash();
        fs::create_dir_all(d.join("альбом")).unwrap();
        fs::write(d.join("альбом/a.jpg"), "a").unwrap();
        let item = trash(&[d.join("альбом")], &Progress::default()).done[0].clone();
        let mut record = item.file_name().unwrap().to_owned();
        record.push(".trashinfo");
        let record = root.join("info").join(record);
        assert!(record.exists());
        fs::create_dir_all(d.join("альбом")).unwrap();
        struct Merge;
        impl Asker for Merge {
            fn ask(&self, _: Question, _: &Progress) -> Option<Answer> {
                Some(Answer { choice: Choice::Merge, all: true })
            }
        }
        let r = move_into_with(std::slice::from_ref(&item), &d, &Progress::default(), Policy::asking(&Merge));
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert!(d.join("альбом/a.jpg").exists() && !taken(&item));
        assert!(!record.exists(), "no record of something no longer in the trash");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn mount_points_with_spaces() {
        assert_eq!(unescape_mount("/media/me/My\\040Disk"), PathBuf::from("/media/me/My Disk"));
        assert_eq!(unescape_mount("/"), PathBuf::from("/"));
    }
}

