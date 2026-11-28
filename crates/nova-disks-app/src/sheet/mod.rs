// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sheets that slide from the title bar, as a state machine: format a
//! volume or partition a disk (a form, `form`), then confirm what will be
//! lost; check a volume; the drive's SMART data; disk images (`image`:
//! make, restore, attach); the size of a volume (`resize`); the speed test
//! (`bench`); a volume's label and partition name, a drive's own name
//! (`rename`). A step says what the window does next: stay, close, run
//! operations, measure, check a file, name a drive or say something.

pub mod bench;
pub mod fields;
pub mod form;
pub mod image;
pub mod rename;
pub mod resize;

pub use bench::BenchSheet;
pub use fields::Fields;
pub use form::{FieldId, Form};
pub use image::ImageSheet;
pub use rename::RenameSheet;
pub use resize::Resize;

use nova_disks::{Erase, FormatSpec, ObjectId, Op, TableKind};

/// A sheet over the window.
#[derive(Debug, Clone)]
pub enum Sheet {
    Format(Form),
    Partition(Form),
    /// What the form will erase, asked once more.
    Confirm(Form),
    Check { volume: ObjectId, about: String, system: bool, mounted: bool, repair: bool },
    Smart { drive: ObjectId },
    /// Make, restore or attach a disk image.
    Image(ImageSheet),
    /// A partition's new size.
    Resize(Resize),
    /// The drive's speed test.
    Bench(BenchSheet),
    /// A volume's label and partition name, or a drive's own name.
    Rename(RenameSheet),
}

/// What to run once the user confirmed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Run(Op),
    /// A new table, then one partition over the free space it leaves
    /// (known only once the disks are read again).
    TableThenPartition { drive: ObjectId, kind: TableKind, erase: Erase, name: String, spec: FormatSpec },
    /// Several operations of one change (a label and a partition name).
    Each(Vec<Op>),
}

/// What happens after a step of a sheet.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Stay,
    Close,
    Run(Plan),
    /// Close and say this: something NovaOS cannot do yet.
    Say(String),
    /// Look at this file off the window's thread, then tell the sheet.
    Probe(std::path::PathBuf),
    /// Run the speed test of `drive` (stays open to show it); `free`: it
    /// may unmount the drive's volumes for the write test.
    Measure { drive: ObjectId, write: bool, free: bool },
    /// Call `drive` `name` in NovaOS (empty: its own name again).
    Alias { drive: ObjectId, name: String },
}

/// A choice in a sheet's segments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Table(usize),
    Fs(usize),
}

/// A toggle of a sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toggle {
    Erase,
    Encrypt,
    Repair,
    ReadOnly,
    /// The speed test writes back too.
    Write,
}

impl Sheet {
    /// The drive or volume the sheet is about; None when it is about a
    /// file alone (attaching an image).
    pub fn target(&self) -> Option<&ObjectId> {
        match self {
            Sheet::Format(f) | Sheet::Partition(f) | Sheet::Confirm(f) => Some(&f.target),
            Sheet::Check { volume, .. } => Some(volume),
            Sheet::Smart { drive } => Some(drive),
            Sheet::Image(s) => match &s.kind {
                image::Kind::Create(id) | image::Kind::Restore(id) => Some(id),
                image::Kind::Attach => None,
            },
            Sheet::Resize(r) => Some(&r.volume),
            Sheet::Bench(b) => Some(&b.drive),
            Sheet::Rename(r) => match &r.target {
                rename::Target::Volume { part, .. } => Some(part),
                rename::Target::Drive { drive, .. } => Some(drive),
            },
        }
    }

    /// The sheet whose text field has the keyboard (not a confirmation).
    pub fn editing(&mut self) -> Option<&mut dyn Fields> {
        match self {
            Sheet::Format(f) | Sheet::Partition(f) => Some(f),
            Sheet::Image(s) if s.editable() => Some(s),
            Sheet::Resize(r) if r.refusal.is_none() && !r.confirming => Some(r),
            Sheet::Rename(r) => Some(r),
            _ => None,
        }
    }

    pub fn choose(&mut self, c: Choice) {
        if let Sheet::Format(f) | Sheet::Partition(f) = self {
            match c {
                Choice::Table(i) => f.table = i.min(form::TABLES.len() - 1),
                Choice::Fs(i) => f.fs = i.min(form::FS.len() - 1),
            }
        }
    }

    pub fn toggle(&mut self, t: Toggle) {
        match (self, t) {
            (Sheet::Format(f) | Sheet::Partition(f), Toggle::Erase) => f.erase = !f.erase,
            (Sheet::Format(f) | Sheet::Partition(f), Toggle::Encrypt) => {
                let on = !f.encrypt;
                f.set_encrypt(on);
            }
            (Sheet::Check { repair, .. }, Toggle::Repair) => *repair = !*repair,
            (Sheet::Image(s), Toggle::ReadOnly) => s.read_only = !s.read_only,
            (Sheet::Bench(b), Toggle::Write) => b.toggle_write(),
            _ => {}
        }
    }

    /// The main button (and Enter): «Далее», «Форматировать», «Проверить»…
    pub fn next(&mut self) -> Step {
        match self {
            Sheet::Format(f) | Sheet::Partition(f) => {
                if !f.check() {
                    Step::Stay
                } else if f.free.is_some() {
                    // Free space holds nothing: nothing to confirm.
                    Step::Run(plan(f))
                } else {
                    *self = Sheet::Confirm(f.clone());
                    Step::Stay
                }
            }
            Sheet::Confirm(f) => Step::Run(plan(f)),
            Sheet::Check { volume, system: true, .. } => {
                let _ = volume;
                Step::Say("Проверка при загрузке пока не назначается из «Дисков» — скоро".into())
            }
            Sheet::Check { volume, repair, .. } => Step::Run(Plan::Run(if *repair { Op::Repair { volume: volume.clone() } } else { Op::Check { volume: volume.clone() } })),
            Sheet::Image(s) => s.next(),
            Sheet::Resize(r) => r.next(),
            Sheet::Bench(b) => b.next(),
            Sheet::Rename(r) => r.next(),
            Sheet::Smart { .. } => Step::Close,
        }
    }

    /// «Назад» of the confirmation: the form as it was.
    pub fn back(&mut self) {
        match self {
            Sheet::Confirm(f) => {
                let f = f.clone();
                *self = if f.whole { Sheet::Partition(f) } else { Sheet::Format(f) };
            }
            Sheet::Resize(r) => r.back(),
            Sheet::Image(s) => s.back(),
            _ => {}
        }
    }
}

/// What a confirmed form runs.
fn plan(f: &mut Form) -> Plan {
    let erase = if f.erase { Erase::Zeros } else { Erase::None };
    let name = f.name.text().trim().to_string();
    let target = f.target.clone();
    let kind = f.table_kind();
    let mut spec = f.spec();
    if let Some((offset, size)) = f.free {
        return Plan::Run(Op::CreatePartition { drive: target, offset, size, kind: String::new(), name: name.clone(), format: Some(spec) });
    }
    match (f.whole, kind) {
        (true, Some(kind)) => {
            // The table is erased already; the partition need not be again.
            spec.erase = Erase::None;
            Plan::TableThenPartition { drive: target, kind, erase, name, spec }
        }
        _ => Plan::Run(Op::Format { volume: target, spec }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_disks::fake::server;

    #[test]
    fn format_asks_then_runs() {
        let s = server();
        let data = &s.drives[1].volumes[0];
        let mut sheet = Sheet::Format(Form::format(data, data, None));
        sheet.choose(Choice::Fs(2));
        sheet.toggle(Toggle::Erase);
        assert_eq!(sheet.next(), Step::Stay);
        assert!(matches!(sheet, Sheet::Confirm(_)), "«Далее» asks first");
        sheet.back();
        assert!(matches!(&sheet, Sheet::Format(f) if f.fs == 2 && f.erase), "«Назад» keeps the choices");
        sheet.next();
        let Step::Run(Plan::Run(Op::Format { volume, spec })) = sheet.next() else { panic!("formats") };
        assert_eq!((volume, spec.fs.as_str(), spec.label.as_str(), spec.erase), (data.id.clone(), "exfat", "ServerData", Erase::Zeros));
    }

    #[test]
    fn partitioning_makes_a_table_then_a_partition_or_formats_the_whole_disk() {
        let s = server();
        let wd = &s.drives[3];
        let mut sheet = Sheet::Partition(Form::partition(&s, wd));
        sheet.toggle(Toggle::Erase);
        sheet.next();
        let Step::Run(Plan::TableThenPartition { drive, kind, erase, name, spec }) = sheet.next() else { panic!("a table first") };
        assert_eq!((drive, kind, erase, name.as_str(), spec.erase), (wd.id.clone(), TableKind::Gpt, Erase::Zeros, "Данные", Erase::None));
        let mut bare = Sheet::Partition(Form::partition(&s, wd));
        bare.choose(Choice::Table(2));
        bare.next();
        assert!(matches!(bare.next(), Step::Run(Plan::Run(Op::Format { volume, .. })) if volume == wd.id), "no table: the drive itself");
    }

    #[test]
    fn checks_and_stubs() {
        let v = ObjectId::new("sda1");
        let mut check = Sheet::Check { volume: v.clone(), about: String::new(), system: false, mounted: true, repair: false };
        check.toggle(Toggle::Repair);
        assert_eq!(check.next(), Step::Run(Plan::Run(Op::Repair { volume: v.clone() })));
        let mut root = Sheet::Check { volume: v, about: String::new(), system: true, mounted: true, repair: false };
        assert!(matches!(root.next(), Step::Say(_)), "the root is not checked while it runs");
        let mut attach = Sheet::Image(ImageSheet::attach());
        attach.toggle(Toggle::ReadOnly);
        assert!(matches!(&attach, Sheet::Image(s) if !s.read_only));
        assert!(matches!(attach.next(), Step::Stay), "a folder is not a file");
        assert_eq!(Sheet::Smart { drive: ObjectId::new("d") }.next(), Step::Close);
    }
}
