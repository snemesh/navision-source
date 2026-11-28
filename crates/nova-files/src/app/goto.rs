// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A folder typed in: ⌘L or ⇧⌘G (or a click on the path bar) turns the
//! path bar into an address field, as Explorer's address bar and Finder's
//! «Переход к папке» are. `~` is home, a relative path starts at the
//! folder shown; Enter goes there (a file is shown selected in its
//! folder), Esc leaves the field.

use super::FilesApp;
use nova_edit::Field;
use std::path::{Component, Path, PathBuf};

impl FilesApp {
    /// The address field gets the keys with the folder shown in it, all selected.
    pub fn start_goto(&mut self) {
        self.cancel_rename();
        self.leave_search();
        self.menu = None;
        let shown = if self.pane().is_virtual() { "~".to_owned() } else { self.tilde(&self.pane().cwd) };
        let mut field = Field::new(&shown);
        field.select_all();
        self.fields.goto = Some(field);
    }

    /// The address field lets go of the keys; the path bar shows the crumbs again.
    pub fn cancel_goto(&mut self) {
        self.fields.goto = None;
    }

    /// Enter in the address field: go to the folder typed, or show the
    /// file typed in its folder, as Finder's «Переход к папке» does.
    pub fn commit_goto(&mut self) {
        let Some(field) = self.fields.goto.take() else { return };
        let typed = field.text().trim().to_owned();
        if typed.is_empty() {
            return;
        }
        let base = if self.pane().is_virtual() { self.home.clone() } else { self.pane().cwd.clone() };
        let path = typed_path(&typed, &self.home, &base);
        // A file typed in is shown in its folder; what is not there says so.
        self.show_typed(&path, false);
    }
}

/// What `typed` names: `~` and `~/…` from `home`, a relative path from
/// `base`, `.` and `..` worked out (without asking the disk).
fn typed_path(typed: &str, home: &Path, base: &Path) -> PathBuf {
    let raw = base.join(nova_paths::xdg::expand_tilde_in(typed, home));
    let mut out = PathBuf::new();
    for c in raw.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    if out.as_os_str().is_empty() { PathBuf::from("/") } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::tests::{home, opened}, Focus};
    use std::fs;

    #[test]
    fn addresses_are_worked_out_like_a_shell() {
        let (home, base) = (Path::new("/home/u"), Path::new("/home/u/projects"));
        assert_eq!(typed_path("~", home, base), PathBuf::from("/home/u"));
        assert_eq!(typed_path("~/Загрузки/", home, base), PathBuf::from("/home/u/Загрузки"));
        assert_eq!(typed_path("/etc", home, base), PathBuf::from("/etc"));
        assert_eq!(typed_path("NovaOS/design", home, base), PathBuf::from("/home/u/projects/NovaOS/design"));
        assert_eq!(typed_path("../..", home, base), PathBuf::from("/home"));
        assert_eq!(typed_path("/../..", home, base), PathBuf::from("/"));
        assert_eq!(typed_path("~user", home, base), PathBuf::from("/home/u/projects/~user"), "only ~ alone is home");
    }

    #[test]
    fn the_address_field_goes_where_it_says() {
        let h = home("goto");
        let mut app = opened(&h);
        app.start_goto();
        assert_eq!(app.focus(), Some(Focus::GoTo));
        app.insert("projects/NovaOS");
        app.commit_goto();
        app.wait_idle();
        assert_eq!(app.pane().cwd, h.join("projects/NovaOS"));
        assert_eq!(app.focus(), None);
        app.start_goto();
        app.cancel_goto();
        assert_eq!(app.focus(), None);
        app.start_goto();
        app.insert("~/setup.sh");
        app.commit_goto();
        app.wait_idle();
        assert_eq!(app.pane().cwd, h, "a file is shown in its folder");
        assert_eq!(app.pane().selected().next().map(|e| e.name.as_str()), Some("setup.sh"), "selected");
        // A file elsewhere (#972: found by the read, not by a stat here).
        app.start_goto();
        app.insert("~/projects/NovaOS/ARCHITECTURE.md");
        app.commit_goto();
        app.wait_idle();
        assert_eq!(app.pane().cwd, h.join("projects/NovaOS"));
        assert_eq!(app.pane().selected().next().map(|e| e.name.as_str()), Some("ARCHITECTURE.md"));
        // What is not there says so, where it was typed.
        app.start_goto();
        app.insert("~/nowhere/at-all");
        app.commit_goto();
        app.wait_idle();
        assert_eq!((app.pane().cwd.clone(), app.pane().error.as_deref()), (h.join("nowhere/at-all"), Some("Папка не найдена")));
        fs::remove_dir_all(h).unwrap();
    }
}
