// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Picking for another app: the window is the file chooser an app opened
//! through xdg-desktop-portal. What it may pick (files by a filter, or
//! folders; one or many), what its main button would pick now, and a save
//! over an existing file that waits for a yes. The window and the answer
//! to the app are the shell's; this is the rule of what is picked. A
//! picker that writes makes a new folder as a Mac's does: made, named, and
//! gone into, so the file is saved there.

use super::{FilesApp, Place, View};
use crate::only::Only;
use std::path::{Path, PathBuf};

/// What the app asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PickMode {
    /// Existing files (or folders).
    #[default]
    Open,
    /// A new file's name in a folder.
    Save,
    /// A folder to save the app's files into.
    SaveFiles,
}

/// The picker's rules, from the asking app.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Picker {
    pub mode: PickMode,
    /// The app's title for the window.
    pub title: String,
    /// The app's label for the main button.
    pub accept: Option<String>,
    pub multiple: bool,
    /// Folders are picked, not files.
    pub folders: bool,
    /// Filters: a name and its name patterns.
    pub filters: Vec<(String, Vec<String>)>,
    /// The filter in use, an index in `filters`.
    pub filter: usize,
    /// The names of the files a save of many writes.
    pub files: Vec<String>,
    /// A save that would replace this file waits for a yes.
    pub replace: Option<PathBuf>,
    /// The menu of filters is open.
    pub filter_menu: bool,
    /// «Новая папка» on its way: made, then named, then gone into.
    pub new_folder: NewFolder,
}

/// Where the picker's «Новая папка» is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum NewFolder {
    #[default]
    None,
    /// Being made.
    Making,
    /// Made here, its name being typed.
    Naming(PathBuf),
}

/// What the main button (or Enter) did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Accept {
    /// These are picked: the window answers and closes.
    Picked(Vec<PathBuf>),
    /// The file to save exists: the window asks whether to replace it.
    Replace(PathBuf),
    /// A folder was picked where files are: the window went into it.
    Entered,
    /// Nothing to pick.
    Nothing,
}

impl Picker {
    /// The main button's label.
    pub fn accept_label(&self) -> String {
        if let Some(label) = self.accept.as_deref().map(mnemonic_free).filter(|l| !l.is_empty()) {
            return label;
        }
        match (self.mode, self.folders) {
            (PickMode::Open, true) => "Выбрать",
            (PickMode::Open, false) => "Открыть",
            (PickMode::Save | PickMode::SaveFiles, _) => "Сохранить",
        }
        .to_owned()
    }

    /// The picker writes into a folder (a save, a folder to pick): it may
    /// make a new one. A picker of existing files does not, as on a Mac.
    pub fn makes_folders(&self) -> bool {
        self.mode != PickMode::Open || self.folders
    }

    /// What the pane shows: folders and what the filter lets through.
    fn only(&self) -> Only {
        let folders = self.folders || self.mode == PickMode::SaveFiles;
        let globs = self.filters.get(self.filter).map(|(_, g)| g.clone()).unwrap_or_default();
        Only { folders, globs }
    }
}

/// GTK labels mark their access key with `_` ("_Open"): it is not shown.
fn mnemonic_free(label: &str) -> String {
    let mut out = String::new();
    let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            if chars.peek() == Some(&'_') {
                out.push('_');
                chars.next();
            }
            continue;
        }
        out.push(c);
    }
    out
}

impl FilesApp {
    /// The window picks for another app by `picker`'s rules from now on.
    pub fn start_picking(&mut self, picker: Picker, name: Option<&str>) {
        self.panes[0].set_only(picker.only());
        if picker.mode == PickMode::Save {
            self.set_save_name(name.unwrap_or_default());
        }
        if !self.views().contains(&self.view) {
            self.set_view(View::List);
        }
        self.picker = Some(picker);
    }

    /// The views the window offers: two panes and columns are the file
    /// manager's, not a picker's.
    pub fn views(&self) -> &'static [View] {
        if self.picker.is_some() {
            &[View::Icons, View::List]
        } else {
            &View::ALL
        }
    }

    /// Use filter `i` of the picker's.
    pub fn set_pick_filter(&mut self, i: usize) {
        let Some(p) = self.picker.as_mut().filter(|p| i < p.filters.len()) else { return };
        p.filter = i;
        p.filter_menu = false;
        let only = p.only();
        self.panes[0].set_only(only);
    }

    /// The main button can pick something now.
    pub fn can_accept(&self) -> bool {
        let Some(p) = &self.picker else { return false };
        let pane = &self.panes[0];
        match p.mode {
            PickMode::Open if p.folders => pane.selected().any(|e| e.is_dir()) || (!pane.is_virtual() && self.place == Place::Dir),
            PickMode::Open => pane.selected().next().is_some(),
            PickMode::Save => !pane.is_virtual() && self.save_name().is_some_and(|f| !f.text().trim().is_empty()),
            PickMode::SaveFiles => !pane.is_virtual() || pane.selected().any(|e| e.is_dir()),
        }
    }

    /// The main button: what is picked, or the step towards it.
    pub fn accept(&mut self) -> Accept {
        let Some(p) = self.picker.clone() else { return Accept::Nothing };
        if !self.can_accept() {
            return Accept::Nothing;
        }
        let pane = &self.panes[0];
        let take = |paths: Vec<PathBuf>| if p.multiple { paths } else { paths.into_iter().take(1).collect() };
        // Picking one: the cursor's item, the one the user last went to.
        // Picking many: as they lie in the folder, top to bottom.
        let first = pane.cursor_entry().filter(|e| !p.multiple && pane.selected().any(|s| s.path == e.path));
        let selected: Vec<_> = first.into_iter().chain(pane.selected().filter(|e| first.is_none_or(|f| f.path != e.path))).collect();
        let dirs: Vec<PathBuf> = selected.iter().filter(|e| e.is_dir()).map(|e| e.path.clone()).collect();
        let files: Vec<PathBuf> = selected.iter().filter(|e| !e.is_dir()).map(|e| e.path.clone()).collect();
        match p.mode {
            PickMode::Open if p.folders => Accept::Picked(take(if dirs.is_empty() { vec![pane.cwd.clone()] } else { dirs })),
            PickMode::Open if files.is_empty() => self.enter(dirs),
            PickMode::Open => Accept::Picked(take(files)),
            PickMode::SaveFiles => {
                let folder = if dirs.len() == 1 { dirs[0].clone() } else { pane.cwd.clone() };
                Accept::Picked(p.files.iter().map(|n| folder.join(n)).collect())
            }
            PickMode::Save => {
                let name = self.save_name().map(|f| f.text().trim().to_owned()).unwrap_or_default();
                if name.contains('/') || name == "." || name == ".." {
                    self.toast("В имени файла не может быть «/»");
                    return Accept::Nothing;
                }
                let path = pane.cwd.join(&name);
                match pane.position(&name).map(|i| pane.item(i)) {
                    Some(e) if e.is_dir() => self.enter(vec![path]),
                    Some(_) => {
                        if let Some(p) = self.picker.as_mut() {
                            p.replace = Some(path.clone());
                        }
                        Accept::Replace(path)
                    }
                    None => Accept::Picked(vec![path]),
                }
            }
        }
    }

    /// A folder was picked where a file is wanted: go into it.
    fn enter(&mut self, dirs: Vec<PathBuf>) -> Accept {
        match dirs.into_iter().next() {
            Some(dir) => {
                self.go(&dir);
                Accept::Entered
            }
            None => Accept::Nothing,
        }
    }

    /// The answer to "replace it?": yes picks the file, no goes back to
    /// the name.
    pub fn answer_replace(&mut self, yes: bool) -> Accept {
        let Some(path) = self.picker.as_mut().and_then(|p| p.replace.take()) else { return Accept::Nothing };
        if yes {
            Accept::Picked(vec![path])
        } else {
            self.focus_name();
            Accept::Nothing
        }
    }

    /// ⇧⌘N or «Новая папка» while picking: false (nothing made) where the
    /// picker only opens files; else the folder to come is named and gone into.
    pub(super) fn pick_folder_starts(&mut self) -> bool {
        match self.picker.as_mut() {
            Some(p) if !p.makes_folders() => false,
            Some(p) => {
                p.new_folder = NewFolder::Making;
                true
            }
            None => true,
        }
    }

    /// The picker's new folder was made at `path` (None: it was not):
    /// its name is typed next.
    pub(super) fn pick_folder_made(&mut self, path: Option<&PathBuf>) {
        if let Some(p) = self.picker.as_mut().filter(|p| p.new_folder == NewFolder::Making) {
            p.new_folder = path.map_or(NewFolder::None, |path| NewFolder::Naming(path.clone()));
        }
    }

    /// The folder at `old` is called `new` now (or kept its name): if it is
    /// the picker's new folder, the window goes into it and the name to
    /// save under has the keys again.
    pub(super) fn pick_folder_named(&mut self, old: &Path, new: &Path) {
        let Some(p) = self.picker.as_mut().filter(|p| p.new_folder == NewFolder::Naming(old.to_owned())) else { return };
        p.new_folder = NewFolder::None;
        let save = p.mode == PickMode::Save;
        self.go(new);
        if save {
            self.focus_name();
        }
    }

    /// The name of the picker's new folder was not typed (Esc): it stays
    /// as made, where it is.
    pub(super) fn pick_folder_unnamed(&mut self) {
        if let Some(p) = self.picker.as_mut().filter(|p| matches!(p.new_folder, NewFolder::Naming(_))) {
            p.new_folder = NewFolder::None;
        }
    }

    /// An item was clicked while picking for a save: a file's name becomes
    /// the name to save under, as on a Mac.
    pub fn pick_clicked(&mut self) {
        if self.picker.as_ref().is_none_or(|p| p.mode != PickMode::Save) {
            return;
        }
        let name = self.pane().cursor_entry().filter(|e| !e.is_dir()).map(|e| e.name.clone());
        if let Some(name) = name {
            self.set_save_name(&name);
            self.leave_name();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{home, opened};
    use crate::Mods;
    use std::fs;

    fn picking(name: &str, picker: Picker) -> (PathBuf, FilesApp) {
        let h = home(name);
        fs::write(h.join("photo.png"), "png").unwrap();
        fs::write(h.join("notes.txt"), "txt").unwrap();
        let mut app = opened(&h);
        app.start_picking(picker, Some("report.txt"));
        (h, app)
    }

    fn select(app: &mut FilesApp, name: &str, mods: Mods) {
        let i = app.panes[0].position(name).unwrap();
        app.click(0, i, mods);
    }

    fn names(app: &FilesApp) -> Vec<&str> {
        app.panes[0].items().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn the_filter_shows_folders_and_matching_files() {
        let filters = vec![("Изображения".into(), vec!["*.png".into()]), ("Все".into(), vec![])];
        let (h, mut app) = picking("pickfilter", Picker { filters, ..Picker::default() });
        assert_eq!(names(&app), ["projects", "photo.png"]);
        app.set_pick_filter(1);
        assert_eq!(names(&app), ["projects", "notes.txt", "photo.png", "setup.sh"]);
        assert_eq!(app.views(), [View::Icons, View::List]);
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn open_picks_files_and_goes_into_folders() {
        let (h, mut app) = picking("pickopen", Picker::default());
        assert!(!app.can_accept() && app.accept() == Accept::Nothing, "nothing selected");
        select(&mut app, "projects", Mods::default());
        assert_eq!(app.accept(), Accept::Entered);
        app.wait_idle();
        assert_eq!(app.pane().cwd, h.join("projects"));
        app.go(&h);
        app.wait_idle();
        select(&mut app, "notes.txt", Mods::default());
        select(&mut app, "photo.png", Mods { cmd: true, shift: false, alt: false });
        assert_eq!(app.accept(), Accept::Picked(vec![h.join("photo.png")]), "one only: the last one gone to");
        app.picker.as_mut().unwrap().multiple = true;
        assert_eq!(app.accept(), Accept::Picked(vec![h.join("notes.txt"), h.join("photo.png")]), "many: in the folder's order");
        assert_eq!(app.picker.as_ref().unwrap().accept_label(), "Открыть");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn folders_pick_the_selected_one_or_the_one_shown() {
        let (h, mut app) = picking("pickdirs", Picker { folders: true, accept: Some("_Выбрать папку".into()), ..Picker::default() });
        assert_eq!(names(&app), ["projects"], "files are not shown");
        assert_eq!(app.accept(), Accept::Picked(vec![h.clone()]));
        select(&mut app, "projects", Mods::default());
        assert_eq!(app.accept(), Accept::Picked(vec![h.join("projects")]));
        assert_eq!(app.picker.as_ref().unwrap().accept_label(), "Выбрать папку", "GTK's access key mark goes");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn save_asks_before_replacing_and_takes_a_clicked_name() {
        let (h, mut app) = picking("picksave", Picker { mode: PickMode::Save, ..Picker::default() });
        assert_eq!(app.focus(), Some(crate::Focus::Name), "the name has the keys");
        assert_eq!(app.save_name().unwrap().selected(), Some("report"), "selected up to its extension");
        assert_eq!(app.accept(), Accept::Picked(vec![h.join("report.txt")]));
        select(&mut app, "notes.txt", Mods::default());
        app.pick_clicked();
        assert_eq!(app.save_name().unwrap().text(), "notes.txt");
        assert_eq!(app.accept(), Accept::Replace(h.join("notes.txt")));
        assert_eq!(app.answer_replace(false), Accept::Nothing);
        assert_eq!(app.focus(), Some(crate::Focus::Name), "a no goes back to the name");
        app.accept();
        assert_eq!(app.answer_replace(true), Accept::Picked(vec![h.join("notes.txt")]));
        app.set_save_name("projects");
        assert_eq!(app.accept(), Accept::Entered, "a folder's name goes into it");
        app.set_save_name("a/b");
        assert_eq!(app.accept(), Accept::Nothing);
        app.set_save_name("  ");
        assert!(!app.can_accept());
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn saving_many_picks_a_folder_for_every_name() {
        let files = vec!["a.txt".into(), "b.txt".into()];
        let (h, mut app) = picking("pickmany", Picker { mode: PickMode::SaveFiles, files, ..Picker::default() });
        assert_eq!(names(&app), ["projects"]);
        assert_eq!(app.accept(), Accept::Picked(vec![h.join("a.txt"), h.join("b.txt")]));
        select(&mut app, "projects", Mods::default());
        assert_eq!(app.accept(), Accept::Picked(vec![h.join("projects/a.txt"), h.join("projects/b.txt")]));
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn a_new_folder_is_named_and_gone_into_and_the_name_has_the_keys_again() {
        let (h, mut app) = picking("picknewdir", Picker { mode: PickMode::Save, ..Picker::default() });
        app.new_folder();
        app.wait_idle();
        assert_eq!(app.focus(), Some(crate::Focus::Rename), "the new folder's name is typed first");
        app.edit_field(|f| {
            f.select_all();
            f.type_text("Отчёты");
        });
        app.commit_rename();
        app.wait_idle();
        assert_eq!(app.pane().cwd, h.join("Отчёты"), "gone into it");
        assert_eq!(app.focus(), Some(crate::Focus::Name));
        assert_eq!(app.accept(), Accept::Picked(vec![h.join("Отчёты/report.txt")]));
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn a_new_folder_kept_as_named_is_gone_into_and_esc_stays() {
        let (h, mut app) = picking("picknewkeep", Picker { mode: PickMode::SaveFiles, files: vec!["a.txt".into()], ..Picker::default() });
        app.new_folder();
        app.wait_idle();
        app.commit_rename();
        app.wait_idle();
        assert_eq!(app.pane().cwd, h.join("Новая папка"), "Enter on the name as made");
        app.new_folder();
        app.wait_idle();
        app.cancel_rename();
        app.wait_idle();
        assert_eq!(app.pane().cwd, h.join("Новая папка"), "Esc leaves the new one where it is");
        assert!(h.join("Новая папка/Новая папка").is_dir());
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn a_picker_of_files_to_open_makes_no_folder() {
        let (h, mut app) = picking("picknewopen", Picker::default());
        app.new_folder();
        app.wait_idle();
        assert!(!h.join("Новая папка").exists());
        assert!(Picker { folders: true, ..Picker::default() }.makes_folders());
        fs::remove_dir_all(h).unwrap();
    }
}
