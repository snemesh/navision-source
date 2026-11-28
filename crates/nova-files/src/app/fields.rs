// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window's text fields, the search query, the new name of an item,
//! the address typed in the path bar (`goto`) and, while picking where to
//! save, the saved file's name, as
//! `nova_edit::Field`s, so they select and edit as on a Mac: which
//! of them has the keys, what keys do in it, and the list following the
//! query as it changes.

use super::{Effect, FilesApp, Place};
use crate::{entry::Entry, io::JobKind};
use nova_edit::{latin, Clip, Field, Key, Layout, Mods};
use std::path::Path;

/// Which text field has the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    /// The search field in the toolbar.
    Search,
    /// The name of the item being renamed.
    Rename,
    /// The name of the file being saved (picking for another app).
    Name,
    /// The folder typed in the path bar (⌘L, ⇧⌘G).
    GoTo,
    /// A tag's name: a sidebar tag renamed, or one added in «Свойства».
    Tag,
}

/// The fields' text and which has the keys: a rename while it lasts, the
/// search field from a click on it or ⌘F until Enter, Esc or a click
/// elsewhere.
#[derive(Debug, Default)]
pub(super) struct Fields {
    query: Field,
    pub(super) search: bool,
    rename: Option<Field>,
    /// The name to save under, while picking for a save.
    name: Option<Field>,
    /// The name field has the keys.
    pub(super) naming: bool,
    /// The address being typed, while it is.
    pub(super) goto: Option<Field>,
    /// A tag's name being typed, and what for (see `tag_field`).
    pub(super) tag: Option<(super::tag_field::TagFor, Field)>,
}

impl Fields {
    /// Another folder: its search starts empty (the pane drops its filter).
    pub(super) fn clear_query(&mut self) {
        self.query = Field::default();
    }
}

impl FilesApp {
    /// The search query as typed.
    pub fn query(&self) -> &Field {
        &self.fields.query
    }

    /// The new name as typed, while an item is being renamed.
    pub fn rename(&self) -> Option<&Field> {
        self.fields.rename.as_ref()
    }

    /// The field `which`: the search always, a name while renaming.
    pub fn field(&self, which: Focus) -> Option<&Field> {
        match which {
            Focus::Search => Some(&self.fields.query),
            Focus::Rename => self.fields.rename.as_ref(),
            Focus::Name => self.fields.name.as_ref(),
            Focus::GoTo => self.fields.goto.as_ref(),
            Focus::Tag => self.fields.tag.as_ref().map(|(_, f)| f),
        }
    }

    /// The name to save under, while picking for a save.
    pub fn save_name(&self) -> Option<&Field> {
        self.fields.name.as_ref()
    }

    /// Picking for a save: the name field holds `name` and has the keys,
    /// the name selected up to its extension.
    pub fn set_save_name(&mut self, name: &str) {
        let mut field = Field::new(name);
        field.select(0..stem(name, false));
        self.fields.name = Some(field);
        self.focus_name();
    }

    /// Give the name field the keys (a click on it).
    pub fn focus_name(&mut self) {
        if self.fields.name.is_some() {
            self.commit_rename();
            self.fields.search = false;
            self.fields.naming = true;
        }
    }

    /// The name field lets go of the keys; its text stays.
    pub fn leave_name(&mut self) {
        self.fields.naming = false;
    }

    /// Which field has the keys; None: the list has them ([`FilesApp::key`]).
    pub fn focus(&self) -> Option<Focus> {
        if self.fields.rename.is_some() {
            Some(Focus::Rename)
        } else if self.fields.tag.is_some() {
            Some(Focus::Tag)
        } else if self.fields.goto.is_some() {
            Some(Focus::GoTo)
        } else {
            self.fields.search.then_some(Focus::Search).or(self.fields.naming.then_some(Focus::Name))
        }
    }

    /// Give the search field the keys with its text selected, as ⌘F does
    /// on a Mac (a click on the field then puts the caret at the click). A
    /// rename going on is saved.
    pub fn focus_search(&mut self) {
        self.commit_rename();
        self.fields.naming = false;
        self.fields.search = true;
        self.fields.query.select_all();
    }

    /// The search field lets go of the keys; the query stays.
    pub fn leave_search(&mut self) {
        self.fields.search = false;
    }

    /// Esc in the search field, or its ✕: the search ends and the whole
    /// folder shows again, what was chosen among the found still chosen.
    pub fn clear_search(&mut self) {
        self.fields.search = false;
        if self.fields.query.is_empty() {
            return;
        }
        self.fields.query = Field::default();
        self.panes[0].set_filter("");
        self.panes[0].reveal = true;
    }

    /// Search for `q`: the list shows what matches it.
    pub fn set_query(&mut self, q: &str) {
        self.fields.query = Field::new(q);
        self.query_changed();
    }

    /// Do `edit` to the field with the keys (a click placing the caret, a
    /// drag selecting); the list follows the query when its text changed.
    /// None when no field has the keys.
    pub fn edit_field<R>(&mut self, edit: impl FnOnce(&mut Field) -> R) -> Option<R> {
        let focus = self.focus()?;
        let field = match focus {
            Focus::Rename => self.fields.rename.as_mut()?,
            Focus::Search => &mut self.fields.query,
            Focus::Name => self.fields.name.as_mut()?,
            Focus::GoTo => self.fields.goto.as_mut()?,
            Focus::Tag => self.fields.tag.as_mut().map(|(_, f)| f)?,
        };
        let before = field.revision();
        let out = edit(field);
        if focus == Focus::Search && self.fields.query.revision() != before {
            self.query_changed();
        }
        Some(out)
    }

    /// A key for the field with the keys: letters type; Enter ends the
    /// search, Esc clears it, ↓ goes to what it found; Enter and Esc save or
    /// drop a new name; ⌘1…⌘4 change the view, as
    /// Finder's menu does from any field; the rest move, select and
    /// edit as `nova_edit` has it (⌥ and ⌘ arrows, ⌘A, ⌘C, ⌘X, ⌘V, ⌘Z).
    /// `layout`: the field as drawn. Copy, Cut and Paste come back for the
    /// shell's clipboard.
    pub fn field_key(&mut self, key: Key, mods: Mods, layout: &dyn Layout) -> Option<Effect> {
        let focus = self.focus()?;
        match key {
            Key::Enter if focus == Focus::Search => self.leave_search(),
            Key::Escape if focus == Focus::Search => self.clear_search(),
            // ⌘F again selects what is typed, to be typed over.
            Key::Char(c) if mods.cmd && focus == Focus::Search && latin(c) == 'f' => self.fields.query.select_all(),
            // ↓ from the search goes to what it found, as in Finder.
            Key::Down if focus == Focus::Search => {
                self.leave_search();
                if !self.pane().is_empty() {
                    self.pane_mut().step_to(0, false);
                }
            }
            // The picker's buttons: the window answers its app.
            Key::Enter | Key::Escape if focus == Focus::Name => {}
            Key::Enter if focus == Focus::GoTo => self.commit_goto(),
            Key::Escape if focus == Focus::GoTo => self.cancel_goto(),
            Key::Enter if focus == Focus::Tag => self.commit_tag_field(),
            Key::Escape if focus == Focus::Tag => self.cancel_tag_field(),
            Key::Backspace if focus == Focus::Tag && self.tag_field_empty() => self.untag_last(),
            // ⌫ in an empty search takes its last tag away, as Finder's tokens.
            Key::Backspace if focus == Focus::Search && self.fields.query.is_empty() && !self.search_tags().is_empty() => {
                let last = self.search_tags().last().cloned().unwrap_or_default();
                self.drop_search_tag(&last);
                self.focus_search();
            }
            Key::Enter => self.commit_rename(),
            Key::Escape => self.cancel_rename(),
            // The view's menu keys, whichever field has the keys.
            Key::Char(c) if mods.cmd && matches!(latin(c), '1'..='4') => self.view_key(latin(c)),
            Key::Char(c) if !mods.cmd => {
                self.edit_field(|f| f.type_text(c.encode_utf8(&mut [0; 4])));
            }
            _ => {
                let command = nova_edit::command(key, mods)?;
                return match self.edit_field(|f| f.apply(&command, layout))?? {
                    Clip::Copy(text) => Some(Effect::Clipboard(text)),
                    Clip::Paste => Some(Effect::Paste),
                };
            }
        }
        None
    }

    /// Text put in at once (pasted, dictated) into the field with the keys,
    /// on one line.
    pub fn insert(&mut self, text: &str) {
        let text = one_line(text);
        if !text.is_empty() {
            self.edit_field(|f| f.paste(&text));
        }
    }

    /// Rename the cursor item (or the first selected): its name goes into a
    /// field, selected up to the extension as in Finder, so typing keeps
    /// the extension.
    pub fn start_rename(&mut self) {
        if self.place == Place::Trash {
            // A new name would part the item from the record of where it came from.
            self.toast("В корзине файлы не переименовываются");
            return;
        }
        let Some(e) = self.rename_target() else { return };
        let mut name = Field::new(&e.name);
        name.select(0..stem(&e.name, e.is_dir()));
        self.fields.rename = Some(name);
        self.fields.search = false;
        self.fields.naming = false;
    }

    /// Save the new name, if there is one: a job renames the item.
    pub fn commit_rename(&mut self) {
        let Some(field) = self.fields.rename.take() else { return };
        let Some(e) = self.rename_target().cloned() else { return };
        let name = field.text();
        if name.trim().is_empty() || name == e.name {
            self.pick_folder_named(&e.path, &e.path);
            return;
        }
        self.start_job(JobKind::Rename { path: e.path, name: name.trim().into() }, 1);
    }

    /// A rename was refused (the name is taken, not allowed): the name as
    /// typed comes back into the field to be fixed, while the item is still
    /// the one a rename is for and no other field has the keys.
    pub(super) fn rename_refused(&mut self, path: &Path, name: &str) {
        if self.focus().is_some() || self.rename_target().is_none_or(|e| e.path != path) {
            return;
        }
        // What the listing knows of it: the disk is not asked on the window's thread.
        let dir = self.rename_target().is_some_and(|e| e.is_dir());
        let mut field = Field::new(name);
        field.select(0..stem(name, dir));
        self.fields.rename = Some(field);
    }

    /// The item a rename is for: the cursor's, else the first selected.
    pub fn rename_target(&self) -> Option<&Entry> {
        self.pane().cursor_entry().or_else(|| self.pane().selected().next())
    }

    /// Drop the new name: the item keeps its own.
    pub fn cancel_rename(&mut self) {
        self.fields.rename = None;
        self.pick_folder_unnamed();
    }

    /// The list follows the query: what matches it from the top, nothing
    /// selected.
    fn query_changed(&mut self) {
        let q = self.fields.query.text().to_owned();
        self.panes[0].set_filter(&q);
        self.panes[0].clear_selection();
        self.scroll[0] = 0.0;
    }
}

/// Where what a rename selects first ends: a file's name before its
/// extension, a folder's whole name.
fn stem(name: &str, dir: bool) -> usize {
    let ext = if dir { None } else { Path::new(name).extension() };
    ext.map_or(name.len(), |e| name.len() - e.len() - 1)
}

/// Text for a one-line field: a final line break goes, other line breaks
/// and tabs become spaces, other control characters go.
fn one_line(text: &str) -> String {
    text.trim_end_matches(['\n', '\r'])
        .chars()
        .filter_map(|c| match c {
            '\n' | '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::tests::{home, opened},
        ops::Progress,
        Key as ListKey, Mods as ListMods,
    };
    use nova_edit::Lines;
    use std::fs;

    const NONE: Mods = Mods { cmd: false, alt: false, shift: false };
    const CMD: Mods = Mods { cmd: true, alt: false, shift: false };
    const SHIFT: Mods = Mods { cmd: false, alt: false, shift: true };
    const ALT: Mods = Mods { cmd: false, alt: true, shift: false };
    const CMD_SHIFT: Mods = Mods { cmd: true, alt: false, shift: true };

    /// A key in the field with the keys, laid out as plain text.
    fn key(app: &mut FilesApp, key: Key, mods: Mods) -> Option<Effect> {
        let which = app.focus().expect("a field has the keys");
        let layout = Lines::plain(app.field(which).unwrap().text());
        app.field_key(key, mods, &layout)
    }

    fn type_in(app: &mut FilesApp, text: &str) {
        for c in text.chars() {
            key(app, Key::Char(c), NONE);
        }
    }

    #[test]
    fn the_search_finds_a_standard_folder_by_the_label_on_screen() {
        let h = home("label");
        fs::create_dir(h.join("Documents")).unwrap();
        let mut app = opened(&h);
        assert_eq!(app.standard_label(&h.join("Documents")), Some("Документы"));
        let found = |app: &FilesApp| app.pane().items().map(|e| e.name.clone()).collect::<Vec<_>>();
        app.set_query("Документы");
        assert_eq!(found(&app), ["Documents"], "as the window shows it (#794)");
        app.set_query("докум");
        assert_eq!(found(&app), ["Documents"]);
        app.set_query("Documents");
        assert_eq!(found(&app), ["Documents"], "and by its name on disk");
        app.set_query("projects");
        assert_eq!(found(&app), ["projects"]);
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn the_search_selects_and_edits_and_the_list_follows() {
        let h = home("search");
        let mut app = opened(&h);
        app.key(ListKey::Char('f'), ListMods { cmd: true, shift: false, alt: false });
        assert_eq!(app.focus(), Some(Focus::Search), "⌘F");
        type_in(&mut app, "setup");
        assert_eq!((app.query().text(), app.pane().len()), ("setup", 1));
        key(&mut app, Key::Left, SHIFT);
        key(&mut app, Key::Left, SHIFT);
        assert_eq!(app.query().selected(), Some("up"), "⇧← selects");
        type_in(&mut app, "x");
        assert_eq!((app.query().text(), app.pane().len()), ("setx", 0), "typing replaces the selection");
        key(&mut app, Key::Char('z'), CMD);
        assert_eq!((app.query().text(), app.pane().len()), ("setup", 1), "⌘Z, and the list follows");
        key(&mut app, Key::Home, NONE);
        key(&mut app, Key::Right, ALT);
        assert_eq!(app.query().caret(), "setup".len(), "⌥→ by words");
        key(&mut app, Key::Backspace, CMD_SHIFT);
        assert!(app.query().is_empty(), "⌘⌫ deletes to the start");
        assert_eq!(app.pane().len(), 2);
        key(&mut app, Key::Escape, NONE);
        assert_eq!(app.focus(), None, "Esc gives the keys back to the list");
        // ↓ goes to what was found; Esc in the field ends the search.
        app.focus_search();
        type_in(&mut app, "set");
        key(&mut app, Key::Char('f'), CMD);
        assert_eq!(app.query().selected(), Some("set"), "⌘F again selects the query");
        type_in(&mut app, "setup");
        key(&mut app, Key::Down, NONE);
        assert_eq!(app.focus(), None);
        assert_eq!(app.pane().selected().next().unwrap().name, "setup.sh", "the first found is chosen");
        app.focus_search();
        key(&mut app, Key::Escape, NONE);
        assert!(app.query().is_empty() && app.focus().is_none());
        assert_eq!(app.pane().len(), 2, "the whole folder again");
        assert_eq!(app.pane().selected().next().unwrap().name, "setup.sh", "still chosen");
        // In the list, Esc clears a search that is left on.
        app.set_query("proj");
        app.key(ListKey::Escape, ListMods::default());
        assert!(app.query().is_empty());
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn cmd_a_selects_the_field_with_the_keys_or_the_files() {
        let h = home("selectall");
        let mut app = opened(&h);
        app.set_query("setup");
        app.click(0, 0, ListMods::default());
        app.key(ListKey::Char('a'), ListMods { cmd: true, shift: false, alt: false });
        assert_eq!(app.pane().selected_count(), 1, "⌘A in the list selects every item shown");
        app.focus_search();
        key(&mut app, Key::Right, NONE);
        assert_eq!(app.query().selected(), None);
        key(&mut app, Key::Char('a'), CMD);
        assert_eq!(app.query().selected(), Some("setup"), "⌘A in the field selects its text");
        assert_eq!(app.pane().selected_count(), 1, "and leaves the files as they are");
        assert_eq!(key(&mut app, Key::Char('с'), CMD), Some(Effect::Clipboard("setup".into())), "⌘C on a Russian layout");
        assert_eq!(key(&mut app, Key::Char('v'), CMD), Some(Effect::Paste), "the shell reads the clipboard");
        app.insert("setup.sh\n");
        assert_eq!(app.query().text(), "setup.sh", "a pasted line break goes");
        key(&mut app, Key::Backspace, CMD);
        key(&mut app, Key::Delete, CMD);
        assert!(!app.busy() && h.join("setup.sh").exists(), "⌘⌫ in a field trashes nothing");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn a_rename_starts_with_the_name_selected_up_to_its_extension() {
        let h = home("rename");
        let mut app = opened(&h);
        let i = app.panes[0].position("setup.sh").unwrap();
        app.click(0, i, ListMods::default());
        app.key(ListKey::Enter, ListMods::default());
        assert_eq!(app.focus(), Some(Focus::Rename));
        assert_eq!(app.rename().and_then(Field::selected), Some("setup"), "as in Finder");
        type_in(&mut app, "run");
        assert_eq!(app.rename().map(Field::text), Some("run.sh"), "typing keeps the extension");
        key(&mut app, Key::Left, ALT);
        key(&mut app, Key::End, SHIFT);
        assert_eq!(app.rename().and_then(Field::selected), Some("run.sh"), "⌥← and ⌘⇧→");
        key(&mut app, Key::Right, NONE);
        type_in(&mut app, "!");
        key(&mut app, Key::Enter, NONE);
        app.wait_idle();
        assert!(h.join("run.sh!").exists());
        assert_eq!(app.pane().selected().next().unwrap().name, "run.sh!", "the renamed file stays selected");
        assert_eq!(app.focus(), None);
        // A folder's whole name; Esc drops the new name.
        let i = app.panes[0].position("projects").unwrap();
        app.click(0, i, ListMods::default());
        app.start_rename();
        assert_eq!(app.rename().and_then(Field::selected), Some("projects"));
        type_in(&mut app, "x");
        key(&mut app, Key::Escape, NONE);
        app.wait_idle();
        assert!(app.rename().is_none() && h.join("projects").exists());
        // A name that is taken: refused, and what was typed is there to fix.
        app.start_rename();
        app.edit_field(|f| f.paste("run.sh!"));
        key(&mut app, Key::Enter, NONE);
        app.wait_idle();
        assert_eq!(app.current_toast(), Some("Не удалось: «run.sh!» — такое имя уже есть"), "named by the name typed");
        assert_eq!(app.focus(), Some(Focus::Rename), "the field is open again");
        assert_eq!(app.rename().map(Field::text), Some("run.sh!"));
        assert_eq!(app.rename().and_then(Field::selected), Some("run.sh!"), "a folder's whole name, selected");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn keys_wait_for_a_field_to_have_them() {
        let h = home("nofield");
        let mut app = opened(&h);
        assert_eq!(key_or_none(&mut app, Key::Char('a'), CMD), None);
        app.insert("dictated");
        assert!(app.query().is_empty(), "no field has the keys: nothing is typed");
        app.focus_search();
        app.insert("dictated");
        app.leave_search();
        assert_eq!((app.focus(), app.query().text()), (None, "dictated"), "the query stays");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn cmd_digits_change_the_view_from_the_search() {
        let h = home("searchview");
        let mut app = opened(&h);
        app.focus_search();
        type_in(&mut app, "setup");
        key(&mut app, Key::Char('2'), CMD);
        assert_eq!(app.view, crate::View::List, "⌘2 in the search: the list");
        assert_eq!((app.focus(), app.query().text()), (Some(Focus::Search), "setup"), "the search keeps the keys and the query");
        assert_eq!(app.pane().len(), 1, "the list still shows what matches");
        key(&mut app, Key::Char('1'), CMD);
        assert_eq!(app.view, crate::View::Icons, "⌘1: icons");
        type_in(&mut app, "x");
        assert_eq!(app.query().text(), "setupx", "typing still goes to the search");
        key(&mut app, Key::Char('4'), CMD);
        assert_eq!(app.view, crate::View::Dual, "⌘4: two panes");
        assert_eq!(app.focus(), None, "two panes have no search field: it lets go of the keys");
        drop(app);
        fs::remove_dir_all(h).unwrap();
    }

    fn key_or_none(app: &mut FilesApp, key: Key, mods: Mods) -> Option<Effect> {
        app.field_key(key, mods, &Lines::default())
    }

    #[test]
    fn trashed_items_are_not_renamed() {
        let h = home("trashname");
        crate::ops::tests::test_trash();
        let trashed = crate::ops::trash(&[h.join("setup.sh")], &Progress::default()).done[0].clone();
        let mut app = opened(&h);
        app.go_place(Place::Trash);
        app.wait_idle();
        let i = app.panes[0].position_of(&trashed).unwrap();
        app.open_menu(0, i, (0.0, 0.0));
        assert!(!app.menu_groups().concat().contains(&crate::MenuItem::Rename));
        app.close_overlays();
        app.key(ListKey::Enter, ListMods::default());
        assert!(app.rename().is_none(), "a new name would part it from its record");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn names_and_pastes_for_one_line() {
        assert_eq!(stem("report.pdf", false), "report".len());
        assert_eq!(stem("archive.tar.gz", false), "archive.tar".len());
        assert_eq!(stem(".bashrc", false), ".bashrc".len(), "a hidden file has no extension");
        assert_eq!(stem("v1.2", true), "v1.2".len(), "a folder: its whole name");
        assert_eq!(one_line("a\r\nb\tc\u{7}\n"), "a b c");
    }
}
