// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Tags in the window, as Finder has them: put on and taken off the
//! selection (the menu's colour circles, ⌃1…⌃7, a drop on a tag in the
//! sidebar, «Свойства»), the sidebar's «Теги» (their order, colour, name,
//! shown or not), a tag's page and what the folders shown teach the
//! index. The rules and the disk are `crate::tags`'; this keeps the
//! window's copy of the catalog and the index, sends the work to the
//! workers and takes their answers in.

use super::{FilesApp, Place};
use crate::{
    io::Req,
    listing::Listing,
    tags::{same, work::Done, work::Edit, Catalog, Hue, Index, TagKeeper},
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// The catalog and the index as the window has them.
pub(crate) struct Tagging {
    pub catalog: Catalog,
    pub index: Index,
    keeper: Arc<TagKeeper>,
    /// Changes made, numbered for the keeper's order; nonzero once
    /// something changed, and a late first read is then merged, not taken.
    gen: u64,
}

impl Tagging {
    pub fn new(keeper: TagKeeper) -> Self {
        Self { catalog: Catalog::default(), index: Index::default(), keeper: Arc::new(keeper), gen: 0 }
    }
}

/// How many of the selection carry a tag: the menu's circle shows a
/// check for all, a dash for some.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagMark {
    None,
    Some,
    All,
}

impl FilesApp {
    /// Read the catalog and the index (when the window opens).
    pub(super) fn read_tags(&mut self) {
        let keeper = self.tagging.keeper.clone();
        self.send(Req::Tags { keeper });
    }

    pub(super) fn tags_arrived(&mut self, catalog: Catalog, index: Index) {
        let t = &mut self.tagging;
        if t.gen == 0 {
            t.catalog = catalog;
            t.index = index;
        } else {
            // Something was learned before the read came: keep both.
            let mut kept = index;
            for (path, tags) in index_entries(&t.index) {
                kept.note(&path, &tags);
            }
            t.index = kept;
            let mut merged = catalog;
            merged.learn(t.catalog.list().iter().map(|d| &d.name));
            t.catalog = merged;
            self.save_tags();
        }
        if let Place::Tags(_) = self.place {
            self.panes[0].reload();
        }
    }

    fn save_tags(&mut self) {
        let t = &mut self.tagging;
        t.gen += 1;
        let req = Req::SaveTags { keeper: t.keeper.clone(), gen: t.gen, catalog: t.catalog.clone(), index: t.index.clone() };
        self.send(req);
    }

    pub(super) fn tags_saved(&mut self, result: Result<(), String>) {
        if let Err(err) = result {
            tracing::warn!(%err, "files: tags not kept");
            self.toast(format!("Теги не сохранились: {err}"));
        }
    }

    /// The tags Files knows, in the sidebar's order.
    pub fn tag_catalog(&self) -> &Catalog {
        &self.tagging.catalog
    }

    /// Folder `pane` was read: what it holds teaches the index and the
    /// catalog (a tag put on by another program, a Mac, Dolphin).
    pub(super) fn learn_tags(&mut self, pane: usize) {
        let p = &self.panes[pane];
        if p.is_virtual() || p.error.is_some() {
            return;
        }
        let all = p.listing();
        let items: Vec<(&Path, &[String])> = all.items().iter().map(|k| (k.entry.path.as_path(), k.entry.tags.as_slice())).collect();
        let t = &mut self.tagging;
        let mut changed = t.index.seen_dir(&p.cwd, items);
        changed |= t.catalog.learn(all.items().iter().flat_map(|k| k.entry.tags.iter()));
        if changed {
            self.save_tags();
        }
    }

    /// How many of the selection carry tag `name`.
    pub fn tag_mark(&self, name: &str) -> TagMark {
        let mut sel = self.pane().selected().peekable();
        if sel.peek().is_none() {
            return TagMark::None;
        }
        let (mut with, mut without) = (0, 0);
        for e in sel {
            if e.tags.iter().any(|t| same(t, name)) { with += 1 } else { without += 1 }
        }
        match (with, without) {
            (0, _) => TagMark::None,
            (_, 0) => TagMark::All,
            _ => TagMark::Some,
        }
    }

    /// Tag `name` on the selection, or off when all of it has it (the
    /// menu's circle, ⌃1…⌃7).
    pub fn toggle_tag(&mut self, name: &str) {
        let paths = self.pane().selected_paths();
        if paths.is_empty() {
            return;
        }
        let on = self.tag_mark(name) != TagMark::All;
        self.retag(paths, Edit::Toggle(name.to_owned(), on));
    }

    /// Colour tag number `n` (0: red … 6: gray) of the sidebar's order:
    /// ⌃1…⌃7, as Finder; ⌃0 takes every tag off.
    pub fn toggle_tag_key(&mut self, n: usize) {
        if n == 0 {
            let paths = self.pane().selected_paths();
            if !paths.is_empty() {
                self.retag(paths, Edit::Set(Vec::new()));
            }
            return;
        }
        let name = Hue::ALL.get(n - 1).map(|h| self.tagging.catalog.list().iter().find(|d| d.hue == Some(*h)).map_or(h.name(), |d| d.name.as_str()).to_owned());
        if let Some(name) = name {
            self.toggle_tag(&name);
        }
    }

    /// Put tag `name` on `paths` (dropped on the tag in the sidebar).
    pub fn tag_paths(&mut self, paths: &[PathBuf], name: &str) {
        if !paths.is_empty() {
            self.retag(paths.to_vec(), Edit::Toggle(name.to_owned(), true));
        }
    }

    /// Take tag `name` off `paths`.
    pub fn untag_paths(&mut self, paths: Vec<PathBuf>, name: &str) {
        self.retag(paths, Edit::Toggle(name.to_owned(), false));
    }

    /// Exactly `tags` on `paths` («Свойства»).
    pub fn set_tags(&mut self, paths: Vec<PathBuf>, tags: Vec<String>) {
        self.retag(paths, Edit::Set(tags));
    }

    fn retag(&mut self, paths: Vec<PathBuf>, edit: Edit) {
        if let Edit::Toggle(name, true) | Edit::Rename(_, name) = &edit {
            if self.tagging.catalog.learn([name]) {
                self.save_tags();
            }
        }
        self.send(Req::Retag { paths, edit });
    }

    /// A change of tags was made on the disk: the index learns it, the
    /// folders showing the files are read again (their entries carry the
    /// tags), and what could not be changed is said.
    pub(super) fn retagged(&mut self, _edit: Edit, done: Done) {
        for (path, _, after) in &done.changed {
            self.tagging.index.note(path, after);
        }
        if !done.changed.is_empty() {
            self.save_tags();
        }
        self.props_retagged(&done.changed);
        let dirs: Vec<&Path> = done.changed.iter().filter_map(|(p, _, _)| p.parent()).collect();
        let tag_page = matches!(self.place, Place::Tags(_));
        for (i, p) in self.panes.iter_mut().enumerate() {
            let hit = if p.is_virtual() { i == 0 && tag_page } else { dirs.contains(&p.cwd.as_path()) };
            if hit {
                p.refresh();
            }
        }
        if let Some((path, why)) = done.failed.first() {
            let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
            let more = if done.failed.len() > 1 { format!(" (и ещё {})", done.failed.len() - 1) } else { String::new() };
            self.toast(format!("Тег не поставлен на «{name}»{more}: {why}"));
        }
    }

    /// Tag `old` is called `new` now, on every file that carries it.
    pub fn rename_tag(&mut self, old: &str, new: &str) -> bool {
        // The name the files will carry is the one the catalog, the place and the index get.
        let new = crate::tags::name(new);
        let new = new.as_str();
        if !self.tagging.catalog.rename(old, new) {
            return false;
        }
        let paths = self.tagging.index.with_all(&[old.to_owned()]);
        self.save_tags();
        self.rename_place(old, new);
        if !paths.is_empty() {
            self.send(Req::Retag { paths, edit: Edit::Rename(old.to_owned(), new.to_owned()) });
        }
        true
    }

    /// Tag `name` is gone: from the sidebar and from every file it was on.
    pub fn delete_tag(&mut self, name: &str) {
        let paths = self.tagging.index.with_all(&[name.to_owned()]);
        if self.tagging.catalog.remove(name) {
            self.save_tags();
        }
        if !paths.is_empty() {
            self.send(Req::Retag { paths, edit: Edit::Toggle(name.to_owned(), false) });
        }
        if matches!(&self.place, Place::Tags(names) if names.iter().any(|n| same(n, name))) {
            let home = self.home.clone();
            self.go(&home);
        }
    }

    /// How many files carry tag `name`, as the index knows («Удалить тег…»).
    pub fn tag_count(&self, name: &str) -> usize {
        self.tagging.index.with_all(&[name.to_owned()]).len()
    }

    pub fn set_tag_hue(&mut self, name: &str, hue: Option<Hue>) {
        if self.tagging.catalog.set_hue(name, hue) {
            self.save_tags();
        }
    }

    pub fn set_tag_shown(&mut self, name: &str, shown: bool) {
        if self.tagging.catalog.set_shown(name, shown) {
            self.save_tags();
        }
    }

    /// Every tag taken out of the sidebar comes back.
    pub fn show_all_tags(&mut self) {
        let hidden: Vec<String> = self.tagging.catalog.list().iter().filter(|d| !d.shown).map(|d| d.name.clone()).collect();
        for name in hidden {
            self.set_tag_shown(&name, true);
        }
    }

    /// The tags the search suggests for what is typed: those whose name
    /// starts with it, then those containing it, not already chosen.
    pub fn tags_matching(&self, typed: &str) -> Vec<String> {
        let typed = typed.trim().to_lowercase();
        if typed.is_empty() {
            return Vec::new();
        }
        let chosen = match &self.place {
            Place::Tags(names) => names.clone(),
            _ => Vec::new(),
        };
        let fresh = |d: &&crate::tags::TagDef| !chosen.iter().any(|c| same(c, &d.name));
        let list = self.tagging.catalog.list();
        let starts = list.iter().filter(fresh).filter(|d| d.name.to_lowercase().starts_with(&typed));
        let within = list.iter().filter(fresh).filter(|d| !d.name.to_lowercase().starts_with(&typed) && d.name.to_lowercase().contains(&typed));
        starts.chain(within).map(|d| d.name.clone()).collect()
    }

    /// The tags the search is narrowed to (the page shown is theirs).
    pub fn search_tags(&self) -> &[String] {
        match &self.place {
            Place::Tags(names) => names,
            _ => &[],
        }
    }

    /// A tag the search suggested was chosen: the files with it (and the
    /// tags chosen before), wherever they are; the typed words go, the
    /// search keeps the keys.
    pub fn search_tag(&mut self, name: &str) {
        let mut names = self.search_tags().to_vec();
        if !names.iter().any(|n| same(n, name)) {
            names.push(name.to_owned());
        }
        self.go_place(Place::Tags(names));
        self.focus_search();
    }

    /// A tag's chip in the search taken away: the others' files, or, none
    /// left, back where the search started.
    pub fn drop_search_tag(&mut self, name: &str) {
        let rest: Vec<String> = self.search_tags().iter().filter(|n| !same(n, name)).cloned().collect();
        if rest.is_empty() {
            self.back();
        } else {
            self.go_place(Place::Tags(rest));
        }
    }

    /// A tag's page asks the workers for its files.
    pub(super) fn request_tag_page(&mut self, gen: u64, names: Vec<String>) {
        let paths = self.tagging.index.with_all(&names);
        self.send(Req::TagPage { gen, paths, names });
    }

    /// The files of a tag's page arrived: shown, and what was found out
    /// about the rest goes into the index.
    pub(super) fn tag_page_arrived(&mut self, gen: u64, items: Listing, dirs: Vec<PathBuf>, seen: Vec<(PathBuf, Vec<String>)>) {
        let mut changed = false;
        for (path, tags) in &seen {
            changed |= self.tagging.index.note(path, tags);
        }
        if changed {
            self.save_tags();
        }
        let p = &mut self.panes[0];
        if p.is_virtual() && p.gen == gen && matches!(self.place, Place::Tags(_)) {
            p.set_virtual(items, None);
            self.tag_dirs = dirs;
        }
    }

    /// Files' own move, rename or trash took tagged files elsewhere.
    pub(super) fn tags_follow(&mut self, moved: &[(PathBuf, PathBuf)], gone: &[PathBuf]) {
        let t = &mut self.tagging;
        let mut changed = false;
        for (from, to) in moved {
            changed |= t.index.moved(from, to);
        }
        for path in gone {
            changed |= t.index.forget(path);
        }
        if changed {
            self.save_tags();
        }
    }

    /// The page of tag `old` follows its new name.
    fn rename_place(&mut self, old: &str, new: &str) {
        if let Place::Tags(names) = &mut self.place {
            for n in names.iter_mut().filter(|n| same(n, old)) {
                *n = new.to_owned();
            }
        }
    }
}

/// Every file of `index` with its tags.
fn index_entries(index: &Index) -> Vec<(PathBuf, Vec<String>)> {
    index.with_all(&[]).into_iter().map(|p| (p.clone(), index.tags_of(&p).to_vec())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{home, opened};
    use crate::{tags::attr, Confirm, MenuItem, SidebarKey};
    use std::fs;

    fn names(app: &FilesApp) -> Vec<String> {
        app.pane().items().map(|e| e.name.clone()).collect()
    }

    #[test]
    fn the_menu_tags_the_selection_and_its_page_finds_it_wherever_it_is() {
        let h = home("tagpage");
        if !attr::supported(&h) {
            eprintln!("skipped: the temp disk keeps no user attributes");
            return;
        }
        let mut app = opened(&h);
        let i = app.pane().position("setup.sh").unwrap();
        app.open_menu(0, i, (10.0, 10.0));
        assert!(app.menu_groups().concat().contains(&MenuItem::TagRow), "the circles are offered");
        assert_eq!(app.menu_circles()[0].name, "Красный");
        app.menu_action(MenuItem::Tag(0));
        app.wait_idle();
        assert_eq!(attr::read(&h.join("setup.sh")), ["Красный"], "kept in the file");
        let e = app.pane().item(app.pane().position("setup.sh").unwrap()).clone();
        assert_eq!(e.tags, ["Красный"], "the folder was read again");
        assert_eq!(app.tag_catalog().tint(&e.tags), Some(Hue::Red.rgb()));
        assert_eq!(app.tag_mark("красный"), TagMark::All);
        // Tagged elsewhere too: the page shows both, and says where it is.
        app.go(&h.join("projects"));
        app.wait_idle();
        let p = app.pane().position("NovaOS").unwrap();
        app.panes[0].select_only(p);
        app.key(crate::Key::Char('1'), crate::Mods { cmd: true, alt: true, shift: false });
        app.wait_idle();
        app.go_place(Place::Tags(vec!["Красный".into()]));
        app.wait_idle();
        assert_eq!(names(&app), ["NovaOS", "setup.sh"]);
        assert_eq!(app.sidebar_key(), SidebarKey::Tag("Красный".into()));
        assert_eq!(app.title(), "Красный");
        // A file that lost the tag elsewhere leaves the page when it is read again.
        attr::write(&h.join("setup.sh"), &[]).unwrap();
        app.panes[0].reload();
        app.wait_idle();
        assert_eq!(names(&app), ["NovaOS"]);
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn a_tag_renamed_or_deleted_changes_every_file_it_is_on() {
        let h = home("tagrename");
        if !attr::supported(&h) {
            eprintln!("skipped: the temp disk keeps no user attributes");
            return;
        }
        let mut app = opened(&h);
        app.panes[0].select_all();
        app.toggle_tag("Работа");
        app.wait_idle();
        assert!(app.tag_catalog().get("Работа").is_some(), "a new tag joins the sidebar");
        assert_eq!(app.tag_count("Работа"), 2, "projects and setup.sh (hidden .bashrc not shown)");
        app.start_tag_rename("Работа");
        app.insert("Проекты");
        app.field_key(nova_edit::Key::Enter, nova_edit::Mods::default(), &nova_edit::Lines::default());
        app.wait_idle();
        assert_eq!(attr::read(&h.join("setup.sh")), ["Проекты"]);
        assert!(app.tag_catalog().get("Работа").is_none());
        app.ask_delete_tag("Проекты");
        assert_eq!(app.confirm(), Some(&Confirm::DeleteTag("Проекты".into(), 2)));
        app.answer(true);
        app.wait_idle();
        assert!(attr::read(&h.join("setup.sh")).is_empty() && attr::read(&h.join("projects")).is_empty());
        assert!(app.tag_catalog().get("Проекты").is_none());
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn tags_put_on_by_another_program_are_learned_and_kept_for_the_next_window() {
        let h = home("taglearn");
        if !attr::supported(&h) {
            eprintln!("skipped: the temp disk keeps no user attributes");
            return;
        }
        attr::write(&h.join("setup.sh"), &["Red".into(), "Отпуск".into()]).unwrap();
        let app = opened(&h);
        assert!(app.tag_catalog().get("Отпуск").is_some());
        let e = app.pane().item(app.pane().position("setup.sh").unwrap()).clone();
        assert_eq!(app.tag_catalog().colors(&e.tags), [Hue::Red.rgb()], "a Mac's «Red» has its colour, a plain tag none");
        drop(app);
        let again = opened(&h);
        assert_eq!(again.tagging.index.tags_of(&h.join("setup.sh")), ["Red", "Отпуск"], "the index was kept");
        fs::remove_dir_all(h).unwrap();
    }
}
