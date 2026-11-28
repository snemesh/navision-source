// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Disk images as the window shows them: an attached image (a loop device
//! with a file behind it) as a drive of its own with its partitions, and
//! the partition's lines of the «⋯» menu (an image of it, restoring one).

use super::actions::{Line, MenuItem};
use nova_disks::{Danger, Drive, ImageOp, Op, Snapshot, TableKind, Volume};

/// The table a loop device's partitions say it has: GPT type GUIDs, or MBR
/// codes.
fn table_of(parts: &[Volume]) -> TableKind {
    let mbr = parts.iter().filter_map(|p| p.partition.as_ref()).all(|p| p.kind.starts_with("0x"));
    if mbr { TableKind::Dos } else { TableKind::Gpt }
}

/// Attached images, each as a removable drive named after its file: its
/// partitions when it has a table, else its one volume.
pub fn drives(snap: &Snapshot) -> Vec<Drive> {
    snap.visible_others()
        .filter(|v| v.loop_file.is_some())
        .map(|v| {
            let file = v.loop_file.clone().unwrap_or_default();
            let mut parts: Vec<Volume> = snap.others.iter().filter(|p| p.table() == Some(&v.id)).cloned().collect();
            parts.sort_by_key(|p| p.partition.as_ref().map_or(0, |p| p.offset));
            let table = (!parts.is_empty()).then(|| table_of(&parts));
            Drive {
                id: v.id.clone(),
                block: v.id.clone(),
                device: v.device.clone(),
                model: file.rsplit('/').next().unwrap_or(&file).to_string(),
                serial: nova_paths::xdg::tilde(&file),
                size: v.size,
                removable: true,
                table,
                volumes: if parts.is_empty() { vec![v.clone()] } else { parts },
                ..Drive::default()
            }
        })
        .collect()
}

/// The menu's lines for partition `part` of a drive (not of an image): an
/// image of it, and one written over it unless the system stands on it.
pub fn part_lines(snap: &Snapshot, part: &Volume, image: bool) -> Vec<Line> {
    if image || part.partition.is_none() {
        return Vec::new();
    }
    let restore = Op::Image(ImageOp::Restore { target: part.id.clone(), file: String::new() });
    let live = restore.danger(snap) != Danger::System;
    vec![(MenuItem::PartImage, true, ""), (MenuItem::PartRestore, live, if live { "" } else { "системный" })]
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_disks::fake::server;
    use nova_disks::{ObjectId, Partition};

    fn attached(s: &mut Snapshot, parts: &[(&str, u64, &str)]) -> ObjectId {
        let lp = ObjectId::new("loop20");
        let whole = Volume { id: lp.clone(), device: "/dev/loop20".into(), size: 8 << 30, loop_file: Some("/home/u/Образы/mac.img".into()), ..Volume::default() };
        s.others.push(whole);
        for (i, (name, offset, kind)) in parts.iter().enumerate() {
            let p = Partition { number: i as u32 + 1, offset: *offset, size: 1 << 30, kind: kind.to_string(), table: lp.clone(), ..Partition::default() };
            s.others.push(Volume { id: ObjectId::new(*name), partition: Some(p), ..Volume::default() });
        }
        lp
    }

    #[test]
    fn an_image_with_partitions_is_a_drive_with_a_table() {
        let mut s = server();
        let lp = attached(&mut s, &[("loop20p2", 2 << 30, "0fc63daf-8483-4772-8e79-3d69d8477de4"), ("loop20p1", 1 << 20, "c12a7328-f81f-11d2-ba4b-00a0c93ec93b")]);
        let d = drives(&s);
        assert_eq!(d.len(), 1, "partitions are not rows of their own");
        assert_eq!((d[0].id.clone(), d[0].model.as_str(), d[0].table.clone()), (lp, "mac.img", Some(TableKind::Gpt)));
        assert_eq!(d[0].volumes.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["loop20p1", "loop20p2"]);
        let segs = crate::model::select::pieces(&d[0]);
        assert!(segs.iter().filter(|s| matches!(s.piece, nova_disks::Piece::Part(_))).count() == 2);
    }

    #[test]
    fn mbr_and_bare_images() {
        let mut s = server();
        attached(&mut s, &[("loop20p1", 1 << 20, "0x83")]);
        assert_eq!(drives(&s)[0].table, Some(TableKind::Dos));
        let mut bare = server();
        attached(&mut bare, &[]);
        let d = drives(&bare);
        assert!(d[0].table.is_none() && d[0].volumes.len() == 1 && d[0].volumes[0].id.as_str() == "loop20");
        assert!(d[0].serial.ends_with("/Образы/mac.img"), "the file, ~ for the home");
        // A read-only image is never formatted.
        let mut ro = d[0].volumes[0].clone();
        ro.read_only = true;
        assert!(!crate::model::actions::card(&bare, &ro, &ro).format);
        assert!(crate::model::actions::card(&bare, &d[0].volumes[0], &d[0].volumes[0]).format);
    }

    #[test]
    fn partitions_of_the_system_drive_are_imaged_not_restored() {
        let s = server();
        let boot = &s.drives[0].volumes[1];
        assert_eq!(part_lines(&s, boot, false), [(MenuItem::PartImage, true, ""), (MenuItem::PartRestore, false, "системный")]);
        let data = &s.drives[1].volumes[0];
        assert_eq!(part_lines(&s, data, false)[1], (MenuItem::PartRestore, true, ""));
        assert!(part_lines(&s, data, true).is_empty(), "not inside an image");
    }
}
