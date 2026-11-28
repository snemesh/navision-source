// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A physical drive: what it is, how it is attached, its health and the
//! volumes on it.

use super::{ObjectId, Volume};

/// How the drive is attached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Connection {
    Nvme,
    Sata,
    Usb,
    /// SD and MMC cards.
    Card,
    #[default]
    Other,
}

impl Connection {
    /// From what udisks says of a drive: its `ConnectionBus`, whether it has
    /// the NVMe or ATA interfaces, and its block device's `by-path` links.
    pub fn detect(bus: &str, nvme: bool, ata: bool, symlinks: &[String]) -> Connection {
        match bus {
            "usb" => return Connection::Usb,
            "sdio" | "mmc" => return Connection::Card,
            _ => {}
        }
        let by_path = symlinks.iter().filter(|l| l.starts_with("/dev/disk/by-path/"));
        let mut kind = None;
        for link in by_path {
            if link.contains("-usb-") {
                return Connection::Usb;
            }
            if link.contains("-mmc-") || link.contains("platform-") && link.contains("mmc") {
                kind = Some(Connection::Card);
            } else if link.contains("-nvme-") {
                kind = kind.or(Some(Connection::Nvme));
            } else if link.contains("-ata-") || link.contains("-sas-") {
                kind = kind.or(Some(Connection::Sata));
            }
        }
        if nvme {
            Connection::Nvme
        } else if let Some(kind) = kind {
            kind
        } else if ata {
            Connection::Sata
        } else {
            Connection::Other
        }
    }
}

/// Whether the drive spins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rotation {
    #[default]
    Solid,
    /// A hard disk, with its speed when known.
    Spinning(Option<u32>),
}

impl Rotation {
    /// From udisks `RotationRate`: 0 does not spin, -1 spins at an unknown
    /// speed, anything else is the speed in rpm.
    pub fn from_rate(rate: i32) -> Rotation {
        match rate {
            0 => Rotation::Solid,
            r if r < 0 => Rotation::Spinning(None),
            r => Rotation::Spinning(Some(r as u32)),
        }
    }
}

/// The partition table on a whole disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableKind {
    Gpt,
    /// MBR.
    Dos,
    Other(String),
}

impl TableKind {
    pub fn parse(kind: &str) -> TableKind {
        match kind {
            "gpt" => TableKind::Gpt,
            "dos" => TableKind::Dos,
            other => TableKind::Other(other.to_string()),
        }
    }

    /// As udisks names it.
    pub fn as_str(&self) -> &str {
        match self {
            TableKind::Gpt => "gpt",
            TableKind::Dos => "dos",
            TableKind::Other(s) => s,
        }
    }
}

/// Where the health data comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthKind {
    /// ATA SMART.
    Ata,
    /// The NVMe health log.
    Nvme,
}

/// The last SMART self-test.
/// Whether udisks2 can say how the drive is, and why not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Smart {
    /// Neither `Drive.Ata` nor `NVMe.Controller`: the drive's link (a USB
    /// bridge, a card reader) passes no SMART on.
    #[default]
    Absent,
    /// `Drive.Ata` with `SmartSupported` false. A SATA drive has SMART;
    /// udisks2 learns that from udev (`ID_ATA_FEATURE_SET_SMART`), and udev
    /// rules that set `ID_SERIAL` before `ata_id` runs (Ubuntu Server's
    /// sg3-utils-udev) leave it out: the system's setup, not the drive.
    Unsupported,
    /// The drive has SMART switched off (`SmartEnabled` false).
    Disabled,
    /// Supported and on, but udisks2 has not read it yet (`SmartUpdated` 0):
    /// `Op::SmartUpdate` reads it.
    NotRead,
    /// Read: `Drive::health` holds it.
    Read,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SelfTest {
    /// As udisks reports it: `success`, `inprogress`, `aborted`, `fatal`,
    /// `error_read`…; empty when never run.
    pub status: String,
    /// Percent left while one runs.
    pub remaining: Option<u8>,
}

impl SelfTest {
    pub fn running(&self) -> bool {
        self.status == "inprogress"
    }
}

/// SMART data, when the drive reports it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Health {
    pub kind: Option<HealthKind>,
    /// The drive predicts its own failure (ATA), or warns critically (NVMe).
    pub failing: bool,
    /// NVMe critical warnings: `spare`, `temperature`, `degraded`,
    /// `readonly`, `volatile_mem`, `pmr_readonly`.
    pub warnings: Vec<String>,
    pub temperature_c: Option<f64>,
    pub power_on_hours: Option<u64>,
    /// ATA: sectors reallocated or pending.
    pub bad_sectors: Option<u64>,
    pub self_test: SelfTest,
}

impl Health {
    /// Kelvin as udisks gives them, 0 meaning unknown.
    pub fn celsius(kelvin: f64) -> Option<f64> {
        (kelvin > 0.0).then(|| ((kelvin - 273.15) * 10.0).round() / 10.0)
    }
}

/// A physical drive.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Drive {
    pub id: ObjectId,
    /// Its whole-disk block device.
    pub block: ObjectId,
    /// `/dev/nvme0n1`.
    pub device: String,
    pub vendor: String,
    pub model: String,
    pub revision: String,
    pub serial: String,
    /// The World Wide Name, when the drive has one (`0x5002538e…`).
    pub wwn: String,
    pub size: u64,
    pub connection: Connection,
    pub rotation: Rotation,
    /// The drive or its media can be removed (a USB stick, a card reader).
    pub removable: bool,
    pub ejectable: bool,
    pub can_power_off: bool,
    /// `None` when the disk has no partition table.
    pub table: Option<TableKind>,
    /// Partitions in offset order; with no table, the whole disk when it
    /// holds something (a filesystem, LUKS), else nothing.
    pub volumes: Vec<Volume>,
    pub health: Option<Health>,
    /// Whether SMART can be read, and why not.
    pub smart: Smart,
    /// Holds the running system (`/`, `/boot`, swap…), see [`super::mark`].
    pub system: bool,
    /// udisks `SiblingId`: drives of one physical device (the slots of a
    /// card reader) share it, and powering one off powers off them all.
    pub sibling: String,
}

impl Drive {
    /// "Vendor Model", or the model alone when the vendor is unknown.
    pub fn name(&self) -> String {
        match (self.vendor.trim(), self.model.trim()) {
            ("", m) => m.to_string(),
            (v, "") => v.to_string(),
            (v, m) if m.starts_with(v) => m.to_string(),
            (v, m) => format!("{v} {m}"),
        }
    }

    /// Nothing on it: no table and no content.
    pub fn is_empty(&self) -> bool {
        self.table.is_none() && self.volumes.is_empty()
    }

    /// Partitions only (the whole-disk volume of a table-less disk is not one).
    pub fn partitions(&self) -> impl Iterator<Item = &Volume> {
        self.volumes.iter().filter(|v| v.partition.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn links(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn connection_from_udisks() {
        assert_eq!(Connection::detect("", true, false, &[]), Connection::Nvme);
        let sata = links(&["/dev/disk/by-id/ata-ST16000", "/dev/disk/by-path/pci-0000:0a:00.0-ata-1"]);
        assert_eq!(Connection::detect("", false, true, &sata), Connection::Sata);
        let usb = links(&["/dev/disk/by-path/pci-0000:00:14.0-usb-0:2:1.0-scsi-0:0:0:0"]);
        assert_eq!(Connection::detect("", false, true, &usb), Connection::Usb);
        assert_eq!(Connection::detect("usb", false, false, &[]), Connection::Usb);
        assert_eq!(Connection::detect("sdio", false, false, &[]), Connection::Card);
        assert_eq!(Connection::detect("", false, false, &[]), Connection::Other);
    }

    #[test]
    fn rotation_and_temperature() {
        assert_eq!(Rotation::from_rate(0), Rotation::Solid);
        assert_eq!(Rotation::from_rate(-1), Rotation::Spinning(None));
        assert_eq!(Rotation::from_rate(7200), Rotation::Spinning(Some(7200)));
        assert_eq!(Health::celsius(302.0), Some(28.9));
        assert_eq!(Health::celsius(0.0), None);
    }

    #[test]
    fn drive_names() {
        let d = |vendor: &str, model: &str| Drive { vendor: vendor.into(), model: model.into(), ..Drive::default() };
        assert_eq!(d("", "KINGSTON SFYR2S2T0").name(), "KINGSTON SFYR2S2T0");
        assert_eq!(d("Samsung", "Flash Drive").name(), "Samsung Flash Drive");
        assert_eq!(d("WD", "WD Elements").name(), "WD Elements");
        assert_eq!(TableKind::parse("gpt"), TableKind::Gpt);
        assert_eq!(TableKind::parse("atari").as_str(), "atari");
    }
}
