// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! New folders and files, as Finder and Explorer make them: «Новая папка»
//! (⇧⌘N), «Новый документ.txt», a copy of a file from the templates folder
//! (Explorer's «Создать»), «Новая папка с объектами» (⌃⌘N). The new item
//! appears selected with its name ready to be typed over.

use super::FilesApp;
use crate::io::{JobKind, Req};
use std::path::PathBuf;

/// The name of a new empty file.
const NEW_FILE: &str = "Новый документ.txt";

impl FilesApp {
    /// The templates folder's files, as found when the window opened.
    pub fn templates(&self) -> &[PathBuf] {
        &self.places.templates
    }

    /// A menu with «Создать» opens: the templates folder is read again, so
    /// a template put there since the window opened is in it.
    pub(super) fn read_templates_again(&mut self) {
        self.send(Req::Places { home: self.home.clone() });
    }

    /// The folder new items go into; None (with a toast) in the special places.
    fn new_here(&mut self) -> Option<PathBuf> {
        if self.pane().is_virtual() {
            self.toast("Здесь нельзя ничего создать");
            return None;
        }
        Some(self.pane().cwd.clone())
    }

    /// ⇧⌘N: «Новая папка» in the folder shown; a picker's goes into it
    /// once named.
    pub fn new_folder(&mut self) {
        if !self.pick_folder_starts() {
            return;
        }
        let Some(dir) = self.new_here() else {
            self.pick_folder_made(None);
            return;
        };
        self.close_overlays();
        self.start_job(JobKind::NewFolder { dir }, 1);
    }

    /// An empty «Новый документ.txt», or a copy of template `template`.
    pub fn new_file(&mut self, template: Option<usize>) {
        let Some(dir) = self.new_here() else { return };
        let template = template.and_then(|i| self.places.templates.get(i)).cloned();
        let name = template.as_ref().and_then(|t| t.file_name()).map_or_else(|| NEW_FILE.to_owned(), |n| n.to_string_lossy().into_owned());
        self.close_overlays();
        self.start_job(JobKind::NewFile { dir, name, template }, 1);
    }

    /// ⌃⌘N: the selection moves into a new folder next to it.
    pub fn new_folder_with_selection(&mut self) {
        let paths = self.pane().selected_paths();
        if paths.is_empty() {
            return self.new_folder();
        }
        let Some(dir) = self.new_here() else { return };
        self.close_overlays();
        let n = paths.len();
        self.start_job(JobKind::NewFolderWith { dir, paths }, n);
    }

    /// Pane `pane` got a listing: a new item in it is selected and renamed.
    /// The other pane may show the same folder (out of sight in a one-pane
    /// view) and be read first: there it is only selected, and the name
    /// waits for the pane the commands go to.
    pub(super) fn listed(&mut self, pane: usize) {
        let Some(new) = self.rename_new.clone() else { return };
        let active = self.pane_index() == pane;
        let p = &mut self.panes[pane];
        let Some(i) = p.position_of(&new) else { return };
        p.select_only(i);
        p.reveal = true;
        if active {
            self.rename_new = None;
            self.start_rename();
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::tests::{home, opened};
    use crate::{Focus, Mods, Key, Place};
    use std::fs;

    #[test]
    fn a_new_folder_waits_for_its_name() {
        let h = home("newdir");
        let mut app = opened(&h);
        app.key(Key::Char('n'), Mods { cmd: true, shift: true, alt: false });
        app.wait_idle();
        assert!(h.join("Новая папка").is_dir());
        assert_eq!(app.focus(), Some(Focus::Rename), "its name is ready to be typed over");
        assert_eq!(app.rename().unwrap().text(), "Новая папка");
        assert_eq!(app.pane().selected().next().unwrap().name, "Новая папка");
        app.cancel_rename();
        app.new_file(None);
        app.wait_idle();
        assert!(h.join("Новый документ.txt").is_file());
        app.new_file(None);
        app.wait_idle();
        assert!(h.join("Новый документ 2.txt").is_file(), "the next one gets a number");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn the_hidden_pane_read_first_leaves_the_name_to_the_shown_one() {
        let h = home("newdir-panes");
        let mut app = opened(&h);
        // The second pane shows home too, out of sight in a one-pane view.
        app.panes[1].go(&h);
        app.wait_idle();
        let new = h.join("Новая папка");
        fs::create_dir(&new).unwrap();
        app.panes[1].reload();
        app.panes[0].reload();
        app.wait_idle();
        app.rename_new = Some(new);
        // The second pane's listing comes in first (the workers race).
        app.listed(1);
        assert_eq!(app.focus(), None, "not renamed in the pane out of sight");
        app.listed(0);
        assert_eq!(app.focus(), Some(Focus::Rename), "the shown pane gets the name field");
        assert_eq!(app.pane().selected().next().unwrap().name, "Новая папка");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn templates_and_folders_with_the_selection() {
        let h = home("templates");
        fs::create_dir(h.join("Templates")).unwrap();
        fs::write(h.join("Templates/Заметка.md"), "# Заголовок").unwrap();
        let mut app = opened(&h);
        assert_eq!(app.templates(), [h.join("Templates/Заметка.md")]);
        // A template added later is in the next menu with «Создать».
        fs::write(h.join("Templates/Таблица.csv"), "a;b").unwrap();
        app.open_folder_menu(0, (10.0, 10.0));
        app.wait_idle();
        assert_eq!(app.templates().len(), 2, "{:?}", app.templates());
        app.close_overlays();
        fs::remove_file(h.join("Templates/Таблица.csv")).unwrap();
        app.go(&h.join("projects"));
        app.wait_idle();
        app.new_file(Some(0));
        app.wait_idle();
        assert_eq!(fs::read_to_string(h.join("projects/Заметка.md")).unwrap(), "# Заголовок");
        app.cancel_rename();
        app.pane_mut().select_all();
        app.new_folder_with_selection();
        app.wait_idle();
        let folder = h.join("projects/Новая папка с объектами");
        assert!(folder.join("Заметка.md").exists() && folder.join("NovaOS").is_dir());
        app.go_place(Place::Recent);
        app.new_folder();
        assert_eq!(app.current_toast(), Some("Здесь нельзя ничего создать"));
        fs::remove_dir_all(h).unwrap();
    }
}
