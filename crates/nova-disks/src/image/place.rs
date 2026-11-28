// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where an image file goes and what it takes: the default file for a
//! drive or volume, `~` in paths, the volume a path lies on, refusing a
//! file on the device being imaged, and how big the image will be.

use crate::model::{Content, ObjectId, Snapshot, Volume};
use std::collections::HashSet;
use std::path::Path;

/// The folder in the home where images go unless asked otherwise.
pub const FOLDER: &str = "Образы";

/// `~/Образы/<name>-<yyyy-mm-dd>.img`: spaces in the name become dashes,
/// slashes go.
pub fn default_file(name: &str, (y, m, d): (i32, u32, u32)) -> String {
    let name: String = name.trim().chars().filter(|c| *c != '/' && !c.is_control()).map(|c| if c.is_whitespace() { '-' } else { c }).collect();
    let name = if name.is_empty() { "disk".to_string() } else { name };
    format!("~/{FOLDER}/{name}-{y:04}-{m:02}-{d:02}.img")
}

/// The mounted volume `path` lies on: the longest mount point it is under.
pub fn holder<'a>(snap: &'a Snapshot, path: &Path) -> Option<&'a Volume> {
    snap.volumes()
        .flat_map(|v| v.mount_points.iter().map(move |m| (m, v)))
        .filter(|(m, _)| path.starts_with(m.as_str()))
        .max_by_key(|(m, _)| Path::new(m.as_str()).components().count())
        .map(|(_, v)| v)
}

/// Every volume on `source` (a drive or a volume) and built on it.
fn on(snap: &Snapshot, source: &ObjectId) -> HashSet<ObjectId> {
    let roots: Vec<&ObjectId> = match snap.drive(source).or_else(|| snap.drive_by_block(source)) {
        Some(d) => d.volumes.iter().map(|v| &v.id).chain([&d.block]).collect(),
        None => vec![source],
    };
    let mut out = HashSet::new();
    for r in roots {
        out.insert(r.clone());
        for v in snap.stack(r) {
            out.insert(v.id.clone());
            if let Some(c) = v.cleartext() {
                out.extend(snap.stack(c).iter().map(|v| v.id.clone()));
            }
        }
    }
    out
}

/// Whether a file in folder `dir` (a real path) would lie on `source`.
pub fn on_source(snap: &Snapshot, source: &ObjectId, dir: &Path) -> bool {
    holder(snap, dir).is_some_and(|v| on(snap, source).contains(&v.id))
}

/// Free space for everybody on the filesystem holding `path`, from the
/// snapshot (no disk is asked).
pub fn free_there(snap: &Snapshot, path: &Path) -> Option<u64> {
    holder(snap, path).and_then(|v| v.usage).map(|u| u.available)
}

/// The bytes of data on `v`: what its mounted filesystems use (it, or
/// what is built on it), nothing for an empty one, all of it when unknown.
fn data(snap: &Snapshot, v: &Volume) -> u64 {
    if v.content == Content::Empty && v.holders.is_empty() {
        return 0;
    }
    let mut stack = snap.stack(&v.id);
    if let Some(c) = v.cleartext().and_then(|c| snap.volume(c)) {
        stack.extend(snap.stack(&c.id));
    }
    let used: Vec<u64> = stack.iter().filter_map(|s| s.usage.filter(|_| s.is_mounted()).map(|u| u.used())).collect();
    if used.is_empty() { v.size } else { used.iter().sum::<u64>().min(v.size) }
}

/// About how much an image of `source` takes on disk: its data and 2 %
/// (holes are not written, but free space that is not zero is).
pub fn estimate(snap: &Snapshot, source: &ObjectId) -> u64 {
    let bytes = match snap.drive(source).or_else(|| snap.drive_by_block(source)) {
        Some(d) => d.volumes.iter().map(|v| data(snap, v)).sum(),
        None => snap.volume(source).map_or(0, |v| data(snap, v)),
    };
    bytes + bytes / 50
}

/// The block device and size of `id`: a drive's whole disk, or a volume.
pub fn block_of(snap: &Snapshot, id: &ObjectId) -> Option<(ObjectId, u64)> {
    match snap.drive(id).or_else(|| snap.drive_by_block(id)) {
        Some(d) => Some((d.block.clone(), d.size)),
        None => snap.volume(id).map(|v| (v.id.clone(), v.size)),
    }
}

/// Today's local date: (year, month, day).
pub fn today() -> (i32, u32, u32) {
    // SAFETY: time(NULL) and localtime_r into a zeroed struct of ours.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() {
            return (1970, 1, 1);
        }
        (tm.tm_year + 1900, (tm.tm_mon + 1) as u32, tm.tm_mday as u32)
    }
}

/// Free space for everybody on the filesystem holding `path` (statvfs;
/// may block on a slow mount, so not on a window's thread).
pub fn free_space(path: &Path) -> Option<u64> {
    let at = path.to_str()?;
    crate::udisks::probe::usage(at).map(|u| u.available)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake;

    fn id(s: &str) -> ObjectId {
        ObjectId::new(format!("/org/freedesktop/UDisks2/block_devices/{s}"))
    }

    #[test]
    fn default_files_and_tildes() {
        assert_eq!(default_file("WD_BLACK SN7100", (2026, 10, 5)), "~/Образы/WD_BLACK-SN7100-2026-10-05.img");
        assert_eq!(default_file(" a/b ", (2026, 1, 2)), "~/Образы/ab-2026-01-02.img");
        let (y, m, d) = today();
        assert!(y >= 2024 && (1..=12).contains(&m) && (1..=31).contains(&d));
    }

    #[test]
    fn a_file_on_the_disk_being_imaged_is_refused() {
        let s = fake::server();
        let sys = s.drives[0].id.clone();
        let home = Path::new("/home/nova/Образы");
        assert_eq!(holder(&s, home).unwrap().id, id("dm_2d0"), "the home lies on the root LV");
        assert!(on_source(&s, &sys, home), "the root LV is on the system NVMe, through LVM");
        assert!(on_source(&s, &id("nvme0n1p3"), home));
        assert!(!on_source(&s, &id("nvme0n1p2"), home), "/boot is another partition");
        assert!(on_source(&s, &id("sda1"), Path::new("/srv/storage/images")));
        assert!(!on_source(&s, &s.drives[1].id, home));
        assert!(on_source(&s, &s.drives[1].id, Path::new("/srv/storage")), "by its drive too");
        assert!(free_there(&s, Path::new("/srv/storage/x")).unwrap() > 1 << 40);
    }

    #[test]
    fn estimates_count_data_not_size() {
        let s = fake::server();
        let sea = &s.drives[1];
        let used = sea.volumes[0].usage.unwrap().used();
        assert_eq!(estimate(&s, &sea.id), used + used / 50);
        assert_eq!(estimate(&s, &sea.block), estimate(&s, &sea.id));
        let wd = &s.drives[3];
        assert_eq!(estimate(&s, &wd.id), 0, "an empty disk is all holes");
        // The LVM partition: what the root LV uses, not its 1.8 TB.
        let lv = s.others[0].usage.unwrap().used();
        assert_eq!(estimate(&s, &id("nvme0n1p3")), lv + lv / 50);
        assert_eq!(block_of(&s, &sea.id), Some((sea.block.clone(), sea.size)));
        assert_eq!(block_of(&s, &id("sda1")).unwrap().0, id("sda1"));
        assert!(free_space(Path::new("/")).is_some());
    }
}
