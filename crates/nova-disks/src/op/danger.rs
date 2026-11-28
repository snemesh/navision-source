// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How dangerous an operation is, for the confirmation the window asks
//! before it: a pure function of the operation and the snapshot.

use super::{ImageOp, Op};
use crate::model::Snapshot;

/// What an operation risks, in rising order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Danger {
    /// Nothing is lost: run it without asking.
    Safe,
    /// Data on the target is gone for good: ask, naming what is lost.
    Destroys,
    /// It touches what the running system stands on (`/`, `/boot`, swap, the
    /// partition table of the system drive): ask loudly, or refuse.
    System,
}

/// What an operation does to its target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Effect {
    /// Changes nothing stored: mounting, unlocking, checking, self-tests.
    Reads,
    /// Takes the device away from whatever uses it.
    Detaches,
    /// Changes the volume's metadata (label, passphrase).
    Edits,
    /// Changes the drive's partition table, keeping data.
    EditsTable,
    /// Destroys data on the volume.
    Destroys,
    /// Destroys data and changes the drive's partition table.
    DestroysTable,
}

impl Op {
    /// How dangerous the operation is with the disks as `snap` shows them.
    /// An unknown target counts as dangerous, never as safe.
    pub fn danger(&self, snap: &Snapshot) -> Danger {
        let effect = self.effect(snap);
        if effect == Effect::Reads {
            return Danger::Safe;
        }
        let target = self.target();
        let (system_target, system_drive, known) = if let Some(drive) = snap.drive(target) {
            (drive.system, drive.system, true)
        } else if let Some(vol) = snap.volume(target) {
            let drive = snap.drive_of(target).or_else(|| vol.table().and_then(|t| snap.drive_by_block(t)));
            (vol.system, drive.is_some_and(|d| d.system), true)
        } else if let Some(drive) = snap.drive_by_block(target) {
            (drive.system, drive.system, true)
        } else {
            (false, false, false)
        };
        if !known {
            return match effect {
                Effect::Destroys | Effect::DestroysTable => Danger::Destroys,
                _ => Danger::Safe,
            };
        }
        let system = match effect {
            Effect::Reads => false,
            Effect::Detaches | Effect::Edits | Effect::Destroys => system_target,
            Effect::EditsTable | Effect::DestroysTable => system_target || system_drive,
        };
        match (system, effect) {
            (true, _) => Danger::System,
            (false, Effect::Destroys | Effect::DestroysTable) => Danger::Destroys,
            _ => Danger::Safe,
        }
    }

    fn effect(&self, snap: &Snapshot) -> Effect {
        match self {
            Op::Mount { .. } | Op::Check { .. } | Op::Unlock { .. } | Op::SelfTest { .. } | Op::SmartUpdate { .. } | Op::CancelJob { .. } => Effect::Reads,
            Op::Unmount { .. } | Op::Lock { .. } | Op::PowerOff { .. } | Op::Eject { .. } => Effect::Detaches,
            Op::SetLabel { .. } | Op::ChangePassphrase { .. } => Effect::Edits,
            Op::SetPartitionName { .. } | Op::SetPartitionType { .. } | Op::CreatePartition { .. } => Effect::EditsTable,
            Op::Format { .. } | Op::Repair { .. } => Effect::Destroys,
            Op::CreateTable { .. } | Op::DeletePartition { .. } => Effect::DestroysTable,
            Op::Image(ImageOp::Create { .. } | ImageOp::Attach { .. }) => Effect::Reads,
            Op::Image(ImageOp::Detach { .. }) => Effect::Detaches,
            Op::Image(ImageOp::Restore { .. }) => Effect::Destroys,
            Op::ResizePartition { volume, size } => {
                let current = snap.volume(volume).and_then(|v| v.partition.as_ref()).map(|p| p.size);
                match current {
                    Some(now) if *size >= now => Effect::EditsTable,
                    _ => Effect::DestroysTable,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake;
    use crate::model::{ObjectId, TableKind};
    use crate::op::{Erase, FormatSpec, Secret, SelfTestKind};

    fn id(s: &str) -> ObjectId {
        ObjectId::new(format!("/org/freedesktop/UDisks2/block_devices/{s}"))
    }

    fn snap() -> Snapshot {
        fake::server()
    }

    fn drive(snap: &Snapshot, dev: &str) -> ObjectId {
        snap.drives.iter().find(|d| d.device == dev).unwrap().id.clone()
    }

    #[test]
    fn reading_is_always_safe() {
        let s = snap();
        let sys = drive(&s, "/dev/nvme0n1");
        for op in [
            Op::Mount { volume: id("nvme0n1p1") },
            Op::Check { volume: id("nvme0n1p2") },
            Op::SelfTest { drive: sys.clone(), test: SelfTestKind::Extended },
            Op::Unlock { volume: id("nvme0n1p3"), passphrase: Secret::new("x") },
        ] {
            assert_eq!(op.danger(&s), Danger::Safe, "{op:?}");
        }
    }

    #[test]
    fn system_drive_is_flagged() {
        let s = snap();
        let sys = drive(&s, "/dev/nvme0n1");
        assert_eq!(Op::Unmount { volume: id("nvme0n1p2") }.danger(&s), Danger::System);
        assert_eq!(Op::Format { volume: id("nvme0n1p1"), spec: FormatSpec::new("vfat", "") }.danger(&s), Danger::System);
        assert_eq!(Op::CreateTable { drive: sys.clone(), kind: TableKind::Gpt, erase: Erase::None }.danger(&s), Danger::System);
        assert_eq!(Op::PowerOff { drive: sys.clone() }.danger(&s), Danger::System);
        assert_eq!(Op::SetPartitionType { volume: id("nvme0n1p1"), kind: "0x83".into() }.danger(&s), Danger::System);
        assert_eq!(Op::DeletePartition { volume: id("nvme0n1p3") }.danger(&s), Danger::System);
        let restore = |target: ObjectId| Op::Image(ImageOp::Restore { target, file: "/a.img".into() });
        assert_eq!(restore(sys.clone()).danger(&s), Danger::System);
        assert_eq!(restore(id("nvme0n1p2")).danger(&s), Danger::System);
        assert_eq!(Op::Image(ImageOp::Create { source: sys.clone(), file: "/a.img".into() }).danger(&s), Danger::Safe, "imaging only reads");
        // The LVM volume holding / is the system's too, though on no drive.
        assert_eq!(Op::Unmount { volume: id("dm_2d0") }.danger(&s), Danger::System);
    }

    #[test]
    fn data_drives() {
        let s = snap();
        let wd = drive(&s, "/dev/nvme1n1");
        assert_eq!(Op::Unmount { volume: id("sda1") }.danger(&s), Danger::Safe);
        assert_eq!(Op::SetLabel { volume: id("sda1"), label: "Data".into() }.danger(&s), Danger::Safe);
        assert_eq!(Op::Format { volume: id("sda1"), spec: FormatSpec::new("ext4", "") }.danger(&s), Danger::Destroys);
        assert_eq!(Op::Repair { volume: id("sda1") }.danger(&s), Danger::Destroys);
        assert_eq!(Op::DeletePartition { volume: id("sdb2") }.danger(&s), Danger::Destroys);
        assert_eq!(Op::CreateTable { drive: wd.clone(), kind: TableKind::Gpt, erase: Erase::None }.danger(&s), Danger::Destroys);
        let create = Op::CreatePartition { drive: wd, offset: 1 << 20, size: 1 << 30, kind: String::new(), name: String::new(), format: None };
        assert_eq!(create.danger(&s), Danger::Safe);
        assert_eq!(Op::Image(ImageOp::Restore { target: id("sdb2"), file: "/a.img".into() }).danger(&s), Danger::Destroys);
        assert_eq!(Op::Image(ImageOp::Attach { file: "/a.iso".into(), read_only: false }).danger(&s), Danger::Safe);
    }

    #[test]
    fn shrinking_destroys_growing_does_not() {
        let s = snap();
        let size = s.volume(&id("sdb1")).unwrap().partition.as_ref().unwrap().size;
        assert_eq!(Op::ResizePartition { volume: id("sdb1"), size: size / 2 }.danger(&s), Danger::Destroys);
        assert_eq!(Op::ResizePartition { volume: id("sdb1"), size }.danger(&s), Danger::Safe);
    }

    #[test]
    fn unknown_targets_are_not_safe() {
        let s = snap();
        let gone = ObjectId::new("gone");
        assert_eq!(Op::Format { volume: gone.clone(), spec: FormatSpec::new("ext4", "") }.danger(&s), Danger::Destroys);
        assert_eq!(Op::Unmount { volume: gone }.danger(&s), Danger::Safe);
        assert!(Danger::System > Danger::Destroys && Danger::Destroys > Danger::Safe);
    }
}
