// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How far a partition can be resized, as a pure function of the snapshot:
//! up to the free space right after it, down to what its filesystem holds
//! plus a margin; whether its filesystem must be unmounted for that; sizes
//! aligned to 1 MiB and typed by people («500 ГБ», «1,5 ТБ», «750G»).

use crate::layout::{drive_room, Piece, Segment, MIB};
use crate::model::{Content, ObjectId, ResizeCaps, Snapshot, Volume};
use crate::op::{Danger, Op};

/// Kept free above the data when shrinking: a tenth of it, at least this.
pub const MARGIN_MIN: u64 = 1 << 30;

/// Why a partition cannot be resized at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    NotFound,
    NotPartition,
    /// An MBR extended partition.
    Container,
    /// The running system stands on it.
    System,
    /// An LVM physical volume: LVM's tools resize it, not this.
    Lvm,
    /// LUKS: the filesystem inside would have to follow.
    Encrypted,
    /// Its filesystem cannot be resized (or it holds something else): the kind.
    Unsupported(String),
}

/// How one direction goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// As it is: mounted stays mounted, unmounted stays unmounted.
    AsIs,
    /// The filesystem is unmounted first (the operation's steps do it).
    Unmount,
}

/// Why one direction is closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    /// The filesystem cannot go this way.
    Filesystem,
    /// Only while mounted, and it is not.
    MountFirst,
    /// How much it holds is unknown (not mounted, or not a filesystem).
    UsageUnknown,
    /// The data leaves no room to shrink, or no free space follows to grow.
    NoRoom,
}

/// The sizes a partition may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub current: u64,
    /// The smallest size; `current` when it cannot shrink.
    pub min: u64,
    /// The largest size; `current` when it cannot grow.
    pub max: u64,
    pub shrink: Result<Way, Closed>,
    pub grow: Result<Way, Closed>,
    /// Bytes the filesystem holds now, when known.
    pub used: Option<u64>,
}

fn align_up(x: u64) -> u64 {
    x.div_ceil(MIB).saturating_mul(MIB)
}

fn align_down(x: u64) -> u64 {
    x / MIB * MIB
}

/// Whether resizing a filesystem with `caps` this way (`shrink` or grow)
/// needs it unmounted first, it being `mounted` now.
pub fn needs_unmount(caps: ResizeCaps, shrink: bool, mounted: bool) -> bool {
    let online = if shrink { caps.shrink_mounted } else { caps.grow_mounted };
    let offline = if shrink { caps.shrink_unmounted } else { caps.grow_unmounted };
    mounted && !online && offline
}

fn way(caps: ResizeCaps, shrink: bool, mounted: bool) -> Result<Way, Closed> {
    let online = if shrink { caps.shrink_mounted } else { caps.grow_mounted };
    let offline = if shrink { caps.shrink_unmounted } else { caps.grow_unmounted };
    match (mounted, online, offline) {
        (true, true, _) | (false, _, true) => Ok(Way::AsIs),
        (true, false, true) => Ok(Way::Unmount),
        (false, true, false) => Err(Closed::MountFirst),
        _ => Err(Closed::Filesystem),
    }
}

/// The resize abilities of the filesystem kind `fs`.
pub fn caps(snap: &Snapshot, fs: &str) -> ResizeCaps {
    snap.filesystems.iter().find(|f| f.kind == fs).map(|f| f.resize).unwrap_or_default()
}

/// Whether resizing `volume` to `size` unmounts it first: what the
/// operation's steps do, and what the call plan then expects.
pub fn unmounts(snap: &Snapshot, volume: &ObjectId, size: u64) -> bool {
    let Some(v) = snap.volume(volume) else { return false };
    let Some(p) = &v.partition else { return false };
    let shrink = size < p.size;
    match v.content.filesystem() {
        Some(fs) => needs_unmount(caps(snap, fs), shrink, v.is_mounted()),
        // Nothing known about it: never shrink anything in use.
        None => shrink && v.is_mounted(),
    }
}

/// The free space right after the segment of `id` in `segs`, nested ones
/// too: it already ends where the next partition's claim begins
/// ([`crate::layout::Span::claimed_from`]), so growing stops where creating does.
fn room_after(segs: &[Segment], vols: &[Volume], id: &ObjectId) -> Option<Option<Segment>> {
    for (i, s) in segs.iter().enumerate() {
        if matches!(s.piece, Piece::Part(k) if vols[k].id == *id) {
            return Some(segs.get(i + 1).filter(|n| n.piece == Piece::Free).cloned());
        }
        if let Some(found) = room_after(&s.inner, vols, id) {
            return Some(found);
        }
    }
    None
}

/// The sizes partition `volume` may take, with the disks as `snap` shows.
pub fn limits(snap: &Snapshot, volume: &ObjectId) -> Result<Limits, Refusal> {
    let v = snap.volume(volume).ok_or(Refusal::NotFound)?;
    let p = v.partition.as_ref().ok_or(Refusal::NotPartition)?;
    if p.container {
        return Err(Refusal::Container);
    }
    if v.system || (Op::ResizePartition { volume: volume.clone(), size: p.size }).danger(snap) == Danger::System {
        return Err(Refusal::System);
    }
    let caps = match &v.content {
        Content::Filesystem { kind, .. } => {
            let c = caps(snap, kind);
            if !c.any() {
                return Err(Refusal::Unsupported(kind.clone()));
            }
            Some(c)
        }
        Content::Empty => None,
        Content::LvmMember => return Err(Refusal::Lvm),
        Content::Encrypted(_) => return Err(Refusal::Encrypted),
        Content::Swap { .. } => return Err(Refusal::Unsupported("swap".into())),
        Content::RaidMember(k) | Content::Other(_, k) => return Err(Refusal::Unsupported(k.clone())),
    };
    let current = p.size;
    let mounted = v.is_mounted();
    let used = v.usage.filter(|_| mounted).map(|u| u.used());
    // Growing: up to the end of the free space that follows — for a logical
    // partition, short of the next one's boot record, as the layout has it.
    let end = snap.drive_of(volume).and_then(|d| room_after(&drive_room(d), &d.volumes, volume)).flatten().map(|f| f.offset + f.size);
    let max = end.map_or(current, |e| align_down(e.saturating_sub(p.offset)).max(current));
    let grow = match caps {
        Some(c) => way(c, false, mounted),
        None => Ok(Way::AsIs),
    }
    .and_then(|w| if max > current { Ok(w) } else { Err(Closed::NoRoom) });
    // Shrinking: down to the data and a margin, when the data is known.
    let floor = used.map(|u| align_up(u.saturating_add((u / 10).max(MARGIN_MIN))));
    let shrink = match (caps, floor) {
        (None, _) => Err(Closed::UsageUnknown),
        (Some(c), _) if way(c, true, mounted).is_err() => way(c, true, mounted),
        (Some(_), None) => Err(Closed::UsageUnknown),
        (Some(c), Some(f)) if f < current => way(c, true, mounted),
        _ => Err(Closed::NoRoom),
    };
    let min = match (shrink, floor) {
        (Ok(_), Some(f)) => f,
        _ => current,
    };
    let max = if grow.is_ok() { max } else { current };
    Ok(Limits { current, min, max, shrink, grow, used })
}

impl Limits {
    /// `size` brought within the limits, aligned to 1 MiB; the current
    /// size stays as it is.
    pub fn fit(&self, size: u64) -> u64 {
        if size == self.current {
            return size;
        }
        let aligned = (size.saturating_add(MIB / 2)) / MIB * MIB;
        aligned.clamp(self.min, self.max)
    }

    /// Whether the partition can change at all.
    pub fn any(&self) -> bool {
        self.min < self.max
    }
}

const UNITS: [(&str, u64); 20] = [
    ("", 1_000_000_000),
    ("б", 1),
    ("b", 1),
    ("кб", 1_000),
    ("kb", 1_000),
    ("k", 1_000),
    ("мб", 1_000_000),
    ("mb", 1_000_000),
    ("m", 1_000_000),
    ("гб", 1_000_000_000),
    ("gb", 1_000_000_000),
    ("g", 1_000_000_000),
    ("тб", 1_000_000_000_000),
    ("tb", 1_000_000_000_000),
    ("t", 1_000_000_000_000),
    ("миб", 1 << 20),
    ("mib", 1 << 20),
    ("гиб", 1 << 30),
    ("gib", 1 << 30),
    ("тиб", 1 << 40),
];

/// A size as people type it: a number with a decimal point or comma and a
/// unit — decimal like the window shows them («500 ГБ», «1,5 ТБ», «750G»,
/// «750 GB»), binary with «i» («512 MiB», «2 ГиБ»). A bare number is in
/// gigabytes. `None` when it is not a size.
pub fn parse(text: &str) -> Option<u64> {
    let t: String = text.trim().to_lowercase().chars().filter(|c| !c.is_whitespace()).map(|c| if c == ',' { '.' } else { c }).collect();
    let split = t.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(t.len());
    let (num, unit) = t.split_at(split);
    if num.is_empty() || num.matches('.').count() > 1 {
        return None;
    }
    let n: f64 = num.parse().ok()?;
    let unit = match unit {
        "tib" | "ti" => "тиб",
        "gi" => "gib",
        "mi" => "mib",
        "ги" => "гиб",
        "ми" => "миб",
        "ти" => "тиб",
        u => u,
    };
    let scale = UNITS.iter().find(|(u, _)| *u == unit).map(|(_, s)| *s)?;
    let bytes = n * scale as f64;
    (bytes.is_finite() && bytes >= 0.0 && bytes < u64::MAX as f64).then(|| bytes.round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::server;
    use crate::model::Usage;

    const GIB: u64 = 1 << 30;
    const GB: u64 = 1_000_000_000;

    fn id(s: &str) -> ObjectId {
        ObjectId::new(format!("/org/freedesktop/UDisks2/block_devices/{s}"))
    }

    #[test]
    fn sizes_people_type() {
        assert_eq!(parse("500 ГБ"), Some(500 * GB));
        assert_eq!(parse("1,5 ТБ"), Some(1_500 * GB));
        assert_eq!(parse("750G"), Some(750 * GB));
        assert_eq!(parse("750 gb"), Some(750 * GB));
        assert_eq!(parse(" 2 ГиБ "), Some(2 * GIB));
        assert_eq!(parse("512MiB"), Some(512 << 20));
        assert_eq!(parse("512 Mi"), Some(512 << 20));
        assert_eq!(parse("1.25t"), Some(1_250 * GB));
        assert_eq!(parse("100"), Some(100 * GB), "a bare number is in gigabytes");
        assert_eq!(parse("1\u{a0}000 МБ"), Some(GB));
        for bad in ["", "ГБ", "1,2,3 ГБ", "12 парсеков", "-5 ГБ", "1e9"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn unmounting_follows_the_filesystem() {
        let ext4 = ResizeCaps::from_bits(22);
        assert!(needs_unmount(ext4, true, true), "ext4 shrinks only unmounted");
        assert!(!needs_unmount(ext4, false, true), "and grows online");
        assert!(!needs_unmount(ext4, true, false));
        let btrfs = ResizeCaps::from_bits(24);
        assert!(!needs_unmount(btrfs, true, true), "btrfs shrinks mounted");
        let ntfs = ResizeCaps::from_bits(6);
        assert!(needs_unmount(ntfs, false, true), "ntfs grows only unmounted");
        assert_eq!(way(btrfs, true, false), Err(Closed::MountFirst));
        assert_eq!(way(ResizeCaps::default(), false, true), Err(Closed::Filesystem));
    }

    #[test]
    fn the_seagate_shrinks_to_its_data_and_cannot_grow() {
        let s = server();
        let l = limits(&s, &id("sda1")).unwrap();
        let used = 2_911_000_000_000;
        assert_eq!(l.used, Some(used));
        // A tenth of 2.9 TB is more than 1 GiB; rounded up to a MiB.
        assert_eq!(l.min, (used + used / 10).div_ceil(MIB) * MIB);
        assert_eq!(l.min % MIB, 0);
        assert_eq!((l.max, l.current), (16_000_898_564_096, 16_000_898_564_096));
        assert_eq!(l.shrink, Ok(Way::Unmount));
        assert_eq!(l.grow, Err(Closed::NoRoom));
        assert!(l.any());
    }

    #[test]
    fn room_after_the_partition_is_the_ceiling() {
        let mut s = server();
        // Halve the Seagate's partition: the rest of the disk follows it.
        let size = 8_000_000_000_000;
        let v = &mut s.drives[1].volumes[0];
        v.size = size;
        v.partition.as_mut().unwrap().size = size;
        v.usage = Some(Usage { total: size, free: size - 100 * GB, available: size - 120 * GB });
        let l = limits(&s, &id("sda1")).unwrap();
        assert_eq!(l.grow, Ok(Way::AsIs), "ext4 grows mounted");
        assert_eq!(l.max % MIB, 0);
        let disk = s.drives[1].size;
        assert!(l.max > size && 1_048_576 + l.max <= disk - crate::layout::TAIL_RESERVE);
        assert_eq!(l.min, (100 * GB + 10 * GB).div_ceil(MIB) * MIB);
        // A little data: the margin is a gibibyte at least.
        s.drives[1].volumes[0].usage = Some(Usage { total: size, free: size - GB, available: size - GB });
        assert_eq!(limits(&s, &id("sda1")).unwrap().min, (GB + GIB).div_ceil(MIB) * MIB);
        // Unmounted: how much it holds is unknown; it still grows.
        s.drives[1].volumes[0].mount_points.clear();
        let l = limits(&s, &id("sda1")).unwrap();
        assert_eq!((l.shrink, l.min, l.grow), (Err(Closed::UsageUnknown), size, Ok(Way::AsIs)));
    }

    #[test]
    fn a_logical_partition_grows_short_of_the_next_ones_boot_record() {
        use crate::model::{Partition, TableKind, Volume};
        let mut s = server();
        let d = &mut s.drives[3];
        d.table = Some(TableKind::Dos);
        let table = d.block.clone();
        let part = |n: u32, offset: u64, size: u64, container: bool| Partition { number: n, offset, size, container, contained: !container, table: table.clone(), ..Partition::default() };
        let vol = |name: &str, p: Partition| Volume { id: id(name), device: format!("/dev/{name}"), size: p.size, partition: Some(p), ..Volume::default() };
        // Extended 1 MiB…20 GiB+1 MiB; logical 5 at 2 MiB (1 GiB), logical 6 at 10 GiB.
        d.volumes = vec![vol("nvme1n1p1", part(1, MIB, 20 * GIB, true)), vol("nvme1n1p5", part(5, 2 * MIB, GIB, false)), vol("nvme1n1p6", part(6, 10 * GIB, GIB, false))];
        let l = limits(&s, &id("nvme1n1p5")).unwrap();
        assert_eq!(2 * MIB + l.max, 10 * GIB - MIB, "logical 6's EBR lies in the MiB before it");
        // Creating in the same gap ends at the same place as growing into it.
        let inner = &crate::layout::drive_segments(&s.drives[3])[0].inner;
        let free = inner.iter().find(|f| f.piece == Piece::Free && f.offset < 10 * GIB).unwrap();
        assert_eq!(free.offset + free.size, 2 * MIB + l.max, "create and grow share the boundary");
        // The last logical one grows to the end of the extended partition.
        let l = limits(&s, &id("nvme1n1p6")).unwrap();
        assert_eq!(10 * GIB + l.max, 20 * GIB + MIB);
    }

    #[test]
    fn refusals() {
        let s = server();
        assert_eq!(limits(&s, &id("nvme0n1p3")), Err(Refusal::System));
        assert_eq!(limits(&s, &id("nvme0n1p2")), Err(Refusal::System));
        assert_eq!(limits(&s, &id("sdb1")), Err(Refusal::Unsupported("vfat".into())));
        assert_eq!(limits(&s, &id("sdb2")), Err(Refusal::Unsupported("apfs".into())));
        assert_eq!(limits(&s, &id("dm_2d0")), Err(Refusal::NotPartition));
        assert_eq!(limits(&s, &id("gone")), Err(Refusal::NotFound));
        let mut s = server();
        for v in s.drives[0].volumes.iter_mut().chain(s.others.iter_mut()) {
            v.system = false;
            v.mount_points.clear();
        }
        s.drives[0].system = false;
        assert_eq!(limits(&s, &id("nvme0n1p3")), Err(Refusal::Lvm));
    }

    #[test]
    fn fit_aligns_and_clamps() {
        let l = Limits { current: 10 * GIB + 7, min: 4 * GIB, max: 20 * GIB, shrink: Ok(Way::AsIs), grow: Ok(Way::AsIs), used: None };
        assert_eq!(l.fit(10 * GIB + 7), 10 * GIB + 7, "unchanged stays");
        assert_eq!(l.fit(GIB), 4 * GIB);
        assert_eq!(l.fit(99 * GIB), 20 * GIB);
        assert_eq!(l.fit(5 * GIB + 3), 5 * GIB);
        assert_eq!(l.fit(5 * GIB + MIB - 3) % MIB, 0);
    }

    #[test]
    fn steps_unmount_only_when_the_filesystem_needs_it() {
        let s = server();
        let size = s.volume(&id("sda1")).unwrap().size;
        assert!(unmounts(&s, &id("sda1"), size / 2), "ext4 shrinks unmounted");
        assert!(!unmounts(&s, &id("sda1"), size + GIB), "and grows mounted");
        assert!(!unmounts(&s, &id("gone"), 1));
    }
}
