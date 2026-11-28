// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One operation step as udisks2 method calls: which object, interface and
//! method, with which arguments and option dictionary; pure, so every
//! destructive mapping is checked by tests and never on a real disk.

use super::read::{BLOCK, ENCRYPTED, FILESYSTEM, JOB, NVME, PARTITION, TABLE};
use crate::model::{Connection, HealthKind, ObjectId, Snapshot, TableKind};
use crate::op::{Erase, FormatSpec, Op, OpError, Outcome, SelfTestKind};
use crate::parttype;
use std::collections::BTreeMap;

const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
const ATA: &str = "org.freedesktop.UDisks2.Drive.Ata";

/// A value in an `a{sv}` option dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opt {
    Bool(bool),
    Str(String),
}

pub type Options = BTreeMap<&'static str, Opt>;

/// The arguments of a call, by shape; every shape ends in options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Args {
    Opts(Options),
    Str(String, Options),
    Str2(String, String, Options),
    Size(u64, Options),
    /// `CreatePartition(offset, size, type, name, options)`.
    Create { offset: u64, size: u64, kind: String, name: String, opts: Options },
    /// `CreatePartitionAndFormat(…, format_type, format_options)`.
    CreateFormat { offset: u64, size: u64, kind: String, name: String, opts: Options, fs: String, format: Options },
}

/// What the reply holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Nothing,
    /// `s`: where it was mounted.
    MountPath,
    /// `o`: the new partition.
    Created,
    /// `o`: the cleartext device.
    Unlocked,
    /// `b`: the filesystem is clean.
    Checked,
    /// `b`: it was repaired.
    Repaired,
}

/// One method call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub path: String,
    pub iface: &'static str,
    pub method: &'static str,
    pub args: Args,
    pub reply: Reply,
}

fn call(path: &ObjectId, iface: &'static str, method: &'static str, args: Args, reply: Reply) -> Call {
    Call { path: path.0.clone(), iface, method, args, reply }
}

/// Options every call carries: a polkit agent may ask for a password.
pub fn base() -> Options {
    let mut o = Options::new();
    o.insert("auth.no_user_interaction", Opt::Bool(false));
    o
}

/// Filesystems whose files have owners, so `take-ownership` applies.
fn has_owners(fs: &str) -> bool {
    matches!(fs, "ext2" | "ext3" | "ext4" | "xfs" | "btrfs" | "f2fs" | "nilfs2")
}

/// Whether `tear-down` has anything to do on `id`: udisks keeps an fstab or
/// crypttab entry for it, for what is built on it (the cleartext of its
/// LUKS) or, for a whole disk's block device, for anything on that disk.
/// Only then is it passed: with it `Block.Format` also asks polkit for
/// `modify-system-configuration` (admin password, `format_check_auth` in
/// udiskslinuxblock.c), which GNOME Disks never asks for a stick — it frees
/// the device itself and passes no `tear-down`. The steps before the call
/// have unmounted and locked everything anyway.
fn configured(snap: &Snapshot, id: &ObjectId) -> bool {
    let on_disk = snap.drive_by_block(id).into_iter().flat_map(|d| d.volumes.iter().map(|v| &v.id));
    std::iter::once(id).chain(on_disk).any(|id| snap.stack(id).iter().any(|v| v.configured))
}

/// The options of `Block.Format` (also the format options of
/// `CreatePartitionAndFormat`); `tear_down` when [`configured`].
pub fn format_options(spec: &FormatSpec, partition: bool, encryption: &str, tear_down: bool) -> Options {
    let mut o = base();
    if !spec.label.is_empty() && spec.fs != "empty" {
        o.insert("label", Opt::Str(spec.label.clone()));
    }
    if spec.take_ownership && has_owners(&spec.fs) {
        o.insert("take-ownership", Opt::Bool(true));
    }
    if spec.erase == Erase::Zeros {
        o.insert("erase", Opt::Str("zero".into()));
    }
    if let Some(pass) = &spec.encrypt {
        o.insert("encrypt.passphrase", Opt::Str(pass.expose().to_string()));
        o.insert("encrypt.type", Opt::Str(encryption.to_string()));
    }
    if tear_down {
        o.insert("tear-down", Opt::Bool(true));
    }
    if partition {
        o.insert("update-partition-type", Opt::Bool(true));
    }
    o
}

fn with(mut o: Options, key: &'static str, value: Opt) -> Options {
    o.insert(key, value);
    o
}

/// The calls for one step.
pub fn plan(op: &Op, snap: &Snapshot) -> Result<Vec<Call>, OpError> {
    let encryption = snap.encryption.first().map_or("luks2", String::as_str);
    let one = |c: Call| Ok(vec![c]);
    match op {
        Op::Mount { volume } => one(call(volume, FILESYSTEM, "Mount", Args::Opts(base()), Reply::MountPath)),
        Op::Unmount { volume } => one(call(volume, FILESYSTEM, "Unmount", Args::Opts(base()), Reply::Nothing)),
        Op::Format { volume, spec } => {
            // A drive is formatted on its block device: the drive object has no `Block`.
            let volume = snap.drive(volume).map_or(volume, |d| &d.block);
            let partition = snap.volume(volume).is_some_and(|v| v.partition.is_some());
            let opts = format_options(spec, partition, encryption, configured(snap, volume));
            one(call(volume, BLOCK, "Format", Args::Str(spec.fs.clone(), opts), Reply::Nothing))
        }
        Op::CreateTable { drive, kind, erase } => {
            let d = snap.drive(drive).ok_or_else(|| OpError::NotFound(drive.clone()))?;
            let mut opts = base();
            if configured(snap, &d.block) {
                opts.insert("tear-down", Opt::Bool(true));
            }
            if *erase == Erase::Zeros {
                opts.insert("erase", Opt::Str("zero".into()));
            }
            one(call(&d.block, BLOCK, "Format", Args::Str(kind.as_str().to_string(), opts), Reply::Nothing))
        }
        Op::CreatePartition { drive, offset, size, kind, name, format } => {
            let d = snap.drive(drive).ok_or_else(|| OpError::NotFound(drive.clone()))?;
            let table = d.table.clone().ok_or_else(|| OpError::Invalid(format!("{} has no partition table", d.device)))?;
            let fs = format.as_ref().map_or("ext4", |f| f.fs.as_str());
            let kind = if kind.is_empty() { parttype::default_for(&table, fs).to_string() } else { kind.clone() };
            let (name, opts) = match table {
                // MBR has no partition names; free space inside the extended
                // partition takes a logical one, anywhere else a primary.
                TableKind::Dos => {
                    let kind = if logical(d, *offset) { "logical" } else { "primary" };
                    (String::new(), with(base(), "partition-type", Opt::Str(kind.into())))
                }
                _ => (name.clone(), base()),
            };
            let (offset, size) = (*offset, *size);
            let args = match format {
                // A new partition has no fstab entry to tear down.
                Some(spec) => Args::CreateFormat { offset, size, kind, name, opts, fs: spec.fs.clone(), format: format_options(spec, true, encryption, false) },
                None => Args::Create { offset, size, kind, name, opts },
            };
            let method = if format.is_some() { "CreatePartitionAndFormat" } else { "CreatePartition" };
            one(call(&d.block, TABLE, method, args, Reply::Created))
        }
        Op::DeletePartition { volume } => one(call(volume, PARTITION, "Delete", Args::Opts(with(base(), "tear-down", Opt::Bool(true))), Reply::Nothing)),
        Op::ResizePartition { volume, size } => resize(snap, volume, *size),
        Op::SetLabel { volume, label } => one(call(volume, FILESYSTEM, "SetLabel", Args::Str(label.clone(), base()), Reply::Nothing)),
        Op::SetPartitionName { volume, name } => one(call(volume, PARTITION, "SetName", Args::Str(name.clone(), base()), Reply::Nothing)),
        Op::SetPartitionType { volume, kind } => one(call(volume, PARTITION, "SetType", Args::Str(kind.clone(), base()), Reply::Nothing)),
        Op::Check { volume } => one(call(volume, FILESYSTEM, "Check", Args::Opts(base()), Reply::Checked)),
        Op::Repair { volume } => one(call(volume, FILESYSTEM, "Repair", Args::Opts(base()), Reply::Repaired)),
        Op::Unlock { volume, passphrase } => one(call(volume, ENCRYPTED, "Unlock", Args::Str(passphrase.expose().to_string(), base()), Reply::Unlocked)),
        Op::Lock { volume } => one(call(volume, ENCRYPTED, "Lock", Args::Opts(base()), Reply::Nothing)),
        Op::ChangePassphrase { volume, old, new } => {
            one(call(volume, ENCRYPTED, "ChangePassphrase", Args::Str2(old.expose().to_string(), new.expose().to_string(), base()), Reply::Nothing))
        }
        Op::PowerOff { drive } => one(call(drive, DRIVE, "PowerOff", Args::Opts(base()), Reply::Nothing)),
        Op::Eject { drive } => one(call(drive, DRIVE, "Eject", Args::Opts(base()), Reply::Nothing)),
        Op::SmartUpdate { drive, wake } => {
            let opts = if *wake { base() } else { with(base(), "nowakeup", Opt::Bool(true)) };
            one(call(drive, smart_iface(snap, drive)?, "SmartUpdate", Args::Opts(opts), Reply::Nothing))
        }
        Op::SelfTest { drive, test } => {
            let iface = smart_iface(snap, drive)?;
            one(match test {
                SelfTestKind::Abort => call(drive, iface, "SmartSelftestAbort", Args::Opts(base()), Reply::Nothing),
                SelfTestKind::Short => call(drive, iface, "SmartSelftestStart", Args::Str("short".into(), base()), Reply::Nothing),
                SelfTestKind::Extended => call(drive, iface, "SmartSelftestStart", Args::Str("extended".into(), base()), Reply::Nothing),
            })
        }
        Op::CancelJob { job } => one(call(job, JOB, "Cancel", Args::Opts(base()), Reply::Nothing)),
        Op::Image(i) => super::image::plan(i),
    }
}

/// The outcome of `op` after its `call` answered `got`, `so_far` being what
/// the calls before said: a repair that only prepares a resize says
/// nothing of the resize, and a filesystem it could not repair stops it.
pub fn fold(op: &Op, call: &Call, got: Outcome, so_far: Outcome) -> Result<Outcome, OpError> {
    if call.reply != Reply::Repaired || matches!(op, Op::Repair { .. }) {
        return Ok(got);
    }
    match got {
        Outcome::Repaired { repaired: false } => Err(OpError::Failed(format!("{} could not be repaired, so it was not resized", call.path))),
        _ => Ok(so_far),
    }
}

/// The interface with the SMART calls of `drive`: NVMe's or ATA's.
fn smart_iface(snap: &Snapshot, drive: &ObjectId) -> Result<&'static str, OpError> {
    let d = snap.drive(drive).ok_or_else(|| OpError::NotFound(drive.clone()))?;
    let kind = d.health.as_ref().and_then(|h| h.kind).or(match d.connection {
        Connection::Nvme => Some(HealthKind::Nvme),
        Connection::Sata => Some(HealthKind::Ata),
        _ => None,
    });
    match kind {
        Some(HealthKind::Nvme) => Ok(NVME),
        Some(HealthKind::Ata) => Ok(ATA),
        None => Err(OpError::NotSupported(format!("{} has no SMART", d.device))),
    }
}

/// Whether a new partition at `offset` of MBR drive `d` lies in its
/// extended partition.
fn logical(d: &crate::model::Drive, offset: u64) -> bool {
    d.partitions().filter_map(|v| v.partition.as_ref()).any(|p| p.container && offset >= p.offset && offset < p.offset + p.size)
}

/// Partition and filesystem together: the filesystem shrinks before the
/// partition, and grows after it to fill it.
fn resize(snap: &Snapshot, volume: &ObjectId, size: u64) -> Result<Vec<Call>, OpError> {
    let v = snap.volume(volume).ok_or_else(|| OpError::NotFound(volume.clone()))?;
    let current = v.partition.as_ref().ok_or_else(|| OpError::Invalid(format!("{} is not a partition", v.device)))?.size;
    let part = call(volume, PARTITION, "Resize", Args::Size(size, base()), Reply::Nothing);
    let shrink = size < current;
    match v.content.filesystem() {
        None if v.content == crate::model::Content::Empty => Ok(vec![part]),
        None => Err(OpError::NotSupported(format!("cannot resize what {} holds", v.device))),
        Some(fs) => {
            let caps = crate::resize::caps(snap, fs);
            // The steps before this one unmounted it when it had to be.
            let mounted = v.is_mounted() && !crate::resize::needs_unmount(caps, shrink, true);
            let can = match (shrink, mounted) {
                (true, false) => caps.shrink_unmounted,
                (true, true) => caps.shrink_mounted,
                (false, false) => caps.grow_unmounted,
                (false, true) => caps.grow_mounted,
            };
            if !can {
                let how = if shrink { "shrunk" } else { "grown" };
                return Err(OpError::NotSupported(format!("{fs} cannot be {how}{}", if mounted { " while mounted" } else { "" })));
            }
            // 0: fill the partition.
            let fs_resize = call(volume, FILESYSTEM, "Resize", Args::Size(if shrink { size } else { 0 }, base()), Reply::Nothing);
            // resize2fs refuses an unmounted ext filesystem not checked with
            // `e2fsck -f` since it was last mounted («Please run 'e2fsck -f'
            // first»), and libblockdev runs it bare: GNOME Disks repairs
            // before and after an offline resize (gduresizedialog.c).
            let fsck = !mounted && matches!(fs, "ext2" | "ext3" | "ext4");
            let repair = || fsck.then(|| call(volume, FILESYSTEM, "Repair", Args::Opts(base()), Reply::Repaired));
            let fs_calls = repair().into_iter().chain([fs_resize]).chain(repair());
            Ok(if shrink { fs_calls.chain([part]).collect() } else { std::iter::once(part).chain(fs_calls).collect() })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake;
    use crate::op::Secret;

    fn id(s: &str) -> ObjectId {
        ObjectId::new(format!("/org/freedesktop/UDisks2/block_devices/{s}"))
    }

    fn opts(pairs: &[(&'static str, Opt)]) -> Options {
        let mut o = base();
        o.extend(pairs.iter().cloned());
        o
    }

    fn single(op: &Op) -> Call {
        let mut calls = plan(op, &fake::server()).unwrap();
        assert_eq!(calls.len(), 1);
        calls.remove(0)
    }

    #[test]
    fn every_call_lets_polkit_ask() {
        assert_eq!(base().get("auth.no_user_interaction"), Some(&Opt::Bool(false)));
        let c = single(&Op::Mount { volume: id("sdb2") });
        assert_eq!((c.path.as_str(), c.iface, c.method, c.reply), (id("sdb2").as_str(), FILESYSTEM, "Mount", Reply::MountPath));
        assert_eq!(c.args, Args::Opts(base()));
    }

    #[test]
    fn format_options_cover_label_erase_and_encryption() {
        let mut spec = FormatSpec::new("ext4", "Data");
        spec.erase = Erase::Zeros;
        spec.encrypt = Some(Secret::new("pw"));
        let c = single(&Op::Format { volume: id("sda1"), spec });
        assert_eq!((c.iface, c.method), (BLOCK, "Format"));
        let expected = opts(&[
            ("label", Opt::Str("Data".into())),
            ("take-ownership", Opt::Bool(true)),
            ("erase", Opt::Str("zero".into())),
            ("encrypt.passphrase", Opt::Str("pw".into())),
            ("encrypt.type", Opt::Str("luks2".into())),
            ("update-partition-type", Opt::Bool(true)),
        ]);
        assert_eq!(c.args, Args::Str("ext4".into(), expected));
        // FAT has no owners; nothing to label when leaving it empty.
        let vfat = format_options(&FormatSpec::new("vfat", "STICK"), false, "luks2", false);
        assert_eq!(vfat, opts(&[("label", Opt::Str("STICK".into()))]));
        let empty = format_options(&FormatSpec::new("empty", "x"), true, "luks2", false);
        assert!(!empty.contains_key("label") && empty.contains_key("update-partition-type"));
    }

    /// `tear-down` makes udisks ask polkit for modify-system-configuration
    /// (an admin password): only when there is an fstab or crypttab entry
    /// to take away — on the volume, its cleartext, or anywhere on a disk
    /// formatted whole — never on a partition just created.
    #[test]
    fn tear_down_only_where_udisks_keeps_configuration() {
        let tear = |c: Call| match c.args {
            Args::Str(_, o) => o.contains_key("tear-down"),
            other => panic!("{other:?}"),
        };
        let mut s = fake::server();
        let fmt = Op::Format { volume: id("sda1"), spec: FormatSpec::new("ext4", "") };
        assert!(!tear(plan(&fmt, &s).unwrap().remove(0)), "a volume nothing names: no admin password");
        s.drives[1].volumes[0].configured = true;
        assert!(tear(plan(&fmt, &s).unwrap().remove(0)), "its fstab line goes with it");
        let table = Op::CreateTable { drive: s.drives[1].id.clone(), kind: TableKind::Gpt, erase: Erase::None };
        assert!(tear(plan(&table, &s).unwrap().remove(0)), "a partition of the disk is in fstab");
        let whole = Op::Format { volume: s.drives[1].block.clone(), spec: FormatSpec::new("exfat", "") };
        assert!(tear(plan(&whole, &s).unwrap().remove(0)), "the whole disk over a partition in fstab");
        // The fstab line of a LUKS volume's filesystem is on its cleartext.
        let luks = crate::model::Volume {
            id: id("sdc1"),
            content: crate::model::Content::Encrypted(crate::model::Crypto { kind: "crypto_LUKS".into(), cleartext: Some(id("dm_2d1")) }),
            holders: vec![id("dm_2d1")],
            ..Default::default()
        };
        s.others.push(crate::model::Volume { id: id("dm_2d1"), backing: vec![id("sdc1")], configured: true, ..Default::default() });
        s.drives[3].volumes = vec![luks];
        assert!(tear(plan(&Op::Format { volume: id("sdc1"), spec: FormatSpec::new("ext4", "") }, &s).unwrap().remove(0)));
        let table = Op::CreateTable { drive: s.drives[3].id.clone(), kind: TableKind::Gpt, erase: Erase::None };
        assert!(tear(plan(&table, &s).unwrap().remove(0)));
        // A new partition has nothing to tear down.
        s.drives[3].volumes.clear();
        s.drives[3].table = Some(TableKind::Gpt);
        let op = Op::CreatePartition { drive: s.drives[3].id.clone(), offset: 1 << 20, size: 1 << 30, kind: String::new(), name: String::new(), format: Some(FormatSpec::new("ext4", "")) };
        let Args::CreateFormat { format, .. } = plan(&op, &s).unwrap().remove(0).args else { panic!() };
        assert!(!format.contains_key("tear-down") && format.contains_key("update-partition-type"));
    }

    #[test]
    fn whole_disk_table() {
        let s = fake::server();
        let wd = s.drives[3].id.clone();
        let c = single(&Op::CreateTable { drive: wd, kind: TableKind::Gpt, erase: Erase::None });
        assert_eq!((c.path.as_str(), c.method), (id("nvme1n1").as_str(), "Format"));
        assert_eq!(c.args, Args::Str("gpt".into(), base()));
    }

    #[test]
    fn create_partition_with_and_without_format() {
        let mut s = fake::server();
        s.drives[3].table = Some(TableKind::Gpt);
        let wd = s.drives[3].id.clone();
        let op = Op::CreatePartition { drive: wd.clone(), offset: 1 << 20, size: 1 << 30, kind: String::new(), name: "Games".into(), format: Some(FormatSpec::new("exfat", "G")) };
        let c = plan(&op, &s).unwrap().remove(0);
        assert_eq!((c.path.as_str(), c.iface, c.method, c.reply), (id("nvme1n1").as_str(), TABLE, "CreatePartitionAndFormat", Reply::Created));
        let Args::CreateFormat { offset, size, kind, name, opts: o, fs, format } = c.args else { panic!() };
        assert_eq!((offset, size, kind.as_str(), name.as_str(), fs.as_str()), (1 << 20, 1 << 30, parttype::MS_BASIC_DATA, "Games", "exfat"));
        assert_eq!(o, base());
        assert_eq!(format.get("label"), Some(&Opt::Str("G".into())));
        // MBR: primary, no name.
        s.drives[3].table = Some(TableKind::Dos);
        let op = Op::CreatePartition { drive: wd, offset: 1 << 20, size: 1 << 30, kind: String::new(), name: "x".into(), format: None };
        let c = plan(&op, &s).unwrap().remove(0);
        assert_eq!(c.args, Args::Create { offset: 1 << 20, size: 1 << 30, kind: "0x83".into(), name: String::new(), opts: opts(&[("partition-type", Opt::Str("primary".into()))]) });
        // Free space inside an extended partition: a logical one.
        let ext = crate::model::Partition { number: 1, offset: 1 << 20, size: 10 << 30, kind: "0x05".into(), container: true, ..Default::default() };
        s.drives[3].volumes = vec![crate::model::Volume { id: id("nvme1n1p1"), partition: Some(ext), ..Default::default() }];
        let inside = Op::CreatePartition { drive: s.drives[3].id.clone(), offset: 2 << 20, size: 1 << 30, kind: String::new(), name: String::new(), format: None };
        let Args::Create { opts: o, .. } = plan(&inside, &s).unwrap().remove(0).args else { panic!() };
        assert_eq!(o.get("partition-type"), Some(&Opt::Str("logical".into())));
    }

    #[test]
    fn partition_and_filesystem_calls() {
        let c = single(&Op::DeletePartition { volume: id("sdb2") });
        assert_eq!((c.iface, c.method), (PARTITION, "Delete"));
        assert_eq!(c.args, Args::Opts(opts(&[("tear-down", Opt::Bool(true))])));
        assert_eq!(single(&Op::SetLabel { volume: id("sda1"), label: "L".into() }).args, Args::Str("L".into(), base()));
        assert_eq!(single(&Op::SetPartitionName { volume: id("sda1"), name: "N".into() }).method, "SetName");
        assert_eq!(single(&Op::SetPartitionType { volume: id("sda1"), kind: "t".into() }).method, "SetType");
        assert_eq!(single(&Op::Check { volume: id("sda1") }).reply, Reply::Checked);
        assert_eq!(single(&Op::Repair { volume: id("sda1") }).reply, Reply::Repaired);
        let c = single(&Op::ChangePassphrase { volume: id("sdb2"), old: Secret::new("a"), new: Secret::new("b") });
        assert_eq!((c.iface, c.args), (ENCRYPTED, Args::Str2("a".into(), "b".into(), base())));
        assert_eq!(single(&Op::Unlock { volume: id("sdb2"), passphrase: Secret::new("p") }).reply, Reply::Unlocked);
    }

    #[test]
    fn resize_orders_filesystem_and_partition() {
        let mut s = fake::server();
        let methods = |calls: Vec<Call>| calls.into_iter().map(|c| (c.iface, c.args)).collect::<Vec<_>>();
        // sda1 is ext4 and mounted: grows online, partition first, then
        // the filesystem fills it.
        let size = s.volume(&id("sda1")).unwrap().size;
        let grow = plan(&Op::ResizePartition { volume: id("sda1"), size: size + (1 << 20) }, &s).unwrap();
        assert_eq!(methods(grow), [(PARTITION, Args::Size(size + (1 << 20), base())), (FILESYSTEM, Args::Size(0, base()))]);
        // It shrinks only unmounted: the steps unmount it before this call,
        // and the filesystem goes first, to the partition's new size.
        let half = size / 2 / (1 << 20) * (1 << 20);
        assert_eq!(crate::op::steps(&Op::ResizePartition { volume: id("sda1"), size: half }, &s).unwrap()[0], Op::Unmount { volume: id("sda1") });
        // Unmounted ext is repaired around its resize (resize2fs wants a
        // fresh `e2fsck -f`), as GNOME Disks does.
        let shrink = plan(&Op::ResizePartition { volume: id("sda1"), size: half }, &s).unwrap();
        let fsck = (FILESYSTEM, Args::Opts(base()));
        assert_eq!(methods(shrink.clone()), [fsck.clone(), (FILESYSTEM, Args::Size(half, base())), fsck.clone(), (PARTITION, Args::Size(half, base()))]);
        assert_eq!((shrink[0].method, shrink[0].reply), ("Repair", Reply::Repaired));
        s.drives[1].volumes[0].mount_points.clear();
        let shrink = plan(&Op::ResizePartition { volume: id("sda1"), size: half }, &s).unwrap();
        assert_eq!(methods(shrink)[1], (FILESYSTEM, Args::Size(half, base())));
        // Grown unmounted: partition, then the repaired filesystem fills it.
        let grow = plan(&Op::ResizePartition { volume: id("sda1"), size: size + (1 << 20) }, &s).unwrap();
        assert_eq!(methods(grow), [(PARTITION, Args::Size(size + (1 << 20), base())), fsck.clone(), (FILESYSTEM, Args::Size(0, base())), fsck]);
        // xfs never shrinks; ntfs grows only unmounted, which the steps do.
        s.drives[1].volumes[0].content = crate::model::Content::Filesystem { kind: "xfs".into(), mountable: true };
        assert!(matches!(plan(&Op::ResizePartition { volume: id("sda1"), size: half }, &s), Err(OpError::NotSupported(_))));
        s.drives[1].volumes[0].content = crate::model::Content::Filesystem { kind: "ntfs".into(), mountable: true };
        s.drives[1].volumes[0].mount_points = vec!["/mnt".into()];
        assert_eq!(plan(&Op::ResizePartition { volume: id("sda1"), size: size + (1 << 20) }, &s).unwrap().len(), 2);
        // vfat cannot be resized at all; LVM is not ours to resize.
        assert!(plan(&Op::ResizePartition { volume: id("sdb1"), size: 1 << 30 }, &s).is_err());
        assert!(plan(&Op::ResizePartition { volume: id("nvme0n1p3"), size: 1 << 40 }, &s).is_err());
    }

    #[test]
    fn a_repair_before_a_resize_is_not_its_outcome() {
        let s = fake::server();
        let half = s.volume(&id("sda1")).unwrap().size / 2 / (1 << 20) * (1 << 20);
        let op = Op::ResizePartition { volume: id("sda1"), size: half };
        let calls = plan(&op, &s).unwrap();
        let mut outcome = Outcome::Done;
        for c in &calls {
            let got = if c.reply == Reply::Repaired { Outcome::Repaired { repaired: true } } else { Outcome::Done };
            outcome = fold(&op, c, got, outcome).unwrap();
        }
        assert_eq!(outcome, Outcome::Done, "a resize says «resized», not «repaired»");
        assert!(matches!(fold(&op, &calls[0], Outcome::Repaired { repaired: false }, Outcome::Done), Err(OpError::Failed(_))), "not resized over a broken filesystem");
        let repair = Op::Repair { volume: id("sda1") };
        let c = plan(&repair, &s).unwrap().remove(0);
        assert_eq!(fold(&repair, &c, Outcome::Repaired { repaired: false }, Outcome::Done), Ok(Outcome::Repaired { repaired: false }));
    }

    #[test]
    fn drives_and_self_tests() {
        let s = fake::server();
        let nvme = s.drives[0].id.clone();
        let sata_ssd = s.drives[2].id.clone();
        let c = single(&Op::SelfTest { drive: nvme.clone(), test: SelfTestKind::Short });
        assert_eq!((c.path.as_str(), c.iface, c.method, c.args), (nvme.as_str(), NVME, "SmartSelftestStart", Args::Str("short".into(), base())));
        // No health read, but SATA: ATA's interface.
        let c = single(&Op::SelfTest { drive: sata_ssd.clone(), test: SelfTestKind::Abort });
        assert_eq!((c.iface, c.method), (ATA, "SmartSelftestAbort"));
        assert_eq!(single(&Op::PowerOff { drive: sata_ssd.clone() }).method, "PowerOff");
        assert_eq!(single(&Op::Eject { drive: sata_ssd }).iface, DRIVE);
        // Asked by a person: a sleeping disk may wake; otherwise nowakeup.
        let c = single(&Op::SmartUpdate { drive: nvme.clone(), wake: true });
        assert_eq!((c.iface, c.method, c.args), (NVME, "SmartUpdate", Args::Opts(base())));
        let c = single(&Op::SmartUpdate { drive: s.drives[1].id.clone(), wake: false });
        assert_eq!((c.iface, c.args), (ATA, Args::Opts(opts(&[("nowakeup", Opt::Bool(true))]))));
        let job = ObjectId::new("/org/freedesktop/UDisks2/jobs/3");
        assert_eq!(single(&Op::CancelJob { job }).iface, JOB);
    }
}
