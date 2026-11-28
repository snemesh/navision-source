// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which volumes and drives hold the running system: marked after every read
//! so the UI can warn before touching them.

use super::{Content, ObjectId, Snapshot};
use std::collections::HashSet;

/// Mount points without which the running system breaks.
pub const SYSTEM_MOUNTS: [&str; 6] = ["/", "/boot", "/boot/efi", "/efi", "/usr", "/var"];

/// Sets `Volume::system` and `Drive::system`: a volume is the system's when
/// it is mounted at one of [`SYSTEM_MOUNTS`], is active swap, or anything
/// built on it is (the LVM physical volume under `/`, the LUKS volume under
/// an unlocked root); a drive is when any of its volumes is.
pub fn mark(snap: &mut Snapshot) {
    let own: HashSet<ObjectId> = snap.volumes().filter(|v| holds_system(&v.mount_points, &v.content)).map(|v| v.id.clone()).collect();
    let system: HashSet<ObjectId> = snap.volumes().filter(|v| reaches(snap, &v.id, &own, 0)).map(|v| v.id.clone()).collect();
    for drive in &mut snap.drives {
        for v in &mut drive.volumes {
            v.system = system.contains(&v.id);
        }
        drive.system = drive.volumes.iter().any(|v| v.system) || system.contains(&drive.block);
    }
    for v in &mut snap.others {
        v.system = system.contains(&v.id);
    }
}

fn holds_system(mounts: &[String], content: &Content) -> bool {
    matches!(content, Content::Swap { active: true }) || mounts.iter().any(|m| SYSTEM_MOUNTS.contains(&m.as_str()))
}

/// `id` or anything built on it, however deep, is in `own`.
fn reaches(snap: &Snapshot, id: &ObjectId, own: &HashSet<ObjectId>, depth: usize) -> bool {
    if own.contains(id) {
        return true;
    }
    if depth > 16 {
        return false;
    }
    let Some(v) = snap.volume(id) else { return false };
    let cleartext = v.cleartext().into_iter();
    v.holders.iter().chain(cleartext).any(|h| reaches(snap, h, own, depth + 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Crypto, Drive, Volume};

    fn vol(id: &str, mounts: &[&str]) -> Volume {
        Volume { id: ObjectId::new(id), mount_points: mounts.iter().map(|m| m.to_string()).collect(), ..Volume::default() }
    }

    fn drive(id: &str, volumes: Vec<Volume>) -> Drive {
        Drive { id: ObjectId::new(id), block: ObjectId::new(format!("{id}-block")), volumes, ..Drive::default() }
    }

    #[test]
    fn root_in_lvm_marks_its_drive() {
        let mut pv = vol("nvme0n1p3", &[]);
        pv.content = Content::LvmMember;
        pv.holders = vec![ObjectId::new("dm_2d0")];
        let mut snap = Snapshot {
            drives: vec![
                drive("nvme0", vec![vol("nvme0n1p1", &["/boot/efi"]), vol("nvme0n1p2", &["/boot"]), pv]),
                drive("sda", vec![vol("sda1", &["/srv/storage"])]),
                drive("nvme1", vec![]),
            ],
            others: vec![vol("dm_2d0", &["/"]), vol("loop0", &["/snap/core24/1643"])],
            ..Snapshot::default()
        };
        mark(&mut snap);
        assert!(snap.drives[0].system);
        assert!(snap.drives[0].volumes.iter().all(|v| v.system));
        assert!(!snap.drives[1].system && !snap.drives[1].volumes[0].system);
        assert!(!snap.drives[2].system);
        assert!(snap.others[0].system);
        assert!(!snap.others[1].system);
    }

    #[test]
    fn swap_and_luks_root() {
        let mut swap = vol("sdb1", &[]);
        swap.content = Content::Swap { active: true };
        let mut idle_swap = vol("sdb2", &[]);
        idle_swap.content = Content::Swap { active: false };
        let mut luks = vol("sdc1", &[]);
        luks.content = Content::Encrypted(Crypto { kind: "crypto_LUKS".into(), cleartext: Some(ObjectId::new("dm_2d1")) });
        let mut snap = Snapshot {
            drives: vec![drive("sdb", vec![swap, idle_swap]), drive("sdc", vec![luks])],
            others: vec![vol("dm_2d1", &["/"])],
            ..Snapshot::default()
        };
        mark(&mut snap);
        assert!(snap.drives[0].volumes[0].system);
        assert!(!snap.drives[0].volumes[1].system);
        assert!(snap.drives[1].system, "the LUKS volume under / is the system's");
    }
}
