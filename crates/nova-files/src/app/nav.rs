// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Moving around: folders, places, views and history; clicks on items and
//! columns, and opening them.

use super::{Effect, FilesApp, Mods, Place, View};
use crate::{entry::Entry, io::Req, Kind};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

impl FilesApp {
    // Navigation.

    pub fn go(&mut self, dir: &Path) {
        self.close_overlays();
        self.place = Place::Dir;
        self.fields.clear_query();
        self.leave_search();
        self.drop_pending_sizes();
        self.pane_mut().go(dir);
        let i = self.pane_index();
        self.scroll[i] = 0.0;
    }

    /// Show `path` in its folder, selected ("Show in folder" of other apps).
    /// A folder is shown as itself.
    pub fn reveal(&mut self, path: &Path) {
        self.show_typed(path, true);
    }

    /// Go to `path` without knowing what it is: a folder is read and shown; a
    /// file (and, `or_missing`, a path that is not there) is shown selected
    /// in its folder once the read says so (`Pane::file_instead`). Why not
    /// ask the disk first: that is a stat on the window's thread, and on a
    /// network folder whose server is gone it does not come back (#972).
    pub(super) fn show_typed(&mut self, path: &Path, or_missing: bool) {
        // A file of the folder shown: selected at once.
        let pane = self.pane_mut();
        if pane.reveal_file(path) {
            return;
        }
        let moves = pane.is_virtual() || path != pane.cwd;
        self.go(path);
        if moves {
            self.pane_mut().maybe_file = Some((path.to_owned(), or_missing));
        }
    }

    pub fn go_place(&mut self, place: Place) {
        self.close_overlays();
        if self.view == View::Dual {
            self.view = View::List;
        }
        if place == Place::Dir {
            return;
        }
        self.place = place;
        self.fields.clear_query();
        self.drop_pending_sizes();
        self.panes[0].show_virtual(Vec::new());
        self.panes[0].reload();
        self.scroll[0] = 0.0;
    }

    pub fn back(&mut self) {
        self.close_overlays();
        if self.view == View::Dual {
            return;
        }
        self.place = Place::Dir;
        self.fields.clear_query();
        self.drop_pending_sizes();
        if self.panes[0].can_back() {
            // Another folder starts at its top, as one opened does (`go`);
            // the folder come from is then revealed when it arrives.
            self.panes[0].back();
            self.scroll[0] = 0.0;
        }
    }

    /// As `back`, the other way: the folder ahead is an ordinary one, so a
    /// special place is left and the search starts empty. Nowhere to go:
    /// the place shown stays.
    pub fn forward(&mut self) {
        self.close_overlays();
        if self.view == View::Dual || !self.panes[0].can_forward() {
            return;
        }
        self.place = Place::Dir;
        self.fields.clear_query();
        self.drop_pending_sizes();
        self.panes[0].forward();
        self.scroll[0] = 0.0;
    }

    pub fn up(&mut self) {
        if self.place != Place::Dir && self.view != View::Dual {
            return;
        }
        self.close_overlays();
        self.fields.clear_query();
        self.drop_pending_sizes();
        let i = self.pane_index();
        let moves = !self.panes[i].is_virtual() && self.panes[i].cwd.parent().is_some();
        self.panes[i].up();
        if moves {
            self.scroll[i] = 0.0;
        }
    }

    pub fn set_view(&mut self, v: View) {
        self.close_overlays();
        if v == View::Dual {
            self.place = Place::Dir;
            if self.panes[0].is_virtual() {
                self.panes[0].back();
            }
            self.fields.clear_query();
            self.panes[0].set_filter("");
        }
        self.view = v;
        self.panes[0].view_ticket = Some(0);
    }

    /// A choice in the toolbar, menu or keyboard applies to this folder.
    /// A picker and an explicit launch mode are independent of its preference.
    pub fn choose_view(&mut self, v: View) {
        self.set_view(v);
        if self.picker.is_none() && !self.panes[0].is_virtual() {
            let file = crate::order_store::file(&self.home, &self.panes[0].cwd);
            self.send(Req::SaveView { file, view: v });
        }
    }

    pub fn toggle_hidden(&mut self) {
        for p in &mut self.panes {
            p.toggle_hidden();
        }
        let shown = self.panes[0].show_hidden;
        self.toast(if shown { "Скрытые файлы показаны" } else { "Скрытые файлы скрыты" });
    }

    /// Read the shown folders (and the columns) again, in the background.
    pub fn reload(&mut self) {
        for p in &mut self.panes {
            p.reload();
        }
        let dirs: Vec<PathBuf> = self.columns.keys().filter(|d| !self.column_pending.contains(*d)).cloned().collect();
        for dir in dirs {
            self.column_pending.insert(dir.clone());
            self.send(Req::Column { dir });
        }
    }

    // Items.

    /// Click on item `i` of pane `pane` (Finder rules).
    pub fn click(&mut self, pane: usize, i: usize, mods: Mods) {
        self.cancel_rename();
        self.menu = None;
        if self.view == View::Dual {
            self.active = pane;
        }
        // Finder: Shift takes a range in a list; icons have no order to
        // span, so there Shift picks one more, as ⌘ does.
        let range = self.view != View::Icons;
        let p = &mut self.panes[pane];
        if mods.shift && range {
            p.extend_to(i);
        } else if mods.cmd || mods.shift {
            p.toggle(i);
        } else {
            p.select_only(i);
        }
    }

    pub fn click_empty(&mut self, pane: usize) {
        self.cancel_rename();
        self.menu = None;
        if self.view == View::Dual {
            self.active = pane;
        }
        self.panes[pane].clear_selection();
    }

    /// The button went down on pane `pane`'s empty space and a band may be
    /// dragged from there: as a click there, but ⌘ or Shift (`mods`) keep
    /// the selection for the band to add to.
    pub fn begin_band(&mut self, pane: usize, mods: Mods) {
        self.cancel_rename();
        self.menu = None;
        if self.view == View::Dual {
            self.active = pane;
        }
        self.panes[pane].begin_band(mods.cmd || mods.shift);
    }

    /// Double click / Ctrl+↓ / Enter in dual: folders open, files launch.
    pub fn open(&mut self, pane: usize, i: usize) -> Option<Effect> {
        let e = self.panes.get(pane)?.items().nth(i)?.clone();
        if e.is_dir() {
            if self.view == View::Dual {
                self.active = pane;
            }
            self.go(&e.path);
            None
        } else if e.kind == Kind::Special {
            self.toast("Это канал или устройство — его нельзя открыть");
            None
        } else if e.kind == Kind::Broken {
            self.toast(BROKEN);
            None
        } else {
            Some(open_file(&e))
        }
    }

    /// Columns view: the items of `dir` (cached; read in the background the
    /// first time, empty until then).
    pub fn column_items(&mut self, dir: &Path) -> Arc<Vec<Entry>> {
        if let Some(v) = self.columns.get(dir) {
            return v.clone();
        }
        if !self.column_pending.contains(dir) {
            if self.columns.len() > 64 {
                self.columns.clear();
            }
            self.column_pending.insert(dir.to_owned());
            self.send(Req::Column { dir: dir.to_owned() });
        }
        Arc::default()
    }

    /// The item `name` of the column showing `dir`, as last read.
    fn column_entry(&self, dir: &Path, name: &str) -> Option<Entry> {
        let p = &self.panes[0];
        if p.cwd == dir && !p.is_virtual() {
            if let Some(e) = p.items().find(|e| e.name == name) {
                return Some(e.clone());
            }
        }
        self.columns.get(dir)?.iter().find(|e| e.name == name).cloned()
    }

    /// Columns view: double click on an item of the column showing `dir`.
    /// A folder was opened by the first click already; a file launches.
    pub fn open_column(&mut self, dir: &Path, name: &str) -> Option<Effect> {
        let e = self.column_entry(dir, name)?;
        match e.kind {
            Kind::Dir => None,
            Kind::Special => {
                self.toast("Это канал или устройство — его нельзя открыть");
                None
            }
            Kind::Broken => {
                self.toast(BROKEN);
                None
            }
            Kind::File => Some(open_file(&e)),
        }
    }

    /// Where a drop on the column row `name` of `dir` goes: into it when it
    /// is a folder, else into `dir`.
    pub fn column_target(&self, dir: &Path, name: &str) -> PathBuf {
        match self.column_entry(dir, name) {
            Some(e) if e.is_dir() => e.path,
            _ => dir.to_owned(),
        }
    }

    /// Columns view: click on an item of the column showing `dir`.
    pub fn column_click(&mut self, dir: &Path, name: &str) {
        self.close_overlays();
        // The entry's own path: `name` is for display and loses bytes that
        // are not UTF-8.
        let entry = self.column_entry(dir, name);
        match entry {
            Some(e) if e.is_dir() => self.go(&e.path),
            _ => {
                let path = entry.map_or_else(|| dir.join(name), |e| e.path);
                if self.panes[0].cwd != dir {
                    self.go(dir);
                    // Selected once the folder has been read.
                    self.panes[0].select_on_load(path.clone());
                }
                if let Some(i) = self.panes[0].position_of(&path) {
                    self.panes[0].select_only(i);
                }
            }
        }
    }

    /// Columns view: the folders from "/" or home down to the current one.
    pub fn column_dirs(&self) -> Vec<PathBuf> {
        let cwd = &self.panes[0].cwd;
        if self.panes[0].is_virtual() {
            return vec![cwd.clone()];
        }
        let mut dirs: Vec<PathBuf> = cwd.ancestors().map(Path::to_owned).collect();
        dirs.reverse();
        dirs
    }

    pub fn ask_folder(&self) -> Effect {
        Effect::Ask(format!("Что лежит в папке «{}»?", self.title()))
    }


    /// Close what floats over the list: the menu, Quick Look, «Свойства»,
    /// a question, the address being typed; a rename is dropped.
    pub fn close_overlays(&mut self) {
        self.menu = None;
        self.quicklook = false;
        self.props = None;
        self.confirm = None;
        self.cancel_rename();
        self.cancel_goto();
    }
}

/// What a double click on a link to nothing says (it would open nothing, silently).
const BROKEN: &str = "Ссылка ведёт в никуда: того, на что она указывала, больше нет";

/// A file opens as `nova-open` decides (`nova_launch::open`): a text in
/// NovaOS's editor unless the user chose another program for its type, a
/// picture in «Просмотр», the rest with its default program — and with
/// the program chosen for this file in «Свойства». Sending text to a
/// terminal editor here would pass all of that by.
fn open_file(e: &Entry) -> Effect {
    Effect::Open(e.path.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{home, opened};
    use std::fs;

    #[test]
    fn folder_views_survive_navigation_reopening_and_an_explicit_launch_mode() {
        let h = home("folder-views");
        let folder = h.join("projects");
        let mut app = opened(&h);
        app.choose_view(View::Columns);
        app.go(&folder);
        app.view_key('2');
        app.wait_idle();
        assert_eq!(app.view, View::List, "the late folder read cannot undo the shortcut");
        app.back();
        app.wait_idle();
        assert_eq!(app.view, View::Columns);
        app.forward();
        app.wait_idle();
        assert_eq!(app.view, View::List);
        drop(app);
        let mut reopened = opened(&h);
        assert_eq!(reopened.view, View::Columns);
        reopened.go(&folder);
        reopened.set_view(View::Icons);
        reopened.wait_idle();
        assert_eq!(reopened.view, View::Icons, "explicit --view wins for this visit");
        reopened.back();
        reopened.wait_idle();
        reopened.forward();
        reopened.wait_idle();
        assert_eq!(reopened.view, View::List, "the override did not overwrite this folder");
        reopened.choose_view(View::Dual);
        drop(reopened);
        let mut dual = opened(&h);
        dual.go(&folder);
        dual.wait_idle();
        assert_eq!(dual.view, View::Dual);
        drop(dual);
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn a_text_opens_as_nova_open_decides_and_a_dead_link_says_so() {
        let h = home("openfile");
        std::os::unix::fs::symlink(h.join("gone.txt"), h.join("dead.txt")).unwrap();
        let mut app = opened(&h);
        let at = |app: &FilesApp, name: &str| app.panes[0].position(name).unwrap();
        let i = at(&app, "setup.sh");
        assert_eq!(app.open(0, i), Some(Effect::Open(h.join("setup.sh"))), "the editor or the chosen program, as nova-open decides");
        let i = at(&app, "dead.txt");
        assert_eq!(app.open(0, i), None);
        assert_eq!(app.current_toast(), Some(BROKEN));
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn search_then_dual_view_keeps_the_selected_file() {
        let h = home("searchdual");
        let mut app = opened(&h);
        app.set_query("setup");
        app.click(0, 0, Mods::default());
        app.set_view(View::Dual);
        let names: Vec<&str> = app.panes[0].selected().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["setup.sh"], "F6 must move what was selected, not the first row");
        assert!(app.query().is_empty(), "the dual view has no search");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn shift_spans_a_list_and_picks_one_more_icon() {
        let h = home("shift");
        for n in ["a", "b", "c", "d"] {
            fs::write(h.join(format!("{n}.txt")), "").unwrap();
        }
        let mut app = opened(&h);
        let shift = Mods { shift: true, ..Mods::default() };
        app.set_view(View::List);
        app.click(0, 0, Mods::default());
        app.click(0, 3, shift);
        assert_eq!(app.panes[0].selected_rows(), [0, 1, 2, 3], "a list: the range");
        app.set_view(View::Icons);
        app.click(0, 0, Mods::default());
        app.click(0, 3, shift);
        assert_eq!(app.panes[0].selected_rows(), [0, 3], "icons: one more");
        app.click(0, 3, shift);
        assert_eq!(app.panes[0].selected_rows(), [0], "and again: one less");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn reveal_shows_the_file_selected_in_its_folder() {
        let h = home("reveal");
        let mut app = opened(&h);
        let file = h.join("projects/NovaOS/ARCHITECTURE.md");
        app.reveal(&file);
        app.wait_idle();
        assert_eq!(app.pane().cwd, h.join("projects/NovaOS"));
        assert_eq!(app.panes[0].selected_paths(), std::slice::from_ref(&file), "the file itself is selected");
        assert!(app.pane().reveal, "and scrolled to");
        // Already there: selected at once.
        app.go(&h);
        app.wait_idle();
        app.reveal(&h.join("setup.sh"));
        assert_eq!(app.panes[0].selected_paths(), [h.join("setup.sh")]);
        // A folder is shown as itself.
        app.reveal(&h.join("projects"));
        app.wait_idle();
        assert_eq!(app.pane().cwd, h.join("projects"));
        fs::remove_dir_all(h).unwrap();
    }

    /// #972: what a path is was asked of the disk on the window's thread.
    #[test]
    fn a_file_gone_to_is_no_place_of_its_own() {
        let h = home("reveal-way");
        let mut app = opened(&h);
        app.go(&h.join("projects"));
        app.wait_idle();
        let file = h.join("projects/NovaOS/ARCHITECTURE.md");
        app.reveal(&file);
        assert!(app.pane().error.is_none() && app.pane().selected_paths().is_empty(), "nothing is known of it until the read answers");
        app.wait_idle();
        assert_eq!((app.pane().cwd.clone(), app.pane().selected_paths()), (h.join("projects/NovaOS"), vec![file]));
        assert!(app.pane().error.is_none(), "«Это не папка» is not shown on the way");
        app.back();
        app.wait_idle();
        assert_eq!(app.pane().cwd, h.join("projects"), "back leads to the folder before, not to the file");
        // A file of the folder before: that folder is not twice on the way back.
        app.go(&h.join("projects"));
        app.wait_idle();
        app.go(&h);
        app.wait_idle();
        let gone = h.join("projects/gone.txt");
        app.reveal(&gone);
        app.wait_idle();
        assert_eq!(app.pane().cwd, h.join("projects"), "a file that is no more: its folder");
        assert!(app.pane().error.is_none() && app.pane().selected_paths().is_empty());
        app.back();
        app.wait_idle();
        assert_eq!(app.pane().cwd, h);
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn forward_from_a_special_place_shows_the_folder_ahead() {
        let h = home("forward-from-recent");
        let mut app = opened(&h);
        app.go_place(Place::Recent);
        app.wait_idle();
        app.forward();
        assert_eq!(app.place, Place::Recent, "nowhere to go: the place stays");
        app.go(&h.join("projects"));
        app.wait_idle();
        app.back();
        app.wait_idle();
        app.go_place(Place::Recent);
        app.wait_idle();
        assert!(app.pane().can_forward(), "the place keeps the history, so «Вперёд» is alive in it");
        app.forward();
        app.wait_idle();
        assert_eq!((app.title(), app.place.clone()), ("projects".to_owned(), Place::Dir), "not «Недавние» over the folder");
        assert!(!app.pane().is_virtual() && app.pane().position("NovaOS").is_some(), "and the folder is read");
        app.back();
        app.wait_idle();
        assert_eq!(app.pane().cwd, h, "back leads to the folder before, as after any step forward");
        // The search of the folder left does not stay over the one ahead.
        app.set_query("setup");
        app.forward();
        assert!(app.query().is_empty());
        fs::remove_dir_all(h).unwrap();
    }

    /// Back, forward and up show another folder: it starts at its top, as
    /// one opened does, not at the scroll of the folder left.
    #[test]
    fn history_and_up_do_not_carry_the_scroll_of_the_folder_left() {
        let h = home("history-scroll");
        let mut app = opened(&h);
        app.go(&h.join("projects"));
        app.wait_idle();
        app.scroll[0] = 900.0;
        app.back();
        assert_eq!(app.scroll[0], 0.0, "back");
        app.wait_idle();
        app.scroll[0] = 900.0;
        app.forward();
        assert_eq!(app.scroll[0], 0.0, "forward");
        app.wait_idle();
        app.scroll[0] = 900.0;
        app.up();
        assert_eq!(app.scroll[0], 0.0, "up");
        app.wait_idle();
        assert_eq!(app.pane().cursor_entry().map(|e| e.name.as_str()), Some("projects"), "the folder come from is still revealed");
        // Nowhere to go: the folder shown keeps its place.
        let mut fresh = opened(&h);
        fresh.scroll[0] = 900.0;
        fresh.forward();
        assert_eq!(fresh.scroll[0], 900.0, "no step forward, no jump");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn recent_selection_follows_the_path_not_the_name() {
        let h = home("recent");
        for p in ["a", "b", "c"] {
            fs::create_dir_all(h.join(p)).unwrap();
            fs::write(h.join(p).join("README.md"), p).unwrap();
        }
        let mut app = opened(&h);
        app.go_place(Place::Recent);
        app.wait_idle();
        let i = app.panes[0].position("README.md").unwrap();
        app.click(0, i, Mods::default());
        let picked = app.panes[0].selected_paths();
        assert_eq!(picked.len(), 1);
        app.toggle_hidden();
        assert_eq!(app.panes[0].selected_paths(), picked, "same-named files elsewhere stay unselected");
        app.reload();
        app.wait_idle();
        assert_eq!(app.panes[0].selected_paths(), picked, "and after the place is read again");
        assert_eq!(app.pane().cursor_entry().map(|e| &e.path), picked.first(), "the focus stays on the same file");
        fs::remove_dir_all(h).unwrap();
    }
}
