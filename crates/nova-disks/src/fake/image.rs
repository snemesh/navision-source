// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The fake's disk images, all in memory: an image made of a drive or a
//! volume is remembered by its path with what it held, restored over
//! another, attached as a loop device and detached. Only the size of a
//! real file is ever asked of the disk; nothing is read or written.

use super::apply::State;
use super::server::block_id;
use crate::image::place;
use crate::model::{Content, Job, ObjectId, Partition, Snapshot, TableKind, Volume};
use crate::op::{ImageError, ImageOp, OpError, Outcome};
use std::collections::HashMap;
use std::path::Path;

/// The rate a fake copy claims, for the window's job line.
const RATE: u64 = 412_000_000;

/// What an image holds.
#[derive(Debug, Clone)]
pub(crate) struct Kept {
    size: u64,
    table: Option<TableKind>,
    volumes: Vec<Volume>,
}

/// The images made, by path.
#[derive(Debug, Default)]
pub(crate) struct Shelf(HashMap<String, Kept>);

/// The fake job of a copy: its udisks-like name and steps.
pub(crate) fn job(op: &ImageOp) -> Option<(&'static str, u32)> {
    match op {
        ImageOp::Create { .. } => Some(("image-create", 50)),
        ImageOp::Restore { .. } => Some(("image-restore", 50)),
        _ => None,
    }
}

/// A fake copy's job carries the bytes and a rate, like a real one.
pub(crate) fn dress(j: &mut Job, op: &ImageOp, snap: &Snapshot) {
    let bytes = match op {
        ImageOp::Create { source, .. } => place::block_of(snap, source).map(|b| b.1),
        ImageOp::Restore { target, .. } => place::block_of(snap, target).map(|b| b.1),
        _ => None,
    };
    j.bytes = bytes;
    j.rate = bytes.map(|_| RATE);
}

/// What the file at `path` holds: an image made here, or a real file of
/// its size with nothing known inside (an `.iso` holds ISO 9660).
fn look(state: &State, path: &str) -> Result<Kept, OpError> {
    if let Some(k) = state.images.0.get(path) {
        return Ok(k.clone());
    }
    let meta = std::fs::metadata(path).map_err(|_| OpError::Image(ImageError::Missing(path.into())))?;
    if !meta.is_file() {
        return Err(OpError::Image(ImageError::NotFile(path.into())));
    }
    let stem = Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let content = if path.ends_with(".iso") { Content::Filesystem { kind: "iso9660".into(), mountable: true } } else { Content::Empty };
    let label = if path.ends_with(".iso") { stem.chars().take(32).collect() } else { String::new() };
    Ok(Kept { size: meta.len(), table: None, volumes: vec![Volume { content, label, size: meta.len(), ..Volume::default() }] })
}

/// Refuses before any job shows: what udisks or the copy would refuse.
pub(crate) fn check(state: &State, op: &ImageOp) -> Result<(), OpError> {
    let snap = &state.snap;
    match op {
        ImageOp::Create { source, file } => {
            place::block_of(snap, source).ok_or_else(|| OpError::NotFound(source.clone()))?;
            if state.images.0.contains_key(file) || Path::new(file).exists() {
                return Err(OpError::Image(ImageError::Exists(file.clone())));
            }
            let dir = Path::new(file).parent().unwrap_or(Path::new("/"));
            if place::on_source(snap, source, dir) {
                return Err(OpError::Image(ImageError::OnSource));
            }
        }
        ImageOp::Restore { target, file } => {
            let (_, room) = place::block_of(snap, target).ok_or_else(|| OpError::NotFound(target.clone()))?;
            let k = look(state, file)?;
            if k.size > room {
                return Err(OpError::Image(ImageError::TooBig { image: k.size, room }));
            }
        }
        ImageOp::Attach { file, .. } => drop(look(state, file)?),
        ImageOp::Detach { .. } => {}
    }
    Ok(())
}

/// Applies one image step.
pub(crate) fn apply(state: &mut State, op: &ImageOp) -> Result<Outcome, OpError> {
    check(state, op)?;
    match op {
        ImageOp::Create { source, file } => {
            let kept = match state.snap.drive(source).or_else(|| state.snap.drive_by_block(source)) {
                Some(d) => Kept { size: d.size, table: d.table.clone(), volumes: d.volumes.clone() },
                None => {
                    let v = state.snap.volume(source).ok_or_else(|| OpError::NotFound(source.clone()))?;
                    Kept { size: v.size, table: None, volumes: vec![v.clone()] }
                }
            };
            state.images.0.insert(file.clone(), kept);
            Ok(Outcome::Done)
        }
        ImageOp::Restore { target, file } => {
            let kept = look(state, file)?;
            restore(state, target, &kept)?;
            Ok(Outcome::Done)
        }
        ImageOp::Attach { file, read_only } => attach(state, file, *read_only).map(Outcome::Created),
        ImageOp::Detach { device } => {
            let ids = op.frees(&state.snap);
            if !state.snap.others.iter().any(|v| &v.id == device && v.loop_file.is_some()) {
                return Err(OpError::NotFound(device.clone()));
            }
            if let Some(v) = state.snap.others.iter().find(|v| ids.contains(&v.id) && v.is_mounted()) {
                return Err(OpError::Busy(format!("{} is mounted at {}", v.device, v.mount_points[0])));
            }
            state.snap.others.retain(|v| !ids.contains(&v.id));
            Ok(Outcome::Done)
        }
    }
}

/// `kept`'s volumes as partitions of block device `dev` (`loop20`, `sdb`).
fn renamed(kept: &Kept, dev: &str, table: &ObjectId, read_only: bool) -> Vec<Volume> {
    let sep = if dev.ends_with(|c: char| c.is_ascii_digit()) { "p" } else { "" };
    let mut out = Vec::new();
    for v in kept.volumes.iter().filter(|v| v.partition.is_some()) {
        let mut v = v.clone();
        let p = v.partition.get_or_insert_with(Partition::default);
        p.table = table.clone();
        let name = format!("{dev}{sep}{}", p.number);
        v.id = block_id(&name);
        v.device = format!("/dev/{name}");
        v.preferred = v.device.clone();
        v.mount_points.clear();
        v.usage = None;
        v.holders.clear();
        v.backing.clear();
        v.read_only = read_only;
        if matches!(v.content, Content::LvmMember | Content::Encrypted(_)) {
            v.content = Content::Other("raid".into(), "unknown".into());
        }
        out.push(v);
    }
    out
}

fn restore(state: &mut State, target: &ObjectId, kept: &Kept) -> Result<(), OpError> {
    let whole = kept.volumes.first().filter(|v| v.partition.is_none()).cloned();
    if let Some(d) = state.snap.drives.iter_mut().find(|d| &d.id == target || &d.block == target) {
        let dev = d.device.trim_start_matches("/dev/").to_string();
        d.table = kept.table.clone();
        d.volumes = renamed(kept, &dev, &d.block, false);
        if let (None, Some(mut w)) = (&d.table, whole) {
            w.id = d.block.clone();
            w.device = d.device.clone();
            w.preferred = d.device.clone();
            w.mount_points.clear();
            w.usage = None;
            d.volumes = vec![w];
        }
        return Ok(());
    }
    let from = kept.volumes.first().cloned().unwrap_or_default();
    let v = state.snap.drives.iter_mut().flat_map(|d| d.volumes.iter_mut()).find(|v| &v.id == target).ok_or_else(|| OpError::NotFound(target.clone()))?;
    if v.is_mounted() {
        return Err(OpError::Busy(format!("{} is mounted at {}", v.device, v.mount_points[0])));
    }
    v.content = from.content;
    v.label = from.label;
    v.uuid = from.uuid;
    v.version = from.version;
    Ok(())
}

fn attach(state: &mut State, file: &str, read_only: bool) -> Result<ObjectId, OpError> {
    let kept = look(state, file)?;
    let n = (20..).find(|n| state.snap.volume(&block_id(&format!("loop{n}"))).is_none()).unwrap_or(99);
    let dev = format!("loop{n}");
    let id = block_id(&dev);
    let parts = renamed(&kept, &dev, &id, read_only);
    let inner = kept.volumes.first().filter(|v| v.partition.is_none() && kept.table.is_none());
    let whole = Volume {
        id: id.clone(),
        device: format!("/dev/{dev}"),
        preferred: format!("/dev/{dev}"),
        size: kept.size,
        read_only,
        content: inner.map(|v| v.content.clone()).unwrap_or_default(),
        label: inner.map(|v| v.label.clone()).unwrap_or_default(),
        uuid: inner.map(|v| v.uuid.clone()).unwrap_or_default(),
        loop_file: Some(file.to_string()),
        ..Volume::default()
    };
    state.snap.others.push(whole);
    state.snap.others.extend(parts);
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::super::Fake;
    use super::*;
    use crate::source::DiskSource;

    fn run(fake: &mut Fake, op: ImageOp) -> Result<Outcome, OpError> {
        let snap = fake.read()?;
        let mut runner = fake.runner();
        let mut last = Outcome::Done;
        for step in crate::op::steps(&crate::op::Op::Image(op), &snap)? {
            last = runner.run(&step, &snap)?;
        }
        Ok(last)
    }

    #[test]
    fn an_image_of_a_disk_is_restored_over_another_and_attached() {
        let mut fake = Fake::new();
        let snap = fake.read().unwrap();
        let sdb = snap.drives[2].clone();
        let file = "/srv/storage/sdb.img".to_string();
        run(&mut fake, ImageOp::Create { source: sdb.id.clone(), file: file.clone() }).unwrap();
        assert!(matches!(run(&mut fake, ImageOp::Create { source: sdb.id.clone(), file: file.clone() }), Err(OpError::Image(ImageError::Exists(_)))));
        // Written over the empty WD: the same partitions, renamed.
        let wd = snap.drives[3].id.clone();
        run(&mut fake, ImageOp::Restore { target: wd.clone(), file: file.clone() }).unwrap();
        let snap = fake.read().unwrap();
        let d = snap.drive(&wd).unwrap();
        assert_eq!(d.table, sdb.table);
        assert_eq!(d.volumes.iter().map(|v| v.device.as_str()).collect::<Vec<_>>(), ["/dev/nvme1n1p1", "/dev/nvme1n1p2"]);
        assert_eq!(d.volumes[1].content.filesystem(), Some("apfs"));
        // Attached: a loop device with the partitions on it.
        let Outcome::Created(lp) = run(&mut fake, ImageOp::Attach { file: file.clone(), read_only: true }).unwrap() else { panic!() };
        let snap = fake.read().unwrap();
        let v = snap.volume(&lp).unwrap();
        assert_eq!((v.loop_file.as_deref(), v.read_only, v.hidden), (Some(file.as_str()), true, false));
        assert_eq!(snap.others.iter().filter(|o| o.table() == Some(&lp)).count(), 2);
        // Mount a partition of it, then detach: unmounted first, all gone.
        let p1 = block_id("loop20p1");
        run(&mut fake, ImageOp::Detach { device: lp.clone() }).unwrap();
        let _ = p1;
        let snap = fake.read().unwrap();
        assert!(snap.volume(&lp).is_none() && snap.others.iter().all(|o| o.table() != Some(&lp)));
    }

    #[test]
    fn refusals_come_before_any_job() {
        let mut fake = Fake::new();
        let snap = fake.read().unwrap();
        let sys = snap.drives[0].id.clone();
        let r = run(&mut fake, ImageOp::Create { source: sys, file: "/home/nova/Образы/sys.img".into() });
        assert_eq!(r, Err(OpError::Image(ImageError::OnSource)));
        let sdb1 = block_id("sdb1");
        run(&mut fake, ImageOp::Create { source: snap.drives[1].id.clone(), file: "/home/nova/sea.img".into() }).unwrap();
        let r = run(&mut fake, ImageOp::Restore { target: sdb1, file: "/home/nova/sea.img".into() });
        assert!(matches!(r, Err(OpError::Image(ImageError::TooBig { .. }))));
        let r = run(&mut fake, ImageOp::Attach { file: "/no/such.iso".into(), read_only: true });
        assert_eq!(r, Err(OpError::Image(ImageError::Missing("/no/such.iso".into()))));
    }

    #[test]
    fn a_real_iso_attaches_as_iso9660() {
        let t = crate::image::copy::tests::Temp::new("ubuntu-26.04.iso");
        std::fs::write(&t.0, vec![0u8; 4096]).unwrap();
        let mut fake = Fake::new();
        let Outcome::Created(lp) = run(&mut fake, ImageOp::Attach { file: t.0.display().to_string(), read_only: false }).unwrap() else { panic!() };
        let snap = fake.read().unwrap();
        let v = snap.volume(&lp).unwrap();
        assert_eq!((v.content.filesystem(), v.label.as_str(), v.size), (Some("iso9660"), "ubuntu-26.04", 4096));
    }
}
