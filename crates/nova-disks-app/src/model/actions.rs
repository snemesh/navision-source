// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which actions the window offers for a volume and a drive, and which of
//! them are dead: what the running system stands on is never formatted,
//! unmounted or resized here (the model's [`Op::danger`] says so, not a
//! list of devices), and what Linux cannot read is not mounted or checked.

use super::names;
use nova_disks::{Content, Danger, Drive, ObjectId, Op, SelfTestKind, Snapshot, TableKind, Volume};

/// Filesystems udisks can check and repair.
const CHECKABLE: [&str; 8] = ["ext2", "ext3", "ext4", "vfat", "exfat", "ntfs", "xfs", "btrfs"];
/// Filesystems Linux cannot mount without a driver of a third party.
const FOREIGN: [&str; 2] = ["apfs", "refs"];

/// The mount button: which one it is and whether it works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mount {
    Mount(bool),
    Unmount(bool),
}

/// The volume card's actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub mount: Mount,
    pub check: bool,
    pub format: bool,
    pub resize: bool,
    /// It has a label or a GPT partition name to change.
    pub rename: bool,
    /// Where it is mounted: «Открыть» and Помощник's question go there.
    pub open: Option<String>,
    /// The running system works from it.
    pub system: bool,
    /// What else the card should say about it (a Mac volume).
    pub note: Option<&'static str>,
}

fn allowed(op: &Op, snap: &Snapshot) -> bool {
    op.danger(snap) != Danger::System
}

/// The actions for `vol` (the filesystem the card shows), which lies in
/// partition `part` (the same volume, or what it is built on).
pub fn card(snap: &Snapshot, part: &Volume, vol: &Volume) -> Card {
    let kind = names::content_kind(vol);
    let fs = matches!(vol.content, Content::Filesystem { .. });
    let foreign = FOREIGN.contains(&kind.as_str());
    let mount = if vol.is_mounted() {
        Mount::Unmount(allowed(&Op::Unmount { volume: vol.id.clone() }, snap))
    } else {
        Mount::Mount(matches!(vol.content, Content::Filesystem { mountable: true, .. }) && !foreign)
    };
    let resizable = snap.filesystems.iter().any(|f| f.kind == kind && f.resize.any());
    let labelled = fs && nova_disks::op::label::limit(&kind).is_some();
    Card {
        mount,
        check: fs && CHECKABLE.contains(&kind.as_str()),
        format: !part.read_only && allowed(&Op::Format { volume: part.id.clone(), spec: nova_disks::FormatSpec::new("ext4", "") }, snap),
        resize: part.partition.is_some() && !part.read_only && resizable && allowed(&Op::ResizePartition { volume: part.id.clone(), size: part.size }, snap),
        rename: !part.read_only && (labelled || gpt(snap, part)),
        open: vol.mount_points.first().cloned(),
        system: vol.system || part.system,
        note: if foreign {
            Some("Том macOS: Linux читает APFS только через сторонний драйвер.")
        } else if part.read_only {
            Some("Только для чтения: форматировать и менять размер нельзя.")
        } else {
            None
        },
    }
}

/// Whether `part` is a partition of a GPT table: it has a name to change.
pub fn gpt(snap: &Snapshot, part: &Volume) -> bool {
    part.partition.as_ref().and_then(|p| snap.drive_by_block(&p.table)).is_some_and(|d| d.table == Some(TableKind::Gpt))
}

/// An item of the drive's «⋯» menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuItem {
    /// NovaOS's own name for the drive.
    RenameDrive,
    FormatDisk,
    MakeImage,
    Restore,
    Bench,
    Smart,
    SelfTest,
    Eject,
    PowerOff,
    /// An image of the chosen partition, one written over it.
    PartImage,
    PartRestore,
    /// Take an attached image away.
    Detach,
}

/// One line of the menu: the item, whether it works, a note at its right.
pub type Line = (MenuItem, bool, &'static str);

/// The drive menu in groups; `image`: the drive is an attached image.
pub fn menu(snap: &Snapshot, d: &Drive, image: bool) -> Vec<Vec<Line>> {
    let table = allowed(&Op::CreateTable { drive: d.id.clone(), kind: TableKind::Gpt, erase: Default::default() }, snap);
    let mut disk = if image { Vec::new() } else { vec![(MenuItem::RenameDrive, true, "")] };
    disk.push((MenuItem::FormatDisk, table && !image, if image { "образ" } else if table { "" } else { "системный" }));
    if !image {
        disk.push((MenuItem::MakeImage, true, ""));
        disk.push((MenuItem::Restore, table, ""));
    }
    let mut health = vec![(MenuItem::Bench, !image, if image { "образ" } else { "" })];
    if !image {
        let smart = d.health.is_some();
        let why = match d.smart {
            _ if smart => "",
            nova_disks::Smart::Unsupported => "не виден",
            nova_disks::Smart::Disabled => "выключен",
            nova_disks::Smart::NotRead => "не считан",
            _ => "нет",
        };
        health.push((MenuItem::Smart, smart, why));
        if smart {
            let running = d.health.as_ref().is_some_and(|h| h.self_test.status == "inprogress");
            health.push((MenuItem::SelfTest, !running, if running { "идёт" } else { "" }));
        }
    }
    let mut power = Vec::new();
    if image {
        power.push((MenuItem::Detach, true, ""));
    }
    if d.ejectable {
        power.push((MenuItem::Eject, allowed(&Op::Eject { drive: d.id.clone() }, snap), ""));
    }
    if !image {
        let off = d.can_power_off && allowed(&Op::PowerOff { drive: d.id.clone() }, snap);
        // The other slots of a card reader lose power with it (udisks
        // `SiblingId`; GNOME Disks asks about «the drives»): the menu says so.
        let note = if !d.can_power_off {
            "внутренний"
        } else if snap.siblings(d).next().is_some() {
            "и соседние"
        } else {
            ""
        };
        power.push((MenuItem::PowerOff, off, note));
    }
    [disk, health, power].into_iter().filter(|g| !g.is_empty()).collect()
}

/// The self-test the menu starts.
pub fn self_test(d: &Drive) -> Op {
    Op::SelfTest { drive: d.id.clone(), test: SelfTestKind::Short }
}

/// The job running on any of `ids`, the newest first.
pub fn job<'a>(snap: &'a Snapshot, ids: &[&ObjectId]) -> Option<&'a nova_disks::Job> {
    snap.jobs.iter().rev().find(|j| j.objects.iter().any(|o| ids.contains(&o)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_disks::fake::server;

    #[test]
    fn the_system_volume_can_only_be_checked() {
        let s = server();
        let pv = &s.drives[0].volumes[2];
        let root = names::inner(&s, pv);
        let c = card(&s, pv, root);
        assert_eq!(c.mount, Mount::Unmount(false));
        assert!(c.check && !c.format && !c.resize && c.system);
        assert!(c.rename, "a label is harmless where fstab names it by UUID; the sheet checks");
        assert_eq!(c.open.as_deref(), Some("/"));
        let boot = &s.drives[0].volumes[1];
        assert!(!card(&s, boot, boot).format, "/boot too");
    }

    #[test]
    fn a_data_volume_can_do_everything() {
        let s = server();
        let data = &s.drives[1].volumes[0];
        let c = card(&s, data, data);
        assert_eq!(c.mount, Mount::Unmount(true));
        assert!(c.check && c.format && c.resize && c.rename && !c.system && c.note.is_none());
    }

    #[test]
    fn a_mac_volume_is_only_formatted() {
        let s = server();
        let apfs = &s.drives[2].volumes[1];
        let c = card(&s, apfs, apfs);
        assert_eq!(c.mount, Mount::Mount(false));
        assert!(!c.check && c.format && !c.resize && c.note.is_some());
        assert!(c.rename, "no label for APFS, but a GPT partition name");
        let efi = &s.drives[2].volumes[0];
        assert_eq!(card(&s, efi, efi).mount, Mount::Mount(true));
    }

    #[test]
    fn a_running_self_test_is_not_started_again() {
        let mut s = server();
        assert!(menu(&s, &s.drives[0], false)[1].contains(&(MenuItem::SelfTest, true, "")));
        s.drives[0].health.as_mut().unwrap().self_test.status = "inprogress".into();
        assert!(menu(&s, &s.drives[0], false)[1].contains(&(MenuItem::SelfTest, false, "идёт")));
    }

    #[test]
    fn the_system_drive_menu_refuses_to_format_it() {
        let s = server();
        let m = menu(&s, &s.drives[0], false);
        assert_eq!(m[0][0], (MenuItem::RenameDrive, true, ""), "even the system drive takes a name");
        assert_eq!(m[0][1], (MenuItem::FormatDisk, false, "системный"));
        assert!(m[0].contains(&(MenuItem::Restore, false, "")));
        assert!(m[1].contains(&(MenuItem::Smart, true, "")));
        assert_eq!(m[2], vec![(MenuItem::PowerOff, false, "внутренний")]);
        let wd = menu(&s, &s.drives[3], false);
        assert_eq!(wd[0][1], (MenuItem::FormatDisk, true, ""));
        let img = menu(&s, &s.drives[3], true);
        assert_eq!(img, vec![vec![(MenuItem::FormatDisk, false, "образ")], vec![(MenuItem::Bench, false, "образ")], vec![(MenuItem::Detach, true, "")]], "dead, and saying why");
    }

    #[test]
    fn powering_off_a_card_reader_slot_says_the_others_go_too() {
        let mut s = server();
        s.drives[2].can_power_off = true;
        assert!(menu(&s, &s.drives[2], false).last().unwrap().contains(&(MenuItem::PowerOff, true, "")));
        let mut slot = s.drives[3].clone();
        s.drives[2].sibling = "reader".into();
        slot.sibling = "reader".into();
        s.drives[3] = slot;
        assert!(menu(&s, &s.drives[2], false).last().unwrap().contains(&(MenuItem::PowerOff, true, "и соседние")));
    }

    #[test]
    fn a_read_only_image_is_not_formatted_or_resized() {
        let s = server();
        let mut part = s.drives[1].volumes[0].clone();
        part.read_only = true;
        let c = card(&s, &part, &part);
        assert!(!c.format && !c.resize, "{c:?}");
        assert!(c.note.is_some_and(|n| n.contains("Только для чтения")));
    }
}
