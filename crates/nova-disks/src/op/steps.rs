// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The steps an operation takes: first freeing its target (unmounting what
//! is mounted on it, locking LUKS on it, the way GNOME Disks does), then the
//! operation itself, aimed at the cleartext of an unlocked volume where that
//! is what it means.

use super::{Op, OpError};
use crate::model::{Content, ObjectId, Snapshot, Volume};

/// The operations to run, in order, for `op` with the disks as in `snap`.
/// Refuses (`Busy`) to free what the running system stands on, active swap
/// and LVM physical volumes in use, rather than tearing them down.
pub fn steps(op: &Op, snap: &Snapshot) -> Result<Vec<Op>, OpError> {
    if let Op::CancelJob { .. } | Op::Image(super::ImageOp::Attach { .. }) = op {
        return Ok(vec![op.clone()]);
    }
    let target = op.target();
    let drive = whole(snap, target);
    let volume = snap.volume(target);
    if drive.is_none() && volume.is_none() {
        return Err(OpError::NotFound(target.clone()));
    }
    // A whole drive formatted without a table: udisks formats its block
    // device (a drive object has no `Block`), once nothing on it is in use.
    if let (Op::Format { spec, .. }, Some(d)) = (op, drive) {
        let mut out = Vec::new();
        for v in &d.volumes {
            free(snap, &v.id, true, &mut out)?;
        }
        push(&mut out, Op::Format { volume: d.block.clone(), spec: spec.clone() });
        return Ok(out);
    }
    // The filesystem of an unlocked LUKS volume is its cleartext's.
    let op = match volume.and_then(|v| v.cleartext()) {
        Some(clear) => op.retarget(clear),
        None => op.clone(),
    };
    let mut out = Vec::new();
    // A filesystem unmounted only for the operation is mounted again after it.
    let mut remount = None;
    match &op {
        // An MBR extended partition holds only the logical ones' boot
        // records: a filesystem written over it (and its type changed by
        // `update-partition-type`) loses every logical partition.
        Op::Format { volume, .. } if extended(snap, volume).is_some() => {
            let what = extended(snap, volume).map_or(volume.as_str(), name);
            return Err(OpError::Invalid(format!("{what} is an extended partition: format the partitions inside it")));
        }
        Op::Format { volume, .. } => free(snap, volume, true, &mut out)?,
        Op::DeletePartition { volume } => {
            // libfdisk deletes the logical partitions with their extended
            // one (`delete_partition`): they are freed first, like it.
            for v in snap.contained(volume) {
                free(snap, &v.id, true, &mut out)?;
            }
            free(snap, volume, true, &mut out)?;
        }
        Op::Check { volume } | Op::Repair { volume } => {
            // Unmounted only for the check (the sheet says «на время проверки»).
            free(snap, volume, false, &mut out)?;
            remount = snap.volume(volume).filter(|v| v.is_mounted()).map(|v| Op::Mount { volume: v.id.clone() });
        }
        Op::ResizePartition { volume, size } => {
            let current = snap.volume(volume).and_then(|v| v.partition.as_ref()).map(|p| p.size);
            if *size % crate::layout::MIB != 0 && current != Some(*size) {
                return Err(OpError::Invalid(format!("{size} is not a whole number of MiB")));
            }
            // Unmounted only when its filesystem cannot go this way mounted,
            // and mounted again once resized.
            if crate::resize::unmounts(snap, volume, *size) {
                free(snap, volume, false, &mut out)?;
                remount = snap.volume(volume).filter(|v| v.is_mounted()).map(|v| Op::Mount { volume: v.id.clone() });
            }
        }
        // Only ext takes a new label mounted: the rest is unmounted for it
        // and mounted again.
        Op::SetLabel { volume, .. } => {
            if let Some(v) = snap.volume(volume).filter(|v| v.is_mounted() && !super::label::online(v.content.filesystem().unwrap_or(""))) {
                free(snap, volume, false, &mut out)?;
                remount = Some(Op::Mount { volume: v.id.clone() });
            }
        }
        Op::Lock { volume } => {
            if let Some(clear) = snap.volume(volume).and_then(|v| v.cleartext()) {
                free(snap, clear, true, &mut out)?;
            }
        }
        Op::CreateTable { drive, .. } | Op::Eject { drive } => {
            if let Some(d) = whole(snap, drive) {
                for v in &d.volumes {
                    free(snap, &v.id, true, &mut out)?;
                }
            }
        }
        // udisks refuses PowerOff while a sibling drive (another slot of
        // the same card reader) is in use, and its power goes too: GNOME
        // Disks frees the siblings as well (`do_power_off`).
        Op::PowerOff { drive } => {
            if let Some(d) = whole(snap, drive) {
                for v in std::iter::once(d).chain(snap.siblings(d)).flat_map(|d| &d.volumes) {
                    free(snap, &v.id, true, &mut out)?;
                }
            }
        }
        Op::Image(i) => {
            for id in i.frees(snap) {
                free(snap, &id, true, &mut out)?;
            }
        }
        _ => {}
    }
    push(&mut out, op);
    if let Some(mount) = remount {
        push(&mut out, mount);
    }
    Ok(out)
}

/// The drive `id` names: by its own id or by its whole-disk block device,
/// which `danger`, `identity` and the image places take as well. Steps free
/// the same volumes either way, so the block id is no way past `Busy`.
pub(crate) fn whole<'a>(snap: &'a Snapshot, id: &ObjectId) -> Option<&'a crate::model::Drive> {
    snap.drive(id).or_else(|| snap.drive_by_block(id))
}

/// Unmounts everything mounted on `id` and above it, locks LUKS above it
/// (and `id` itself when `lock_self`), deepest first.
pub(crate) fn free(snap: &Snapshot, id: &ObjectId, lock_self: bool, out: &mut Vec<Op>) -> Result<(), OpError> {
    for v in snap.stack(id) {
        if v.system {
            return Err(OpError::Busy(format!("{} holds the running system", name(v))));
        }
        if matches!(v.content, Content::Swap { active: true }) {
            return Err(OpError::Busy(format!("{} is swap in use", name(v))));
        }
        if !matches!(v.content, Content::Encrypted(_)) {
            if let Some(holder) = v.holders.first() {
                let by = snap.volume(holder).map_or_else(|| holder.to_string(), |h| name(h).to_string());
                return Err(OpError::Busy(format!("{} is in use by {by}", name(v))));
            }
        }
        if v.is_mounted() {
            push(out, Op::Unmount { volume: v.id.clone() });
        }
        if v.cleartext().is_some() && (lock_self || &v.id != id) {
            push(out, Op::Lock { volume: v.id.clone() });
        }
    }
    Ok(())
}

/// `id` when it is an MBR extended partition.
fn extended<'a>(snap: &'a Snapshot, id: &ObjectId) -> Option<&'a Volume> {
    snap.volume(id).filter(|v| v.partition.as_ref().is_some_and(|p| p.container))
}

fn push(out: &mut Vec<Op>, op: Op) {
    if !out.contains(&op) {
        out.push(op);
    }
}

fn name(v: &Volume) -> &str {
    if v.preferred.is_empty() {
        &v.device
    } else {
        &v.preferred
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake;
    use crate::model::{Crypto, Drive, TableKind};
    use crate::op::{Erase, FormatSpec};

    fn id(s: &str) -> ObjectId {
        ObjectId::new(format!("/org/freedesktop/UDisks2/block_devices/{s}"))
    }

    fn unmount(s: &str) -> Op {
        Op::Unmount { volume: id(s) }
    }

    #[test]
    fn format_unmounts_first() {
        let s = fake::server();
        let fmt = Op::Format { volume: id("sda1"), spec: FormatSpec::new("ext4", "") };
        assert_eq!(steps(&fmt, &s).unwrap(), [unmount("sda1"), fmt.clone()]);
        let check = Op::Check { volume: id("sdb2") };
        assert_eq!(steps(&check, &s).unwrap(), [check]);
    }

    #[test]
    fn a_check_gives_the_volume_back_mounted() {
        let s = fake::server();
        for op in [Op::Check { volume: id("sda1") }, Op::Repair { volume: id("sda1") }] {
            assert_eq!(steps(&op, &s).unwrap(), [unmount("sda1"), op.clone(), Op::Mount { volume: id("sda1") }]);
        }
    }

    #[test]
    fn a_whole_drive_is_formatted_on_its_block_device() {
        let s = fake::server();
        let (sea, block) = (s.drives[1].id.clone(), s.drives[1].block.clone());
        let spec = FormatSpec::new("exfat", "Disk");
        let fmt = Op::Format { volume: sea, spec: spec.clone() };
        assert_eq!(steps(&fmt, &s).unwrap(), [unmount("sda1"), Op::Format { volume: block, spec: spec.clone() }], "not the drive object, and what is mounted goes first");
        let sys = Op::Format { volume: s.drives[0].id.clone(), spec };
        assert!(matches!(steps(&sys, &s), Err(OpError::Busy(_))));
    }

    #[test]
    fn system_volumes_are_never_torn_down() {
        let s = fake::server();
        let fmt = Op::Format { volume: id("nvme0n1p2"), spec: FormatSpec::new("ext4", "") };
        assert!(matches!(steps(&fmt, &s), Err(OpError::Busy(_))));
        let del = Op::DeletePartition { volume: id("nvme0n1p3") };
        assert!(matches!(steps(&del, &s), Err(OpError::Busy(m)) if m.contains("running system")));
        let sys = s.drives.iter().find(|d| d.system).unwrap().id.clone();
        assert!(steps(&Op::CreateTable { drive: sys, kind: TableKind::Gpt, erase: Erase::None }, &s).is_err());
        // Plain unmount is the UI's call (Danger::System); udisks refuses it anyway.
        assert_eq!(steps(&unmount("nvme0n1p2"), &s).unwrap(), [unmount("nvme0n1p2")]);
    }

    #[test]
    fn resize_unmounts_to_shrink_only_and_wants_whole_mib() {
        let s = fake::server();
        let size = s.volume(&id("sda1")).unwrap().size;
        let half = size / 2 / (1 << 20) * (1 << 20);
        let shrink = Op::ResizePartition { volume: id("sda1"), size: half };
        assert_eq!(steps(&shrink, &s).unwrap(), [unmount("sda1"), shrink.clone(), Op::Mount { volume: id("sda1") }], "unmounted for the shrink only");
        let grow = Op::ResizePartition { volume: id("sda1"), size: size + (1 << 30) };
        assert_eq!(steps(&grow, &s).unwrap(), std::slice::from_ref(&grow), "ext4 grows mounted");
        assert!(matches!(steps(&Op::ResizePartition { volume: id("sda1"), size: half + 1 }, &s), Err(OpError::Invalid(_))));
    }

    #[test]
    fn restore_unmounts_its_target_and_spares_the_system() {
        use crate::op::ImageOp;
        let s = fake::server();
        let sea = s.drives[1].id.clone();
        let op = Op::Image(ImageOp::Restore { target: sea, file: "/a.img".into() });
        assert_eq!(steps(&op, &s).unwrap(), [unmount("sda1"), op.clone()]);
        let sys = Op::Image(ImageOp::Restore { target: id("nvme0n1p2"), file: "/a.img".into() });
        assert!(matches!(steps(&sys, &s), Err(OpError::Busy(_))));
        let attach = Op::Image(ImageOp::Attach { file: "/a.iso".into(), read_only: true });
        assert_eq!(steps(&attach, &s).unwrap(), std::slice::from_ref(&attach));
    }

    /// `danger`, `identity` and the image places take a drive by its
    /// whole-disk block device too: the steps free the same volumes for it
    /// and refuse the system's the same way (docs/DISKS.md, «шаги не разбирают»).
    #[test]
    fn a_drive_named_by_its_block_device_is_freed_like_the_drive() {
        use crate::op::ImageOp;
        let s = fake::server();
        let (sys, sea) = (&s.drives[0], &s.drives[1]);
        assert!(sys.system && sys.block != sys.id && sea.block != sea.id);
        let spec = FormatSpec::new("ext4", "");
        let block_ops = |d: &Drive| {
            [
                Op::Format { volume: d.block.clone(), spec: spec.clone() },
                Op::Image(ImageOp::Restore { target: d.block.clone(), file: "/a.img".into() }),
                Op::CreateTable { drive: d.block.clone(), kind: TableKind::Gpt, erase: Erase::Zeros },
                Op::Eject { drive: d.block.clone() },
                Op::PowerOff { drive: d.block.clone() },
            ]
        };
        for op in block_ops(sys) {
            assert!(matches!(steps(&op, &s), Err(OpError::Busy(_))), "{op:?} on the system drive's block device is refused");
        }
        for op in block_ops(sea) {
            assert_eq!(steps(&op, &s).unwrap(), [unmount("sda1"), op.clone()], "{op:?}: the mounted volume goes first");
        }
    }

    #[test]
    fn labels_unmount_only_where_the_filesystem_cannot_take_one_mounted() {
        let mut s = fake::server();
        let ext = Op::SetLabel { volume: id("sda1"), label: "Archive".into() };
        assert_eq!(steps(&ext, &s).unwrap(), std::slice::from_ref(&ext), "ext4 is relabelled mounted");
        if let Content::Filesystem { kind, .. } = &mut s.drives[1].volumes[0].content {
            *kind = "xfs".into();
        }
        assert_eq!(steps(&ext, &s).unwrap(), [unmount("sda1"), ext.clone(), Op::Mount { volume: id("sda1") }]);
        let efi = Op::SetLabel { volume: id("nvme0n1p1"), label: "EFI".into() };
        assert!(matches!(steps(&efi, &s), Err(OpError::Busy(_))), "the system's FAT stays mounted, so it keeps its label");
        let unmounted = Op::SetLabel { volume: id("sdb1"), label: "EFI".into() };
        assert_eq!(steps(&unmounted, &s).unwrap(), std::slice::from_ref(&unmounted));
    }

    #[test]
    fn unknown_target() {
        let s = fake::server();
        assert_eq!(steps(&unmount("nope"), &s), Err(OpError::NotFound(id("nope"))));
    }

    fn luks_snapshot() -> Snapshot {
        let luks = Volume {
            id: id("sdc1"),
            device: "/dev/sdc1".into(),
            content: Content::Encrypted(Crypto { kind: "crypto_LUKS".into(), cleartext: Some(id("dm_2d1")) }),
            holders: vec![id("dm_2d1")],
            ..Volume::default()
        };
        let clear = Volume {
            id: id("dm_2d1"),
            device: "/dev/dm-1".into(),
            content: Content::Filesystem { kind: "ext4".into(), mountable: true },
            mount_points: vec!["/media/me/Secret".into()],
            backing: vec![id("sdc1")],
            ..Volume::default()
        };
        Snapshot {
            drives: vec![Drive { id: ObjectId::new("sdc"), device: "/dev/sdc".into(), volumes: vec![luks], ..Drive::default() }],
            others: vec![clear],
            ..Snapshot::default()
        }
    }

    #[test]
    fn luks_is_unmounted_then_locked() {
        let s = luks_snapshot();
        let fmt = Op::Format { volume: id("sdc1"), spec: FormatSpec::new("exfat", "") };
        assert_eq!(steps(&fmt, &s).unwrap(), [unmount("dm_2d1"), Op::Lock { volume: id("sdc1") }, fmt.clone()]);
        assert_eq!(steps(&Op::Lock { volume: id("sdc1") }, &s).unwrap(), [unmount("dm_2d1"), Op::Lock { volume: id("sdc1") }]);
        // Mounting, checking, labelling the LUKS volume mean its cleartext.
        assert_eq!(steps(&unmount("sdc1"), &s).unwrap(), [unmount("dm_2d1")]);
        assert_eq!(steps(&Op::Check { volume: id("sdc1") }, &s).unwrap(), [unmount("dm_2d1"), Op::Check { volume: id("dm_2d1") }, Op::Mount { volume: id("dm_2d1") }]);
        let eject = Op::Eject { drive: ObjectId::new("sdc") };
        assert_eq!(steps(&eject, &s).unwrap(), [unmount("dm_2d1"), Op::Lock { volume: id("sdc1") }, eject.clone()]);
    }

    /// An MBR disk: extended partition 1 with logical 5 (mounted) inside.
    fn extended_snapshot() -> Snapshot {
        use crate::model::Partition;
        let part = |n: u32, offset: u64, size: u64, container: bool| Partition { number: n, offset, size, container, contained: !container, ..Partition::default() };
        let ext = Volume { id: id("sdd1"), device: "/dev/sdd1".into(), partition: Some(part(1, 1 << 20, 10 << 30, true)), ..Volume::default() };
        let logical = Volume {
            id: id("sdd5"),
            device: "/dev/sdd5".into(),
            partition: Some(part(5, 2 << 20, 1 << 30, false)),
            content: Content::Filesystem { kind: "ext4".into(), mountable: true },
            mount_points: vec!["/media/me/Old".into()],
            ..Volume::default()
        };
        Snapshot { drives: vec![Drive { id: ObjectId::new("sdd"), table: Some(TableKind::Dos), volumes: vec![ext, logical], ..Drive::default() }], ..Snapshot::default() }
    }

    #[test]
    fn an_extended_partition_goes_with_its_logical_ones() {
        let s = extended_snapshot();
        let del = Op::DeletePartition { volume: id("sdd1") };
        assert_eq!(steps(&del, &s).unwrap(), [unmount("sdd5"), del.clone()], "libfdisk deletes the logical ones too: unmounted first");
        let fmt = Op::Format { volume: id("sdd1"), spec: FormatSpec::new("ext4", "") };
        assert!(matches!(steps(&fmt, &s), Err(OpError::Invalid(m)) if m.contains("extended")), "a filesystem over it would lose them");
        let inner = Op::Format { volume: id("sdd5"), spec: FormatSpec::new("ext4", "") };
        assert_eq!(steps(&inner, &s).unwrap(), [unmount("sdd5"), inner.clone()]);
    }

    #[test]
    fn power_off_frees_the_sibling_drives_too() {
        let mut s = luks_snapshot();
        s.drives[0].sibling = "reader-1".into();
        let card = Volume { id: id("sde1"), device: "/dev/sde1".into(), content: Content::Filesystem { kind: "exfat".into(), mountable: true }, mount_points: vec!["/media/me/SD".into()], ..Volume::default() };
        s.drives.push(Drive { id: ObjectId::new("sde"), device: "/dev/sde".into(), sibling: "reader-1".into(), volumes: vec![card], ..Drive::default() });
        let off = Op::PowerOff { drive: ObjectId::new("sdc") };
        assert_eq!(steps(&off, &s).unwrap(), [unmount("dm_2d1"), Op::Lock { volume: id("sdc1") }, unmount("sde1"), off.clone()]);
        // Ejecting media touches only its own drive, as udisks checks.
        let eject = Op::Eject { drive: ObjectId::new("sdc") };
        assert_eq!(steps(&eject, &s).unwrap(), [unmount("dm_2d1"), Op::Lock { volume: id("sdc1") }, eject.clone()]);
        // No sibling id: no siblings.
        s.drives[1].sibling.clear();
        s.drives[0].sibling.clear();
        assert_eq!(steps(&off, &s).unwrap().len(), 3);
    }

    #[test]
    fn lvm_in_use_is_busy() {
        let mut s = fake::server();
        // Pretend / were elsewhere: the physical volume is still in use by LVM.
        for v in s.drives.iter_mut().flat_map(|d| d.volumes.iter_mut()).chain(s.others.iter_mut()) {
            v.system = false;
            v.mount_points.clear();
        }
        let del = Op::DeletePartition { volume: id("nvme0n1p3") };
        assert!(matches!(steps(&del, &s), Err(OpError::Busy(m)) if m.contains("in use by")));
    }
}
