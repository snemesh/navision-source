// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! udisks2's managed objects turned into a [`Snapshot`]: drives with their
//! partitions, the other block devices, jobs; a pure function, with the
//! two things udisks does not say (what a device-mapper device or RAID is built on,
//! free space) asked of a [`Probe`].

use super::props::{Objects, Props};
use crate::model::{mark, Connection, Content, Crypto, Drive, Health, HealthKind, Job, ObjectId, Partition, Rotation, SelfTest, Smart, Snapshot, TableKind, Usage, Volume};
use std::collections::HashMap;

pub const BLOCK: &str = "org.freedesktop.UDisks2.Block";
pub const PARTITION: &str = "org.freedesktop.UDisks2.Partition";
pub const TABLE: &str = "org.freedesktop.UDisks2.PartitionTable";
pub const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
pub const ENCRYPTED: &str = "org.freedesktop.UDisks2.Encrypted";
pub const SWAP: &str = "org.freedesktop.UDisks2.Swapspace";
pub const LOOP: &str = "org.freedesktop.UDisks2.Loop";
pub const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
pub const ATA: &str = "org.freedesktop.UDisks2.Drive.Ata";
pub const NVME: &str = "org.freedesktop.UDisks2.NVMe.Controller";
pub const JOB: &str = "org.freedesktop.UDisks2.Job";

/// What the reader asks of the machine.
pub struct Probe<'a> {
    /// The devices a device (`dm-0`, `md0`) is built on, by kernel name.
    pub slaves: &'a dyn Fn(&str) -> Vec<String>,
    /// Space on the filesystem mounted at a path.
    pub usage: &'a dyn Fn(&str) -> Option<Usage>,
}

/// The snapshot of `objects`, without the manager's filesystem lists.
pub fn build(objects: &Objects, probe: &Probe<'_>) -> Snapshot {
    let empty = Props::default();
    let blocks: Vec<(&String, &HashMap<String, Props>)> = objects.iter().filter(|(_, ifs)| ifs.contains_key(BLOCK)).collect();
    let mut volumes: HashMap<&str, Volume> = blocks.iter().map(|(path, ifs)| (path.as_str(), volume(path, ifs, probe))).collect();
    link_holders(&mut volumes, &blocks, probe);

    let mut drives: Vec<(String, Drive)> = Vec::new();
    for (path, ifs) in objects {
        let Some(props) = ifs.get(DRIVE) else { continue };
        let whole = blocks
            .iter()
            .find(|(_, b)| b.get(BLOCK).and_then(|p| p.path("Drive")).as_deref() == Some(path.as_str()) && !b.contains_key(PARTITION))
            .map(|(p, b)| (p.as_str(), *b));
        let mut d = drive(path, props, ifs.get(ATA), ifs.get(NVME), whole.and_then(|(_, b)| b.get(BLOCK)).unwrap_or(&empty));
        if let Some((block_path, block_ifs)) = whole {
            d.block = ObjectId::new(block_path);
            d.table = block_ifs.get(TABLE).map(|t| TableKind::parse(&t.str("Type")));
            let mut parts: Vec<Volume> = blocks
                .iter()
                .filter(|(_, b)| b.get(PARTITION).and_then(|p| p.path("Table")).as_deref() == Some(block_path))
                .filter_map(|(p, _)| volumes.remove(p.as_str()))
                .collect();
            parts.sort_by_key(|v| v.partition.as_ref().map_or(0, |p| p.offset));
            let whole_vol = volumes.remove(block_path);
            d.volumes = match (d.table.is_some(), whole_vol) {
                (false, Some(v)) if v.content != Content::Empty => vec![v],
                _ => parts,
            };
        }
        drives.push((props.str("SortKey"), d));
    }
    drives.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.device.cmp(&b.1.device)));
    // Whatever is left belongs to no drive: LVM, LUKS cleartext, loops.
    let mut others: Vec<Volume> = volumes.into_values().collect();
    others.sort_by_key(|v| natural(&v.device));

    let mut jobs: Vec<Job> = objects.iter().filter_map(|(path, ifs)| ifs.get(JOB).map(|p| job(path, p))).collect();
    jobs.sort_by_key(|j| j.started);
    let mut snap = Snapshot { drives: drives.into_iter().map(|(_, d)| d).collect(), others, jobs, ..Snapshot::default() };
    mark(&mut snap);
    snap
}

/// `/dev/loop10` after `/dev/loop9`.
fn natural(device: &str) -> (String, u64) {
    let digits = device.len() - device.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let (name, num) = device.split_at(device.len() - digits);
    (name.to_string(), num.parse().unwrap_or(0))
}

fn volume(path: &str, ifs: &HashMap<String, Props>, probe: &Probe<'_>) -> Volume {
    let block = &ifs[BLOCK];
    let usage = block.str("IdUsage");
    let kind = block.str("IdType");
    let content = if let Some(swap) = ifs.get(SWAP) {
        Content::Swap { active: swap.bool("Active") }
    } else if let Some(enc) = ifs.get(ENCRYPTED) {
        Content::Encrypted(Crypto { kind: kind.clone(), cleartext: enc.path("CleartextDevice").map(ObjectId::new) })
    } else {
        match usage.as_str() {
            "filesystem" => Content::Filesystem { kind: kind.clone(), mountable: ifs.contains_key(FILESYSTEM) },
            "crypto" => Content::Encrypted(Crypto { kind: kind.clone(), cleartext: None }),
            "other" if kind == "swap" => Content::Swap { active: false },
            "raid" if kind == "LVM2_member" => Content::LvmMember,
            "raid" => Content::RaidMember(kind.clone()),
            "" => Content::Empty,
            _ => Content::Other(usage.clone(), kind.clone()),
        }
    };
    let mount_points = ifs.get(FILESYSTEM).map(|f| f.byte_list("MountPoints")).unwrap_or_default();
    let loop_file = ifs.get(LOOP).map(|l| l.bytes("BackingFile")).filter(|f| !f.is_empty());
    let options = block.list("UserspaceMountOptions");
    let snap_loop = loop_file.as_deref().is_some_and(|f| f.starts_with("/var/lib/snapd/") || f.starts_with("/snap/"));
    // Unused loop devices have no file and no size.
    let idle = block.u64("Size") == 0;
    let hidden = idle || block.bool("HintIgnore") || snap_loop || options.iter().any(|o| o == "x-gdu.hide" || o == "x-gvfs-hide");
    let partition = ifs.get(PARTITION).map(|p| Partition {
        number: p.u64("Number") as u32,
        offset: p.u64("Offset"),
        size: p.u64("Size"),
        kind: p.str("Type"),
        name: p.str("Name"),
        uuid: p.str("UUID"),
        table: ObjectId::new(p.path("Table").unwrap_or_default()),
        container: p.bool("IsContainer"),
        contained: p.bool("IsContained"),
    });
    let device = block.bytes("Device");
    let preferred = Some(block.bytes("PreferredDevice")).filter(|p| !p.is_empty()).unwrap_or_else(|| device.clone());
    Volume {
        id: ObjectId::new(path),
        usage: mount_points.first().and_then(|m| (probe.usage)(m)),
        device,
        preferred,
        size: block.u64("Size"),
        read_only: block.bool("ReadOnly"),
        partition,
        content,
        label: block.str("IdLabel"),
        uuid: block.str("IdUUID"),
        version: block.str("IdVersion"),
        mount_points,
        holders: Vec::new(),
        backing: Vec::new(),
        loop_file,
        hidden,
        system: false,
        hint_name: block.str("HintName"),
        // A locked LUKS volume keeps its filesystem's fstab entry here.
        configured: block.entries("Configuration") || ifs.get(ENCRYPTED).is_some_and(|e| e.entries("ChildConfiguration")),
    }
}

/// Fills `holders` and `backing`: LUKS cleartext over its volume (udisks
/// says so), devices over their slaves (sysfs says so). Every device is asked,
/// not only `dm-*`: a software RAID (`md0`) names its members there too, and
/// without that link a disk under `/` on RAID was not the system's. A device
/// built on nothing (a partition, a plain disk) has no slaves.
fn link_holders(volumes: &mut HashMap<&str, Volume>, blocks: &[(&String, &HashMap<String, Props>)], probe: &Probe<'_>) {
    let by_device: HashMap<String, String> = volumes.values().map(|v| (v.device.clone(), v.id.0.clone())).collect();
    let mut links: Vec<(String, String)> = Vec::new(); // (holder, backing)
    for (path, ifs) in blocks {
        let block = &ifs[BLOCK];
        if let Some(backing) = block.path("CryptoBackingDevice") {
            links.push((path.to_string(), backing));
        }
        let device = block.bytes("Device");
        if let Some(name) = device.strip_prefix("/dev/") {
            for slave in (probe.slaves)(name) {
                if let Some(backing) = by_device.get(&format!("/dev/{slave}")) {
                    links.push((path.to_string(), backing.clone()));
                }
            }
        }
    }
    for (holder, backing) in links {
        if let Some(v) = volumes.get_mut(backing.as_str()) {
            let id = ObjectId::new(holder.clone());
            if !v.holders.contains(&id) {
                v.holders.push(id);
            }
        }
        if let Some(v) = volumes.get_mut(holder.as_str()) {
            let id = ObjectId::new(backing);
            if !v.backing.contains(&id) {
                v.backing.push(id);
            }
        }
    }
}

fn drive(path: &str, props: &Props, ata: Option<&Props>, nvme: Option<&Props>, block: &Props) -> Drive {
    let symlinks = block.byte_list("Symlinks");
    Drive {
        id: ObjectId::new(path),
        block: ObjectId::default(),
        device: block.bytes("Device"),
        vendor: props.str("Vendor"),
        model: props.str("Model"),
        revision: props.str("Revision"),
        serial: props.str("Serial"),
        wwn: props.str("WWN"),
        size: props.u64("Size").max(block.u64("Size")),
        connection: Connection::detect(&props.str("ConnectionBus"), nvme.is_some(), ata.is_some(), &symlinks),
        rotation: Rotation::from_rate(props.int("RotationRate").unwrap_or(0) as i32),
        removable: props.bool("Removable") || props.bool("MediaRemovable"),
        ejectable: props.bool("Ejectable"),
        can_power_off: props.bool("CanPowerOff"),
        table: None,
        volumes: Vec::new(),
        health: nvme.and_then(nvme_health).or_else(|| ata.and_then(ata_health)),
        smart: smart(ata, nvme),
        system: false,
        sibling: props.str("SiblingId"),
    }
}

/// Whether udisks2 can read the drive's SMART, and why not.
fn smart(ata: Option<&Props>, nvme: Option<&Props>) -> Smart {
    match (nvme, ata) {
        (Some(p), _) if p.u64("SmartUpdated") == 0 => Smart::NotRead,
        (Some(_), _) => Smart::Read,
        (None, Some(p)) if !p.bool("SmartSupported") => Smart::Unsupported,
        (None, Some(p)) if !p.bool("SmartEnabled") => Smart::Disabled,
        (None, Some(p)) if p.u64("SmartUpdated") == 0 => Smart::NotRead,
        (None, Some(_)) => Smart::Read,
        (None, None) => Smart::Absent,
    }
}

fn self_test(p: &Props) -> SelfTest {
    let remaining = p.int("SmartSelftestPercentRemaining").filter(|&n| (0..=100).contains(&n)).map(|n| n as u8);
    SelfTest { status: p.str("SmartSelftestStatus"), remaining }
}

/// ATA SMART, when the drive has it on and udisks has read it.
fn ata_health(p: &Props) -> Option<Health> {
    if !p.bool("SmartSupported") || !p.bool("SmartEnabled") || p.u64("SmartUpdated") == 0 {
        return None;
    }
    let seconds = p.u64("SmartPowerOnSeconds");
    Some(Health {
        kind: Some(HealthKind::Ata),
        failing: p.bool("SmartFailing"),
        warnings: Vec::new(),
        temperature_c: Health::celsius(p.f64("SmartTemperature")),
        power_on_hours: (seconds > 0).then_some(seconds / 3600),
        bad_sectors: p.int("SmartNumBadSectors").filter(|&n| n >= 0).map(|n| n as u64),
        self_test: self_test(p),
    })
}

/// The NVMe health log, once udisks has read it.
fn nvme_health(p: &Props) -> Option<Health> {
    if p.u64("SmartUpdated") == 0 {
        return None;
    }
    let warnings = p.list("SmartCriticalWarning");
    Some(Health {
        kind: Some(HealthKind::Nvme),
        failing: !warnings.is_empty(),
        warnings,
        temperature_c: Health::celsius(p.f64("SmartTemperature")),
        power_on_hours: Some(p.u64("SmartPowerOnHours")),
        bad_sectors: None,
        self_test: self_test(p),
    })
}

fn job(path: &str, p: &Props) -> Job {
    let opt = |key: &str| Some(p.u64(key)).filter(|&n| n > 0);
    Job {
        id: ObjectId::new(path),
        operation: p.str("Operation"),
        progress: p.bool("ProgressValid").then(|| p.f64("Progress").clamp(0.0, 1.0)),
        bytes: opt("Bytes"),
        rate: opt("Rate"),
        started: p.u64("StartTime"),
        expected_end: opt("ExpectedEndTime"),
        objects: p.list("Objects").into_iter().map(ObjectId::new).collect(),
        cancelable: p.bool("Cancelable"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::udisks::props::tests::{aay, ay, path, props};
    use zbus::zvariant::{OwnedValue, Value};

    const B: &str = "/org/freedesktop/UDisks2/block_devices/";
    const D: &str = "/org/freedesktop/UDisks2/drives/";

    fn s(text: &str) -> Value<'static> {
        Value::from(text.to_string())
    }

    fn set(p: &mut Props, key: &str, v: Value<'static>) {
        p.0.insert(key.into(), OwnedValue::try_from(v).unwrap());
    }

    fn block(dev: &str, drive: &str, size: u64, usage: &str, kind: &str) -> Props {
        let bus = if dev.starts_with("nvme") { "nvme" } else { "ata" };
        props(vec![
            ("Device", ay(&format!("/dev/{dev}"))),
            ("PreferredDevice", ay(&format!("/dev/{dev}"))),
            ("Drive", path(&if drive.is_empty() { "/".to_string() } else { format!("{D}{drive}") })),
            ("Size", Value::U64(size)),
            ("IdUsage", s(usage)),
            ("IdType", s(kind)),
            ("IdLabel", s("")),
            ("CryptoBackingDevice", path("/")),
            ("HintIgnore", Value::Bool(false)),
            ("Symlinks", aay(&[&format!("/dev/disk/by-path/pci-0000:01:00.0-{bus}-1")])),
        ])
    }

    fn partition(table: &str, number: u32, offset: u64, size: u64) -> Props {
        props(vec![
            ("Number", Value::U32(number)),
            ("Offset", Value::U64(offset)),
            ("Size", Value::U64(size)),
            ("Type", s(crate::parttype::LINUX_FS)),
            ("Name", s("")),
            ("Table", path(&format!("{B}{table}"))),
        ])
    }

    fn mounted(points: &[&str]) -> Props {
        props(vec![("MountPoints", aay(points))])
    }

    fn table() -> Props {
        props(vec![("Type", s("gpt"))])
    }

    fn drive_props(model: &str, sort: &str, rate: i32) -> Props {
        props(vec![("Model", s(model)), ("Vendor", s("")), ("Serial", s("S")), ("SortKey", s(sort)), ("RotationRate", Value::I32(rate)), ("ConnectionBus", s(""))])
    }

    fn ifs(list: Vec<(&str, Props)>) -> HashMap<String, Props> {
        list.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
    }

    /// The server, cut down: the system NVMe, the data disk, the empty NVMe,
    /// snaps and a running job.
    fn server() -> Objects {
        let mut o = Objects::new();
        let nvme = "KINGSTON_SFYR2S2T0";
        let health = props(vec![
            ("SmartUpdated", Value::U64(1_792_930_309)),
            ("SmartCriticalWarning", Value::from(Vec::<String>::new())),
            ("SmartPowerOnHours", Value::U64(41)),
            ("SmartTemperature", Value::U16(302)),
            ("SmartSelftestStatus", s("success")),
            ("SmartSelftestPercentRemaining", Value::I32(-1)),
        ]);
        o.insert(format!("{D}{nvme}"), ifs(vec![(DRIVE, drive_props("KINGSTON SFYR2S2T0", "00coldplug/00fixed/nvme0", 0)), (NVME, health)]));
        o.insert(format!("{B}nvme0n1"), ifs(vec![(BLOCK, block("nvme0n1", nvme, 2_048_408_248_320, "", "")), (TABLE, table())]));
        let mut efi = block("nvme0n1p1", nvme, 1_127_219_200, "filesystem", "vfat");
        set(&mut efi, "HintIgnore", Value::Bool(true));
        o.insert(format!("{B}nvme0n1p1"), ifs(vec![(BLOCK, efi), (PARTITION, partition("nvme0n1", 1, 1_048_576, 1_127_219_200)), (FILESYSTEM, mounted(&["/boot/efi"]))]));
        let pv = block("nvme0n1p3", nvme, 2_045_131_096_064, "raid", "LVM2_member");
        o.insert(format!("{B}nvme0n1p3"), ifs(vec![(BLOCK, pv), (PARTITION, partition("nvme0n1", 3, 3_275_751_424, 2_045_131_096_064))]));
        let mut lv = block("dm-0", "", 2_045_130_047_488, "filesystem", "ext4");
        set(&mut lv, "PreferredDevice", ay("/dev/ubuntu-vg/ubuntu-lv"));
        o.insert(format!("{B}dm_2d0"), ifs(vec![(BLOCK, lv), (FILESYSTEM, mounted(&["/"]))]));

        let sea = "ST16000NT001";
        let ata = props(vec![("SmartSupported", Value::Bool(false)), ("SmartTemperature", Value::F64(0.0))]);
        o.insert(format!("{D}{sea}"), ifs(vec![(DRIVE, drive_props("ST16000NT001-3MC", "00coldplug/00fixed/sd____a", -1)), (ATA, ata)]));
        o.insert(format!("{B}sda"), ifs(vec![(BLOCK, block("sda", sea, 16_000_900_661_248, "", "")), (TABLE, table())]));
        let data = block("sda1", sea, 16_000_898_564_096, "filesystem", "ext4");
        o.insert(format!("{B}sda1"), ifs(vec![(BLOCK, data), (PARTITION, partition("sda", 1, 1_048_576, 16_000_898_564_096)), (FILESYSTEM, mounted(&["/srv/storage"]))]));

        let wd = "WD_BLACK_SN7100";
        o.insert(format!("{D}{wd}"), ifs(vec![(DRIVE, drive_props("WD_BLACK SN7100 2TB", "00coldplug/00fixed/nvme1", 0)), (NVME, props(vec![("SmartUpdated", Value::U64(0))]))]));
        o.insert(format!("{B}nvme1n1"), ifs(vec![(BLOCK, block("nvme1n1", wd, 2_000_398_934_016, "", ""))]));

        let snap = props(vec![("BackingFile", ay("/var/lib/snapd/snaps/core24_1643.snap"))]);
        o.insert(format!("{B}loop0"), ifs(vec![(BLOCK, block("loop0", "", 70_049_792, "filesystem", "squashfs")), (FILESYSTEM, mounted(&["/snap/core24/1643"])), (LOOP, snap)]));
        o.insert(format!("{B}loop10"), ifs(vec![(BLOCK, block("loop10", "", 0, "", ""))]));
        let job = props(vec![
            ("Operation", s("format-erase")),
            ("Progress", Value::F64(0.25)),
            ("ProgressValid", Value::Bool(true)),
            ("Rate", Value::U64(0)),
            ("Objects", Value::from(vec![zbus::zvariant::ObjectPath::try_from(format!("{B}sda1")).unwrap()])),
            ("Cancelable", Value::Bool(true)),
        ]);
        o.insert("/org/freedesktop/UDisks2/jobs/7".into(), ifs(vec![(JOB, job)]));
        o
    }

    fn read(o: &Objects) -> Snapshot {
        let slaves = |name: &str| if name == "dm-0" { vec!["nvme0n1p3".to_string()] } else { Vec::new() };
        let usage = |at: &str| (at == "/").then_some(Usage { total: 100, free: 60, available: 55 });
        build(o, &Probe { slaves: &slaves, usage: &usage })
    }

    fn id(name: &str) -> ObjectId {
        ObjectId::new(format!("{B}{name}"))
    }

    #[test]
    fn reads_the_server() {
        let s = read(&server());
        let names: Vec<_> = s.drives.iter().map(|d| d.device.as_str()).collect();
        assert_eq!(names, ["/dev/nvme0n1", "/dev/nvme1n1", "/dev/sda"], "in SortKey order");
        let sys = &s.drives[0];
        assert!(sys.system);
        assert_eq!(sys.connection, Connection::Nvme);
        assert_eq!(sys.table, Some(TableKind::Gpt));
        assert_eq!(sys.volumes.iter().map(|v| v.device.as_str()).collect::<Vec<_>>(), ["/dev/nvme0n1p1", "/dev/nvme0n1p3"]);
        let health = sys.health.as_ref().unwrap();
        assert_eq!((health.temperature_c, health.power_on_hours, health.failing), (Some(28.9), Some(41), false));
        let pv = &sys.volumes[1];
        assert_eq!(pv.content, Content::LvmMember);
        assert_eq!(pv.holders, [id("dm_2d0")]);
        assert!(sys.volumes[0].hidden, "the ESP has HintIgnore");

        let wd = &s.drives[1];
        assert!(wd.is_empty() && !wd.system && wd.health.is_none());
        let sea = &s.drives[2];
        assert_eq!((sea.connection, sea.rotation), (Connection::Sata, Rotation::Spinning(None)));
        assert!(sea.health.is_none(), "SMART not supported there");
        assert!(!sea.system);

        assert_eq!(s.others.iter().map(|v| v.device.as_str()).collect::<Vec<_>>(), ["/dev/dm-0", "/dev/loop0", "/dev/loop10"]);
        let lv = &s.others[0];
        assert_eq!(lv.preferred, "/dev/ubuntu-vg/ubuntu-lv");
        assert_eq!(lv.backing, [id("nvme0n1p3")]);
        assert_eq!(lv.usage, Some(Usage { total: 100, free: 60, available: 55 }));
        assert!(lv.system && !lv.hidden);
        assert!(s.others[1].hidden, "snaps are hidden");
        assert!(s.others[2].hidden, "an unused loop device is hidden");
        assert_eq!(s.visible_others().count(), 1);

        assert_eq!(s.jobs.len(), 1);
        assert_eq!((s.jobs[0].progress, s.jobs[0].rate), (Some(0.25), None));
        assert_eq!(s.jobs[0].objects, [id("sda1")]);
    }

    #[test]
    fn table_less_disk_with_a_filesystem_is_one_volume() {
        let mut o = Objects::new();
        let stick = props(vec![("ConnectionBus", s("usb")), ("Removable", Value::Bool(true)), ("Ejectable", Value::Bool(true))]);
        o.insert(format!("{D}stick"), ifs(vec![(DRIVE, stick)]));
        o.insert(format!("{B}sdc"), ifs(vec![(BLOCK, block("sdc", "stick", 16 << 30, "filesystem", "exfat")), (FILESYSTEM, mounted(&[]))]));
        let s = read(&o);
        let d = &s.drives[0];
        assert_eq!((d.connection, d.removable, d.ejectable, d.table.clone()), (Connection::Usb, true, true, None));
        assert_eq!(d.volumes.len(), 1);
        assert_eq!(d.volumes[0].content, Content::Filesystem { kind: "exfat".into(), mountable: true });
        assert!(s.others.is_empty());
    }

    #[test]
    fn smart_says_why_it_is_not_there() {
        let b = |v: bool| Value::Bool(v);
        let ata = |supported: bool, enabled: bool, updated: u64| props(vec![("SmartSupported", b(supported)), ("SmartEnabled", b(enabled)), ("SmartUpdated", Value::U64(updated))]);
        // The server's SATA drives: Drive.Ata is there, udev left SMART out.
        assert_eq!(smart(Some(&ata(false, false, 0)), None), Smart::Unsupported);
        assert_eq!(smart(Some(&ata(true, false, 0)), None), Smart::Disabled);
        assert_eq!(smart(Some(&ata(true, true, 0)), None), Smart::NotRead);
        assert_eq!(smart(Some(&ata(true, true, 1_792_875_106)), None), Smart::Read);
        // A USB bridge: no ATA, no NVMe.
        assert_eq!(smart(None, None), Smart::Absent);
        assert_eq!(smart(None, Some(&props(vec![("SmartUpdated", Value::U64(0))]))), Smart::NotRead);
        assert_eq!(smart(None, Some(&props(vec![("SmartUpdated", Value::U64(5))]))), Smart::Read);
    }

    #[test]
    fn luks_links_both_ways() {
        let mut o = Objects::new();
        o.insert(format!("{D}x"), ifs(vec![(DRIVE, props(vec![]))]));
        let enc = props(vec![("CleartextDevice", path(&format!("{B}dm_2d1")))]);
        o.insert(format!("{B}sdc"), ifs(vec![(BLOCK, block("sdc", "x", 1 << 30, "crypto", "crypto_LUKS")), (ENCRYPTED, enc)]));
        let mut clear = block("dm-1", "", 1 << 30, "filesystem", "ext4");
        set(&mut clear, "CryptoBackingDevice", path(&format!("{B}sdc")));
        o.insert(format!("{B}dm_2d1"), ifs(vec![(BLOCK, clear), (FILESYSTEM, mounted(&["/"]))]));
        let s = read(&o);
        let v = &s.drives[0].volumes[0];
        assert_eq!(v.cleartext(), Some(&id("dm_2d1")));
        assert_eq!(v.holders, [id("dm_2d1")]);
        assert!(s.drives[0].system, "root lives in the LUKS volume");
    }

    /// Two disks whose partitions are both members of `md0`, ext4 at `/` (a
    /// server installed on RAID1): sysfs says what `md0` is built on, as for `dm-*`.
    #[test]
    fn md_raid_under_root_marks_its_drives_system() {
        let mut o = Objects::new();
        for (drive, dev) in [("DiskA", "sda"), ("DiskB", "sdb")] {
            o.insert(format!("{D}{drive}"), ifs(vec![(DRIVE, drive_props(drive, dev, 0))]));
            o.insert(format!("{B}{dev}"), ifs(vec![(BLOCK, block(dev, drive, 1 << 40, "", "")), (TABLE, table())]));
            let member = block(&format!("{dev}1"), drive, (1 << 40) - (2 << 20), "raid", "linux_raid_member");
            o.insert(format!("{B}{dev}1"), ifs(vec![(BLOCK, member), (PARTITION, partition(dev, 1, 1 << 20, (1 << 40) - (2 << 20)))]));
        }
        let md = block("md0", "", (1 << 40) - (3 << 20), "filesystem", "ext4");
        o.insert(format!("{B}md0"), ifs(vec![(BLOCK, md), (FILESYSTEM, mounted(&["/"]))]));
        let slaves = |name: &str| if name == "md0" { vec!["sda1".to_string(), "sdb1".to_string()] } else { Vec::new() };
        let usage = |_: &str| None;
        let s = build(&o, &Probe { slaves: &slaves, usage: &usage });
        assert_eq!(s.volume(&id("sda1")).unwrap().holders, [id("md0")]);
        assert_eq!(s.volume(&id("md0")).unwrap().backing, [id("sda1"), id("sdb1")]);
        assert!(s.drives.iter().all(|d| d.system), "both RAID1 disks carry the running system");
        let format = crate::op::Op::Format { volume: id("sda1"), spec: crate::op::FormatSpec::new("ext4", "") };
        assert_eq!(format.danger(&s), crate::op::Danger::System, "formatting a member of the root array");
    }

    #[test]
    fn natural_order() {
        assert!(natural("/dev/loop9") < natural("/dev/loop10"));
        assert!(natural("/dev/dm-0") < natural("/dev/loop0"));
    }
}
