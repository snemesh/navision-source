// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the window shows: the sidebar's rows (drives inside, drives outside,
//! attached images), the one chosen, the piece of its bar chosen and,
//! under an LVM or LUKS partition, the volume chosen inside it. The choice
//! is kept by identity, so a new snapshot keeps it where the disks still
//! have it.

use nova_disks::{drive_segments, Connection, Drive, ObjectId, Piece, Segment, Snapshot, Volume};

/// A sidebar row.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Target {
    Drive(ObjectId),
    /// An attached image, by its loop device.
    Image(ObjectId),
}

/// Which group of the sidebar a row is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Internal,
    External,
    Images,
}

/// Attached disk images (loop devices with a file behind them), each as a
/// drive with its partitions, so the bar and the card show them as they
/// show disks.
pub fn images(snap: &Snapshot) -> Vec<Drive> {
    super::images::drives(snap)
}

fn external(d: &Drive) -> bool {
    d.removable || matches!(d.connection, Connection::Usb | Connection::Card)
}

/// The sidebar's rows in order, with their groups.
pub fn rows(snap: &Snapshot, images: &[Drive]) -> Vec<(Group, Target)> {
    let drives = |ext: bool, g: Group| snap.drives.iter().filter(move |d| external(d) == ext).map(move |d| (g, Target::Drive(d.id.clone())));
    drives(false, Group::Internal).chain(drives(true, Group::External)).chain(images.iter().map(|d| (Group::Images, Target::Image(d.id.clone())))).collect()
}

/// A piece of the bar by identity: a partition by its volume, free space by
/// where it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Key {
    Part(ObjectId),
    Free(u64),
}

/// The choice.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Selection {
    pub target: Option<Target>,
    piece: Option<Key>,
    holder: Option<ObjectId>,
}

/// The bar's pieces: partitions and free space, the logical partitions of
/// an MBR extended one in its place.
pub fn pieces(d: &Drive) -> Vec<Segment> {
    drive_segments(d).into_iter().flat_map(|s| if s.inner.is_empty() { vec![s] } else { s.inner }).collect()
}

/// What the main pane shows.
#[derive(Debug)]
pub struct Shown<'a> {
    pub drive: &'a Drive,
    pub image: bool,
    pub segments: Vec<Segment>,
    /// The chosen piece, an index into `segments`.
    pub seg: Option<usize>,
    /// What is built on the chosen partition (LVM volumes, LUKS cleartext).
    pub holders: Vec<&'a Volume>,
    pub holder: Option<usize>,
}

impl<'a> Shown<'a> {
    /// The chosen partition, if a partition is chosen.
    pub fn part(&self) -> Option<&'a Volume> {
        match self.segments.get(self.seg?)?.piece {
            Piece::Part(i) => self.drive.volumes.get(i),
            Piece::Free | Piece::Unallocated => None,
        }
    }

    /// The chosen free space or unallocated disk.
    pub fn free(&self) -> Option<&Segment> {
        self.segments.get(self.seg?).filter(|s| !matches!(s.piece, Piece::Part(_)))
    }

    /// The volume the card is about: the one chosen inside the partition
    /// (and what is built on it), else the partition's own filesystem.
    pub fn volume(&self, snap: &'a Snapshot) -> Option<&'a Volume> {
        match self.holder.and_then(|h| self.holders.get(h)) {
            Some(h) => Some(super::names::inner(snap, h)),
            None => self.part().map(|p| super::names::inner(snap, p)),
        }
    }
}

fn key_of(d: &Drive, s: &Segment) -> Key {
    match s.piece {
        Piece::Part(i) => Key::Part(d.volumes[i].id.clone()),
        Piece::Free | Piece::Unallocated => Key::Free(s.offset),
    }
}

impl Selection {
    fn drive<'a>(&self, snap: &'a Snapshot, images: &'a [Drive]) -> Option<(&'a Drive, bool)> {
        match self.target.as_ref()? {
            Target::Drive(id) => snap.drive(id).map(|d| (d, false)),
            Target::Image(id) => images.iter().find(|d| &d.id == id).map(|d| (d, true)),
        }
    }

    /// Choose `target` and its default piece: the last partition, as a
    /// new disk's last partition is usually the one in use.
    pub fn choose(&mut self, target: Target) {
        if self.target.as_ref() != Some(&target) {
            *self = Selection { target: Some(target), piece: None, holder: None };
        }
    }

    /// The row `delta` rows away from the chosen one, kept in the list.
    pub fn step_target(&mut self, rows: &[(Group, Target)], delta: isize) {
        let at = rows.iter().position(|(_, t)| Some(t) == self.target.as_ref()).unwrap_or(0) as isize;
        if let Some((_, t)) = rows.get((at + delta).clamp(0, rows.len() as isize - 1) as usize) {
            self.choose(t.clone());
        }
    }

    /// Choose piece `i` of the shown bar.
    pub fn choose_piece(&mut self, shown: &Shown, i: usize) {
        if let Some(s) = shown.segments.get(i) {
            self.piece = Some(key_of(shown.drive, s));
            self.holder = None;
        }
    }

    /// The piece `delta` pieces away from the chosen one.
    pub fn step_piece(&mut self, shown: &Shown, delta: isize) {
        let n = shown.segments.len() as isize;
        if n > 0 {
            let at = shown.seg.unwrap_or(0) as isize;
            self.choose_piece(shown, (at + delta).clamp(0, n - 1) as usize);
        }
    }

    /// Choose the `i`-th volume built on the chosen partition.
    pub fn choose_holder(&mut self, shown: &Shown, i: usize) {
        if let Some(v) = shown.holders.get(i) {
            self.holder = Some(v.id.clone());
        }
    }

    /// What to show of `snap`: the chosen target (the first row when it
    /// is gone), its piece (the default when that is gone) and the volume
    /// chosen inside it. Fixes the choice to match.
    pub fn show<'a>(&mut self, snap: &'a Snapshot, images: &'a [Drive]) -> Option<Shown<'a>> {
        if self.drive(snap, images).is_none() {
            self.target = None;
            if let Some((_, first)) = rows(snap, images).into_iter().next() {
                self.choose(first);
            }
        }
        let (drive, image) = self.drive(snap, images)?;
        let segments = pieces(drive);
        let found = self.piece.as_ref().and_then(|k| segments.iter().position(|s| &key_of(drive, s) == k));
        let seg = found.or_else(|| segments.iter().rposition(|s| matches!(s.piece, Piece::Part(_)))).or((!segments.is_empty()).then_some(0));
        if found.is_none() {
            self.piece = seg.map(|i| key_of(drive, &segments[i]));
        }
        let part = seg.and_then(|i| match segments[i].piece {
            Piece::Part(p) => drive.volumes.get(p),
            _ => None,
        });
        let holders: Vec<&Volume> = part.map(|p| p.holders.iter().filter_map(|h| snap.volume(h)).collect()).unwrap_or_default();
        let holder = self.holder.as_ref().and_then(|id| holders.iter().position(|v| &v.id == id)).or((!holders.is_empty()).then_some(0));
        self.holder = holder.map(|i| holders[i].id.clone());
        Some(Shown { drive, image, segments, seg, holders, holder })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_disks::fake::server;

    #[test]
    fn the_first_drive_and_its_last_partition_come_first() {
        let s = server();
        let mut sel = Selection::default();
        let shown = sel.show(&s, &[]).unwrap();
        assert_eq!(shown.drive.device, "/dev/nvme0n1");
        assert_eq!(shown.part().unwrap().device, "/dev/nvme0n1p3");
        assert_eq!(shown.holders.len(), 1, "the root LV on the LVM partition");
        assert_eq!(shown.volume(&s).unwrap().preferred, "/dev/ubuntu-vg/ubuntu-lv");
    }

    #[test]
    fn arrows_walk_rows_and_pieces_and_stop_at_the_ends() {
        let s = server();
        let rows = rows(&s, &[]);
        assert_eq!(rows.len(), 4);
        let mut sel = Selection::default();
        sel.show(&s, &[]);
        sel.step_target(&rows, -1);
        assert_eq!(sel.target, Some(rows[0].1.clone()), "stays at the top");
        sel.step_target(&rows, 3);
        let shown = sel.show(&s, &[]).unwrap();
        assert!(shown.drive.is_empty() && shown.part().is_none() && shown.free().is_some(), "the empty WD shows its unallocated space");
        sel.step_target(&rows, -3);
        let shown = sel.show(&s, &[]).unwrap();
        sel.step_piece(&shown, -1);
        let shown = sel.show(&s, &[]).unwrap();
        assert_eq!(shown.part().unwrap().device, "/dev/nvme0n1p2");
        assert!(shown.holders.is_empty() && shown.volume(&s).unwrap().device == "/dev/nvme0n1p2");
        sel.step_piece(&shown, -5);
        assert_eq!(sel.show(&s, &[]).unwrap().seg, Some(0));
    }

    #[test]
    fn a_new_snapshot_keeps_the_choice_or_falls_back() {
        let mut s = server();
        let mut sel = Selection::default();
        sel.choose(Target::Drive(s.drives[2].id.clone()));
        let shown = sel.show(&s, &[]).unwrap();
        sel.choose_piece(&shown, 0);
        assert_eq!(sel.show(&s, &[]).unwrap().part().unwrap().device, "/dev/sdb1");
        s.drives[2].volumes.remove(0);
        assert_eq!(sel.show(&s, &[]).unwrap().part().unwrap().device, "/dev/sdb2", "gone: the default piece");
        s.drives.remove(2);
        assert_eq!(sel.show(&s, &[]).unwrap().drive.device, "/dev/nvme0n1", "drive gone: the first row");
    }

    #[test]
    fn attached_images_are_rows_of_their_own() {
        let mut s = server();
        let mut iso = s.others[1].clone();
        iso.hidden = false;
        iso.loop_file = Some("/home/u/Загрузки/ubuntu.iso".into());
        s.others.push(iso);
        let imgs = images(&s);
        assert_eq!(imgs.len(), 1);
        assert_eq!(imgs[0].model, "ubuntu.iso");
        let rows = rows(&s, &imgs);
        assert_eq!(rows.last().map(|r| r.0), Some(Group::Images));
        let mut sel = Selection::default();
        sel.choose(rows.last().unwrap().1.clone());
        let shown = sel.show(&s, &imgs).unwrap();
        assert!(shown.image && shown.part().is_some(), "its one volume fills the bar");
    }
}
