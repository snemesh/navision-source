// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Свойства» (⌘I, Alt+Enter): what the selection (or the folder shown)
//! is, how big, when it was made and changed, whose it is, and who may
//! read, write and run it — with the permissions changed right there,
//! Finder's «Общий доступ и права доступа» and Explorer's «Безопасность».
//! The details are read in the background (`Req::Info`); a change of
//! permissions is a job that can be undone. A file's «Открывать в
//! программе» (`Req::OpenWith`) chooses the program it opens with, for it
//! alone or for every file of its type.

use super::FilesApp;
use crate::{entry::{Entry, Kind}, io::{JobKind, Req}, ops::{Info, OpenWith}, OBJECTS};
use std::path::{Path, PathBuf};

/// One permission: whose and what, and its bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Perm {
    pub who: &'static str,
    pub what: &'static str,
    pub bit: u32,
}

/// The nine permissions, rows by whose: owner, group, everyone else.
pub const PERMS: [Perm; 9] = [
    Perm { who: "Владелец", what: "Чтение", bit: 0o400 },
    Perm { who: "Владелец", what: "Запись", bit: 0o200 },
    Perm { who: "Владелец", what: "Запуск", bit: 0o100 },
    Perm { who: "Группа", what: "Чтение", bit: 0o040 },
    Perm { who: "Группа", what: "Запись", bit: 0o020 },
    Perm { who: "Группа", what: "Запуск", bit: 0o010 },
    Perm { who: "Остальные", what: "Чтение", bit: 0o004 },
    Perm { who: "Остальные", what: "Запись", bit: 0o002 },
    Perm { who: "Остальные", what: "Запуск", bit: 0o001 },
];

/// The «Свойства» panel.
#[derive(Debug, Clone, PartialEq)]
pub struct Props {
    /// What it is about: the selection, or the folder shown.
    pub paths: Vec<PathBuf>,
    /// The first item as listed (built from `info` for the folder shown).
    pub entry: Option<Entry>,
    /// Details of the first item; None while they are read.
    pub info: Option<Result<Info, String>>,
    /// A permission change of a folder goes to everything inside too.
    pub recursive: bool,
    /// Its sections folded away (Finder's ▸), by index: «Основные»,
    /// «Подробнее», «Общий доступ и права», «Открывать в программе».
    pub folded: [bool; 4],
    /// The programs of a single file's type, once read.
    pub open_with: Option<OpenWith>,
    /// They were looked for: `open_with` None then means the type is not
    /// known (nothing to offer), not that the search is still on.
    pub open_with_read: bool,
    /// The list of those programs is open.
    pub programs_open: bool,
}

impl Props {
    /// The mode bits shown, once read.
    pub fn mode(&self) -> Option<u32> {
        self.info.as_ref()?.as_ref().ok().map(|i| i.mode)
    }

    /// Permissions can be changed (the user owns the first item).
    pub fn editable(&self) -> bool {
        self.info.as_ref().is_some_and(|i| i.as_ref().is_ok_and(|i| i.mine))
    }

    /// The first item is a folder.
    pub fn is_dir(&self) -> bool {
        self.entry.as_ref().is_some_and(Entry::is_dir)
    }
}

impl FilesApp {
    pub fn props(&self) -> Option<&Props> {
        self.props.as_ref()
    }

    /// ⌘I: «Свойства» of the selection, or of the folder shown.
    pub fn open_props(&mut self) {
        let sel: Vec<Entry> = self.pane().selected().cloned().collect();
        let (paths, entry) = match sel.first() {
            Some(first) => (sel.iter().map(|e| e.path.clone()).collect(), Some(first.clone())),
            None if self.pane().is_virtual() => return,
            None => (vec![self.pane().cwd.clone()], None),
        };
        self.close_overlays();
        self.props_scroll = 0.0;
        self.send(Req::Info { path: paths[0].clone() });
        // One file: which programs open it.
        if paths.len() == 1 && entry.as_ref().is_some_and(|e| e.kind == Kind::File) {
            self.send(Req::OpenWith { path: paths[0].clone() });
        }
        self.props = Some(Props { paths, entry, info: None, recursive: false, folded: [false; 4], open_with: None, open_with_read: false, programs_open: false });
    }

    /// The programs of the file's type arrived.
    pub(super) fn open_with_arrived(&mut self, path: &Path, with: Option<OpenWith>) {
        if let Some(p) = self.props.as_mut().filter(|p| p.paths.first().map(PathBuf::as_path) == Some(path)) {
            p.open_with = with;
            p.open_with_read = true;
        }
    }

    /// The programs of the file's type, as if read: for tests of the
    /// window, where `xdg-mime` may be missing.
    pub fn set_open_with(&mut self, with: Option<OpenWith>) {
        if let Some(p) = self.props.as_mut() {
            p.open_with = with;
            p.open_with_read = true;
        }
    }

    /// The list of programs opens, or closes.
    pub fn toggle_programs(&mut self) {
        if let Some(p) = self.props.as_mut().filter(|p| p.open_with.is_some()) {
            p.programs_open = !p.programs_open;
        }
    }

    /// Program `i` of the list opens the file from now on (`all`: every file
    /// of its type; `i` None: the one it opens with now).
    pub fn choose_program(&mut self, i: Option<usize>, all: bool) {
        let Some(p) = self.props.as_mut() else { return };
        p.programs_open = false;
        let Some(w) = &p.open_with else { return };
        let id = match i {
            Some(i) => w.programs.get(i).map(|h| h.id.clone()),
            None => w.current().map(str::to_string),
        };
        let Some(id) = id else { return };
        let (path, mime) = (p.paths[0].clone(), w.mime.clone());
        self.send(Req::Choose { path, mime, id, all });
    }

    /// A choice was written: read the programs again, and say so.
    pub(super) fn program_chosen(&mut self, path: &Path, id: &str, all: bool, result: Result<(), String>) {
        let name = self.props.as_ref().and_then(|p| p.open_with.as_ref()).map(|w| w.name_of(id)).unwrap_or_default();
        match result {
            Ok(()) if all => self.toast(format!("Все такие файлы открываются в «{name}»")),
            Ok(()) => self.toast(format!("Открывается в «{name}»")),
            Err(err) => self.toast(format!("Не получилось: {err}")),
        }
        if self.props.as_ref().is_some_and(|p| p.paths.first().map(PathBuf::as_path) == Some(path)) {
            self.send(Req::OpenWith { path: path.to_path_buf() });
        }
    }

    /// Fold section `i` of «Свойства» away, or open it again.
    pub fn fold_props(&mut self, i: usize) {
        if let Some(f) = self.props.as_mut().and_then(|p| p.folded.get_mut(i)) {
            *f = !*f;
        }
    }

    pub fn close_props(&mut self) {
        self.props = None;
        // A tag being typed for them goes with them.
        if matches!(self.fields.tag, Some((super::tag_field::TagFor::Add, _))) {
            self.fields.tag = None;
        }
    }

    /// Details of `path` arrived.
    pub(super) fn info_arrived(&mut self, path: &Path, info: Result<Info, String>) {
        let Some(p) = self.props.as_mut().filter(|p| p.paths.first().map(PathBuf::as_path) == Some(path)) else { return };
        if p.entry.is_none() {
            if let Ok(i) = &info {
                p.entry = Some(entry_of(path, i));
            }
        }
        p.info = Some(info);
    }

    /// A permission change finished: read the details again.
    pub(super) fn props_changed(&mut self, paths: &[PathBuf]) {
        let Some(first) = self.props.as_ref().and_then(|p| p.paths.first()).filter(|f| paths.contains(f)).cloned() else { return };
        self.send(Req::Info { path: first });
    }

    /// The panel's size line: «4,2 МБ», «3 объекта · 1,2 ГБ», «…» while a
    /// folder is counted.
    pub fn props_size(&mut self) -> String {
        let Some(p) = self.props.clone() else { return String::new() };
        if p.paths.len() == 1 {
            return p.entry.map(|e| self.size_text(&e)).unwrap_or_else(|| "…".into());
        }
        let entries: Vec<Entry> = self.pane().selected().cloned().collect();
        let sizes: Option<u64> = entries.iter().map(|e| self.size_of(e)).sum();
        let size = sizes.map(nova_words::size).unwrap_or_else(|| "…".into());
        format!("{} · {size}", nova_words::count(p.paths.len(), OBJECTS))
    }

    /// A click on permission `bit`: on if it was off, off if it was on,
    /// for every item of the panel.
    pub fn toggle_perm(&mut self, bit: u32) {
        let Some(mode) = self.props.as_ref().filter(|p| p.editable()).and_then(Props::mode) else { return };
        if mode & bit != 0 { self.change_mode(0, bit) } else { self.change_mode(bit, 0) }
    }

    /// «Разрешить запуск как программы»: run bits where there are read
    /// bits, or none.
    pub fn toggle_exec(&mut self) {
        let Some(mode) = self.props.as_ref().filter(|p| p.editable()).and_then(Props::mode) else { return };
        if mode & 0o111 != 0 { self.change_mode(0, 0o111) } else { self.change_mode((mode & 0o444) >> 2, 0) }
    }

    /// «Применить к вложенным»: changes of a folder go inside too.
    pub fn set_props_recursive(&mut self, on: bool) {
        if let Some(p) = &mut self.props {
            p.recursive = on && p.is_dir();
        }
    }

    fn change_mode(&mut self, set: u32, clear: u32) {
        let Some(p) = &self.props else { return };
        let old = (p.paths.len() == 1 && !p.recursive).then(|| p.mode()).flatten();
        let (paths, recursive) = (p.paths.clone(), p.recursive);
        // Shown at once; the details are read again when the job is done.
        if let Some(Some(Ok(info))) = self.props.as_mut().map(|p| p.info.as_mut()) {
            info.mode = (info.mode & !clear) | set;
        }
        let n = paths.len();
        self.start_job(JobKind::Chmod { paths, set, clear, recursive, old }, n);
    }
}

/// The folder shown, as a listing would have it.
fn entry_of(path: &Path, i: &Info) -> Entry {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
    Entry {
        hidden: name.starts_with('.'),
        name,
        path: path.to_owned(),
        kind: i.kind,
        size: i.size,
        created: i.created,
        modified: i.modified,
        symlink: i.link.is_some(),
        executable: i.mode & 0o111 != 0,
        tags: i.tags.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{home, opened};
    use std::{fs, os::unix::fs::PermissionsExt};

    fn mode(p: &Path) -> u32 {
        fs::metadata(p).unwrap().permissions().mode() & 0o7777
    }

    #[test]
    fn permissions_change_from_the_panel_and_back() {
        let h = home("props");
        fs::set_permissions(h.join("setup.sh"), fs::Permissions::from_mode(0o644)).unwrap();
        let mut app = opened(&h);
        let i = app.panes[0].position("setup.sh").unwrap();
        app.panes[0].select_only(i);
        app.open_props();
        app.wait_idle();
        let p = app.props().unwrap();
        assert_eq!(p.mode(), Some(0o644));
        assert!(p.editable(), "my own file");
        assert_eq!(app.props_size(), "17 Б");
        app.toggle_exec();
        app.wait_idle();
        assert_eq!(mode(&h.join("setup.sh")), 0o755, "run where it can be read");
        assert_eq!(app.props().unwrap().mode(), Some(0o755), "read again");
        app.toggle_perm(0o002);
        app.wait_idle();
        assert_eq!(mode(&h.join("setup.sh")), 0o757);
        app.undo();
        app.wait_idle();
        assert_eq!(mode(&h.join("setup.sh")), 0o755, "undone");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn the_folder_shown_without_a_selection() {
        let h = home("propsdir");
        let mut app = opened(&h);
        app.open_props();
        app.wait_idle();
        let p = app.props().unwrap();
        assert_eq!(p.paths, std::slice::from_ref(&h));
        assert!(p.is_dir() && p.entry.is_some(), "built from the details");
        app.set_props_recursive(true);
        assert!(app.props().unwrap().recursive);
        app.close_overlays();
        assert!(app.props().is_none());
        fs::remove_dir_all(h).unwrap();
    }
}
