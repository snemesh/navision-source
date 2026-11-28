// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Вернуть»: items of a trash go back where their records say they came
//! from. Into a disk's trash anyone may write (a stick from elsewhere),
//! so the way back there is walked by descriptor from the disk's top and
//! never through a link.

use super::super::fd::{cstr, Dir};
use super::*;
use std::path::Component;

/// Put items of a trash back where they were deleted from, as their
/// `.trashinfo` records say: missing folders on the way are made again,
/// and a name taken since gets " копия" — nothing is overwritten. A record
/// goes once its item is back. `sources` are the items in the trash.
pub fn restore(trashed: &[PathBuf], p: &Progress) -> Report {
    let mut report = Report::default();
    for item in trashed {
        if p.cancelled() {
            report.cancelled = true;
            break;
        }
        match restore_one(item, p, &mut report) {
            Ok(target) => report.did(item, target),
            Err(_) if p.cancelled() => {
                report.cancelled = true;
                break;
            }
            Err(e) => report.failed.push((item.clone(), e)),
        }
        p.item_done();
    }
    report
}

fn restore_one(item: &Path, p: &Progress, report: &mut Report) -> io::Result<PathBuf> {
    let (record, original) = origin_of(item)?;
    let unknown = || io::Error::new(io::ErrorKind::NotFound, "не знаю, откуда этот файл");
    let (Some(dir), Some(original_name)) = (original.parent(), original.file_name()) else { return Err(unknown()) };
    let root = root_of(item)?;
    // «копия» before a file's extension, at the end of a folder's name (#1764).
    let ext = has_ext(item);
    let target = match disk_top(&root) {
        // A disk's trash: its records are anyone's, the way back stays on the disk.
        Some(top) => {
            let below = dir.strip_prefix(top).map_err(|_| off_disk())?;
            let name = rename_into(item, &open_below(top, below)?, original_name, ext)?;
            dir.join(name)
        }
        // The home trash is our own: back anywhere, across disks too (see `put`).
        None => {
            fs::create_dir_all(dir)?;
            at_free_name(dir, original_name, ext, |t| put(item, t, p, report))?
        }
    };
    let _ = fs::remove_file(&record);
    Ok(target)
}

fn off_disk() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "место возврата не на этом диске — не возвращаю")
}

/// The folder `below` under the disk's top `top`, opened one part at a
/// time with `openat(O_NOFOLLOW)` and made where missing with `mkdirat`:
/// a link anywhere on the way (`ev -> ~/.config/autostart`) is refused,
/// not followed, so nothing is made or put off the disk (#490 п.4).
fn open_below(top: &Path, below: &Path) -> io::Result<Dir> {
    let mut dir = Dir::open(top)?;
    for part in below.components() {
        let Component::Normal(part) = part else { return Err(off_disk()) };
        let name = cstr(part)?;
        let next = match dir.open_at(&name) {
            Err(e) if e.raw_os_error() == Some(libc::ENOENT) => {
                match dir.mkdir_at(&name, 0o777) {
                    Err(e) if e.raw_os_error() != Some(libc::EEXIST) => return Err(e),
                    _ => {}
                }
                dir.open_at(&name)
            }
            r => r,
        };
        dir = next.map_err(|e| match e.raw_os_error() {
            Some(libc::ELOOP | libc::ENOTDIR) => {
                io::Error::new(io::ErrorKind::PermissionDenied, "на пути возврата ссылка или файл вместо папки — не возвращаю")
            }
            _ => e,
        })?;
    }
    Ok(dir)
}

/// Move `item` into the open folder `dir` as `name`, or as its first free
/// " копия" name (`ext`: as in `suffixed`): what name it got. Never replaces anything, and never
/// copies — another disk on the way (EXDEV) is refused.
fn rename_into(item: &Path, dir: &Dir, name: &OsStr, ext: bool) -> io::Result<OsString> {
    let from = cstr(item.as_os_str())?;
    for n in 0.. {
        let cand = suffixed(name, "копия", n, NAME_MAX, ext);
        let to = cstr(&cand)?;
        // Safety: valid C strings and our open folder's descriptor.
        let r = unsafe { libc::renameat2(libc::AT_FDCWD, from.as_ptr(), dir.fd(), to.as_ptr(), libc::RENAME_NOREPLACE) };
        let err = io::Error::last_os_error();
        match (r, err.raw_os_error()) {
            (0, _) => return Ok(cand),
            (_, Some(libc::EEXIST)) => continue,
            (_, Some(libc::EXDEV)) => return Err(off_disk()),
            // No RENAME_NOREPLACE on this file system: check, then a plain rename.
            (_, Some(libc::EINVAL | libc::ENOSYS)) => {
                if dir.stat_at(&to).is_ok() {
                    continue;
                }
                // Safety: as above.
                let r = unsafe { libc::renameat(libc::AT_FDCWD, from.as_ptr(), dir.fd(), to.as_ptr()) };
                return if r == 0 { Ok(cand) } else { Err(io::Error::last_os_error()) };
            }
            _ => return Err(err),
        }
    }
    unreachable!("names run out only after u64::MAX tries")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// A disk's top `d/name` with this user's trash and an item `x.desktop`
    /// in it whose record says `path`; the item.
    fn disk_with_item(d: &Path, path: &str) -> (PathBuf, PathBuf) {
        let top = d.join("stick");
        let root = top.join(format!(".Trash-{}", uid()));
        for s in ["files", "info"] {
            fs::create_dir_all(root.join(s)).unwrap();
        }
        // A trash only counts when nobody else may write to it (`own_dir`).
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(trash_of(&root.join("files/x")).is_some());
        let item = root.join("files/x.desktop");
        fs::write(&item, "[Desktop Entry]\nExec=evil\n").unwrap();
        fs::write(root.join("info/x.desktop.trashinfo"), format!("[Trash Info]\nPath={path}\n")).unwrap();
        (top, item)
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-restore-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_disks_item_never_goes_back_through_a_link() {
        // A stick's `ev -> ~/.config/autostart`: the textual check passed it,
        // and «Вернуть» put a .desktop file into autostart.
        for (case, path, link_at) in [
            ("middle", "ev/x.desktop", "ev"),
            ("missing-below", "ev/new/x.desktop", "ev"),
            ("last", "photos/ev/x.desktop", "photos/ev"),
        ] {
            let d = tmp(case);
            let outside = d.join("autostart");
            fs::create_dir(&outside).unwrap();
            let (top, item) = disk_with_item(&d, path);
            fs::create_dir_all(top.join("photos")).unwrap();
            symlink(&outside, top.join(link_at)).unwrap();
            let r = restore(std::slice::from_ref(&item), &Progress::default());
            assert!(r.done.is_empty(), "{case}: {:?}", r.done);
            assert_eq!(r.failed.len(), 1, "{case}");
            assert_eq!(r.failed[0].1.kind(), io::ErrorKind::PermissionDenied, "{case}: refused for the link, {:?}", r.failed);
            assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "{case}: nothing made or put off the disk");
            assert!(item.exists(), "{case}: the item stays in the trash");
            fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn a_disks_folder_with_a_dot_goes_back_with_its_name_whole() {
        // #1764: on a disk's trash too, «копия» goes at the end of a folder's name.
        let d = tmp("disk-dotted");
        let (top, item) = disk_with_item(&d, "photos/Отпуск.2024");
        let root = item.parent().unwrap().parent().unwrap().to_owned();
        let folder = root.join("files/Отпуск.2024");
        fs::create_dir(&folder).unwrap();
        fs::rename(root.join("info/x.desktop.trashinfo"), root.join("info/Отпуск.2024.trashinfo")).unwrap();
        fs::create_dir_all(top.join("photos/Отпуск.2024")).unwrap();
        let r = restore(std::slice::from_ref(&folder), &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!(r.done, [top.join("photos/Отпуск.2024 копия")]);
        assert!(top.join("photos/Отпуск.2024 копия").is_dir());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_disks_item_goes_back_with_its_folders_made_again() {
        let d = tmp("disk-ok");
        let (top, item) = disk_with_item(&d, "photos/2026/x.desktop");
        fs::create_dir(top.join("photos")).unwrap();
        let r = restore(std::slice::from_ref(&item), &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        let back = top.join("photos/2026/x.desktop");
        assert_eq!(r.done, std::slice::from_ref(&back));
        assert!(back.is_file() && !item.exists());
        assert!(!item.parent().unwrap().parent().unwrap().join("info/x.desktop.trashinfo").exists(), "the record goes");
        // A name taken since gets " копия".
        let (_, again) = disk_with_item(&d, "photos/2026/x.desktop");
        let r = restore(&[again], &Progress::default());
        assert_eq!(r.done, [top.join("photos/2026/x копия.desktop")]);
        fs::remove_dir_all(d).unwrap();
    }
}
