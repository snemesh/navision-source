// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! When the speed test may write: never on the drive the running system
//! stands on, nor while anything on the drive is mounted, used as swap or
//! held by LVM or LUKS — a filesystem writing at the same time could lose
//! what it wrote between our read and our write back. A pure rule, so the
//! window greys the toggle with the reason and the runner checks it again.
//! Some reasons the user can take away — a mount, an unlocked LUKS volume —
//! and [`super::free`] does so for the run; the others ([`hard`]) stay.

use crate::model::{Content, Drive, Snapshot, Volume};

/// Why the write test is off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoWrite {
    /// The running system works from this drive.
    System,
    /// This volume is mounted here.
    Mounted { volume: String, at: String },
    /// This volume is swap in use.
    Swap(String),
    /// LVM (or anything but LUKS) sits on this one.
    Held(String),
    /// This LUKS volume is unlocked.
    Unlocked(String),
    /// The drive or one of its volumes is read-only.
    ReadOnly,
}

impl NoWrite {
    /// Whether the speed test could take this reason away for its run:
    /// unmount the volume, lock the LUKS volume ([`super::free`]).
    pub fn freeable(&self) -> bool {
        matches!(self, NoWrite::Mounted { .. } | NoWrite::Unlocked(_))
    }
}

fn name(v: &Volume) -> String {
    if v.preferred.is_empty() { v.device.clone() } else { v.preferred.clone() }
}

/// Whether `drive` may be written back to, with the disks as `snap` shows.
pub fn write_test(snap: &Snapshot, drive: &Drive) -> Result<(), NoWrite> {
    if drive.system {
        return Err(NoWrite::System);
    }
    for vol in &drive.volumes {
        if vol.read_only {
            return Err(NoWrite::ReadOnly);
        }
        for v in snap.stack(&vol.id) {
            if let Some(at) = v.mount_points.first() {
                return Err(NoWrite::Mounted { volume: name(v), at: at.clone() });
            }
            if matches!(v.content, Content::Swap { active: true }) {
                return Err(NoWrite::Swap(name(v)));
            }
            if v.system {
                return Err(NoWrite::System);
            }
        }
        if !vol.holders.is_empty() {
            return Err(held(vol));
        }
    }
    Ok(())
}

/// What holds `v`: an unlocked LUKS volume its cleartext, anything else LVM.
fn held(v: &Volume) -> NoWrite {
    if v.cleartext().is_some() { NoWrite::Unlocked(name(v)) } else { NoWrite::Held(name(v)) }
}

/// The reasons no run can take away: the system, active swap, LVM (or
/// anything but LUKS) on a volume, read-only volumes — mounts and unlocked
/// LUKS volumes aside.
pub(crate) fn hard(snap: &Snapshot, drive: &Drive) -> Result<(), NoWrite> {
    if drive.system {
        return Err(NoWrite::System);
    }
    for vol in &drive.volumes {
        if vol.read_only {
            return Err(NoWrite::ReadOnly);
        }
        for v in snap.stack(&vol.id) {
            if matches!(v.content, Content::Swap { active: true }) {
                return Err(NoWrite::Swap(name(v)));
            }
            if v.system {
                return Err(NoWrite::System);
            }
            if !v.holders.is_empty() && v.cleartext().is_none() {
                return Err(NoWrite::Held(name(v)));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::server;

    #[test]
    fn the_server_drives() {
        let s = server();
        assert_eq!(write_test(&s, &s.drives[0]), Err(NoWrite::System));
        assert_eq!(write_test(&s, &s.drives[1]), Err(NoWrite::Mounted { volume: "/dev/sda1".into(), at: "/srv/storage".into() }));
        assert_eq!(write_test(&s, &s.drives[2]), Ok(()), "the Mac SSD: nothing mounted");
        assert_eq!(write_test(&s, &s.drives[3]), Ok(()), "the empty WD");
        assert_eq!(hard(&s, &s.drives[1]), Ok(()), "only mounted: a run can free it");
        assert_eq!(hard(&s, &s.drives[0]), Err(NoWrite::System));
    }

    #[test]
    fn unmounted_is_writable_but_held_swap_and_read_only_are_not() {
        let mut s = server();
        s.drives[1].volumes[0].mount_points.clear();
        assert_eq!(write_test(&s, &s.drives[1]), Ok(()));
        s.drives[1].volumes[0].content = Content::Swap { active: true };
        assert_eq!(write_test(&s, &s.drives[1]), Err(NoWrite::Swap("/dev/sda1".into())));
        s.drives[1].volumes[0].content = Content::Swap { active: false };
        s.drives[1].volumes[0].holders = vec![crate::model::ObjectId::new("dm-9")];
        assert_eq!(write_test(&s, &s.drives[1]), Err(NoWrite::Held("/dev/sda1".into())));
        assert!(!NoWrite::Held("x".into()).freeable() && NoWrite::Unlocked("x".into()).freeable());
        assert_eq!(hard(&s, &s.drives[1]), Err(NoWrite::Held("/dev/sda1".into())));
        s.drives[2].volumes[1].read_only = true;
        assert_eq!(write_test(&s, &s.drives[2]), Err(NoWrite::ReadOnly));
    }

    #[test]
    fn a_mount_deep_in_the_stack_counts() {
        // / lives in LVM on nvme0n1p3: even without the system mark, the
        // mounted logical volume keeps the drive read-only.
        let mut s = server();
        s.drives[0].system = false;
        for v in s.drives[0].volumes.iter_mut().chain(s.others.iter_mut()) {
            v.system = false;
        }
        s.drives[0].volumes[0].mount_points.clear();
        s.drives[0].volumes[1].mount_points.clear();
        assert!(matches!(write_test(&s, &s.drives[0]), Err(NoWrite::Mounted { at, .. }) if at == "/"));
    }
}
