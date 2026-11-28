// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The fake's disks change as udisks2 would change real ones: one step of
//! an operation applied to the in-memory state, with udisks's refusals.

use crate::layout::{drive_segments, Piece, MIB};
use crate::model::{Content, Crypto, Drive, Health, ObjectId, Partition, Smart, Snapshot, TableKind, Usage, Volume};
use crate::op::{Erase, FormatSpec, Op, OpError, Outcome, SelfTestKind};
use crate::parttype;
use std::collections::HashMap;

/// The fake's disks and what a snapshot does not show.
#[derive(Debug, Default)]
pub(crate) struct State {
    pub snap: Snapshot,
    /// Passphrase and the (filesystem, label) inside each LUKS volume.
    pub luks: HashMap<ObjectId, (String, String, String)>,
    pub serial: u64,
    /// Disk images made, by path.
    pub images: super::image::Shelf,
    /// Where /etc/fstab mounts a volume: udisks mounts it there, not in /media.
    pub fstab: HashMap<ObjectId, String>,
    /// What a filesystem holds while it is not mounted (no statvfs then).
    used: HashMap<ObjectId, u64>,
    /// SMART drives hold that udisks has not read yet.
    unread: HashMap<ObjectId, Health>,
}

impl State {
    pub fn new(snap: Snapshot) -> State {
        // What is mounted outside /media at the start is in /etc/fstab.
        let fstab = snap
            .volumes()
            .filter(|v| !v.hidden)
            .filter_map(|v| v.mount_points.first().filter(|m| !m.starts_with("/media/") && !m.starts_with("/run/media/")).map(|m| (v.id.clone(), m.clone())))
            .collect();
        let unread = super::server::unread().into_iter().filter(|(id, _)| snap.drive(id).is_some_and(|d| d.smart == Smart::NotRead)).collect();
        State { snap, luks: HashMap::new(), serial: 1, images: Default::default(), fstab, used: HashMap::new(), unread }
    }

    /// The disks as a read shows them: what /etc/fstab names carries
    /// udisks's `Configuration`.
    pub fn view(&self) -> Snapshot {
        let mut snap = self.snap.clone();
        for v in snap.drives.iter_mut().flat_map(|d| d.volumes.iter_mut()).chain(snap.others.iter_mut()) {
            v.configured = self.fstab.contains_key(&v.id);
        }
        crate::model::mark(&mut snap);
        snap
    }

    fn next(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }

    fn vol(&mut self, id: &ObjectId) -> Result<&mut Volume, OpError> {
        let s = &mut self.snap;
        s.drives.iter_mut().flat_map(|d| d.volumes.iter_mut()).chain(s.others.iter_mut()).find(|v| &v.id == id).ok_or_else(|| OpError::NotFound(id.clone()))
    }

    fn drive(&mut self, id: &ObjectId) -> Result<&mut Drive, OpError> {
        self.snap.drives.iter_mut().find(|d| &d.id == id || &d.block == id).ok_or_else(|| OpError::NotFound(id.clone()))
    }

    /// Applies one step.
    pub fn apply(&mut self, op: &Op) -> Result<Outcome, OpError> {
        match op {
            Op::Mount { volume } => self.mount(volume),
            Op::Unmount { volume } => {
                let v = self.vol(volume)?;
                if !v.is_mounted() {
                    return Err(OpError::NotMounted);
                }
                if v.system {
                    return Err(OpError::Busy(format!("{} is in use", v.mount_points[0])));
                }
                v.mount_points.clear();
                let used = v.usage.take().map(|u| u.used());
                if let Some(used) = used {
                    self.used.insert(volume.clone(), used);
                }
                Ok(Outcome::Done)
            }
            Op::Format { volume, spec } => self.format(volume, spec).map(|_| Outcome::Done),
            Op::CreateTable { drive, kind, erase: _ } => {
                let d = self.drive(drive)?;
                if d.volumes.iter().any(|v| v.is_mounted() || !v.holders.is_empty()) {
                    return Err(OpError::Busy(format!("{} is in use", d.device)));
                }
                d.volumes.clear();
                d.table = Some(kind.clone());
                Ok(Outcome::Done)
            }
            Op::CreatePartition { drive, offset, size, kind, name, format } => self.create(drive, *offset, *size, kind, name, format.as_ref()),
            Op::DeletePartition { volume } => {
                let v = self.vol(volume)?;
                if v.partition.is_none() {
                    return Err(OpError::Invalid("not a partition".into()));
                }
                unused(v)?;
                // An extended partition goes with its logical ones (libfdisk);
                // the kernel refuses while one of them is in use.
                let gone: Vec<ObjectId> = std::iter::once(volume.clone()).chain(self.snap.contained(volume).into_iter().map(|v| v.id.clone())).collect();
                for v in self.snap.contained(volume) {
                    unused(v)?;
                }
                for d in &mut self.snap.drives {
                    d.volumes.retain(|v| !gone.contains(&v.id));
                }
                for id in &gone {
                    self.luks.remove(id);
                    self.fstab.remove(id);
                    self.used.remove(id);
                }
                Ok(Outcome::Done)
            }
            Op::ResizePartition { volume, size } => self.resize(volume, *size),
            Op::SetLabel { volume, label } => {
                let v = self.vol(volume)?;
                if v.content.filesystem().is_none() {
                    return Err(OpError::NotSupported("no filesystem".into()));
                }
                v.label = label.clone();
                Ok(Outcome::Done)
            }
            Op::SetPartitionName { volume, name } => {
                part(self.vol(volume)?)?.name = name.clone();
                Ok(Outcome::Done)
            }
            Op::SetPartitionType { volume, kind } => {
                part(self.vol(volume)?)?.kind = kind.clone();
                Ok(Outcome::Done)
            }
            Op::Check { volume } | Op::Repair { volume } => {
                let v = self.vol(volume)?;
                if v.content.filesystem().is_none() {
                    return Err(OpError::NotSupported("no filesystem".into()));
                }
                unused(v)?;
                Ok(if matches!(op, Op::Check { .. }) { Outcome::Checked { clean: true } } else { Outcome::Repaired { repaired: true } })
            }
            Op::Unlock { volume, passphrase } => self.unlock(volume, passphrase.expose()),
            Op::Lock { volume } => self.lock(volume),
            Op::ChangePassphrase { volume, old, new } => {
                let entry = self.luks.get_mut(volume).ok_or_else(|| OpError::NotSupported("not encrypted".into()))?;
                if entry.0 != old.expose() {
                    return Err(OpError::WrongPassphrase);
                }
                entry.0 = new.expose().to_string();
                Ok(Outcome::Done)
            }
            Op::PowerOff { drive } | Op::Eject { drive } => {
                let power = matches!(op, Op::PowerOff { .. });
                let d = self.drive(drive)?;
                if !(if power { d.can_power_off } else { d.ejectable }) {
                    return Err(OpError::NotSupported(format!("{} cannot be {}", d.device, if power { "powered off" } else { "ejected" })));
                }
                // udisks: nothing on the drive may be in use; powering off
                // also needs its siblings unused, and they go dark with it.
                for v in &d.volumes {
                    unused(v)?;
                }
                let d = d.clone();
                let mut gone = vec![d.id.clone()];
                if power {
                    for s in self.snap.siblings(&d) {
                        if let Some(v) = s.volumes.iter().find(|v| unused(v).is_err()) {
                            return Err(OpError::Busy(format!("A drive that is part of the same device is in use: {}", v.device)));
                        }
                        gone.push(s.id.clone());
                    }
                }
                self.snap.drives.retain(|d| !gone.contains(&d.id));
                Ok(Outcome::Done)
            }
            Op::SelfTest { drive, test } => {
                let d = self.drive(drive)?;
                let id = d.id.clone();
                let health = d.health.as_mut().ok_or_else(|| OpError::NotSupported("no SMART".into()))?;
                health.self_test.status = if *test == SelfTestKind::Abort { "aborted" } else { "success" }.into();
                health.self_test.remaining = None;
                if *test == SelfTestKind::Abort {
                    // The job following the test goes with it.
                    self.snap.jobs.retain(|j| !(j.objects.contains(&id) && j.operation.ends_with("selftest")));
                }
                Ok(Outcome::Done)
            }
            Op::SmartUpdate { drive, .. } => {
                let id = self.drive(drive)?.id.clone();
                let unread = self.unread.remove(&id);
                let d = self.drive(drive)?;
                match d.smart {
                    // udisks: «SMART is not supported», «SMART is not enabled».
                    Smart::Absent | Smart::Unsupported => Err(OpError::NotSupported(format!("SMART is not supported on {}", d.device))),
                    Smart::Disabled => Err(OpError::Failed(format!("SMART is not enabled on {}", d.device))),
                    Smart::NotRead | Smart::Read => {
                        if let Some(h) = unread {
                            d.health = Some(h);
                        }
                        d.smart = Smart::Read;
                        Ok(Outcome::Done)
                    }
                }
            }
            Op::CancelJob { job } => {
                let before = self.snap.jobs.len();
                self.snap.jobs.retain(|j| &j.id != job || !j.cancelable);
                if self.snap.jobs.len() == before {
                    return Err(OpError::NotFound(job.clone()));
                }
                Ok(Outcome::Done)
            }
            Op::Image(i) => super::image::apply(self, i),
        }
    }

    fn mount(&mut self, id: &ObjectId) -> Result<Outcome, OpError> {
        let v = self.vol(id)?;
        if !matches!(v.content, Content::Filesystem { mountable: true, .. }) {
            return Err(OpError::NotSupported("nothing to mount".into()));
        }
        if v.is_mounted() {
            return Err(OpError::AlreadyMounted);
        }
        let name = if !v.label.is_empty() { v.label.clone() } else if !v.uuid.is_empty() { v.uuid.clone() } else { v.device.trim_start_matches("/dev/").to_string() };
        let size = v.size;
        let at = self.fstab.get(id).cloned().unwrap_or_else(|| format!("/media/nova/{name}"));
        let used = self.used.get(id).copied().unwrap_or(size / 50);
        let v = self.vol(id)?;
        v.mount_points = vec![at.clone()];
        let free = v.size.saturating_sub(used);
        v.usage = Some(Usage { total: v.size, free, available: free });
        Ok(Outcome::Mounted(at))
    }

    fn format(&mut self, id: &ObjectId, spec: &FormatSpec) -> Result<(), OpError> {
        let uuid = format!("{:08x}-fake-4000-8000-{:012x}", self.next(), self.serial);
        if self.snap.drives.iter().any(|d| &d.id == id) {
            // udisks: the drive object has no Block interface.
            return Err(OpError::NotSupported(format!("{id} has no org.freedesktop.UDisks2.Block")));
        }
        if self.vol(id).is_err() {
            // A whole disk becomes one volume; its table and partitions are
            // wiped, once none is in use.
            let d = self.drive(id)?;
            for v in &d.volumes {
                unused(v)?;
            }
            d.table = None;
            d.volumes = vec![Volume { id: d.block.clone(), device: d.device.clone(), preferred: d.device.clone(), size: d.size, ..Volume::default() }];
        }
        let table = self.snap.drives.iter().find(|d| d.volumes.iter().any(|v| &v.id == id)).and_then(|d| d.table.clone());
        let v = self.vol(id)?;
        unused(v)?;
        v.uuid = uuid;
        v.label.clear();
        v.version.clear();
        v.content = match (spec.fs.as_str(), &spec.encrypt) {
            (_, Some(_)) => Content::Encrypted(Crypto { kind: "crypto_LUKS".into(), cleartext: None }),
            ("empty", None) => Content::Empty,
            ("swap", None) => Content::Swap { active: false },
            (fs, None) => Content::Filesystem { kind: fs.into(), mountable: true },
        };
        if spec.encrypt.is_none() && spec.fs != "empty" {
            v.label = spec.label.clone();
        }
        if let (Some(p), Some(table)) = (&mut v.partition, &table) {
            if spec.fs != "empty" {
                p.kind = parttype::default_for(table, &spec.fs).into();
            }
        }
        // tear-down takes its /etc/fstab line away; the new filesystem is empty.
        self.fstab.remove(id);
        self.used.remove(id);
        match &spec.encrypt {
            Some(pass) => {
                self.luks.insert(id.clone(), (pass.expose().into(), spec.fs.clone(), spec.label.clone()));
                // udisks formats LUKS, opens it, makes the filesystem inside
                // and leaves it open.
                self.unlock(id, pass.expose())?;
            }
            None => {
                self.luks.remove(id);
            }
        }
        Ok(())
    }

    fn create(&mut self, drive: &ObjectId, offset: u64, size: u64, kind: &str, name: &str, format: Option<&FormatSpec>) -> Result<Outcome, OpError> {
        let d = self.drive(drive)?;
        let table = d.table.clone().ok_or_else(|| OpError::Invalid(format!("{} has no partition table", d.device)))?;
        // udisks aligns to 1 MiB the way the layout already has.
        let start = offset.div_ceil(MIB) * MIB;
        let end = (offset + size) / MIB * MIB;
        // Free space at the top level, or inside an MBR extended partition.
        let segs = drive_segments(d);
        let free = segs.iter().chain(segs.iter().flat_map(|s| s.inner.iter()));
        let fits = free.clone().any(|s| s.piece == Piece::Free && s.offset <= start && end <= s.offset + s.size);
        if end <= start || !fits {
            return Err(OpError::Invalid("no free space there".into()));
        }
        let parts = || d.partitions().filter_map(|v| v.partition.as_ref());
        let logical = table == TableKind::Dos && parts().any(|p| p.container && start >= p.offset && start < p.offset + p.size);
        if table == TableKind::Dos && !logical && parts().filter(|p| !p.contained).count() >= 4 {
            return Err(OpError::NotSupported("an MBR table holds four primary partitions".into()));
        }
        let used: Vec<u32> = parts().map(|p| p.number).collect();
        // Logical partitions of MBR are numbered from 5.
        let number = (if logical { 5 } else { 1 }..).find(|n| !used.contains(n)).unwrap_or(1);
        let base = d.device.trim_start_matches("/dev/");
        let dev = if base.ends_with(|c: char| c.is_ascii_digit()) { format!("{base}p{number}") } else { format!("{base}{number}") };
        let id = super::server::block_id(&dev);
        let fs = format.map(|f| f.fs.as_str()).unwrap_or("ext4");
        let kind = if kind.is_empty() { parttype::default_for(&table, fs).to_string() } else { kind.to_string() };
        let partition = Partition { number, offset: start, size: end - start, kind, name: name.into(), table: d.block.clone(), contained: logical, ..Partition::default() };
        let vol = Volume { id: id.clone(), device: format!("/dev/{dev}"), preferred: format!("/dev/{dev}"), size: end - start, partition: Some(partition), ..Volume::default() };
        d.volumes.push(vol);
        d.volumes.sort_by_key(|v| v.partition.as_ref().map_or(0, |p| p.offset));
        if let Some(spec) = format {
            self.format(&id, spec)?;
        }
        Ok(Outcome::Created(id))
    }

    fn resize(&mut self, id: &ObjectId, size: u64) -> Result<Outcome, OpError> {
        let d = self.snap.drives.iter().find(|d| d.volumes.iter().any(|v| &v.id == id)).ok_or_else(|| OpError::NotFound(id.clone()))?;
        let v = d.volumes.iter().find(|v| &v.id == id).expect("found above");
        let p = v.partition.as_ref().ok_or_else(|| OpError::Invalid("not a partition".into()))?;
        let next = d.partitions().filter_map(|o| o.partition.as_ref()).map(|o| o.offset).filter(|&o| o > p.offset).min();
        let limit = next.unwrap_or(d.size.saturating_sub(crate::layout::TAIL_RESERVE));
        if size < MIB || p.offset + size > limit {
            return Err(OpError::Invalid("the new size does not fit".into()));
        }
        let held = self.used.get(id).copied();
        let v = self.vol(id)?;
        let held = held.or(v.usage.map(|u| u.used()));
        if size < v.size {
            unused(v)?;
            // resize2fs, ntfsresize: not below what the filesystem holds.
            if held.is_some_and(|used| size < used) {
                return Err(OpError::Failed(format!("Error resizing filesystem on {}: New size smaller than minimum", v.device)));
            }
        }
        v.size = size;
        if let Some(p) = &mut v.partition {
            p.size = size;
        }
        if let Some(u) = &mut v.usage {
            let used = u.used();
            *u = Usage { total: size, free: size.saturating_sub(used), available: size.saturating_sub(used) };
        }
        Ok(Outcome::Done)
    }

    fn unlock(&mut self, id: &ObjectId, pass: &str) -> Result<Outcome, OpError> {
        let n = self.next();
        let (secret, fs, label) = self.luks.get(id).cloned().ok_or_else(|| OpError::NotSupported("not encrypted".into()))?;
        let v = self.vol(id)?;
        let Content::Encrypted(crypto) = &mut v.content else { return Err(OpError::NotSupported("not encrypted".into())) };
        if crypto.cleartext.is_some() {
            return Err(OpError::Failed("already unlocked".into()));
        }
        if secret != pass {
            return Err(OpError::WrongPassphrase);
        }
        let clear_id = super::server::block_id(&format!("dm_2d{n}"));
        crypto.cleartext = Some(clear_id.clone());
        v.holders = vec![clear_id.clone()];
        let size = v.size.saturating_sub(16 * MIB);
        let content = match fs.as_str() {
            "empty" => Content::Empty,
            "swap" => Content::Swap { active: false },
            fs => Content::Filesystem { kind: fs.into(), mountable: true },
        };
        let clear = Volume {
            id: clear_id.clone(),
            device: format!("/dev/dm-{n}"),
            preferred: format!("/dev/mapper/luks-{n}"),
            size,
            content,
            label,
            backing: vec![id.clone()],
            ..Volume::default()
        };
        self.snap.others.push(clear);
        Ok(Outcome::Unlocked(clear_id))
    }

    fn lock(&mut self, id: &ObjectId) -> Result<Outcome, OpError> {
        let v = self.vol(id)?;
        let clear = v.cleartext().cloned().ok_or_else(|| OpError::Failed("not unlocked".into()))?;
        if self.snap.volume(&clear).is_some_and(|c| c.is_mounted()) {
            return Err(OpError::Busy("the unlocked volume is mounted".into()));
        }
        let v = self.vol(id)?;
        v.holders.clear();
        if let Content::Encrypted(c) = &mut v.content {
            c.cleartext = None;
        }
        self.snap.others.retain(|o| o.id != clear);
        Ok(Outcome::Done)
    }
}

/// udisks refuses to change a volume in use.
fn unused(v: &Volume) -> Result<(), OpError> {
    if v.is_mounted() {
        return Err(OpError::Busy(format!("{} is mounted at {}", v.device, v.mount_points[0])));
    }
    if !v.holders.is_empty() {
        return Err(OpError::Busy(format!("{} is in use", v.device)));
    }
    Ok(())
}

fn part(v: &mut Volume) -> Result<&mut Partition, OpError> {
    v.partition.as_mut().ok_or_else(|| OpError::Invalid("not a partition".into()))
}

/// How long the fake pretends an operation takes, in steps of its job.
pub(crate) fn job_of(op: &Op) -> Option<(&'static str, u32)> {
    match op {
        Op::Format { spec, .. } if spec.erase == Erase::Zeros => Some(("format-erase", 40)),
        Op::Format { .. } => Some(("format-mkfs", 8)),
        Op::CreateTable { erase: Erase::Zeros, .. } => Some(("format-erase", 40)),
        Op::CreatePartition { format: Some(_), .. } => Some(("format-mkfs", 8)),
        Op::Check { .. } => Some(("filesystem-check", 12)),
        Op::Repair { .. } => Some(("filesystem-repair", 16)),
        Op::ResizePartition { .. } => Some(("filesystem-resize", 12)),
        Op::SelfTest { test: SelfTestKind::Short, .. } => Some(("ata-smart-selftest", 20)),
        Op::SelfTest { test: SelfTestKind::Extended, .. } => Some(("ata-smart-selftest", 60)),
        Op::Image(i) => super::image::job(i),
        _ => None,
    }
}
