// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The form of the format and partition sheets: the volume's name, its
//! filesystem, the partition table, erasing, encryption and its
//! passphrase; which field has the keyboard and which one is wrong.

use crate::model::names;
use nova_disks::{Drive, Erase, FormatSpec, ObjectId, Secret, Snapshot, TableKind, Volume};
use nova_edit::Field;

/// The filesystems offered: as udisks names them, as people do.
pub const FS: [(&str, &str); 4] = [("ext4", "ext4"), ("ntfs", "NTFS"), ("exfat", "exFAT"), ("vfat", "FAT32")];
/// The partition tables offered.
pub const TABLES: [&str; 3] = ["GPT", "MBR", "Без разметки"];

/// A text field of the form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldId {
    Name,
    Pass,
    /// An image sheet's file.
    Path,
    /// The size sheet's size.
    Size,
    /// The rename sheet's partition name (its label is `Name`).
    PartName,
}

/// The format or partition form.
#[derive(Debug, Clone)]
pub struct Form {
    /// The volume to format, or the drive to partition.
    pub target: ObjectId,
    /// The whole drive gets a new table (the partition sheet).
    pub whole: bool,
    /// A new partition in this free space of the drive: (offset, size).
    pub free: Option<(u64, u64)>,
    /// What it is now: «ServerData · /dev/sda1», «WD_BLACK SN7100 · 2,00 ТБ».
    pub about: String,
    /// Its name in the question: «том «ServerData»», «весь диск «WD_BLACK…»».
    pub what: String,
    /// What is on it now, for the confirmation.
    pub data: String,
    /// It spins: erasing takes a day, not an hour.
    pub slow: bool,
    pub name: Field,
    pub pass: Field,
    /// Indices into [`FS`] and [`TABLES`].
    pub fs: usize,
    pub table: usize,
    pub erase: bool,
    pub encrypt: bool,
    pub focus: FieldId,
    /// The field that stopped «Далее».
    pub bad: Option<FieldId>,
}

impl Form {
    fn new(target: ObjectId, whole: bool, name: &str) -> Form {
        let mut field = Field::new(name);
        field.select_all();
        Form {
            target,
            whole,
            free: None,
            about: String::new(),
            what: String::new(),
            data: String::new(),
            slow: false,
            name: field,
            pass: Field::new(""),
            fs: 0,
            table: 0,
            erase: false,
            encrypt: false,
            focus: FieldId::Name,
            bad: None,
        }
    }

    /// Formatting `part`, whose filesystem is `vol`, on drive `d`.
    pub fn format(part: &Volume, vol: &Volume, d: Option<&Drive>) -> Form {
        let name = names::part_name(part);
        let mut f = Form::new(part.id.clone(), false, &name);
        f.about = format!("{name} · {}", part.device);
        f.what = format!("том «{name}»");
        f.data = match vol.usage.filter(|_| vol.is_mounted()) {
            Some(u) => format!("Сейчас на нём {} данных.", nova_words::size(u.used())),
            None => "Данные на нём сейчас не прочитать.".into(),
        };
        f.slow = d.is_some_and(|d| names::kind(d) == names::Kind::Hdd);
        f.fs = FS.iter().position(|(k, _)| *k == names::content_kind(vol)).unwrap_or(0);
        f
    }

    /// A new table on drive `d` with one partition over all of it.
    pub fn partition(snap: &Snapshot, d: &Drive) -> Form {
        let mut f = Form::new(d.id.clone(), true, "Данные");
        f.about = format!("{} · {}", d.name(), nova_words::size(d.size));
        f.what = format!("весь диск «{}»", d.name());
        let n = d.partitions().count();
        f.data = match (n, names::usage(snap, d)) {
            (0, _) if d.volumes.is_empty() => "На диске нет данных.".into(),
            (_, Some((used, _))) => format!("Сейчас на нём {} данных.", nova_words::size(used)),
            (n, None) => format!("На нём {n} {}.", nova_words::plural(n, ["раздел", "раздела", "разделов"])),
        };
        f.slow = names::kind(d) == names::Kind::Hdd;
        f
    }

    /// A new partition in free space `(offset, size)` of drive `d`.
    pub fn new_partition(d: &Drive, free: (u64, u64)) -> Form {
        let mut f = Form::new(d.id.clone(), false, "Данные");
        f.free = Some(free);
        f.about = format!("{} · свободно {}", d.name(), nova_words::size(free.1));
        f.what = format!("свободное место на «{}»", d.name());
        f.data = "Там нет данных.".into();
        f.slow = names::kind(d) == names::Kind::Hdd;
        f
    }

    pub fn fs_kind(&self) -> &'static str {
        FS[self.fs].0
    }

    /// The line under the filesystem segments.
    pub fn fs_hint(&self) -> &'static str {
        match self.fs_kind() {
            "ext4" => "Для Linux. Лучший выбор для дисков этой машины.",
            "ntfs" => "Для Windows. Linux читает и пишет его тоже.",
            "exfat" => "Для всех систем: флешки и внешние диски для Mac и Windows.",
            _ => "Старый формат, понимают все устройства. Файлы до 4 ГБ.",
        }
    }

    /// The line under the table segments.
    pub fn table_hint(&self) -> &'static str {
        match self.table {
            0 => "GPT — для современных систем и дисков больше 2 ТБ.",
            1 => "MBR — для старых компьютеров. Видит только первые 2 ТБ.",
            _ => "Файловая система на весь диск, без разделов. Так размечают флешки.",
        }
    }

    /// The table to create; `None`: the filesystem goes on the whole disk.
    pub fn table_kind(&self) -> Option<TableKind> {
        match self.table {
            0 => Some(TableKind::Gpt),
            1 => Some(TableKind::Dos),
            _ => None,
        }
    }

    /// What is wrong with the name for this filesystem, as its label.
    fn label_problem(&self) -> Option<nova_disks::op::label::Problem> {
        nova_disks::op::label::check(self.fs_kind(), self.name.text()).err()
    }

    pub fn field(&self, id: FieldId) -> &Field {
        match id {
            FieldId::Name | FieldId::Path | FieldId::Size | FieldId::PartName => &self.name,
            FieldId::Pass => &self.pass,
        }
    }

    pub fn field_mut(&mut self, id: FieldId) -> &mut Field {
        self.bad = self.bad.filter(|b| *b != id);
        match id {
            FieldId::Name | FieldId::Path | FieldId::Size | FieldId::PartName => &mut self.name,
            FieldId::Pass => &mut self.pass,
        }
    }

    /// The fields shown, in Tab order.
    pub fn fields(&self) -> Vec<FieldId> {
        if self.encrypt { vec![FieldId::Name, FieldId::Pass] } else { vec![FieldId::Name] }
    }

    /// Tab: the next field (Shift: the one before).
    pub fn tab(&mut self, back: bool) {
        let f = self.fields();
        let at = f.iter().position(|x| *x == self.focus).unwrap_or(0);
        self.focus = f[(at + if back { f.len() - 1 } else { 1 }) % f.len()];
    }

    pub fn set_encrypt(&mut self, on: bool) {
        self.encrypt = on;
        if on {
            self.focus = FieldId::Pass;
        } else if self.focus == FieldId::Pass {
            self.focus = FieldId::Name;
        }
    }

    /// Whether «Далее» may go on; else the wrong field takes the keyboard.
    pub fn check(&mut self) -> bool {
        let name = self.name.text().trim();
        self.bad = if name.is_empty() || self.label_problem().is_some() {
            Some(FieldId::Name)
        } else if self.encrypt && self.pass.text().is_empty() {
            Some(FieldId::Pass)
        } else {
            None
        };
        if let Some(b) = self.bad {
            self.focus = b;
        }
        self.bad.is_none()
    }

    /// What is wrong with the name, if anything.
    pub fn name_problem(&self) -> Option<String> {
        use nova_disks::op::label::{Problem, Unit};
        (self.bad == Some(FieldId::Name)).then(|| match (self.name.text().trim(), self.label_problem()) {
            ("", _) => "Дайте тому имя.".to_string(),
            (_, Some(Problem::TooLong { limit, .. })) => format!("Для {} — не длиннее {} {}.", FS[self.fs].1, limit.max, if limit.unit == Unit::Bytes { "байт (кириллица — по два)" } else { "знаков" }),
            (_, Some(Problem::NotAscii(_))) => format!("{} хранит в имени только латиницу, цифры и знаки.", FS[self.fs].1),
            (_, Some(Problem::Forbidden(c))) => format!("Знак «{c}» {} в имени не принимает.", FS[self.fs].1),
            _ => "В имени не должно быть табуляций и переводов строки.".to_string(),
        })
    }

    /// The format the form describes; the passphrase leaves the field.
    pub fn spec(&mut self) -> FormatSpec {
        let mut spec = FormatSpec::new(self.fs_kind(), nova_disks::op::label::normalize(self.fs_kind(), self.name.text()));
        spec.erase = if self.erase { Erase::Zeros } else { Erase::None };
        if self.encrypt {
            // Spaces at its ends belong to the passphrase too.
            spec.encrypt = Some(Secret::new(self.pass.text()));
            self.pass = Field::new("");
        }
        spec.take_ownership = matches!(self.fs_kind(), "ext4");
        spec
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_disks::fake::server;

    #[test]
    fn a_format_form_starts_from_the_volume() {
        let s = server();
        let data = &s.drives[1].volumes[0];
        let f = Form::format(data, data, Some(&s.drives[1]));
        assert_eq!((f.about.as_str(), f.what.as_str()), ("ServerData · /dev/sda1", "том «ServerData»"));
        assert!(f.data.starts_with("Сейчас на нём 2,91 ТБ") && f.slow);
        assert_eq!((f.name.text(), f.name.selection()), ("ServerData", Some(0..10)), "the name is selected to be typed over");
        let wd = Form::partition(&s, &s.drives[3]);
        assert_eq!((wd.name.text(), wd.data.as_str()), ("Данные", "На диске нет данных."));
    }

    #[test]
    fn next_needs_a_name_that_fits_and_a_passphrase() {
        let s = server();
        let mut f = Form::partition(&s, &s.drives[3]);
        f.name = Field::new("  ");
        assert!(!f.check());
        assert_eq!(f.name_problem().as_deref(), Some("Дайте тому имя."));
        f.name = Field::new("Очень длинное имя");
        assert!(!f.check(), "ext4 keeps 16 bytes: 32 here");
        assert!(f.name_problem().unwrap().contains("16 байт"));
        f.fs = 3;
        assert!(!f.check(), "FAT32 keeps 11 Latin letters");
        f.fs = 1;
        assert!(f.check());
        f.set_encrypt(true);
        assert_eq!(f.focus, FieldId::Pass);
        assert!(!f.check() && f.bad == Some(FieldId::Pass));
        f.field_mut(FieldId::Pass).type_text("секрет");
        assert!(f.bad.is_none() && f.check());
        f.tab(false);
        assert_eq!(f.focus, FieldId::Name);
        let spec = f.spec();
        assert_eq!((spec.fs.as_str(), spec.label.as_str()), ("ntfs", "Очень длинное имя"));
        assert_eq!(spec.encrypt.map(|p| p.expose().to_string()).as_deref(), Some("секрет"));
        assert!(f.pass.text().is_empty(), "the passphrase left the field");
    }

    #[test]
    fn labels_fit_what_mkfs_takes() {
        let s = server();
        let mut f = Form::partition(&s, &s.drives[3]);
        // The default name is Russian: FAT cannot write it (mkfs.fat fails on
        // code page 850), exFAT and NTFS can.
        f.fs = 3;
        assert!(!f.check());
        assert!(f.name_problem().is_some_and(|p| p.contains("латиницу")), "{:?}", f.name_problem());
        f.name = Field::new("DATA 2026");
        assert!(f.check());
        f.name = Field::new("A:B");
        assert!(!f.check(), "FAT forbids :");
        // ext4 keeps 16 bytes: 8 Russian letters, not 16.
        f.fs = 0;
        f.name = Field::new("Фотографии");
        assert!(!f.check());
        assert!(f.name_problem().is_some_and(|p| p.contains("байт")), "{:?}", f.name_problem());
        f.name = Field::new("Фото2026");
        assert!(f.check());
        f.fs = 2;
        f.name = Field::new("Фотографии 2026");
        assert!(f.check(), "exFAT counts UTF-16 units: 15");
    }

    #[test]
    fn tables_and_hints() {
        let s = server();
        let mut f = Form::partition(&s, &s.drives[3]);
        assert_eq!(f.table_kind(), Some(TableKind::Gpt));
        f.table = 2;
        assert_eq!(f.table_kind(), None);
        assert!(f.table_hint().contains("без разделов"));
        assert!(f.fs_hint().contains("Linux"));
    }
}
