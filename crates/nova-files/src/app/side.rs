// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sidebar arranged as Finder's lets you: folders pinned to
//! «Избранное» (⌃⌘T, «Добавить в боковое меню», a drop between its rows),
//! moved, taken out, and the standard folders taken out and put back. The
//! rules are `pins`'; this keeps the window's copy, asks for it when the
//! window opens and has a worker keep each change.

use super::{FilesApp, XDG};
use crate::{
    io::Req,
    pins::{Keeper, Pin, Pins},
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// The key of the standard folder with sidebar icon `icon` (`DOWNLOAD`).
fn standard_key(icon: &str) -> Option<&'static str> {
    XDG.iter().find(|(_, i)| *i == icon).map(|(key, _)| *key)
}

/// A row of «Избранное» a menu is opened on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideRow {
    /// A pinned folder, by its place among the pins.
    Pin(usize),
    /// A standard folder, by its place in [`XDG`].
    Standard(usize),
}

/// The sidebar's arrangement as the window has it.
pub(crate) struct Side {
    pub pins: Pins,
    keeper: Arc<Keeper>,
    /// Changes made, numbered for the keeper's order; nonzero once the
    /// person changed something, and a late first read is then dropped.
    gen: u64,
}

impl Side {
    pub fn new(keeper: Keeper) -> Self {
        Self { pins: Pins::default(), keeper: Arc::new(keeper), gen: 0 }
    }
}

impl FilesApp {
    /// Read the sidebar's arrangement (when the window opens).
    pub(super) fn read_pins(&mut self) {
        let keeper = self.side.keeper.clone();
        self.send(Req::Pins { keeper });
    }

    /// The arrangement was read: the window's copy, unless the person
    /// changed it in the meantime.
    pub(super) fn pins_arrived(&mut self, pins: Pins) {
        if self.side.gen == 0 {
            self.side.pins = pins;
        }
    }

    /// The folders pinned to «Избранное», in order.
    pub fn pins(&self) -> &[Pin] {
        self.side.pins.list()
    }

    /// The standard folder `key` is in the sidebar.
    pub fn shows_standard(&self, key: &str) -> bool {
        self.side.pins.shows(key)
    }

    /// The standard folders the sidebar shows, in [`XDG`] order: (label,
    /// icon, path), those taken out left out.
    pub fn shown_standards(&self) -> Vec<(String, &'static str, PathBuf)> {
        self.places.xdg.iter().filter(|(_, icon, _)| standard_key(icon).is_none_or(|k| self.shows_standard(k))).cloned().collect()
    }

    /// The row of «Избранное» that goes to `path`, for its menu: a pin, or
    /// a standard folder; None for the fixed rows (home, projects) and the rest.
    pub fn side_row_of(&self, path: &Path) -> Option<SideRow> {
        if let Some(i) = self.pins().iter().position(|p| p.path == path) {
            return Some(SideRow::Pin(i));
        }
        let (_, icon, _) = self.places.xdg.iter().find(|(_, _, p)| p == path)?;
        XDG.iter().position(|(_, i)| i == icon).map(SideRow::Standard)
    }

    /// Some standard folder was taken out of the sidebar.
    pub fn any_standard_hidden(&self) -> bool {
        self.side.pins.any_hidden()
    }

    /// Pin the folders of `paths` at `at` among the pins (None: after
    /// them), in their order; a pinned one moves there. Only folders the
    /// window has listed, or pinned, are taken (it asks no disk): files are
    /// not pinned, as in Finder's «Избранное» of folders.
    pub fn pin_paths(&mut self, paths: &[PathBuf], at: Option<usize>) {
        let dirs: Vec<&PathBuf> = paths.iter().filter(|p| self.known_dir(p)).collect();
        if dirs.is_empty() {
            self.toast("В боковое меню добавляются только папки");
            return;
        }
        let mut changed = false;
        let mut n = 0;
        for dir in dirs {
            // A row of its own already: home, projects; a standard folder
            // taken out comes back instead of a pin of it.
            if *dir == self.home || self.projects_dir().as_ref() == Some(dir) {
                continue;
            }
            if let Some(key) = self.places.xdg.iter().find(|(_, _, p)| p == dir).and_then(|(_, icon, _)| standard_key(icon)) {
                changed |= self.side.pins.set_shown(key, true);
                continue;
            }
            changed |= self.side.pins.pin(dir, at.map(|a| a + n));
            n += 1;
        }
        if changed {
            self.keep_pins();
        }
    }

    /// `path` is a folder by what the window has read: listed in a pane, pinned, or shown.
    fn known_dir(&self, path: &Path) -> bool {
        self.side.pins.has(path)
            || self.panes.iter().any(|p| p.cwd == path || p.position_of(path).is_some_and(|i| p.item(i).is_dir()))
    }

    /// ⌃⌘T, «Добавить в боковое меню»: the selected folders, else the one shown.
    pub fn pin_selection(&mut self) {
        let mut paths: Vec<PathBuf> = self.pane().selected().filter(|e| e.is_dir()).map(|e| e.path.clone()).collect();
        if paths.is_empty() && self.pane().selected_count() == 0 && !self.pane().is_virtual() {
            paths.push(self.pane().cwd.clone());
        }
        let standards = self.shown_standards();
        let fixed = |p: &PathBuf| *p == self.home || self.projects_dir().as_ref() == Some(p);
        let shown = |p: &PathBuf| self.side.pins.has(p) || fixed(p) || standards.iter().any(|(_, _, s)| s == p);
        let fresh: Vec<PathBuf> = paths.iter().filter(|p| !shown(p)).cloned().collect();
        if !paths.is_empty() && fresh.is_empty() {
            self.toast("Уже в боковом меню");
            return;
        }
        self.pin_paths(&fresh, None);
    }

    /// The menu's command: a pinned row out, or a standard folder hidden.
    pub fn side_remove(&mut self, row: SideRow) {
        let changed = match row {
            SideRow::Pin(i) => match self.side.pins.list().get(i).map(|p| p.path.clone()) {
                Some(path) => self.side.pins.unpin(&path),
                None => false,
            },
            SideRow::Standard(i) => XDG.get(i).is_some_and(|(key, _)| self.side.pins.set_shown(key, false)),
        };
        if changed {
            self.keep_pins();
        }
    }

    /// Folder `path` out of the sidebar (the folder itself stays).
    pub fn unpin(&mut self, path: &Path) {
        if self.side.pins.unpin(path) {
            self.keep_pins();
        }
    }

    /// Every standard folder back in the sidebar.
    pub fn show_standards(&mut self) {
        if self.side.pins.show_all() {
            self.keep_pins();
        }
    }

    /// The arrangement changed: a worker keeps it.
    fn keep_pins(&mut self) {
        self.side.gen += 1;
        let (keeper, gen, pins) = (self.side.keeper.clone(), self.side.gen, self.side.pins.clone());
        self.send(Req::SavePins { keeper, gen, pins });
    }

    /// The worker kept it, or could not.
    pub(super) fn pins_saved(&mut self, gen: u64, result: Result<Option<Pins>, String>) {
        if let Ok(Some(pins)) = result {
            if self.side.gen == gen { self.side.pins = pins; }
            return;
        }
        if let Err(err) = result {
            tracing::warn!(%err, "cannot keep the sidebar's bookmarks");
            self.toast(format!("Боковое меню не сохранилось: {err}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::tests::{home, opened};
    use crate::{app::side::SideRow, Mods};
    use std::fs;

    #[test]
    fn folders_are_pinned_kept_and_taken_out() {
        let h = home("pins");
        fs::create_dir_all(h.join("Счета")).unwrap();
        fs::create_dir_all(h.join("Архив")).unwrap();
        let mut app = opened(&h);
        assert!(app.pins().is_empty());
        let i = app.panes[0].position("Счета").unwrap();
        app.click(0, i, Mods::default());
        app.pin_selection();
        app.pin_paths(&[h.join("setup.sh")], None);
        app.pin_paths(&[h.join("Архив")], Some(0));
        app.wait_idle();
        let names: Vec<String> = app.pins().iter().map(|p| p.name()).collect();
        assert_eq!(names, ["Архив", "Счета"], "a file is not pinned");
        let kept = fs::read_to_string(h.join(".config/gtk-3.0/bookmarks")).unwrap();
        assert!(kept.starts_with(&nova_paths::uri::file_uri(&h.join("Архив"))), "{kept}");
        app.pin_selection();
        assert_eq!(app.pins().len(), 2, "pinned once");
        // A new window reads them back.
        let mut again = opened(&h);
        assert_eq!(again.pins().len(), 2);
        again.side_remove(SideRow::Pin(0));
        again.side_remove(SideRow::Standard(2));
        assert!(!again.shows_standard("DOWNLOAD") && again.any_standard_hidden());
        again.wait_idle();
        let back = opened(&h);
        assert_eq!(back.pins().iter().map(|p| p.name()).collect::<Vec<_>>(), ["Счета"]);
        assert!(!back.shows_standard("DOWNLOAD"));
        again.show_standards();
        assert!(again.shows_standard("DOWNLOAD"));
        // Its worker writes the change; the folder goes after it.
        again.wait_idle();
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn a_standard_folder_is_not_pinned_twice_but_comes_back() {
        let h = home("pinstd");
        fs::create_dir_all(h.join("Downloads")).unwrap();
        let mut app = opened(&h);
        let row = app.side_row_of(&h.join("Downloads"));
        assert_eq!(row, Some(SideRow::Standard(2)));
        app.side_remove(row.unwrap());
        assert!(!app.shown_standards().iter().any(|(_, _, p)| *p == h.join("Downloads")));
        app.pin_paths(&[h.join("Downloads"), h.clone(), h.join("projects")], None);
        assert!(app.pins().is_empty(), "home, projects and a standard folder have rows of their own");
        assert!(app.shown_standards().iter().any(|(label, _, p)| *p == h.join("Downloads") && label == "Загрузки"), "it came back");
        app.wait_idle();
        fs::remove_dir_all(h).unwrap();
    }
}
