// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Plain data of the disk utility: one [`Snapshot`] of every drive, volume
//! and running job, as a source read it, with lookups across them.

mod drive;
mod identity;
mod system;
mod volume;

pub use drive::{Connection, Drive, Health, HealthKind, Rotation, SelfTest, Smart, TableKind};
pub use identity::Identity;
pub use system::{mark, SYSTEM_MOUNTS};
pub use volume::{Content, Crypto, Job, Partition, Usage, Volume};

/// Which object a drive, volume or job is: its D-Bus object path for udisks2
/// (`/org/freedesktop/UDisks2/block_devices/sda1`), any unique name for
/// other sources.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ObjectId(pub String);

impl ObjectId {
    pub fn new(id: impl Into<String>) -> ObjectId {
        ObjectId(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ObjectId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A filesystem the source can create, and whether its tools are installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsSupport {
    /// As udisks names it: `ext4`, `vfat`, `exfat`, `ntfs`, `swap`…
    pub kind: String,
    pub can_format: bool,
    /// The program to install when it cannot (`mkfs.exfat`), else empty.
    pub missing: String,
    /// How it can be resized; all false when it cannot.
    pub resize: ResizeCaps,
}

/// Which resizes a filesystem supports (udisks `CanResize`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ResizeCaps {
    pub shrink_unmounted: bool,
    pub grow_unmounted: bool,
    pub shrink_mounted: bool,
    pub grow_mounted: bool,
}

impl ResizeCaps {
    /// From libblockdev's flags as udisks passes them.
    pub fn from_bits(bits: u64) -> ResizeCaps {
        ResizeCaps { shrink_unmounted: bits & 2 != 0, grow_unmounted: bits & 4 != 0, shrink_mounted: bits & 8 != 0, grow_mounted: bits & 16 != 0 }
    }

    pub fn any(&self) -> bool {
        self.shrink_unmounted || self.grow_unmounted || self.shrink_mounted || self.grow_mounted
    }
}

/// Everything about the disks at one moment.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    /// Physical drives in the source's order (udisks `SortKey`).
    pub drives: Vec<Drive>,
    /// Block devices that belong to no drive: LVM volumes, unlocked LUKS
    /// devices, RAID arrays, loop devices (snaps among them, `hidden`).
    pub others: Vec<Volume>,
    /// Jobs running now, whoever started them; progress of long operations.
    pub jobs: Vec<Job>,
    /// Filesystems a volume can be formatted as.
    pub filesystems: Vec<FsSupport>,
    /// `luks1`, `luks2`; the first is the default.
    pub encryption: Vec<String>,
}

impl Snapshot {
    pub fn drive(&self, id: &ObjectId) -> Option<&Drive> {
        self.drives.iter().find(|d| &d.id == id)
    }

    /// The drive whose whole-disk block device is `block`.
    pub fn drive_by_block(&self, block: &ObjectId) -> Option<&Drive> {
        self.drives.iter().find(|d| &d.block == block)
    }

    /// Every volume: those of the drives, then the others.
    pub fn volumes(&self) -> impl Iterator<Item = &Volume> {
        self.drives.iter().flat_map(|d| d.volumes.iter()).chain(self.others.iter())
    }

    pub fn volume(&self, id: &ObjectId) -> Option<&Volume> {
        self.volumes().find(|v| &v.id == id)
    }

    /// The drive a volume lies on.
    pub fn drive_of(&self, volume: &ObjectId) -> Option<&Drive> {
        self.drives.iter().find(|d| d.volumes.iter().any(|v| &v.id == volume))
    }

    /// The other drives of the same physical device as `drive` (udisks
    /// `SiblingId`): `Drive.PowerOff` cuts their power too.
    pub fn siblings<'a>(&'a self, drive: &'a Drive) -> impl Iterator<Item = &'a Drive> + 'a {
        self.drives.iter().filter(move |d| !drive.sibling.is_empty() && d.sibling == drive.sibling && d.id != drive.id)
    }

    /// The logical partitions inside `volume` when it is an MBR extended
    /// partition: deleting it deletes them too.
    pub fn contained(&self, volume: &ObjectId) -> Vec<&Volume> {
        let Some(ext) = self.volume(volume).and_then(|v| v.partition.as_ref()).filter(|p| p.container) else { return Vec::new() };
        let Some(d) = self.drive_of(volume) else { return Vec::new() };
        d.partitions().filter(|v| v.partition.as_ref().is_some_and(|p| p.contained && p.offset >= ext.offset && p.offset < ext.offset + ext.size)).collect()
    }

    /// Volumes listed on their own: every `other` not hidden.
    pub fn visible_others(&self) -> impl Iterator<Item = &Volume> {
        self.others.iter().filter(|v| !v.hidden)
    }

    /// `volume` and everything built on it, deepest first: the cleartext of
    /// an unlocked LUKS volume before the volume, an LVM volume before its
    /// physical volume. What must stop being used before `volume` changes.
    pub fn stack(&self, volume: &ObjectId) -> Vec<&Volume> {
        let mut out = Vec::new();
        let mut seen = Vec::new();
        self.stack_into(volume, &mut out, &mut seen);
        out
    }

    fn stack_into<'a>(&'a self, id: &ObjectId, out: &mut Vec<&'a Volume>, seen: &mut Vec<ObjectId>) {
        let Some(v) = self.volume(id) else { return };
        if seen.contains(&v.id) {
            return;
        }
        seen.push(v.id.clone());
        for holder in &v.holders {
            self.stack_into(holder, out, seen);
        }
        out.push(v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vol(id: &str, holders: &[&str]) -> Volume {
        Volume { id: ObjectId::new(id), holders: holders.iter().map(|h| ObjectId::new(*h)).collect(), ..Volume::default() }
    }

    #[test]
    fn stack_lists_holders_first() {
        let snap = Snapshot {
            drives: vec![Drive { id: ObjectId::new("d"), volumes: vec![vol("p3", &["lv"])], ..Drive::default() }],
            others: vec![vol("lv", &["inner"]), vol("inner", &[])],
            ..Snapshot::default()
        };
        let ids: Vec<_> = snap.stack(&ObjectId::new("p3")).iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, ["inner", "lv", "p3"]);
        assert_eq!(snap.drive_of(&ObjectId::new("p3")).map(|d| d.id.as_str()), Some("d"));
        assert!(snap.drive_of(&ObjectId::new("lv")).is_none());
    }

    #[test]
    fn resize_caps_from_udisks() {
        // ext4 on this server: 22; xfs: 20; btrfs: 24.
        let ext4 = ResizeCaps::from_bits(22);
        assert!(ext4.shrink_unmounted && ext4.grow_unmounted && ext4.grow_mounted && !ext4.shrink_mounted);
        let xfs = ResizeCaps::from_bits(20);
        assert!(!xfs.shrink_unmounted && xfs.grow_mounted);
        assert!(ResizeCaps::from_bits(24).shrink_mounted);
        assert!(!ResizeCaps::from_bits(0).any());
    }

    #[test]
    fn stack_survives_cycles() {
        let snap = Snapshot { others: vec![vol("a", &["b"]), vol("b", &["a"])], ..Snapshot::default() };
        assert_eq!(snap.stack(&ObjectId::new("a")).len(), 2);
    }
}
