// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Moving between folders and special places, with history: the old
//! items go at once, the new ones are asked for.

use super::{retire, next_rev, Bits, FocusOnLoad, Pane};
use crate::{
    entry::Entry,
    listing::{Listing, RemapOf},
};
use std::{path::{Path, PathBuf}, sync::Arc};

impl Pane {
    /// Show a fixed list of entries (special places); history is kept.
    pub fn show_virtual(&mut self, items: Vec<Entry>) {
        self.special = true;
        self.sort_ticket = None;
        self.view_ticket = None;
        self.sort = Default::default();
        self.clear_selection();
        self.cursor = None;
        self.filter.clear();
        self.set_virtual(Listing::given(items), None);
    }

    /// New contents of the special place, keeping the selection on the
    /// same items.
    pub(crate) fn set_virtual(&mut self, items: Listing, remap: Option<RemapOf>) {
        self.special = true;
        self.want_load = false;
        self.apply_listing(Ok(items), remap);
    }

    pub fn is_virtual(&self) -> bool {
        self.special
    }

    /// Select a file already in this folder's listing, including a hidden one.
    pub(crate) fn reveal_file(&mut self, path: &Path) -> bool {
        let Some(row) = self.show_file_row(path) else { return false };
        self.focus_on_load = None;
        self.also_on_load.clear();
        self.step_to(row, false);
        true
    }

    fn show_file_row(&mut self, path: &Path) -> Option<usize> {
        if self.special || path.parent() != Some(self.cwd.as_path()) {
            return None;
        }
        let i = self.index_of(path)?;
        let e = &self.all.get(i).entry;
        if e.is_dir() {
            return None;
        }
        let hidden_file = (e.hidden && !self.show_hidden).then_some(i);
        if hidden_file != self.query.hidden_file {
            self.refilter_showing(hidden_file);
        }
        self.place(i)
    }

    pub(crate) fn select_on_load(&mut self, path: PathBuf) {
        self.focus_on_load = Some(FocusOnLoad::Shown(path));
    }

    /// A pending item gets the focus as soon as its batch arrives.
    pub(super) fn focus_loaded(&mut self) {
        let Some(wanted) = self.focus_on_load.take() else { return };
        let row = match &wanted {
            FocusOnLoad::Shown(path) => self.position_of(path),
            FocusOnLoad::RevealFile(path) => self.show_file_row(path),
        };
        if let Some(row) = row {
            self.step_to(row, false);
            let also = std::mem::take(&mut self.also_on_load);
            self.select_also(&also);
        } else if self.partial {
            self.focus_on_load = Some(wanted);
        }
    }

    pub fn go(&mut self, dir: &Path) {
        if std::mem::take(&mut self.special) {
            // Leaving a special place: back returns to the folder before it.
            self.back.push(std::mem::replace(&mut self.cwd, dir.to_owned()));
            self.forward.clear();
            self.enter(None);
            return;
        }
        if dir == self.cwd {
            return;
        }
        let from = std::mem::replace(&mut self.cwd, dir.to_owned());
        self.back.push(from.clone());
        self.forward.clear();
        self.enter(Some(&from));
    }

    /// The read of the folder gone to failed with `err`: if it was gone to
    /// as what may be a file and is one, its folder is read instead, with
    /// the file to select; true then. The file never was a place: «Назад»
    /// leads where it led before.
    pub(crate) fn file_instead(&mut self, err: &std::io::Error) -> bool {
        let Some((path, or_missing)) = self.maybe_file.take().filter(|(p, _)| *p == self.cwd) else { return false };
        let is_file = err.kind() == std::io::ErrorKind::NotADirectory || or_missing && err.kind() == std::io::ErrorKind::NotFound;
        let Some(dir) = path.parent().filter(|_| is_file) else { return false };
        // `go` put the folder we came from on the way back; it stays there
        // unless it is the very folder shown now.
        if self.back.last().is_some_and(|from| from == dir) {
            self.back.pop();
        }
        let explicit_view = self.view_ticket == Some(0);
        self.cwd = dir.to_owned();
        self.enter(None);
        if explicit_view {
            self.view_ticket = Some(0);
        }
        self.focus_on_load = Some(FocusOnLoad::RevealFile(path));
        true
    }

    /// After a folder change: the old items go at once (a click must never
    /// land on an item of the folder we left), the new ones are asked for,
    /// and the folder we came from gets the focus when they arrive.
    pub(crate) fn enter(&mut self, from: Option<&Path>) {
        *self.sel() = Bits::default();
        self.cursor = None;
        self.anchor = None;
        self.filter.clear();
        self.error = None;
        retire(std::mem::take(&mut self.all));
        self.shown = Arc::default();
        self.at = Arc::default();
        self.sort_ticket = None;
        self.view_ticket = None;
        self.sort = Default::default();
        self.query = self.make_query(None);
        self.loading = None;
        self.refresh_after = false;
        self.partial = false;
        self.all_selected = false;
        self.top = None;
        self.top_moved = None;
        self.rev = next_rev();
        self.focus_on_load = from.filter(|f| f.parent() == Some(self.cwd.as_path())).map(|p| FocusOnLoad::Shown(p.to_owned()));
        self.also_on_load.clear();
        self.maybe_file = None;
        self.reload();
    }

    pub fn can_back(&self) -> bool {
        self.special || !self.back.is_empty()
    }

    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    pub fn back(&mut self) {
        if std::mem::take(&mut self.special) {
            self.enter(None);
            return;
        }
        if let Some(dir) = self.back.pop() {
            let from = std::mem::replace(&mut self.cwd, dir);
            self.forward.push(from.clone());
            self.enter(Some(&from));
        }
    }

    pub fn forward(&mut self) {
        if let Some(dir) = self.forward.pop() {
            // From a special place too: it is left as `go` leaves it, or
            // the folder ahead would never be read.
            self.special = false;
            let from = std::mem::replace(&mut self.cwd, dir);
            self.back.push(from.clone());
            self.enter(Some(&from));
        }
    }

    pub fn up(&mut self) {
        if self.is_virtual() {
            return;
        }
        if let Some(parent) = self.cwd.parent().map(Path::to_owned) {
            self.go(&parent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{opened, tree};
    use std::fs;

    #[test]
    fn navigation_history_and_focus_on_return() {
        let d = tree("nav");
        let mut p = opened(&d);
        assert_eq!(p.len(), 3, "hidden file is not shown");
        assert_eq!(p.hidden_count(), 1);
        p.go(&d.join("projects"));
        assert!(p.is_empty() && p.want_load, "the old items go at once, the new ones are asked for");
        p.load_now();
        p.go(&d.join("projects/NovaOS"));
        p.load_now();
        p.up();
        p.load_now();
        assert_eq!(p.cwd, d.join("projects"));
        assert_eq!(p.cursor_entry().unwrap().name, "NovaOS", "came from NovaOS: it is selected");
        p.back();
        p.load_now();
        assert_eq!(p.cwd, d.join("projects/NovaOS"));
        p.back();
        p.back();
        p.load_now();
        assert_eq!(p.cwd, d);
        assert!(p.can_forward());
        p.forward();
        assert_eq!(p.cwd, d.join("projects"));
        fs::remove_dir_all(d).unwrap();
    }
}
