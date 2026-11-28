// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Deleting for good, past the trash: whole folders, links as links,
//! read-only folders of this user opened up just enough to empty them,
//! and the trash's record of an item deleted from it.

use super::fd::Dir;
use super::remove::{remove_at, OpenUp};
use super::trash::{forget_trashed, trash_of};
use super::*;

/// Remove `paths` permanently. A folder goes with everything inside it,
/// links are removed and never followed, and a read-only folder of this
/// user inside gets its owner's write permission so it can be emptied
/// (its old mode comes back if it still cannot go). An item of a trash
/// takes its `.trashinfo` along. A cancel stops between entries.
pub fn delete(paths: &[PathBuf], p: &Progress) -> Report {
    let mut report = Report::default();
    for path in paths {
        if p.cancelled() {
            report.cancelled = true;
            break;
        }
        let trashed = trash_of(path).is_some();
        match remove(path, p) {
            Ok(()) => {
                if trashed {
                    forget_trashed(path);
                }
                report.did(path, path.clone());
            }
            Err(_) if p.cancelled() => {
                report.cancelled = true;
                break;
            }
            Err(e) => report.failed.push((path.clone(), e)),
        }
        p.item_done();
    }
    report
}

/// Remove `path` and, for a folder, all inside it.
fn remove(path: &Path, p: &Progress) -> io::Result<()> {
    p.check()?;
    let (dir, name) = Dir::parent_of(path)?;
    remove_at(&dir, &name, OpenUp::Mine, Some(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::tests::test_trash;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-delete-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn set_mode(p: &Path, m: u32) {
        fs::set_permissions(p, fs::Permissions::from_mode(m)).unwrap();
    }

    #[test]
    fn a_tree_with_read_only_folders_goes() {
        let d = tmp("tree");
        let top = d.join("модуль");
        fs::create_dir_all(top.join("ro/inner")).unwrap();
        fs::create_dir_all(top.join("shut")).unwrap();
        fs::write(top.join("ro/a.go"), "package a").unwrap();
        fs::write(top.join("ro/inner/b.go"), "package b").unwrap();
        fs::write(top.join("shut/c"), "c").unwrap();
        set_mode(&top.join("ro/a.go"), 0o444);
        set_mode(&top.join("ro/inner"), 0o555);
        set_mode(&top.join("ro"), 0o555);
        set_mode(&top.join("shut"), 0o000);
        // A link inside goes as a link: what it leads to stays.
        let kept = d.join("kept");
        fs::create_dir(&kept).unwrap();
        fs::write(kept.join("k"), "k").unwrap();
        std::os::unix::fs::symlink(&kept, top.join("link")).unwrap();
        let r = delete(std::slice::from_ref(&top), &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!((r.done.clone(), r.sources.clone()), (vec![top.clone()], vec![top.clone()]));
        assert!(!taken(&top));
        assert!(kept.join("k").exists());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_cancelled_delete_leaves_everything() {
        let d = tmp("keep");
        let top = d.join("top");
        fs::create_dir_all(top.join("ro")).unwrap();
        fs::write(top.join("ro/f"), "f").unwrap();
        set_mode(&top.join("ro"), 0o555);
        let p = Progress::default();
        p.cancel();
        let r = delete(std::slice::from_ref(&top), &p);
        assert!(r.cancelled && r.done.is_empty());
        assert_eq!(fs::symlink_metadata(top.join("ro")).unwrap().permissions().mode() & 0o777, 0o555);
        set_mode(&top.join("ro"), 0o755);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn deleting_from_the_trash_takes_the_record() {
        let d = tmp("trash");
        let root = test_trash();
        fs::create_dir_all(d.join("delete-me/sub")).unwrap();
        fs::write(d.join("delete-me/sub/x"), "x").unwrap();
        let item = trash(&[d.join("delete-me")], &Progress::default()).done[0].clone();
        let mut record = item.file_name().unwrap().to_owned();
        record.push(".trashinfo");
        let record = root.join("info").join(record);
        assert!(record.exists());
        let r = delete(std::slice::from_ref(&item), &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert!(!taken(&item) && !record.exists());
        assert!(delete(&[d.join("missing")], &Progress::default()).failed.len() == 1);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn deleting_in_a_folder_that_is_a_link_deletes_there() {
        let d = tmp("linked");
        fs::create_dir_all(d.join("data/music/album")).unwrap();
        fs::write(d.join("data/music/album/song"), "la").unwrap();
        fs::write(d.join("data/music/single"), "si").unwrap();
        let music = d.join("Музыка");
        std::os::unix::fs::symlink(d.join("data/music"), &music).unwrap();
        let r = delete(&[music.join("album"), music.join("single")], &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert!(!taken(&d.join("data/music/album")) && !taken(&d.join("data/music/single")));
        // Deleting the link itself takes only the link.
        fs::write(d.join("data/music/kept"), "k").unwrap();
        let r = delete(std::slice::from_ref(&music), &Progress::default());
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert!(!taken(&music) && d.join("data/music/kept").exists());
        fs::remove_dir_all(d).unwrap();
    }
}
