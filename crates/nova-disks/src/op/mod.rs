// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Everything the disk utility can do to a disk, as data: the operations,
//! what they return and how they fail. How dangerous one is lives in
//! `danger`, the steps it takes in `steps`, the rules for labels and
//! partition names in `label`.

mod danger;
mod image;
pub mod label;
mod secret;
mod steps;

pub use danger::Danger;
pub use image::{ImageError, ImageOp};
pub use secret::Secret;
pub use steps::steps;
pub(crate) use steps::free;

use crate::model::{ObjectId, TableKind};

/// What happens to the old contents of a volume being formatted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Erase {
    /// Only new metadata is written: quick, the old data can be recovered.
    #[default]
    None,
    /// Every byte is overwritten with zeros: slow, the old data is gone.
    Zeros,
}

/// How to format a volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatSpec {
    /// A filesystem from `Snapshot::filesystems` (`ext4`, `exfat`, `swap`…),
    /// or `empty` to leave nothing.
    pub fs: String,
    pub label: String,
    pub erase: Erase,
    /// Wrap it in LUKS with this passphrase.
    pub encrypt: Option<Secret>,
    /// The new filesystem belongs to the user formatting it (ext*, xfs,
    /// btrfs), not to root.
    pub take_ownership: bool,
}

impl FormatSpec {
    pub fn new(fs: impl Into<String>, label: impl Into<String>) -> FormatSpec {
        FormatSpec { fs: fs.into(), label: label.into(), erase: Erase::None, encrypt: None, take_ownership: true }
    }
}

/// The SMART self-tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelfTestKind {
    /// A couple of minutes.
    Short,
    /// Reads the whole surface: hours on a big disk.
    Extended,
    /// Stops the one running.
    Abort,
}

/// One operation. Volumes, drives and jobs are named by their [`ObjectId`]
/// from the latest snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Mount { volume: ObjectId },
    Unmount { volume: ObjectId },
    /// Formats a partition or a whole table-less disk.
    Format { volume: ObjectId, spec: FormatSpec },
    /// Formats a whole drive with a new, empty partition table.
    CreateTable { drive: ObjectId, kind: TableKind, erase: Erase },
    /// A partition in the drive's free space (a [`crate::layout::Piece::Free`]
    /// segment's offset and size), of type `kind` (empty: the default for
    /// `format`'s filesystem), formatted right away when `format` is given.
    CreatePartition { drive: ObjectId, offset: u64, size: u64, kind: String, name: String, format: Option<FormatSpec> },
    DeletePartition { volume: ObjectId },
    /// Resizes the partition and the filesystem on it together.
    ResizePartition { volume: ObjectId, size: u64 },
    /// The filesystem's label.
    SetLabel { volume: ObjectId, label: String },
    /// The GPT partition name.
    SetPartitionName { volume: ObjectId, name: String },
    SetPartitionType { volume: ObjectId, kind: String },
    Check { volume: ObjectId },
    Repair { volume: ObjectId },
    Unlock { volume: ObjectId, passphrase: Secret },
    Lock { volume: ObjectId },
    ChangePassphrase { volume: ObjectId, old: Secret, new: Secret },
    PowerOff { drive: ObjectId },
    Eject { drive: ObjectId },
    SelfTest { drive: ObjectId, test: SelfTestKind },
    /// Reads the drive's SMART now (`SmartUpdate`); `wake`: spin a sleeping
    /// disk up for it (a person asked), else leave it asleep (`nowakeup`).
    SmartUpdate { drive: ObjectId, wake: bool },
    CancelJob { job: ObjectId },
    /// Disk images: make, restore, attach, detach.
    Image(ImageOp),
}

impl Op {
    /// The volume, drive or job it works on.
    pub fn target(&self) -> &ObjectId {
        match self {
            Op::Mount { volume }
            | Op::Unmount { volume }
            | Op::Format { volume, .. }
            | Op::DeletePartition { volume }
            | Op::ResizePartition { volume, .. }
            | Op::SetLabel { volume, .. }
            | Op::SetPartitionName { volume, .. }
            | Op::SetPartitionType { volume, .. }
            | Op::Check { volume }
            | Op::Repair { volume }
            | Op::Unlock { volume, .. }
            | Op::Lock { volume }
            | Op::ChangePassphrase { volume, .. } => volume,
            Op::CreateTable { drive, .. } | Op::CreatePartition { drive, .. } | Op::PowerOff { drive } | Op::Eject { drive } | Op::SelfTest { drive, .. } | Op::SmartUpdate { drive, .. } => drive,
            Op::CancelJob { job } => job,
            Op::Image(i) => i.target(),
        }
    }

    /// The same operation on another volume (the cleartext of an unlocked
    /// LUKS volume instead of the volume).
    pub(crate) fn retarget(&self, to: &ObjectId) -> Op {
        let mut op = self.clone();
        match &mut op {
            Op::Mount { volume } | Op::Unmount { volume } | Op::SetLabel { volume, .. } | Op::Check { volume } | Op::Repair { volume } => *volume = to.clone(),
            _ => {}
        }
        op
    }
}

/// What a finished operation reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// Where it was mounted.
    Mounted(String),
    /// The new partition.
    Created(ObjectId),
    /// The cleartext device.
    Unlocked(ObjectId),
    /// The filesystem has no errors.
    Checked { clean: bool },
    Repaired { repaired: bool },
}

/// Why an operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpError {
    /// Policy forbids it outright.
    NotAuthorized(String),
    /// Allowed after authentication, but no agent asked (none is running).
    NeedsAuthentication(String),
    /// The user dismissed the authentication dialog.
    Dismissed,
    /// The passphrase does not open the volume.
    WrongPassphrase,
    /// Something uses the device: open files, a mount that will not go, LVM,
    /// the running system.
    Busy(String),
    Cancelled,
    AlreadyMounted,
    NotMounted,
    NotSupported(String),
    /// No such volume, drive or job in the snapshot (gone meanwhile).
    NotFound(ObjectId),
    /// The operation makes no sense for its target (no free space there,
    /// not a partition…).
    Invalid(String),
    /// The disk service is not there (no system bus, no udisks2).
    Unavailable(String),
    Failed(String),
    /// A disk image operation failed in a way of its own.
    Image(ImageError),
}

impl std::fmt::Display for OpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpError::NotAuthorized(m) => write!(f, "not authorized: {m}"),
            OpError::NeedsAuthentication(m) => write!(f, "authentication required: {m}"),
            OpError::Dismissed => write!(f, "authentication dismissed"),
            OpError::WrongPassphrase => write!(f, "wrong passphrase"),
            OpError::Busy(m) => write!(f, "device busy: {m}"),
            OpError::Cancelled => write!(f, "cancelled"),
            OpError::AlreadyMounted => write!(f, "already mounted"),
            OpError::NotMounted => write!(f, "not mounted"),
            OpError::NotSupported(m) => write!(f, "not supported: {m}"),
            OpError::NotFound(id) => write!(f, "no such device: {id}"),
            OpError::Invalid(m) => write!(f, "invalid: {m}"),
            OpError::Unavailable(m) => write!(f, "disk service unavailable: {m}"),
            OpError::Failed(m) => f.write_str(m),
            OpError::Image(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for OpError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_and_retarget() {
        let v = ObjectId::new("sda1");
        let op = Op::Mount { volume: v.clone() };
        assert_eq!(op.target(), &v);
        let clear = ObjectId::new("dm_2d1");
        assert_eq!(op.retarget(&clear), Op::Mount { volume: clear.clone() });
        let fmt = Op::Format { volume: v.clone(), spec: FormatSpec::new("ext4", "") };
        assert_eq!(fmt.retarget(&clear), fmt, "format works on the LUKS volume itself");
        assert_eq!(Op::SelfTest { drive: ObjectId::new("d"), test: SelfTestKind::Short }.target().as_str(), "d");
    }

    #[test]
    fn errors_read_well() {
        assert_eq!(OpError::Busy("/srv is in use".into()).to_string(), "device busy: /srv is in use");
        assert_eq!(OpError::NotFound(ObjectId::new("x")).to_string(), "no such device: x");
    }
}
