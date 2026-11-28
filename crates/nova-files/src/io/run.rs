// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Running one job on its thread: which disk's queue it waits in, the
//! count of its work and the check of the target's room before it starts,
//! then the operation itself.

use super::JobKind;
use crate::ops::{self, Progress, Report};
use std::{
    ffi::OsString,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

impl JobKind {
    /// Long work that waits its turn on its disk ([`lane_of`]); the rest
    /// is quick and runs at once, never behind a big copy: renames, new
    /// files and folders, permissions. A move, the trash and restoring
    /// from it wait only when something in them goes to another disk
    /// ([`lane_of`] tells): else they are renames on the item's own disk.
    pub(crate) fn queued(&self) -> bool {
        matches!(
            self,
            JobKind::Copy { .. }
                | JobKind::Move { .. }
                | JobKind::MoveBack { .. }
                | JobKind::Trash { .. }
                | JobKind::Restore { .. }
                | JobKind::EmptyTrash
                | JobKind::Delete { .. }
                | JobKind::Compress { .. }
                | JobKind::Extract { .. }
        )
    }
}

/// The disk (st_dev) whose queue a [`JobKind::queued`] job waits in: the
/// one it writes to, or for removing, the one it removes from. None when
/// that cannot be told (the job then runs at once and names the error).
/// Blocks (a stat): called on the job's thread.
pub(super) fn lane_of(job: &JobKind) -> Option<u64> {
    let dev = |p: &Path| fs::metadata(p).ok().map(|m| m.dev());
    // A link is removed where it lies, not where it points.
    let own_dev = |p: &Path| fs::symlink_metadata(p).ok().map(|m| m.dev());
    match job {
        // All on the target's disk: renames, no queue.
        JobKind::Move { paths, dest } | JobKind::MoveBack { paths, dest, .. } if far_from(paths, dest).is_empty() => None,
        JobKind::Copy { dest, .. } | JobKind::Move { dest, .. } | JobKind::MoveBack { dest, .. } | JobKind::Compress { dest, .. } | JobKind::Extract { dest, .. } => dev(dest),
        // Copied to the disk of the first one that crosses; the rest are renames.
        JobKind::Trash { paths } => ops::trash_far(paths).first().and_then(|f| dev(&f.to)),
        JobKind::Restore { paths } => ops::restore_far(paths).first().and_then(|f| dev(&f.to)),
        JobKind::Delete { paths } => paths.first().and_then(|p| own_dev(p)),
        JobKind::EmptyTrash => ops::trash_dir().and_then(|t| dev(&t)),
        _ => None,
    }
}

/// Run `job`: count and check first where that applies, then do it. A job
/// cancelled before its turn ends at once, doing nothing.
/// `asker` answers a taken name in a copy or move.
pub(super) fn run(job: &JobKind, p: &Progress, asker: &dyn ops::Asker) -> Report {
    if p.cancelled() {
        return cancelled();
    }
    if let Err(report) = prepare(job, p) {
        return report;
    }
    p.run();
    operate(job, p, asker)
}

pub(super) fn cancelled() -> Report {
    Report { cancelled: true, ..Default::default() }
}

/// Count the work of a job measured by it, and refuse a copy the target
/// disk has no room for, before anything is written (Nautilus'
/// `verify_destination`).
fn prepare(job: &JobKind, p: &Progress) -> Result<(), Report> {
    match job {
        JobKind::Copy { paths, dest } => count(paths, Some(dest), false, p, ops::free_space),
        // Only what goes to another disk is copied; a rename needs no room.
        JobKind::Move { paths, dest } | JobKind::MoveBack { paths, dest, .. } => {
            let far = far_from(paths, dest);
            if far.is_empty() { Ok(()) } else { count(&far, Some(dest), true, p, ops::free_space) }
        }
        // Only what crosses to another disk is copied (a move keeps links).
        JobKind::Trash { paths } => far_room(&ops::trash_far(paths), p, ops::free_space),
        JobKind::Restore { paths } => far_room(&ops::restore_far(paths), p, ops::free_space),
        JobKind::Compress { paths, .. } | JobKind::Delete { paths } => count(paths, None, false, p, ops::free_space),
        _ => Ok(()),
    }
}

/// Count `paths` into `p`; with a `dest`, the copies must fit in the
/// `free` space there (unknown free space lets them try).
fn count(paths: &[PathBuf], dest: Option<&PathBuf>, links_kept: bool, p: &Progress, free: fn(&Path) -> Option<u64>) -> Result<(), Report> {
    // Counting fails only when cancelled.
    let count = ops::scan(paths, links_kept, p).map_err(|_| cancelled())?;
    let Some(dest) = dest.filter(|d| !ops::may_share_blocks(paths, d)) else { return Ok(()) };
    match free(dest).map(|free| ops::room(count.need, free)) {
        Some(Err(no)) => Err(Report { failed: vec![(dest.clone(), no.into())], ..Default::default() }),
        _ => Ok(()),
    }
}

/// Count the items of `far` and check the room on each disk they go to.
fn far_room(far: &[ops::Far], p: &Progress, free: fn(&Path) -> Option<u64>) -> Result<(), Report> {
    let mut disks: Vec<(u64, PathBuf, Vec<PathBuf>)> = Vec::new();
    for f in far {
        let Ok(dev) = fs::metadata(&f.to).map(|m| m.dev()) else { continue };
        match disks.iter_mut().find(|(d, ..)| *d == dev) {
            Some((.., items)) => items.push(f.item.clone()),
            None => disks.push((dev, f.to.clone(), vec![f.item.clone()])),
        }
    }
    match disks.as_slice() {
        [] => Ok(()),
        [(_, to, items)] => count(items, Some(to), true, p, free),
        // Seldom: from the home trash back to several disks. The job's
        // count is of all, the room is each disk's own.
        _ => {
            let all: Vec<PathBuf> = far.iter().map(|f| f.item.clone()).collect();
            count(&all, None, true, p, free)?;
            disks.iter().try_for_each(|(_, to, items)| count(items, Some(to), true, &Progress::default(), free))
        }
    }
}

/// The items of `paths` on another disk than the folder `dest`.
fn far_from(paths: &[PathBuf], dest: &Path) -> Vec<PathBuf> {
    let Ok(to) = fs::metadata(dest).map(|m| m.dev()) else { return Vec::new() };
    paths.iter().filter(|p| fs::symlink_metadata(p).is_ok_and(|m| m.dev() != to)).cloned().collect()
}

/// Items moved back take the names they had before the move, where those
/// are free: a move that kept both had called them «… копия».
fn named_back(mut report: Report, paths: &[PathBuf], names: &[OsString]) -> Report {
    for (src, done) in report.sources.iter().zip(report.done.iter_mut()) {
        let Some(name) = paths.iter().position(|p| p == src).and_then(|i| names.get(i)) else { continue };
        if done.file_name().is_some_and(|n| n != name.as_os_str()) {
            if let Ok(back) = ops::rename_to(done, name) {
                *done = back;
            }
        }
    }
    report
}

fn operate(job: &JobKind, p: &Progress, asker: &dyn ops::Asker) -> Report {
    match job {
        JobKind::Copy { paths, dest } => ops::copy_into_with(paths, dest, p, ops::Policy::asking(asker)),
        JobKind::Move { paths, dest } => ops::move_into_with(paths, dest, p, ops::Policy::asking(asker)),
        JobKind::MoveBack { paths, dest, names } => match fs::create_dir_all(dest) {
            Ok(()) => named_back(ops::move_into_with(paths, dest, p, ops::Policy::asking(asker)), paths, names),
            Err(err) => Report { failed: vec![(dest.clone(), err)], ..Default::default() },
        },
        JobKind::Trash { paths } => ops::trash(paths, p),
        JobKind::EmptyTrash => ops::empty_trash(p),
        JobKind::Rename { path, name } => match ops::rename_to(path, name) {
            Ok(new) => Report { done: vec![new], sources: vec![path.clone()], ..Default::default() },
            Err(err) => Report { failed: vec![(path.clone(), err)], ..Default::default() },
        },
        JobKind::MakeDirs { dirs } => ops::make_dirs(dirs),
        JobKind::NewFolder { dir } => created(dir, ops::new_folder(dir)),
        JobKind::NewFile { dir, name, template } => created(dir, ops::new_file(dir, name, template.as_deref())),
        JobKind::Save { dir, name, bytes } => created(dir, ops::save_new(dir, name, bytes)),
        JobKind::NewFolderWith { dir, paths } => match ops::new_folder_named(dir, "Новая папка с объектами") {
            Ok(folder) => {
                let mut report = ops::move_into(paths, &folder, p);
                report.done = vec![folder];
                report.sources = vec![dir.clone()];
                report
            }
            Err(err) => created(dir, Err(err)),
        },
        JobKind::Restore { paths } => ops::restore(paths, p),
        JobKind::Delete { paths } => ops::delete(paths, p),
        JobKind::Chmod { paths, set, clear, recursive, .. } => ops::chmod(paths, *set, *clear, *recursive, p),
        JobKind::Compress { paths, dest } => ops::compress(paths, dest, p),
        JobKind::Extract { archive, dest } => ops::extract(archive, dest, p),
    }
}

/// The report of making one new item in `dir`.
fn created(dir: &Path, made: std::io::Result<PathBuf>) -> Report {
    match made {
        Ok(path) => Report { done: vec![path], sources: vec![dir.to_owned()], ..Default::default() },
        Err(err) => Report { failed: vec![(dir.to_owned(), err)], ..Default::default() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::Stage;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-files-run-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// Nobody asks: taken names keep both.
    struct Nobody;

    impl ops::Asker for Nobody {
        fn ask(&self, _: ops::Question, _: &Progress) -> Option<ops::Answer> {
            Some(ops::Answer { choice: ops::Choice::KeepBoth, all: true })
        }
    }

    #[test]
    fn a_copy_is_counted_before_it_runs() {
        let d = tmp("count");
        fs::create_dir(d.join("src")).unwrap();
        fs::write(d.join("src/a"), vec![0u8; 3000]).unwrap();
        fs::write(d.join("src/b"), vec![0u8; 1000]).unwrap();
        fs::create_dir(d.join("dest")).unwrap();
        let p = Progress::default();
        let r = run(&JobKind::Copy { paths: vec![d.join("src")], dest: d.join("dest") }, &p, &Nobody);
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!((p.stage(), p.counted(), p.total().bytes, p.bytes()), (Stage::Running, true, 4000, 4000));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_move_on_one_disk_counts_nothing_and_a_cancelled_job_does_nothing() {
        let d = tmp("move");
        fs::write(d.join("f"), "x").unwrap();
        fs::create_dir(d.join("dest")).unwrap();
        assert!(far_from(&[d.join("f")], &d.join("dest")).is_empty(), "the same disk: a rename");
        let p = Progress::default();
        let r = run(&JobKind::Move { paths: vec![d.join("f")], dest: d.join("dest") }, &p, &Nobody);
        assert!(r.failed.is_empty() && !p.counted(), "a rename needs no count");
        let p = Progress::default();
        p.cancel();
        let r = run(&JobKind::Copy { paths: vec![d.join("dest/f")], dest: d.clone() }, &p, &Nobody);
        assert!(r.cancelled && r.done.is_empty() && !p.counted());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_copy_that_does_not_fit_is_refused_before_anything_is_written() {
        let d = tmp("room");
        fs::create_dir(d.join("src")).unwrap();
        fs::write(d.join("src/big"), vec![1u8; 64 << 10]).unwrap();
        fs::create_dir(d.join("dest")).unwrap();
        let r = count(&[d.join("src")], Some(&d.join("dest")), false, &Progress::default(), |_| Some(1000)).unwrap_err();
        let (path, err) = &r.failed[0];
        assert_eq!(path, &d.join("dest"));
        assert_eq!(ops::no_space(err), Some(&ops::NoSpace { need: 64 << 10, free: 1000 }));
        assert_eq!(fs::read_dir(d.join("dest")).unwrap().count(), 0, "nothing copied");
        assert!(count(&[d.join("src")], Some(&d.join("dest")), false, &Progress::default(), |_| None).is_ok(), "unknown free space: it tries");
        assert!(count(&[d.join("src")], None, false, &Progress::default(), |_| Some(0)).is_ok(), "no target, no room needed");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn queues_are_by_the_disk_written_to_or_removed_from() {
        let d = tmp("lane");
        fs::write(d.join("f"), "x").unwrap();
        let dev = fs::metadata(&d).unwrap().dev();
        assert_eq!(lane_of(&JobKind::Copy { paths: vec![], dest: d.clone() }), Some(dev));
        assert_eq!(lane_of(&JobKind::Delete { paths: vec![d.join("f")] }), Some(dev));
        assert_eq!(lane_of(&JobKind::Delete { paths: vec![d.join("missing")] }), None);
        let quick = JobKind::Rename { path: d.join("f"), name: "g".into() };
        assert!(!quick.queued() && lane_of(&quick).is_none(), "a rename never waits");
        assert_eq!(lane_of(&JobKind::Trash { paths: vec![d.join("f")] }), None, "the trash is a rename on the item's disk");
        assert_eq!(lane_of(&JobKind::Move { paths: vec![d.join("f")], dest: d.clone() }), None, "so is a move on one disk");
        fs::remove_dir_all(d).unwrap();
    }
}
