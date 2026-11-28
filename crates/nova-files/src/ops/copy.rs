// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Copying and moving: never over an existing name, a copy that fails
//! leaves nothing of itself behind, a move across disks copies first and
//! removes the source only once it is all there — written out to the
//! disk, not just to memory. A copy goes on past what it may not read
//! inside a folder and names it; a move stops there, so its original
//! stays whole. The tree itself is copied in [`super::tree`].

use super::clash::Policy;
use super::fd::Dir;
use super::place::{How, Placed, Placer};
use super::meta::Keep;
use super::remove::remove_tree_forced;
use super::trash::{forget_trashed, remove_tree};
pub(super) use super::tree::copy_tree;
use super::*;

/// What a copy left out on its way.
#[derive(Default)]
pub(super) struct Left {
    /// Pipes, sockets and devices: reading one blocks or never ends.
    pub special: usize,
    /// Items inside a folder it may not read, and why.
    pub unread: Vec<(PathBuf, io::Error)>,
    /// It goes on past them (a copy); a move stops instead.
    pub tolerant: bool,
}

impl Left {
    /// A copy: what it may not read inside a folder is skipped.
    pub(super) fn copy() -> Self {
        Self { tolerant: true, ..Default::default() }
    }

    /// The copy of a move: nothing may be left out.
    pub(super) fn moving() -> Self {
        Self::default()
    }
}

/// A folder `src` that `dest_real` lies inside (links resolved on both sides).
pub(super) fn inside_itself(src: &Path, dest_real: &Path) -> bool {
    let src_real = real(src);
    fs::symlink_metadata(&src_real).is_ok_and(|m| m.is_dir()) && dest_real.starts_with(&src_real)
}

/// Copy files and folders into `dest`; name clashes get " копия".
pub fn copy_into(paths: &[PathBuf], dest: &Path, p: &Progress) -> Report {
    copy_into_with(paths, dest, p, Policy::keep_both())
}

/// Copy files and folders into `dest`, a taken name settled by `policy`
/// (asked, or kept both).
pub fn copy_into_with(paths: &[PathBuf], dest: &Path, p: &Progress, policy: Policy) -> Report {
    into(paths, dest, How::Copy, p, policy)
}

/// Move into `dest`: a rename on the same disk, copy + delete across disks.
pub fn move_into(paths: &[PathBuf], dest: &Path, p: &Progress) -> Report {
    move_into_with(paths, dest, p, Policy::keep_both())
}

/// [`move_into`], a taken name settled by `policy`.
pub fn move_into_with(paths: &[PathBuf], dest: &Path, p: &Progress, policy: Policy) -> Report {
    into(paths, dest, How::Move, p, policy)
}

/// Copy or move each of `paths` into `dest`; each item succeeds, is
/// skipped or fails on its own.
fn into(paths: &[PathBuf], dest: &Path, how: How, p: &Progress, policy: Policy) -> Report {
    let dest_real = match fs::canonicalize(dest) {
        Ok(d) => d,
        Err(e) => return Report::fail(dest, e),
    };
    let mut report = Report::default();
    let mut placer = Placer { how, policy, p, report: &mut report };
    for (i, src) in paths.iter().enumerate() {
        if p.cancelled() {
            placer.report.cancelled = true;
            break;
        }
        // Moved into the folder it is in: nothing to do.
        if how == How::Move && real(src).parent() == Some(dest_real.as_path()) {
            placer.report.did(src, src.clone());
            continue;
        }
        if inside_itself(src, &dest_real) {
            let why = if how == How::Copy { "нельзя скопировать папку в саму себя" } else { "нельзя переместить папку в саму себя" };
            placer.report.failed.push((src.clone(), invalid(why)));
            continue;
        }
        match placer.place(src, dest, i + 1 < paths.len()) {
            Ok(Placed::At(target)) => {
                if how == How::Move {
                    // Moving out of a trash takes the item's record along.
                    forget_trashed(src);
                }
                placer.report.did(src, target);
            }
            Ok(Placed::Skipped) => placer.report.skipped += 1,
            Ok(Placed::Merged) => {}
            Err(_) if p.cancelled() => {
                placer.report.cancelled = true;
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                placer.report.cancelled = true;
                break;
            }
            Err(e) => placer.report.failed.push((src.clone(), e)),
        }
        p.item_done();
    }
    report
}

/// Copy `src` to the free name `dst`; Ok(false) as in [`undo_copy`].
pub(super) fn copy_new(src: &Path, dst: &Path, p: &Progress, left: &mut Left) -> io::Result<bool> {
    let mut made = false;
    match copy_tree(src, dst, p, left, &mut made, &mut Keep::copy()) {
        Ok(()) => Ok(true),
        Err(e) => undo_copy(e, dst, made),
    }
}

/// After a failed copy to `dst`: Ok(false) when `dst` was taken before the
/// copy could make it (nothing changed, the caller tries the next free
/// name), else the error, once what the copy made is removed — never a
/// file someone else put at that name.
pub(super) fn undo_copy(e: io::Error, dst: &Path, made: bool) -> io::Result<bool> {
    if made {
        // Never leave half a copy behind.
        let _ = remove_tree_forced(dst);
        Err(e)
    } else if e.kind() == io::ErrorKind::AlreadyExists {
        Ok(false)
    } else {
        Err(e)
    }
}

/// Copy `src` to the free name `dst`, then delete `src`. A source that
/// could not be deleted whole is refused before anything is copied, and on
/// a failed copy `src` stays and the partial copy is removed (Ok(false) as
/// in [`undo_copy`]). Should deleting still stop half way, the item counts
/// as moved — it is whole at `dst` — and what is left of `src` is reported.
pub(super) fn copy_then_remove(src: &Path, dst: &Path, p: &Progress, report: &mut Report) -> io::Result<bool> {
    copy_then_remove_with(src, dst, p, report, write_out)
}

/// [`copy_then_remove`] with `durable` making the copy safe on its disk
/// before the original goes (tests make it fail).
fn copy_then_remove_with(src: &Path, dst: &Path, p: &Progress, report: &mut Report, durable: fn(&Path) -> io::Result<()>) -> io::Result<bool> {
    removable(src)?;
    let mut made = false;
    let mut left = Left::moving();
    let copied = copy_tree(src, dst, p, &mut left, &mut made, &mut Keep::moving()).and_then(|()| {
        if left.special > 0 {
            Err(io::Error::new(io::ErrorKind::Unsupported, "внутри есть специальные файлы (каналы, устройства) — оригинал оставлен"))
        } else {
            Ok(())
        }
    });
    if let Err(e) = copied {
        return undo_copy(e, dst, made);
    }
    // The copy may still be only in memory: a stick pulled out or a power
    // cut now would lose both. Not one byte of the original goes before
    // the disk says the copy is on it.
    if let Err(e) = durable(dst) {
        return undo_copy(io::Error::new(e.kind(), format!("копия не записалась на диск ({e}) — оригинал оставлен")), dst, true);
    }
    if let Err(e) = remove_tree(src) {
        let why = if e.kind() == io::ErrorKind::PermissionDenied { "нет доступа".to_owned() } else { e.to_string() };
        report.failed.push((src.to_owned(), io::Error::other(format!("перенесено, но часть оригинала осталась — {why}"))));
    }
    Ok(true)
}

/// Write the new copy at `dst` out to its disk and wait for the disk to
/// say it is there. A file: `fsync` on it and on the folder holding its
/// name — what `rsync --fsync` and Windows' `MOVEFILE_WRITE_THROUGH` do.
/// A folder: `syncfs` of the target disk, one call for every file inside
/// rather than an `fsync` each (a tree of 100 000 small files would take
/// minutes on a hard disk). An error here is the disk's own (EIO, ENOSPC
/// found late), reported since Linux 5.8.
fn write_out(dst: &Path) -> io::Result<()> {
    let (dir, name) = Dir::parent_of(dst)?;
    if !dir.stat_at(&name)?.is_file() {
        return dir.sync_fs();
    }
    dir.open_file(&name)?.0.sync_all()?;
    match dir.sync() {
        // Some file systems (FUSE ones among them) cannot fsync a folder:
        // that is no news about the data, which is written.
        Err(e) if matches!(e.raw_os_error(), Some(libc::EINVAL | libc::ENOTSUP)) => Ok(()),
        r => r,
    }
}

/// Before a move across disks: every folder in `src`, and the one holding
/// it, must let us delete what is inside, or the original could only be
/// half deleted after the copy. In a sticky folder (/tmp, a shared one)
/// that is not ours, only what is ours may be deleted, however writable
/// the folder is (#490 п.11).
pub(super) fn removable(src: &Path) -> io::Result<()> {
    removable_as(src, super::trash::uid())
}

fn removable_as(src: &Path, uid: u32) -> io::Result<()> {
    use std::ffi::CString;
    // Safety: access only reads a valid C string.
    let writable = |d: &Path| CString::new(d.as_os_str().as_bytes()).is_ok_and(|c| unsafe { libc::access(c.as_ptr(), libc::W_OK | libc::X_OK) } == 0);
    let refuse = |d: &Path| {
        let name = d.file_name().map_or_else(|| d.display().to_string(), |n| n.to_string_lossy().into_owned());
        Err(io::Error::other(format!("оригинал нельзя удалить: «{name}» только для чтения")))
    };
    // Root deletes anything; else in a sticky folder of someone else only our own.
    let others_sticky = |d: &fs::Metadata| uid != 0 && d.mode() & 0o1000 != 0 && d.uid() != uid;
    let not_ours = |p: &Path| {
        let name = p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned());
        Err(io::Error::other(format!("оригинал нельзя удалить: «{name}» принадлежит другому пользователю, а папка общая")))
    };
    let parent = src.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    if !writable(parent) {
        return refuse(parent);
    }
    let own = fs::symlink_metadata(src)?;
    if fs::metadata(parent).is_ok_and(|m| others_sticky(&m)) && own.uid() != uid {
        return not_ours(src);
    }
    let mut stack = if own.is_dir() { vec![src.to_owned()] } else { Vec::new() };
    while let Some(d) = stack.pop() {
        if !writable(&d) {
            return refuse(&d);
        }
        let sticky = fs::symlink_metadata(&d).is_ok_and(|m| others_sticky(&m));
        for e in fs::read_dir(&d)? {
            let e = e?;
            let m = e.metadata()?;
            if sticky && m.uid() != uid {
                return not_ours(&e.path());
            }
            if m.is_dir() {
                stack.push(e.path());
            }
        }
    }
    Ok(())
}

/// Put `src` at the free name `dst`: a rename on the same disk, copy +
/// delete across disks. Ok(false) when `dst` was taken in the meantime:
/// nothing changed and nothing was overwritten.
pub(super) fn put(src: &Path, dst: &Path, p: &Progress, report: &mut Report) -> io::Result<bool> {
    match rename_noreplace(src, dst) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        // Only another disk falls back to copying; any other error
        // (no access, busy) is reported as is.
        Err(e) if is_cross_device(&e) => copy_then_remove(src, dst, p, report),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-copy-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// A folder with a file and a folder nobody may read.
    fn locked_tree(d: &Path) -> PathBuf {
        let src = d.join("src");
        fs::create_dir_all(src.join("open")).unwrap();
        fs::create_dir_all(src.join("shut")).unwrap();
        fs::write(src.join("open/a"), b"a").unwrap();
        fs::write(src.join("secret"), b"s").unwrap();
        fs::write(src.join("shut/b"), b"b").unwrap();
        fs::set_permissions(src.join("secret"), fs::Permissions::from_mode(0o000)).unwrap();
        fs::set_permissions(src.join("shut"), fs::Permissions::from_mode(0o000)).unwrap();
        src
    }

    fn unlock(src: &Path) {
        fs::set_permissions(src.join("secret"), fs::Permissions::from_mode(0o644)).unwrap();
        fs::set_permissions(src.join("shut"), fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn a_copy_goes_on_past_what_it_may_not_read_and_names_it() {
        let d = tmp("unread");
        let src = locked_tree(&d);
        if fs::File::open(src.join("secret")).is_ok() {
            unlock(&src);
            return; // root reads everything: nothing to skip
        }
        let dest = d.join("dest");
        fs::create_dir(&dest).unwrap();
        let r = copy_into(std::slice::from_ref(&src), &dest, &Progress::default());
        unlock(&src);
        assert_eq!(r.done, [dest.join("src")], "the folder is copied");
        assert_eq!(fs::read(dest.join("src/open/a")).unwrap(), b"a", "with all it could read");
        assert!(!dest.join("src/secret").exists() && !dest.join("src/shut").exists(), "and nothing half made of the rest");
        let mut names: Vec<_> = r.failed.iter().map(|(p, _)| p.file_name().unwrap().to_owned()).collect();
        names.sort();
        assert_eq!(names, ["secret", "shut"], "what it left out is named");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_move_across_disks_leaves_the_original_whole_when_it_may_not_read_all() {
        let d = tmp("unread-move");
        let src = locked_tree(&d);
        if fs::File::open(src.join("secret")).is_ok() {
            unlock(&src);
            return;
        }
        let mut report = Report::default();
        let moved = copy_then_remove(&src, &d.join("moved"), &Progress::default(), &mut report);
        unlock(&src);
        assert!(moved.is_err(), "refused: {moved:?}");
        assert!(src.join("secret").exists() && src.join("open/a").exists(), "the original stays whole");
        assert!(!d.join("moved").exists(), "and no half copy is left");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_move_across_disks_refuses_others_files_in_a_shared_sticky_folder() {
        // #490 п.11: the copy was made, then deleting the original stopped half way.
        let d = tmp("sticky");
        let shared = d.join("shared");
        fs::create_dir_all(shared.join("proj")).unwrap();
        fs::write(shared.join("proj/a"), "a").unwrap();
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o1777)).unwrap();
        fs::set_permissions(shared.join("proj"), fs::Permissions::from_mode(0o1777)).unwrap();
        let me = super::super::trash::uid();
        assert!(removable_as(&shared.join("proj"), me).is_ok(), "all ours: fine");
        // As another user would see them: the folders are not theirs, nor is what is inside.
        let other = if me == 4242 { 4243 } else { 4242 };
        let err = removable_as(&shared.join("proj"), other).unwrap_err();
        assert!(err.to_string().contains("другому пользователю"), "{err}");
        assert!(removable_as(&shared.join("proj"), 0).is_ok(), "root deletes anything");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_move_across_disks_keeps_the_original_when_the_copy_does_not_reach_the_disk() {
        let d = tmp("nosync");
        fs::create_dir_all(d.join("src/sub")).unwrap();
        fs::write(d.join("src/sub/a"), "a").unwrap();
        fs::write(d.join("file"), "f").unwrap();
        let eio = |_: &Path| Err(io::Error::from_raw_os_error(libc::EIO));
        for (src, dst) in [(d.join("src"), d.join("moved")), (d.join("file"), d.join("moved-file"))] {
            let mut report = Report::default();
            let err = copy_then_remove_with(&src, &dst, &Progress::default(), &mut report, eio).unwrap_err();
            assert!(err.to_string().contains("оригинал оставлен"), "{err}");
            assert!(src.exists() && !taken(&dst), "the original stays, the unsure copy goes");
        }
        assert_eq!(fs::read(d.join("src/sub/a")).unwrap(), b"a");
        // And with a disk that answers, the move goes through.
        assert!(copy_then_remove(&d.join("src"), &d.join("moved"), &Progress::default(), &mut Report::default()).unwrap());
        assert!(copy_then_remove(&d.join("file"), &d.join("moved-file"), &Progress::default(), &mut Report::default()).unwrap());
        assert!(!taken(&d.join("src")) && fs::read(d.join("moved/sub/a")).unwrap() == b"a" && fs::read(d.join("moved-file")).unwrap() == b"f");
        fs::remove_dir_all(&d).unwrap();
    }

    /// A folder reached through a link, as `~/Музыка -> /data/music`: the
    /// folder the user chose is the way in, and only links inside a copied
    /// tree stay links (#1747).
    fn linked_folders(d: &Path) -> (PathBuf, PathBuf) {
        fs::create_dir_all(d.join("data/music/album")).unwrap();
        fs::write(d.join("data/music/album/song"), "la").unwrap();
        fs::write(d.join("data/music/single"), "si").unwrap();
        std::os::unix::fs::symlink(d.join("data/music"), d.join("Музыка")).unwrap();
        fs::create_dir(d.join("home")).unwrap();
        fs::write(d.join("home/new"), "new").unwrap();
        (d.join("Музыка"), d.join("home"))
    }

    #[test]
    fn copies_go_into_and_out_of_a_folder_that_is_a_link() {
        let d = tmp("linked");
        let (music, home) = linked_folders(&d);
        let r = copy_into(&[home.join("new")], &music, &Progress::default());
        assert!(r.failed.is_empty(), "into: {:?}", r.failed);
        assert_eq!(fs::read(d.join("data/music/new")).unwrap(), b"new");
        let r = copy_into(&[music.join("album"), music.join("single")], &home, &Progress::default());
        assert!(r.failed.is_empty(), "out of: {:?}", r.failed);
        assert_eq!(fs::read(home.join("album/song")).unwrap(), b"la");
        assert_eq!(fs::read(home.join("single")).unwrap(), b"si");
        // The link itself, chosen as the item, is still copied as a link.
        let r = copy_into(std::slice::from_ref(&music), &home, &Progress::default());
        assert!(r.failed.is_empty(), "the link: {:?}", r.failed);
        assert!(fs::symlink_metadata(home.join("Музыка")).unwrap().file_type().is_symlink());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_move_across_disks_goes_into_and_out_of_a_folder_that_is_a_link() {
        let d = tmp("linked-move");
        let (music, home) = linked_folders(&d);
        // The copy + delete a move across disks takes, on one disk here.
        assert!(copy_then_remove(&home.join("new"), &music.join("new"), &Progress::default(), &mut Report::default()).unwrap());
        assert!(!taken(&home.join("new")) && fs::read(d.join("data/music/new")).unwrap() == b"new");
        let mut report = Report::default();
        assert!(copy_then_remove(&music.join("album"), &home.join("album"), &Progress::default(), &mut report).unwrap());
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert!(!taken(&d.join("data/music/album")) && fs::read(home.join("album/song")).unwrap() == b"la");
        fs::remove_dir_all(&d).unwrap();
    }
}
