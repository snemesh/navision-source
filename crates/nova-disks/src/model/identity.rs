// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What stands behind an object id. An id is a device's name
//! (`…/block_devices/sdb1`), and names are handed out again: pull a USB
//! stick out, plug another disk in, and `sdb1` is a partition of that one.
//! Whoever holds an id across a new [`Snapshot`] — a sheet waiting for
//! «Форматировать» — compares what it stood for then with what it stands
//! for now.

use super::{Drive, ObjectId, Snapshot, Volume};

/// The hardware and the layout an id stood for: equal while it is still
/// the same drive or volume, whatever is mounted, busy or how full.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    drive: Option<Hardware>,
    /// The volume, or every volume of the drive (another card in the same
    /// reader is another disk).
    volumes: Vec<Place>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Hardware {
    vendor: String,
    model: String,
    serial: String,
    wwn: String,
    size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Place {
    device: String,
    size: u64,
    /// Where the partition starts.
    offset: Option<u64>,
    /// The filesystem's UUID.
    uuid: String,
    /// The file behind a loop device.
    loop_file: Option<String>,
}

fn of_drive(d: &Drive) -> Hardware {
    Hardware { vendor: d.vendor.clone(), model: d.model.clone(), serial: d.serial.clone(), wwn: d.wwn.clone(), size: d.size }
}

fn of_volume(v: &Volume) -> Place {
    Place { device: v.device.clone(), size: v.size, offset: v.partition.as_ref().map(|p| p.offset), uuid: v.uuid.clone(), loop_file: v.loop_file.clone() }
}

impl Snapshot {
    /// What `id` (a drive, its block device or a volume) stands for now;
    /// None when nothing has that id.
    pub fn identity(&self, id: &ObjectId) -> Option<Identity> {
        if let Some(d) = self.drive(id).or_else(|| self.drive_by_block(id)) {
            return Some(Identity { drive: Some(of_drive(d)), volumes: d.volumes.iter().map(of_volume).collect() });
        }
        let v = self.volume(id)?;
        Some(Identity { drive: self.drive_of(id).map(of_drive), volumes: vec![of_volume(v)] })
    }
}

#[cfg(test)]
mod tests {
    use crate::fake::server;

    #[test]
    fn mounting_changes_nothing_and_another_disk_under_the_name_does() {
        let s = server();
        let (drive, vol) = (s.drives[1].id.clone(), s.drives[1].volumes[0].id.clone());
        let (was_drive, was_vol) = (s.identity(&drive), s.identity(&vol));
        assert!(was_drive.is_some() && was_vol.is_some());
        let mut busy = s.clone();
        busy.drives[1].volumes[0].mount_points.clear();
        busy.drives[1].volumes[0].usage = None;
        assert_eq!((busy.identity(&drive), busy.identity(&vol)), (was_drive.clone(), was_vol.clone()), "unmounted: the same volume");
        // Another disk plugged in where this one was: the ids are the same.
        let mut other = s.clone();
        other.drives[1].serial = "ANOTHER-0001".into();
        assert_ne!(other.identity(&drive), was_drive);
        assert_ne!(other.identity(&vol), was_vol, "a volume is its drive's");
        let mut card = s.clone();
        card.drives[1].volumes[0].uuid = "0000-0001".into();
        assert_ne!(card.identity(&vol), was_vol);
        assert_ne!(card.identity(&drive), was_drive, "another card in the same reader");
        let mut gone = s.clone();
        gone.drives.remove(1);
        assert_eq!(gone.identity(&vol), None);
    }
}
