// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The disk image sheets as a state machine: make an image of a drive or a
//! partition (the file, how big it gets, room there), restore one over a
//! drive or a partition (the file, then what will be erased), attach an
//! image file (the file, read-only). The file is checked off the window's
//! thread before anything runs.

use super::fields::Fields;
use super::{FieldId, Plan, Step};
use crate::files::FileInfo;
use crate::model::names;
use nova_disks::image::{default_file, estimate, free_there, place::block_of, today};
use nova_disks::{Drive, ImageOp, ObjectId, Op, Snapshot, Volume};
use nova_edit::Field;
use std::path::{Path, PathBuf};

/// Which image sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// An image of this drive or partition.
    Create(ObjectId),
    /// An image written over this drive or partition.
    Restore(ObjectId),
    Attach,
}

/// Where a sheet is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// The file is being chosen.
    Fill,
    /// The file is being checked: waiting for the answer.
    Checking,
    /// A restore asks once more what it will erase.
    Confirm,
}

/// An image sheet.
#[derive(Debug, Clone)]
pub struct ImageSheet {
    pub kind: Kind,
    pub stage: Stage,
    pub path: Field,
    pub read_only: bool,
    /// What it works on: «WD_BLACK SN7100 · 2,00 ТБ».
    pub about: String,
    /// Its name in the question: «весь диск «…»», «раздел «…»».
    pub what: String,
    /// It is a whole drive.
    pub whole: bool,
    /// What is on the target now (a restore).
    pub data: String,
    /// The target's size (a restore), the image's estimate (a create).
    pub room: u64,
    pub estimate: u64,
    /// Free space where the file goes, from the snapshot (a create).
    pub free: Option<u64>,
    /// The image's size once checked (a restore).
    pub image: Option<u64>,
    /// What is wrong with the file, said under the field.
    pub problem: Option<String>,
    /// Too little room was said once: the next press makes it anyway.
    pub warned: bool,
    pub home: String,
}

fn home() -> String {
    std::env::var("HOME").unwrap_or_else(|_| "/".into())
}

impl ImageSheet {
    fn new(kind: Kind, path: &str) -> ImageSheet {
        let mut path = Field::new(path);
        // The name, not the folder, is what one changes.
        let text = path.text().to_string();
        let start = text.rfind('/').map_or(0, |i| i + 1);
        let end = text.rfind(".img").filter(|e| *e >= start).unwrap_or(text.len());
        if end > start {
            path.select(start..end);
        }
        ImageSheet {
            kind,
            stage: Stage::Fill,
            path,
            read_only: true,
            about: String::new(),
            what: String::new(),
            whole: false,
            data: String::new(),
            room: 0,
            estimate: 0,
            free: None,
            image: None,
            problem: None,
            warned: false,
            home: home(),
        }
    }

    /// An image of drive `d`, or of its partition `part`.
    pub fn create(snap: &Snapshot, d: &Drive, part: Option<&Volume>) -> ImageSheet {
        let (id, name, size) = match part {
            Some(p) => (p.id.clone(), names::part_name(p), p.size),
            None => (d.id.clone(), d.name(), d.size),
        };
        let mut s = ImageSheet::new(Kind::Create(id.clone()), &default_file(&name, today()));
        s.whole = part.is_none();
        s.about = format!("{name} · {}", nova_words::size(size));
        s.estimate = estimate(snap, &id);
        s.room = size;
        s.free = free_there(snap, Path::new(&s.file()));
        s
    }

    /// An image written over drive `d`, or over its partition `part`.
    pub fn restore(snap: &Snapshot, d: &Drive, part: Option<&Volume>) -> ImageSheet {
        let (id, name, size) = match part {
            Some(p) => (p.id.clone(), names::part_name(p), p.size),
            None => (d.id.clone(), d.name(), d.size),
        };
        let mut s = ImageSheet::new(Kind::Restore(id.clone()), &format!("~/{}/", nova_disks::image::FOLDER));
        s.whole = part.is_none();
        s.about = format!("{name} · {}", nova_words::size(size));
        s.what = if s.whole { format!("весь диск «{name}»") } else { format!("раздел «{name}»") };
        s.room = block_of(snap, &id).map_or(size, |b| b.1);
        let used = match part {
            Some(p) => names::inner(snap, p).usage.filter(|_| names::inner(snap, p).is_mounted()).map(|u| u.used()),
            None => names::usage(snap, d).map(|u| u.0),
        };
        s.data = match (used, part) {
            (Some(u), _) => format!("Сейчас на нём {} данных.", nova_words::size(u)),
            (None, None) if d.volumes.is_empty() => "На диске нет данных.".into(),
            (None, _) => "Что на нём сейчас, не прочитать.".into(),
        };
        s
    }

    /// Attaching an image file.
    pub fn attach() -> ImageSheet {
        ImageSheet::new(Kind::Attach, "~/Загрузки/")
    }

    /// The file as typed, `~` expanded.
    pub fn file(&self) -> String {
        nova_paths::xdg::expand_tilde_in(self.path.text().trim(), Path::new(&self.home)).to_string_lossy().into_owned()
    }

    /// A file chosen elsewhere goes in the field.
    pub fn set_file(&mut self, path: &str) {
        self.path = Field::new(&nova_paths::xdg::tilde_in(Path::new(path), Path::new(&self.home)));
        self.problem = None;
        self.warned = false;
        // An answer about the old file no longer counts.
        if self.stage == Stage::Checking {
            self.stage = Stage::Fill;
        }
        if self.kind == Kind::Attach || matches!(self.kind, Kind::Restore(_)) {
            self.image = None;
        }
    }

    /// The main button's label.
    pub fn go(&self) -> &'static str {
        match (&self.kind, self.stage) {
            (Kind::Create(_), _) if self.warned => "Всё равно создать",
            (Kind::Create(_), _) => "Создать",
            (Kind::Restore(_), Stage::Confirm) => "Восстановить",
            (Kind::Restore(_), _) => "Далее",
            (Kind::Attach, _) => "Подключить",
        }
    }

    /// The main button (and Enter): check the file first.
    pub fn next(&mut self) -> Step {
        match self.stage {
            Stage::Checking => Step::Stay,
            Stage::Confirm => match &self.kind {
                Kind::Restore(target) => Step::Run(Plan::Run(Op::Image(ImageOp::Restore { target: target.clone(), file: self.file() }))),
                _ => Step::Stay,
            },
            Stage::Fill => {
                let file = self.file();
                if self.path.is_blank() || file.ends_with('/') {
                    self.problem = Some("Впишите имя файла или выберите его.".into());
                    return Step::Stay;
                }
                if !file.starts_with('/') {
                    self.problem = Some("Нужен полный путь: от / или от ~.".into());
                    return Step::Stay;
                }
                self.stage = Stage::Checking;
                Step::Probe(PathBuf::from(file))
            }
        }
    }

    /// What the file worker found at `path`: run, confirm, or say what is
    /// wrong. An answer for another path (the field changed) is dropped.
    pub fn checked(&mut self, path: &Path, info: &FileInfo) -> Step {
        if self.stage != Stage::Checking || Path::new(&self.file()) != path {
            return Step::Stay;
        }
        self.stage = Stage::Fill;
        let file = self.file();
        let problem = match &self.kind {
            Kind::Create(source) => {
                if info.exists {
                    Some("Такой файл уже есть: дайте образу другое имя.".to_string())
                } else if !info.room_for_dir {
                    Some("Нет такой папки.".to_string())
                } else if let Some(free) = info.free.filter(|f| *f < self.estimate && !self.warned) {
                    self.warned = true;
                    Some(format!("Там свободно {}, а образ займёт около {}.", nova_words::size(free), nova_words::size(self.estimate)))
                } else {
                    return Step::Run(Plan::Run(Op::Image(ImageOp::Create { source: source.clone(), file })));
                }
            }
            Kind::Restore(_) | Kind::Attach if !info.exists => Some("Такого файла нет.".to_string()),
            Kind::Restore(_) | Kind::Attach if !info.is_file => Some("Это не файл образа.".to_string()),
            Kind::Restore(_) if info.size > self.room => {
                Some(format!("Образ ({}) больше, чем {} ({}): не поместится.", nova_words::size(info.size), if self.whole { "диск" } else { "раздел" }, nova_words::size(self.room)))
            }
            Kind::Restore(_) => {
                self.image = Some(info.size);
                self.stage = Stage::Confirm;
                return Step::Stay;
            }
            Kind::Attach => return Step::Run(Plan::Run(Op::Image(ImageOp::Attach { file, read_only: self.read_only }))),
        };
        self.problem = problem;
        Step::Stay
    }

    /// «Назад» of the confirmation.
    pub fn back(&mut self) {
        if self.stage == Stage::Confirm {
            self.stage = Stage::Fill;
        }
    }

    /// What the confirmation says will happen to the rest of a bigger target.
    pub fn rest(&self) -> Option<String> {
        let image = self.image?;
        (image < self.room).then(|| format!("Образ меньше: последние {} останутся как были.", nova_words::size(self.room - image)))
    }

    /// The file's name, for the confirmation.
    pub fn file_name(&self) -> String {
        let f = self.file();
        f.rsplit('/').next().unwrap_or(&f).to_string()
    }

    /// Whether the field takes typing now.
    pub fn editable(&self) -> bool {
        self.stage == Stage::Fill
    }
}

impl Fields for ImageSheet {
    fn focus(&self) -> FieldId {
        FieldId::Path
    }
    fn set_focus(&mut self, _: FieldId) {}
    fn field_mut(&mut self, _: FieldId) -> &mut Field {
        self.problem = None;
        self.warned = false;
        &mut self.path
    }
    fn tab(&mut self, _: bool) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_disks::fake::server;
    use nova_disks::ImageError;

    fn info(exists: bool, size: u64) -> FileInfo {
        FileInfo { exists, is_file: exists, size, room_for_dir: true, free: Some(1 << 40) }
    }

    #[test]
    fn create_fills_in_a_file_and_runs_once_checked() {
        let s = server();
        let wd = &s.drives[3];
        let mut sh = ImageSheet::create(&s, wd, None);
        let (y, m, d) = today();
        let name = format!("{}-{y:04}-{m:02}-{d:02}", wd.name().replace(' ', "-"));
        assert_eq!(sh.path.text(), format!("~/Образы/{name}.img"));
        assert_eq!(sh.path.selected(), Some(name.as_str()), "the name is selected");
        assert_eq!((sh.about.clone(), sh.estimate), (format!("{} · 2,00 ТБ", wd.name()), 0));
        let Step::Probe(path) = sh.next() else { panic!("checks first") };
        assert!(path.is_absolute() && path.ends_with(format!("Образы/{name}.img")));
        assert_eq!(sh.next(), Step::Stay, "once is enough");
        let Step::Run(Plan::Run(Op::Image(ImageOp::Create { source, file }))) = sh.checked(&path, &info(false, 0)) else { panic!("runs") };
        assert_eq!((source, file), (wd.id.clone(), path.display().to_string()));
    }

    #[test]
    fn create_refuses_an_existing_file_and_warns_of_room_once() {
        let s = server();
        let sea = &s.drives[1];
        let mut sh = ImageSheet::create(&s, sea, Some(&sea.volumes[0]));
        assert!(sh.estimate > 2_000_000_000_000);
        let Step::Probe(path) = sh.next() else { panic!() };
        assert_eq!(sh.checked(&path, &info(true, 5)), Step::Stay);
        assert!(sh.problem.as_deref().unwrap().contains("уже есть"));
        sh.field_mut(FieldId::Path).type_text("2");
        assert!(sh.problem.is_none(), "typing clears it");
        let Step::Probe(path) = sh.next() else { panic!() };
        let small = FileInfo { free: Some(1 << 30), ..info(false, 0) };
        assert_eq!(sh.checked(&path, &small), Step::Stay);
        assert!(sh.problem.as_deref().unwrap().starts_with("Там свободно 1,07 ГБ") && sh.go() == "Всё равно создать");
        let Step::Probe(path) = sh.next() else { panic!() };
        assert!(matches!(sh.checked(&path, &small), Step::Run(_)), "the second press makes it anyway");
    }

    #[test]
    fn restore_checks_the_size_then_confirms() {
        let s = server();
        let sdb = &s.drives[2];
        let mut sh = ImageSheet::restore(&s, sdb, None);
        assert_eq!(sh.path.text(), "~/Образы/");
        assert!(matches!(sh.next(), Step::Stay) && sh.problem.is_some(), "a folder is not a file");
        sh.set_file(&format!("{}/Образы/mac.img", sh.home));
        assert_eq!(sh.path.text(), "~/Образы/mac.img");
        let Step::Probe(path) = sh.next() else { panic!() };
        // Answers for a path no longer in the field are dropped.
        assert_eq!(sh.checked(Path::new("/other.img"), &info(true, 1)), Step::Stay);
        assert_eq!(sh.stage, Stage::Checking);
        assert_eq!(sh.checked(&path, &info(true, sh.room + 1)), Step::Stay);
        assert!(sh.problem.as_deref().unwrap().contains("не поместится"));
        let Step::Probe(path) = sh.next() else { panic!() };
        sh.checked(&path, &info(true, sh.room / 2));
        assert_eq!((sh.stage, sh.go()), (Stage::Confirm, "Восстановить"));
        assert!(sh.rest().unwrap().contains("останутся"));
        assert_eq!(sh.what, "весь диск «KINGSTON SH103S3»");
        sh.back();
        assert_eq!(sh.stage, Stage::Fill);
        sh.next();
        sh.checked(&path, &info(true, sh.room));
        assert!(sh.rest().is_none(), "the same size leaves nothing");
        let Step::Run(Plan::Run(Op::Image(ImageOp::Restore { target, .. }))) = sh.next() else { panic!() };
        assert_eq!(target, sdb.id);
        let _ = ImageError::NoSpace;
    }

    #[test]
    fn attach_needs_a_file() {
        let mut sh = ImageSheet::attach();
        sh.set_file("/srv/iso/ubuntu.iso");
        let Step::Probe(path) = sh.next() else { panic!() };
        assert_eq!(sh.checked(&path, &FileInfo { is_file: false, ..info(true, 0) }), Step::Stay);
        assert_eq!(sh.problem.as_deref(), Some("Это не файл образа."));
        sh.read_only = false;
        let Step::Probe(path) = sh.next() else { panic!() };
        assert_eq!(sh.checked(&path, &info(true, 9)), Step::Run(Plan::Run(Op::Image(ImageOp::Attach { file: "/srv/iso/ubuntu.iso".into(), read_only: false }))));
        let mut rel = ImageSheet::attach();
        rel.set_file("a.iso");
        assert_eq!(rel.next(), Step::Stay);
        assert!(rel.problem.as_deref().unwrap().contains("полный путь"));
    }
}
