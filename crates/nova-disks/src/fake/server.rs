// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The development server's disks as udisks2 shows them (October 2026):
//! the system NVMe with EFI, /boot and LVM under /, a 16 TB data disk, an
//! old SATA SSD from a Mac and an empty 2 TB NVMe.

use crate::model::{
    mark, Connection, Content, Drive, FsSupport, Health, HealthKind, ObjectId, Partition, ResizeCaps, Rotation, SelfTest, Smart, Snapshot, TableKind, Usage, Volume,
};
use crate::parttype::{EFI_SYSTEM, LINUX_FS};

const BLOCKS: &str = "/org/freedesktop/UDisks2/block_devices/";
const DRIVES: &str = "/org/freedesktop/UDisks2/drives/";

pub(crate) fn block_id(name: &str) -> ObjectId {
    ObjectId::new(format!("{BLOCKS}{name}"))
}

/// The server's snapshot, system volumes marked.
pub fn server() -> Snapshot {
    let mut snap = Snapshot {
        drives: vec![kingston_nvme(), seagate(), kingston_sata(), wd_black()],
        others: others(),
        jobs: Vec::new(),
        filesystems: filesystems(),
        encryption: vec!["luks2".into(), "luks1".into()],
    };
    mark(&mut snap);
    snap
}

fn drive(id: &str, block: &str, model: &str, serial: &str, size: u64, connection: Connection) -> Drive {
    Drive {
        id: ObjectId::new(format!("{DRIVES}{id}")),
        block: block_id(block),
        device: format!("/dev/{block}"),
        model: model.into(),
        serial: serial.into(),
        size,
        connection,
        ..Drive::default()
    }
}

fn part(drive: &str, name: &str, number: u32, offset: u64, size: u64, kind: &str) -> Volume {
    Volume {
        id: block_id(name),
        device: format!("/dev/{name}"),
        preferred: format!("/dev/{name}"),
        size,
        partition: Some(Partition { number, offset, size, kind: kind.into(), table: block_id(drive), ..Partition::default() }),
        ..Volume::default()
    }
}

fn fs(mut v: Volume, kind: &str, label: &str, uuid: &str, mounts: &[&str], used: u64) -> Volume {
    v.content = Content::Filesystem { kind: kind.into(), mountable: true };
    v.label = label.into();
    v.uuid = uuid.into();
    v.mount_points = mounts.iter().map(|m| m.to_string()).collect();
    if v.is_mounted() {
        let free = v.size.saturating_sub(used);
        v.usage = Some(Usage { total: v.size, free, available: free.saturating_sub(v.size / 20) });
    }
    v
}

fn nvme_health(kelvin: f64, hours: u64) -> Option<Health> {
    Some(Health {
        kind: Some(HealthKind::Nvme),
        temperature_c: Health::celsius(kelvin),
        power_on_hours: Some(hours),
        self_test: SelfTest { status: "success".into(), remaining: None },
        ..Health::default()
    })
}

fn kingston_nvme() -> Drive {
    let mut d = drive("KINGSTON_SFYR2S2T0_50026B7200000A01", "nvme0n1", "KINGSTON SFYR2S2T0", "50026B7200000A01", 2_048_408_248_320, Connection::Nvme);
    d.revision = "SGW00113".into();
    d.table = Some(TableKind::Gpt);
    d.health = nvme_health(302.0, 41);
    d.smart = Smart::Read;
    let mut efi = fs(part("nvme0n1", "nvme0n1p1", 1, 1_048_576, 1_127_219_200, EFI_SYSTEM), "vfat", "", "B597-ED22", &["/boot/efi"], 6_496_256);
    efi.version = "FAT32".into();
    efi.hidden = true;
    let boot = fs(part("nvme0n1", "nvme0n1p2", 2, 1_128_267_776, 2_147_483_648, LINUX_FS), "ext4", "", "04400529-0000-4000-8000-00000000b1fc", &["/boot"], 201_326_592);
    let mut pv = part("nvme0n1", "nvme0n1p3", 3, 3_275_751_424, 2_045_131_096_064, LINUX_FS);
    pv.content = Content::LvmMember;
    pv.uuid = "wH7OPU-fgMl-s0q1-NKJD-hUpy-Ramr-gxzDYI".into();
    pv.holders = vec![block_id("dm_2d0")];
    d.volumes = vec![efi, boot, pv];
    d
}

fn seagate() -> Drive {
    let mut d = drive("ST16000NT001_3MC_WZ00EXAK", "sda", "ST16000NT001-3MC", "WZ00EXAK", 16_000_900_661_248, Connection::Sata);
    d.revision = "EN01".into();
    d.rotation = Rotation::Spinning(Some(7200));
    d.table = Some(TableKind::Gpt);
    // SMART supported and on, not read yet: «Считать» reads it
    // ([`unread`]). udisks on the server says unsupported, a udev setup
    // problem NovaOS fixes; the Kingston SATA below shows that case.
    d.smart = Smart::NotRead;
    let mut data = part("sda", "sda1", 1, 1_048_576, 16_000_898_564_096, LINUX_FS);
    if let Some(p) = &mut data.partition {
        p.name = "primary".into();
    }
    d.volumes = vec![fs(data, "ext4", "ServerData", "4345a394-0000-4000-8000-000000000017", &["/srv/storage"], 2_911_000_000_000)];
    d
}

fn kingston_sata() -> Drive {
    let mut d = drive("KINGSTON_SH103S3_50026B7300000B02", "sdb", "KINGSTON SH103S3", "50026B7300000B02", 120_034_123_776, Connection::Sata);
    d.revision = "BBF0".into();
    d.table = Some(TableKind::Gpt);
    // Drive.Ata with SmartSupported false, as udisks says on the server.
    d.smart = Smart::Unsupported;
    let mut efi = fs(part("sdb", "sdb1", 1, 20_480, 209_715_200, EFI_SYSTEM), "vfat", "EFI", "67E3-17ED", &[], 0);
    efi.version = "FAT32".into();
    efi.hidden = true;
    if let Some(p) = &mut efi.partition {
        p.name = "EFI System Partition".into();
    }
    let apfs = fs(part("sdb", "sdb2", 2, 209_735_680, 119_824_367_616, "7c3457ef-0000-11aa-aa11-00306543ecac"), "apfs", "", "1d80afb2-0000-4000-8000-00000000dd23", &[], 0);
    d.volumes = vec![efi, apfs];
    d
}

fn wd_black() -> Drive {
    let mut d = drive("WD_BLACK_SN7100_2TB_25453Q806284", "nvme1n1", "WD_BLACK SN7100 2TB", "25453Q806284", 2_000_398_934_016, Connection::Nvme);
    d.revision = "7615M0WD".into();
    d.health = nvme_health(296.0, 0);
    d.smart = Smart::Read;
    d
}

/// The SMART a drive holds that udisks has not read yet: the Seagate's.
pub(crate) fn unread() -> Vec<(ObjectId, Health)> {
    let health = Health { kind: Some(HealthKind::Ata), temperature_c: Some(36.0), power_on_hours: Some(1_204), bad_sectors: Some(0), ..Health::default() };
    vec![(seagate().id, health)]
}

fn others() -> Vec<Volume> {
    let size = 2_045_130_047_488;
    let mut root = Volume {
        id: block_id("dm_2d0"),
        device: "/dev/dm-0".into(),
        preferred: "/dev/ubuntu-vg/ubuntu-lv".into(),
        size,
        backing: vec![block_id("nvme0n1p3")],
        ..Volume::default()
    };
    root = fs(root, "ext4", "", "28b3a8a3-0000-4000-8000-000000008807", &["/"], 61_000_000_000);
    let snap = |n: u32, name: &str, size: u64| {
        let mut v = fs(
            Volume { id: block_id(&format!("loop{n}")), device: format!("/dev/loop{n}"), preferred: format!("/dev/loop{n}"), size, read_only: true, ..Volume::default() },
            "squashfs",
            "",
            "",
            &[&format!("/snap/{}", name.replace('_', "/"))],
            size,
        );
        v.version = "4.0".into();
        v.loop_file = Some(format!("/var/lib/snapd/snaps/{name}.snap"));
        v.hidden = true;
        v
    };
    vec![root, snap(0, "core24_1643", 70_049_792), snap(1, "hwctl_123", 1_572_864), snap(2, "hwctl_131", 1_572_864), snap(3, "snapd_27710", 52_535_296)]
}

fn filesystems() -> Vec<FsSupport> {
    let caps = |fs: &str| ResizeCaps::from_bits(match fs {
        "ext2" | "ext3" | "ext4" => 22,
        "xfs" => 20,
        "btrfs" => 24,
        "ntfs" => 6,
        _ => 0,
    });
    ["ext2", "ext3", "ext4", "xfs", "vfat", "ntfs", "f2fs", "nilfs2", "exfat", "btrfs", "udf", "swap"]
        .into_iter()
        .map(|kind| {
            let missing = match kind {
                "f2fs" => "mkfs.f2fs",
                "nilfs2" => "mkfs.nilfs2",
                "udf" => "mkudffs",
                _ => "",
            };
            FsSupport { kind: kind.into(), can_format: missing.is_empty(), missing: missing.into(), resize: caps(kind) }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{drive_segments, Piece};

    #[test]
    fn mirrors_the_server() {
        let s = server();
        assert_eq!(s.drives.len(), 4);
        let sys: Vec<_> = s.drives.iter().filter(|d| d.system).map(|d| d.device.as_str()).collect();
        assert_eq!(sys, ["/dev/nvme0n1"]);
        assert!(s.volume(&block_id("dm_2d0")).unwrap().system);
        assert_eq!(s.visible_others().count(), 1, "snaps are hidden");
        let wd = &s.drives[3];
        assert!(wd.is_empty());
        assert_eq!(drive_segments(wd)[0].piece, Piece::Unallocated);
        assert_eq!(s.drives[0].health.as_ref().unwrap().temperature_c, Some(28.9));
        // Partitions fill their disks: nothing free anywhere.
        for d in &s.drives[..3] {
            assert!(drive_segments(d).iter().all(|seg| seg.piece != Piece::Free), "{}", d.device);
        }
    }
}
