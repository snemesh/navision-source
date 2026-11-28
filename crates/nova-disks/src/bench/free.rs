// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Freeing a drive for the write test and giving it back. A mount or an
//! unlocked LUKS volume keeps the write test off ([`super::write_test`]),
//! but the user could take it away, so the test may do it for its run: the
//! model's steps unmount (the deepest mount point first) and lock, the test
//! runs, and the volumes are mounted again — after a stop or a failure too.
//! udisks mounts a volume listed in /etc/fstab where fstab says, so a data
//! disk comes back where it was; one that comes back elsewhere is reported.
//! A LUKS volume stays locked: its passphrase is not kept.
//!
//! The plan is pure ([`plan`]); [`take`] and [`give_back`] run it through
//! an [`OpRunner`], with the disks read afresh through [`DiskOps`].

use super::rule::{hard, write_test, NoWrite};
use crate::model::{Drive, ObjectId, Snapshot};
use crate::op::{Op, OpError, Outcome};
use crate::source::OpRunner;
use std::sync::atomic::{AtomicBool, Ordering};

/// What a speed test needs of the disks beside the service: a fresh look
/// at them (the window's snapshot may predate the last run's remount) and
/// a runner for the steps. The fake and udisks implement it.
pub trait DiskOps: Send + Sync + 'static {
    /// The disks as they are now; may block.
    fn read(&self) -> Result<Snapshot, OpError>;
    fn runner(&self) -> Box<dyn OpRunner>;
}

/// The steps that free a drive and what goes back after.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Free {
    /// Unmounts, the deepest mount point first, then locks.
    pub steps: Vec<Op>,
    /// Mounted again afterwards: each volume and where it was, the
    /// shallowest first.
    pub mounts: Vec<(ObjectId, String)>,
    /// Every mount point it frees, for the window's line.
    pub at: Vec<String>,
    /// LUKS volumes it locks, by name: they stay locked.
    pub locks: Vec<String>,
}

/// How a drive can be written back to: `Ok(None)` as it is, `Ok(Some)`
/// once `Free` ran, `Err` never (system, swap, LVM, read-only).
pub fn plan(snap: &Snapshot, drive: &Drive) -> Result<Option<Free>, NoWrite> {
    let why = match write_test(snap, drive) {
        Ok(()) => return Ok(None),
        Err(why) if !why.freeable() => return Err(why),
        Err(why) => why,
    };
    hard(snap, drive)?;
    let mut ops = Vec::new();
    for v in &drive.volumes {
        // `hard` passed, so the steps take nothing the system needs.
        crate::op::free(snap, &v.id, true, &mut ops).map_err(|_| why.clone())?;
    }
    let mount_of = |id: &ObjectId| snap.volume(id).and_then(|v| v.mount_points.first()).cloned();
    let depth = |op: &Op| mount_of(op.target()).map_or(0, |m| m.split('/').filter(|p| !p.is_empty()).count());
    let (mut unmounts, locks): (Vec<Op>, Vec<Op>) = ops.into_iter().partition(|op| matches!(op, Op::Unmount { .. }));
    // A mount inside another goes first; the stable sort keeps the rest in order.
    unmounts.sort_by_key(|op| std::cmp::Reverse(depth(op)));
    let locked: Vec<&ObjectId> = locks.iter().map(Op::target).collect();
    // A filesystem in a LUKS volume that gets locked cannot come back.
    let inside_locked = |id: &ObjectId| locked.iter().any(|l| snap.volume(l).and_then(|v| v.cleartext()) == Some(id));
    let mut free = Free::default();
    for op in unmounts.iter().rev() {
        let id = op.target();
        let Some(at) = mount_of(id) else { continue };
        free.at.insert(0, at.clone());
        if !inside_locked(id) {
            free.mounts.push((id.clone(), at));
        }
    }
    free.locks = locked.iter().filter_map(|l| snap.volume(l)).map(name).collect();
    free.steps = unmounts.into_iter().chain(locks).collect();
    Ok(Some(free))
}

/// How the volumes came back.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Restored {
    /// Mounted again where they were.
    pub mounted: Vec<String>,
    /// Mounted again elsewhere: (where it was, where it is).
    pub moved: Vec<(String, String)>,
    /// Not mounted again: where it was, and why.
    pub failed: Vec<(String, OpError)>,
    /// LUKS volumes left locked.
    pub locked: Vec<String>,
}

impl Restored {
    /// Everything is where it was.
    pub fn clean(&self) -> bool {
        self.moved.is_empty() && self.failed.is_empty() && self.locked.is_empty()
    }
}

/// Runs `free`'s steps, stopping at the first failure or once `stop` is
/// raised; how many steps were done, and the error if it did not finish.
pub fn take(runner: &mut dyn OpRunner, free: &Free, snap: &Snapshot, stop: &AtomicBool) -> (usize, Result<(), OpError>) {
    for (n, step) in free.steps.iter().enumerate() {
        if stop.load(Ordering::Relaxed) {
            return (n, Err(OpError::Cancelled));
        }
        if let Err(e) = runner.run(step, snap) {
            return (n, Err(e));
        }
    }
    (free.steps.len(), Ok(()))
}

/// Mounts again what the first `done` steps of `free` unmounted, the
/// shallowest first, whatever else fails; never stops early.
pub fn give_back(runner: &mut dyn OpRunner, free: &Free, done: usize, snap: &Snapshot) -> Restored {
    let taken = &free.steps[..done.min(free.steps.len())];
    let unmounted = |id: &ObjectId| taken.iter().any(|s| matches!(s, Op::Unmount { volume } if volume == id));
    let mut out = Restored::default();
    for (id, at) in free.mounts.iter().filter(|(id, _)| unmounted(id)) {
        match runner.run(&Op::Mount { volume: id.clone() }, snap) {
            Ok(Outcome::Mounted(now)) if now != *at => out.moved.push((at.clone(), now)),
            Ok(_) => out.mounted.push(at.clone()),
            Err(e) => out.failed.push((at.clone(), e)),
        }
    }
    out.locked = taken.iter().filter_map(|s| if let Op::Lock { volume } = s { snap.volume(volume).map(name) } else { None }).collect();
    out
}

fn name(v: &crate::model::Volume) -> String {
    if v.preferred.is_empty() { v.device.clone() } else { v.preferred.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::server;
    use crate::model::{Content, Crypto, Volume};

    fn id(s: &str) -> ObjectId {
        ObjectId::new(format!("/org/freedesktop/UDisks2/block_devices/{s}"))
    }

    #[test]
    fn nothing_mounted_needs_nothing_and_the_system_never_frees() {
        let s = server();
        assert_eq!(plan(&s, &s.drives[3]), Ok(None), "the empty WD");
        assert_eq!(plan(&s, &s.drives[0]), Err(NoWrite::System));
    }

    #[test]
    fn a_mounted_data_disk_is_unmounted_and_mounted_back_where_it_was() {
        let s = server();
        let free = plan(&s, &s.drives[1]).unwrap().unwrap();
        assert_eq!(free.steps, [Op::Unmount { volume: id("sda1") }]);
        assert_eq!(free.mounts, [(id("sda1"), "/srv/storage".to_string())]);
        assert_eq!((free.at.as_slice(), free.locks.len()), (&["/srv/storage".to_string()][..], 0));
    }

    #[test]
    fn swap_and_lvm_stay_hard_even_beside_a_mount() {
        let mut s = server();
        let mut swap = s.drives[1].volumes[0].clone();
        swap.id = id("sda2");
        swap.mount_points.clear();
        swap.content = Content::Swap { active: true };
        s.drives[1].volumes.push(swap);
        assert_eq!(plan(&s, &s.drives[1]), Err(NoWrite::Swap("/dev/sda1".into())));
        s.drives[1].volumes[1].content = Content::LvmMember;
        s.drives[1].volumes[1].holders = vec![id("dm_2d9")];
        assert!(matches!(plan(&s, &s.drives[1]), Err(NoWrite::Held(_))));
        s.drives[1].volumes[1].holders.clear();
        s.drives[1].volumes[1].read_only = true;
        assert_eq!(plan(&s, &s.drives[1]), Err(NoWrite::ReadOnly));
    }

    /// The Seagate with a second partition mounted inside the first, and a
    /// LUKS partition unlocked and mounted.
    fn nested() -> Snapshot {
        let mut s = server();
        let first = s.drives[1].volumes[0].clone();
        let mut inner = first.clone();
        inner.id = id("sda2");
        inner.device = "/dev/sda2".into();
        inner.preferred = "/dev/sda2".into();
        inner.mount_points = vec!["/srv/storage/media".into()];
        let mut luks = first.clone();
        luks.id = id("sda3");
        luks.device = "/dev/sda3".into();
        luks.preferred = "/dev/sda3".into();
        luks.mount_points.clear();
        luks.content = Content::Encrypted(Crypto { kind: "crypto_LUKS".into(), cleartext: Some(id("dm_2d5")) });
        luks.holders = vec![id("dm_2d5")];
        s.drives[1].volumes.extend([inner, luks]);
        s.others.push(Volume {
            id: id("dm_2d5"),
            device: "/dev/dm-5".into(),
            content: Content::Filesystem { kind: "ext4".into(), mountable: true },
            mount_points: vec!["/media/nova/Secret".into()],
            backing: vec![id("sda3")],
            ..Volume::default()
        });
        s
    }

    #[test]
    fn nested_mounts_go_deepest_first_and_come_back_shallowest_first() {
        let s = nested();
        assert_eq!(write_test(&s, &s.drives[1]).map_err(|w| w.freeable()), Err(true));
        let free = plan(&s, &s.drives[1]).unwrap().unwrap();
        assert_eq!(
            free.steps,
            [Op::Unmount { volume: id("sda2") }, Op::Unmount { volume: id("dm_2d5") }, Op::Unmount { volume: id("sda1") }, Op::Lock { volume: id("sda3") }],
            "the mount inside first, locks last"
        );
        assert_eq!(free.mounts, [(id("sda1"), "/srv/storage".to_string()), (id("sda2"), "/srv/storage/media".to_string())], "the LUKS filesystem cannot come back");
        assert_eq!(free.locks, ["/dev/sda3"]);
        assert_eq!(free.at.len(), 3);
    }

    /// Runs steps against the fake's state, recording them; fails the ones
    /// named in `fail`.
    struct Log {
        ran: Vec<Op>,
        fail: Vec<Op>,
    }

    impl OpRunner for Log {
        fn run(&mut self, op: &Op, _: &Snapshot) -> Result<Outcome, OpError> {
            self.ran.push(op.clone());
            if self.fail.contains(op) {
                return Err(OpError::Busy("target is busy".into()));
            }
            Ok(match op {
                Op::Mount { volume } if volume == &id("sda2") => Outcome::Mounted("/media/nova/media".into()),
                Op::Mount { .. } => Outcome::Mounted("/srv/storage".into()),
                _ => Outcome::Done,
            })
        }
    }

    #[test]
    fn a_failed_step_gives_back_only_what_was_taken() {
        let s = nested();
        let free = plan(&s, &s.drives[1]).unwrap().unwrap();
        let mut log = Log { ran: Vec::new(), fail: vec![Op::Unmount { volume: id("sda1") }] };
        let (done, r) = take(&mut log, &free, &s, &AtomicBool::new(false));
        assert_eq!((done, r), (2, Err(OpError::Busy("target is busy".into()))));
        let back = give_back(&mut log, &free, done, &s);
        assert_eq!(log.ran.last(), Some(&Op::Mount { volume: id("sda2") }), "sda1 was not unmounted, the LUKS filesystem cannot come back");
        assert_eq!(back.moved, [("/srv/storage/media".to_string(), "/media/nova/media".to_string())]);
        assert!(back.locked.is_empty() && !back.clean());
    }

    #[test]
    fn a_stop_between_steps_ends_freeing_and_everything_comes_back() {
        let s = nested();
        let free = plan(&s, &s.drives[1]).unwrap().unwrap();
        let mut log = Log { ran: Vec::new(), fail: vec![Op::Mount { volume: id("sda1") }] };
        let (done, r) = take(&mut log, &free, &s, &AtomicBool::new(true));
        assert_eq!((done, r), (0, Err(OpError::Cancelled)));
        let (done, r) = take(&mut log, &free, &s, &AtomicBool::new(false));
        assert_eq!((done, r), (4, Ok(())));
        let back = give_back(&mut log, &free, done, &s);
        assert_eq!(back.failed, [("/srv/storage".to_string(), OpError::Busy("target is busy".into()))], "a failure does not stop the rest");
        assert_eq!(back.locked, ["/dev/sda3"]);
        assert_eq!(back.moved.len(), 1);
    }
}
