// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The rename sheet, as GNOME Disks has it but in one place: a volume's
//! filesystem label and, on GPT, its partition name — each checked against
//! its limit as the user types ([`nova_disks::op::label`]) — or NovaOS's own
//! name for a drive. A rename the boot depends on is refused: /etc/fstab or
//! /etc/crypttab finding the volume by its label ([`Tabs`], read off the
//! window's thread), or a label the system could only change unmounted.

use super::{FieldId, Fields, Plan, Step};
use crate::words;
use nova_disks::op::label::{self, Limit, Problem, Unit};
use nova_disks::tabs::{By, Entry, Tabs};
use nova_disks::{Drive, ObjectId, Op, Snapshot, Volume};
use nova_edit::Field;

/// What is renamed.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Volume {
        /// The volume holding the filesystem (labelled) and its partition (named).
        vol: ObjectId,
        part: ObjectId,
        /// Its filesystem as udisks names it.
        fs: String,
        /// Where it is mounted, when a new label unmounts it for a moment.
        unmounts: Option<String>,
        /// Why the label cannot change at all (the system's FAT stays mounted).
        stuck: Option<String>,
    },
    /// NovaOS's own name for a drive: the hardware's when emptied.
    Drive { drive: ObjectId, hardware: String },
}

#[derive(Debug, Clone)]
pub struct RenameSheet {
    pub target: Target,
    /// «ServerData · /dev/sda1 · ext4».
    pub about: String,
    /// The filesystem label, or the drive's name.
    pub label: Field,
    /// The GPT partition name; `None` off GPT.
    pub part_name: Option<Field>,
    /// The names as they are: label, partition name.
    pub was: (String, String),
    pub focus: FieldId,
    pub bad: Option<FieldId>,
    /// /etc/fstab and /etc/crypttab, once read.
    pub tabs: Option<Tabs>,
}

fn field(text: &str) -> Field {
    let mut f = Field::new(text);
    f.select_all();
    f
}

/// «12 из 16 байт», «5 из 15 знаков».
fn count(limit: Limit, used: usize) -> String {
    let unit = match limit.unit {
        Unit::Bytes => "байт",
        Unit::Utf16 => "знаков",
    };
    format!("{used} из {} {unit}", limit.max)
}

/// What is wrong with a name, in words.
fn problem(p: &Problem, what: &str) -> String {
    match p {
        Problem::TooLong { used, limit } => format!("Длинно для {what}: {}.", count(*limit, *used)),
        Problem::NotAscii(c) => format!("FAT хранит в метке только латиницу, цифры и знаки — «{c}» не подойдёт."),
        Problem::Forbidden(c) => format!("Знак «{c}» FAT в метке не принимает."),
        Problem::Control(_) => "В имени не должно быть табуляций и переводов строки.".into(),
    }
}

impl RenameSheet {
    /// Renaming `vol` (the filesystem the card shows) in partition `part`.
    pub fn volume(snap: &Snapshot, part: &Volume, vol: &Volume) -> RenameSheet {
        let fs = crate::model::names::content_kind(vol);
        let labelled = label::limit(&fs).is_some() && vol.content.filesystem().is_some();
        let gpt = crate::model::actions::gpt(snap, part);
        let probe = Op::SetLabel { volume: vol.id.clone(), label: String::new() };
        let (unmounts, stuck) = match nova_disks::steps(&probe, snap) {
            Ok(steps) => (steps.iter().any(|s| matches!(s, Op::Unmount { .. })).then(|| vol.mount_points.first().cloned().unwrap_or_default()), None),
            Err(_) => (None, Some(format!("Метку {} не сменить, не отмонтировав том, а с него работает Ubuntu.", words::fs_name(&fs)))),
        };
        let pname = part.partition.as_ref().map(|p| p.name.clone()).unwrap_or_default();
        let name = crate::model::names::part_name(part);
        RenameSheet {
            target: Target::Volume { vol: vol.id.clone(), part: part.id.clone(), fs: if labelled { fs.clone() } else { String::new() }, unmounts, stuck },
            about: format!("{name} · {} · {}", part.device, words::fs_name(&fs)),
            label: field(&vol.label),
            part_name: gpt.then(|| field(&pname)),
            was: (vol.label.clone(), pname),
            focus: if labelled || !gpt { FieldId::Name } else { FieldId::PartName },
            bad: None,
            tabs: None,
        }
    }

    /// Naming drive `d`, now called `now`.
    pub fn drive(d: &Drive, now: &str) -> RenameSheet {
        RenameSheet {
            target: Target::Drive { drive: d.id.clone(), hardware: nova_disks::alias::friendly(d) },
            about: [d.model.as_str(), d.serial.as_str()].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · "),
            label: field(now),
            part_name: None,
            was: (now.to_string(), String::new()),
            focus: FieldId::Name,
            bad: None,
            tabs: None,
        }
    }

    /// The filesystem whose label is edited; `None`: no label field.
    pub fn fs(&self) -> Option<&str> {
        match &self.target {
            Target::Volume { fs, .. } if !fs.is_empty() => Some(fs),
            _ => None,
        }
    }

    /// The fields shown, in Tab order.
    pub fn fields(&self) -> Vec<FieldId> {
        let mut f = Vec::new();
        if self.fs().is_some() || matches!(self.target, Target::Drive { .. }) {
            f.push(FieldId::Name);
        }
        if self.part_name.is_some() {
            f.push(FieldId::PartName);
        }
        f
    }

    pub fn field(&self, id: FieldId) -> &Field {
        match (id, &self.part_name) {
            (FieldId::PartName, Some(p)) => p,
            _ => &self.label,
        }
    }

    /// The line under the label field: what is wrong, or how much is used.
    pub fn label_line(&self) -> (String, bool) {
        let Some(fs) = self.fs() else {
            let hw = match &self.target {
                Target::Drive { hardware, .. } => hardware.as_str(),
                Target::Volume { .. } => "",
            };
            return (format!("Так диск зовётся только в NovaOS. Пусто — «{hw}», по модели."), false);
        };
        let text = self.label.text();
        match label::check(fs, text) {
            Err(p) => (problem(&p, &words::fs_name(fs)), true),
            Ok(()) => {
                let limit = label::limit(fs).expect("labelled");
                let mut line = format!("{} · {}", words::fs_name(fs), count(limit, limit.used(&label::normalize(fs, text))));
                if fs == "vfat" && text.trim() != label::normalize(fs, text) {
                    line.push_str(&format!(" · FAT запишет «{}»", label::normalize(fs, text)));
                }
                (line, false)
            }
        }
    }

    /// The line under the partition name field.
    pub fn part_line(&self) -> (String, bool) {
        let text = self.part_name.as_ref().map_or("", |f| f.text());
        match label::check_part_name(text) {
            Err(p) => (problem(&p, "имени раздела"), true),
            Ok(()) => (format!("Имя в таблице GPT · {}", count(label::PART_NAME, label::PART_NAME.used(text.trim()))), false),
        }
    }

    /// The operations the fields ask for: only what changed.
    pub fn ops(&self) -> Vec<Op> {
        let Target::Volume { vol, part, .. } = &self.target else { return Vec::new() };
        let mut ops = Vec::new();
        if let Some(fs) = self.fs() {
            let new = label::normalize(fs, self.label.text());
            if new != self.was.0 {
                ops.push(Op::SetLabel { volume: vol.clone(), label: new });
            }
        }
        if let Some(p) = &self.part_name {
            let new = p.text().trim().to_string();
            if new != self.was.1 {
                ops.push(Op::SetPartitionName { volume: part.clone(), name: new });
            }
        }
        ops
    }

    /// What a new label does to a mounted volume, while the label changes.
    pub fn notice(&self) -> Option<String> {
        let Target::Volume { fs, unmounts: Some(at), .. } = &self.target else { return None };
        self.ops().iter().any(|o| matches!(o, Op::SetLabel { .. })).then(|| format!("Чтобы сменить метку {}, том отмонтируется на минуту и смонтируется снова ({at}).", words::fs_name(fs)))
    }

    /// The entry of /etc/fstab or /etc/crypttab the rename would break.
    fn blocking(&self, tabs: &Tabs) -> Option<(&'static str, Entry)> {
        for op in self.ops() {
            let (by, was, new, what) = match &op {
                Op::SetLabel { label, .. } => (By::Label, &self.was.0, label, "метке"),
                Op::SetPartitionName { name, .. } => (By::PartLabel, &self.was.1, name, "имени раздела"),
                _ => continue,
            };
            if let Some(e) = tabs.find(by, was).or_else(|| tabs.find(by, new)) {
                return Some((what, e.clone()));
            }
        }
        None
    }

    /// Why «Переименовать» does not work now, if it does not.
    pub fn refusal(&self) -> Option<String> {
        if let Target::Volume { stuck: Some(why), .. } = &self.target {
            if self.ops().iter().any(|o| matches!(o, Op::SetLabel { .. })) {
                return Some(why.clone());
            }
        }
        if matches!(self.target, Target::Drive { .. }) || self.ops().is_empty() {
            return None;
        }
        let Some(tabs) = &self.tabs else { return Some("Проверяю /etc/fstab и /etc/crypttab…".into()) };
        self.blocking(tabs).map(|(what, e)| {
            let whose = if e.name == self.was.0 || e.name == self.was.1 { "этот том" } else { "другой том" };
            format!("{} ищет {whose} по {what} «{}» ({}): после переименования загрузка его не найдёт. Смените там {} на UUID= и попробуйте снова.", e.file, e.name, e.target, if what == "метке" { "LABEL=" } else { "PARTLABEL=" })
        })
    }

    /// «Переименовать» and Enter.
    pub fn next(&mut self) -> Step {
        if let Target::Drive { drive, .. } = &self.target {
            return Step::Alias { drive: drive.clone(), name: self.label.text().trim().to_string() };
        }
        self.bad = if self.fs().is_some_and(|fs| label::check(fs, self.label.text()).is_err()) {
            Some(FieldId::Name)
        } else if self.part_name.as_ref().is_some_and(|p| label::check_part_name(p.text()).is_err()) {
            Some(FieldId::PartName)
        } else {
            None
        };
        if let Some(b) = self.bad {
            self.focus = b;
            return Step::Stay;
        }
        if self.refusal().is_some() {
            return Step::Stay;
        }
        let mut ops = self.ops();
        match ops.len() {
            0 => Step::Close,
            1 => Step::Run(Plan::Run(ops.remove(0))),
            _ => Step::Run(Plan::Each(ops)),
        }
    }
}

impl Fields for RenameSheet {
    fn focus(&self) -> FieldId {
        self.focus
    }
    fn set_focus(&mut self, id: FieldId) {
        if self.fields().contains(&id) {
            self.focus = id;
        }
    }
    fn field_mut(&mut self, id: FieldId) -> &mut Field {
        self.bad = self.bad.filter(|b| *b != id);
        match (id, &mut self.part_name) {
            (FieldId::PartName, Some(p)) => p,
            _ => &mut self.label,
        }
    }
    fn tab(&mut self, back: bool) {
        let f = self.fields();
        let at = f.iter().position(|x| *x == self.focus).unwrap_or(0);
        self.focus = f[(at + if back { f.len() - 1 } else { 1 }) % f.len()];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_disks::fake::server;

    fn retype(f: &mut Field, text: &str) {
        f.select_all();
        f.type_text(text);
    }

    #[test]
    fn a_data_volume_takes_a_label_and_a_partition_name() {
        let s = server();
        let data = &s.drives[1].volumes[0];
        let mut r = RenameSheet::volume(&s, data, data);
        assert_eq!((r.label.text(), r.part_name.as_ref().map(|f| f.text())), ("ServerData", Some("primary")));
        assert_eq!(r.fields(), [FieldId::Name, FieldId::PartName]);
        assert_eq!(r.label_line(), ("ext4 · 10 из 16 байт".to_string(), false));
        assert!(r.notice().is_none() && r.ops().is_empty());
        assert_eq!(r.next(), Step::Close, "nothing changed");
        retype(&mut r.label, "Склад");
        assert_eq!(r.next(), Step::Stay, "fstab not read yet");
        assert!(r.refusal().unwrap().starts_with("Проверяю"));
        r.tabs = Some(Tabs::default());
        retype(&mut r.label, "Резервные копии");
        assert_eq!(r.label_line(), ("Длинно для ext4: 29 из 16 байт.".to_string(), true));
        assert_eq!(r.next(), Step::Stay);
        assert_eq!(r.bad, Some(FieldId::Name));
        retype(&mut r.label, "Архив");
        r.tab(false);
        assert_eq!(r.focus, FieldId::PartName);
        retype(r.field_mut(FieldId::PartName), "Архив 2026");
        let Step::Run(Plan::Each(ops)) = r.next() else { panic!("two operations") };
        assert_eq!(ops, [Op::SetLabel { volume: data.id.clone(), label: "Архив".into() }, Op::SetPartitionName { volume: data.id.clone(), name: "Архив 2026".into() }]);
    }

    #[test]
    fn fstab_by_label_refuses_and_says_which_line() {
        let s = server();
        let data = &s.drives[1].volumes[0];
        let mut r = RenameSheet::volume(&s, data, data);
        r.tabs = Some(Tabs::parse("LABEL=ServerData /srv/storage ext4 defaults 0 2\n", ""));
        retype(&mut r.label, "Archive");
        let why = r.refusal().unwrap();
        assert!(why.starts_with("/etc/fstab ищет этот том по метке «ServerData» (/srv/storage)"), "{why}");
        assert_eq!(r.next(), Step::Stay);
        r.tabs = Some(Tabs::parse("UUID=4345a394 /srv/storage ext4 defaults 0 2\n", ""));
        assert!(r.refusal().is_none());
        assert!(matches!(r.next(), Step::Run(Plan::Run(Op::SetLabel { .. }))));
    }

    #[test]
    fn fat_capitals_unmounting_and_the_systems_fat() {
        let mut s = server();
        let efi = s.drives[2].volumes[0].clone();
        let mut r = RenameSheet::volume(&s, &efi, &efi);
        retype(&mut r.label, "boot");
        assert_eq!(r.label_line(), ("FAT32 · 4 из 11 байт · FAT запишет «BOOT»".to_string(), false));
        assert_eq!(r.ops(), [Op::SetLabel { volume: efi.id.clone(), label: "BOOT".into() }]);
        assert!(r.notice().is_none(), "not mounted");
        // Mounted, FAT must be unmounted for its label.
        s.drives[2].volumes[0].mount_points = vec!["/media/nova/EFI".into()];
        let efi = s.drives[2].volumes[0].clone();
        let mut r = RenameSheet::volume(&s, &efi, &efi);
        retype(&mut r.label, "BOOT");
        assert!(r.notice().unwrap().contains("отмонтируется на минуту"));
        // The system's: refused outright.
        let sys = s.drives[0].volumes[0].clone();
        let mut r = RenameSheet::volume(&s, &sys, &sys);
        r.tabs = Some(Tabs::default());
        retype(&mut r.label, "ESP");
        assert!(r.refusal().unwrap().contains("работает Ubuntu"));
    }

    #[test]
    fn a_mac_volume_has_only_a_partition_name_and_a_drive_its_alias() {
        let s = server();
        let apfs = &s.drives[2].volumes[1];
        let r = RenameSheet::volume(&s, apfs, apfs);
        assert_eq!((r.fs(), r.fields()), (None, vec![FieldId::PartName]));
        assert_eq!(r.focus, FieldId::PartName);
        let mut d = RenameSheet::drive(&s.drives[2], "Kingston SH103S3");
        assert_eq!(d.about, "KINGSTON SH103S3 · 50026B7300000B02");
        assert!(d.label_line().0.contains("«Kingston SH103S3»"));
        retype(&mut d.label, " Старый Mac ");
        assert_eq!(d.next(), Step::Alias { drive: s.drives[2].id.clone(), name: "Старый Mac".into() });
    }
}
