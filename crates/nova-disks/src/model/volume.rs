// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A volume — one block device: a partition, a whole disk, an LVM or LUKS
//! device — with what it holds; and a job working on volumes.

use super::ObjectId;

/// Where a partition lies in its table.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Partition {
    pub number: u32,
    pub offset: u64,
    pub size: u64,
    /// A GPT type GUID (`0fc63daf-…`) or an MBR code (`0x83`).
    pub kind: String,
    /// The GPT partition name (not the filesystem label).
    pub name: String,
    pub uuid: String,
    /// The disk's block device.
    pub table: ObjectId,
    /// An MBR extended partition, holding logical ones.
    pub container: bool,
    /// A logical partition inside an extended one.
    pub contained: bool,
}

/// What a volume holds.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Content {
    /// Nothing recognised: unformatted or unknown.
    #[default]
    Empty,
    /// `kind`: `ext4`, `vfat`, `apfs`, `squashfs`…; `mountable` when udisks
    /// can mount it here.
    Filesystem { kind: String, mountable: bool },
    Swap { active: bool },
    Encrypted(Crypto),
    /// An LVM physical volume.
    LvmMember,
    /// A member of a RAID array (`linux_raid_member`…).
    RaidMember(String),
    /// Anything else blkid knows: (usage, type).
    Other(String, String),
}

impl Content {
    pub fn filesystem(&self) -> Option<&str> {
        match self {
            Content::Filesystem { kind, .. } => Some(kind),
            _ => None,
        }
    }
}

/// A LUKS (or other encrypted) volume.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Crypto {
    /// `crypto_LUKS`, `bitlocker`…
    pub kind: String,
    /// The unlocked device, `None` while locked.
    pub cleartext: Option<ObjectId>,
}

/// Space on a mounted filesystem, from statvfs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Usage {
    pub total: u64,
    /// Free for everybody (root's reserve not counted).
    pub available: u64,
    pub free: u64,
}

impl Usage {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }
}

/// One block device.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Volume {
    pub id: ObjectId,
    /// `/dev/nvme0n1p2`, `/dev/dm-0`.
    pub device: String,
    /// The name people know: `/dev/ubuntu-vg/ubuntu-lv` for `/dev/dm-0`.
    pub preferred: String,
    pub size: u64,
    pub read_only: bool,
    pub partition: Option<Partition>,
    pub content: Content,
    pub label: String,
    pub uuid: String,
    /// The filesystem's version (`FAT32`, `1.0`).
    pub version: String,
    pub mount_points: Vec<String>,
    /// Filled while mounted.
    pub usage: Option<Usage>,
    /// Devices built on this one: an LVM volume on a physical volume, the
    /// cleartext of LUKS.
    pub holders: Vec<ObjectId>,
    /// Devices this one is built on (the reverse of `holders`).
    pub backing: Vec<ObjectId>,
    /// The file behind a loop device.
    pub loop_file: Option<String>,
    /// Not listed on its own (snaps, udisks `HintIgnore`). Partitions are
    /// still drawn in their drive's bar.
    pub hidden: bool,
    /// Holds the running system, itself or through its holders.
    pub system: bool,
    /// A name for it set by udev (`HintName`).
    pub hint_name: String,
    /// udisks keeps an /etc/fstab or /etc/crypttab entry for it
    /// (`Block.Configuration`): formatting it tears that entry down.
    pub configured: bool,
}

impl Volume {
    pub fn is_mounted(&self) -> bool {
        !self.mount_points.is_empty()
    }

    pub fn is_system(&self) -> bool {
        self.system
    }

    /// The unlocked device of a LUKS volume.
    pub fn cleartext(&self) -> Option<&ObjectId> {
        match &self.content {
            Content::Encrypted(c) => c.cleartext.as_ref(),
            _ => None,
        }
    }

    /// The table the volume is a partition of.
    pub fn table(&self) -> Option<&ObjectId> {
        self.partition.as_ref().map(|p| &p.table)
    }
}

/// A long operation running in the source (udisks `Job`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Job {
    pub id: ObjectId,
    /// As udisks names it: `format-mkfs`, `format-erase`, `filesystem-mount`,
    /// `partition-create`, `ata-smart-selftest`…
    pub operation: String,
    /// 0.0…1.0 when known.
    pub progress: Option<f64>,
    /// Bytes to process, bytes per second, when known.
    pub bytes: Option<u64>,
    pub rate: Option<u64>,
    /// Microseconds since the epoch.
    pub started: u64,
    pub expected_end: Option<u64>,
    /// The volumes and drives it works on.
    pub objects: Vec<ObjectId>,
    pub cancelable: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        let v = Volume {
            content: Content::Encrypted(Crypto { kind: "crypto_LUKS".into(), cleartext: Some(ObjectId::new("dm_2d1")) }),
            ..Volume::default()
        };
        assert_eq!(v.cleartext().map(|c| c.as_str()), Some("dm_2d1"));
        assert!(!v.is_mounted());
        assert_eq!(Content::Filesystem { kind: "ext4".into(), mountable: true }.filesystem(), Some("ext4"));
        assert_eq!(Usage { total: 100, available: 30, free: 40 }.used(), 60);
    }
}
