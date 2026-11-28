// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the window does for names: opens the rename sheets (asking for
//! /etc/fstab and /etc/crypttab off its thread), takes them in, names
//! drives in NovaOS and keeps those names, and lets a rename touch the
//! system only where those files do not find it by the old name.

use super::DisksWindow;
use crate::sheet::{RenameSheet, Sheet};
use nova_disks::tabs::Tabs;
use nova_disks::{Danger, ObjectId, Op};

impl DisksWindow {
    /// «Переименовать…» and a double click on the volume's name.
    pub(super) fn rename_volume(&mut self) {
        let chosen = self.chosen();
        let (Some(part), Some(vol)) = (chosen.part, chosen.vol) else { return };
        if !crate::model::actions::card(&self.session.snap, &part, &vol).rename {
            return self.session.toasts.why(crate::model::why::card(&self.session.snap, &part, &vol, crate::model::why::CardButton::Rename), std::time::Instant::now());
        }
        let mut sheet = RenameSheet::volume(&self.session.snap, &part, &vol);
        sheet.tabs = self.tabs.clone();
        self.open_sheet(Sheet::Rename(sheet));
        // Read again each time: someone may have edited them meanwhile.
        self.files.tabs();
    }

    /// «Переименовать диск…».
    pub(super) fn rename_drive(&mut self, drive: &ObjectId) {
        let snap = self.session.snap.clone();
        let Some(d) = snap.drive(drive) else { return };
        let now = self.session.aliases.display(d);
        self.open_sheet(Sheet::Rename(RenameSheet::drive(d, &now)));
    }

    /// /etc/fstab and /etc/crypttab came in.
    pub(super) fn tabs_in(&mut self, tabs: Tabs) {
        if let Some(Sheet::Rename(r)) = self.sheet.as_mut() {
            r.tabs = Some(tabs.clone());
        }
        self.tabs = Some(tabs);
    }

    /// Call `drive` `name` in NovaOS, and keep it.
    pub(super) fn name_drive(&mut self, drive: &ObjectId, name: &str) {
        let snap = self.session.snap.clone();
        let Some(d) = snap.drive(drive) else { return };
        if self.session.aliases.set(d, name) {
            self.names.save(&self.session.aliases);
            let now = self.session.aliases.display(d);
            self.say(format!("Диск теперь называется «{now}»"));
        }
    }

    /// The names loaded at start; whether they came now.
    pub(super) fn names_in(&mut self) -> bool {
        match self.names.pump() {
            Some(a) => {
                self.session.aliases = a;
                true
            }
            None => false,
        }
    }

    /// Whether `op` may run although it touches the system: only a label
    /// or a partition name, with /etc/fstab and /etc/crypttab read and not
    /// finding anything by the old name or the new one.
    pub(super) fn allowed(&self, op: &Op) -> bool {
        let snap = &self.session.snap;
        if op.danger(snap) != Danger::System {
            return true;
        }
        matches!(op, Op::SetLabel { .. } | Op::SetPartitionName { .. }) && self.tabs.as_ref().is_some_and(|t| t.blocks(op, snap).is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::super::act::tests::{settle, window};
    use crate::model::actions::MenuItem;
    use crate::model::Target;
    use crate::sheet::{FieldId, Fields, Sheet};
    use crate::ui::Act;
    use nova_app::Cx;
    use nova_disks::tabs::Tabs;
    use nova_disks::Op;

    #[test]
    fn a_double_click_renames_the_seagate_and_its_partition() {
        let mut w = window();
        let mut cx = Cx::default();
        let sea = w.session.snap.drives[1].clone();
        let id = sea.volumes[0].id.clone();
        w.act(&mut cx, Act::Row(Target::Drive(sea.id.clone())));
        w.press(&mut cx, Act::Title, (0.0, 0.0), 1, false);
        assert!(!w.sheet_open, "one click only chooses");
        w.press(&mut cx, Act::Title, (0.0, 0.0), 2, false);
        let Some(Sheet::Rename(_)) = &w.sheet else { panic!("the sheet") };
        settle(&mut w, |w| matches!(&w.sheet, Some(Sheet::Rename(r)) if r.tabs.is_some()));
        assert!(w.type_in("Архив"));
        if let Some(Sheet::Rename(r)) = w.live_sheet() {
            r.set_focus(FieldId::PartName);
            r.field_mut(FieldId::PartName).select_all();
        }
        assert!(w.type_in("Склад"));
        w.act(&mut cx, Act::SheetNext);
        assert!(!w.sheet_open);
        settle(&mut w, |w| w.session.snap.volume(&id).is_some_and(|v| v.label == "Архив" && v.partition.as_ref().unwrap().name == "Склад"));
        let v = w.session.snap.volume(&id).unwrap();
        assert_eq!((v.label.as_str(), v.partition.as_ref().unwrap().name.as_str()), ("Архив", "Склад"));
    }

    #[test]
    fn the_system_is_renamed_only_where_fstab_does_not_find_it_by_label() {
        let mut w = window();
        let root = w.session.snap.others.iter().find(|v| v.mount_points.first().map(String::as_str) == Some("/")).unwrap().id.clone();
        let op = Op::SetLabel { volume: root, label: "ubuntu".into() };
        w.tabs = None;
        assert!(!w.allowed(&op), "not before fstab is read");
        w.tabs = Some(Tabs::parse("/dev/disk/by-id/dm-uuid-LVM-x / ext4 defaults 0 1\n", ""));
        assert!(w.allowed(&op), "fstab names / by its id: the label is free");
        let format = Op::Format { volume: w.session.snap.drives[0].volumes[1].id.clone(), spec: nova_disks::FormatSpec::new("ext4", "") };
        assert!(!w.allowed(&format), "only names");
        w.tabs = Some(Tabs::parse("LABEL=ubuntu / ext4 defaults 0 1\n", ""));
        assert!(!w.allowed(&op), "the new label is fstab's for /");
    }

    #[test]
    fn a_drive_takes_a_name_of_novaos_and_gives_it_back() {
        let mut w = window();
        let mut cx = Cx::default();
        let wd = w.session.snap.drives[3].clone();
        w.act(&mut cx, Act::Row(Target::Drive(wd.id.clone())));
        w.act(&mut cx, Act::Menu(MenuItem::RenameDrive));
        let Some(Sheet::Rename(r)) = &w.sheet else { panic!("the sheet") };
        assert_eq!(r.label.text(), "WD Black SN7100 2TB");
        assert!(w.type_in("Игры"));
        w.act(&mut cx, Act::SheetNext);
        assert_eq!(w.session.aliases.display(&wd), "Игры");
        assert_eq!(w.session.toasts.last().unwrap().text, "Диск теперь называется «Игры»");
        w.act(&mut cx, Act::Menu(MenuItem::RenameDrive));
        assert!(w.type_in(" "));
        w.act(&mut cx, Act::SheetNext);
        assert_eq!(w.session.aliases.display(&wd), "WD Black SN7100 2TB", "empty: the hardware's name again");
    }
}
