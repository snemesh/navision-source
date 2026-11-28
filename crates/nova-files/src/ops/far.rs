// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which items of a trash or a restore job cross to another disk. Those
//! are copied there, not renamed: the job then waits its turn on the disk
//! it writes to and checks the room there first, as a copy does
//! (`io/run.rs`, #490 п.2 and п.12).

use super::trash::{foreign_trash, origin_of};
use super::*;

/// An item going to another disk, and the folder there its room is
/// checked in: the nearest one that exists on its way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Far {
    pub item: PathBuf,
    pub to: PathBuf,
}

/// Items of `paths` whose disk has no trash: they go to the home one.
pub fn trash_far(paths: &[PathBuf]) -> Vec<Far> {
    paths
        .iter()
        .filter_map(|p| {
            // Trashing a link trashes the link (see `trash`).
            let item = real(p);
            let to = existing(&foreign_trash(&item)?)?;
            Some(Far { item, to })
        })
        .collect()
}

/// Items of a trash whose place to go back to is on another disk.
pub fn restore_far(paths: &[PathBuf]) -> Vec<Far> {
    paths
        .iter()
        .filter_map(|item| {
            let (_, original) = origin_of(item).ok()?;
            let to = existing(original.parent()?)?;
            let from = fs::symlink_metadata(item).ok()?.dev();
            (fs::metadata(&to).ok()?.dev() != from).then(|| Far {
                item: item.clone(),
                to,
            })
        })
        .collect()
}

/// `path`, or the nearest folder above it that exists.
fn existing(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|a| fs::metadata(a).is_ok())
        .map(Path::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::tests::test_trash;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-far-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn on_one_disk_nothing_is_far() {
        let d = tmp("near");
        test_trash();
        fs::write(d.join("a"), "x").unwrap();
        assert!(
            trash_far(&[d.join("a")]).is_empty(),
            "the trash of its own disk: a rename"
        );
        let item = trash(&[d.join("a")], &Progress::default()).done[0].clone();
        fs::remove_dir(&d).unwrap();
        assert!(
            restore_far(std::slice::from_ref(&item)).is_empty(),
            "back to the same disk, its folder gone meanwhile"
        );
        assert!(restore(&[item], &Progress::default()).failed.is_empty());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_disk_without_a_trash_sends_its_items_home() {
        use super::super::trash::tests::NO_TRASH;
        let d = tmp("no-trash");
        let home = test_trash();
        fs::write(d.join("a"), "x").unwrap();
        NO_TRASH.with(|n| *n.borrow_mut() = Some(d.clone()));
        let far = trash_far(&[d.join("a")]);
        NO_TRASH.with(|n| *n.borrow_mut() = None);
        // The test's home trash is on the same disk, but it is where the item goes.
        assert_eq!(far.len(), 1);
        assert!(home.starts_with(&far[0].to), "{:?}", far[0].to);
        fs::remove_dir_all(d).unwrap();
    }
}
