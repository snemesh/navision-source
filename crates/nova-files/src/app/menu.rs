// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Context menus: which commands a right click offers (on items, on the
//! empty space of a folder, in the trash, behind the toolbar's «+»), their
//! submenus «Создать» and «Сортировать», on a row of the sidebar's
//! «Избранное», and what each command does
//! (the toolbar's «»» is `overflow`'s). The
//! window draws the groups it is given and sends the chosen item back.

use super::{side::SideRow, Effect, FilesApp, Place, Tucked, View};
use crate::{ops, sort::SortBy, tags::Hue, Kind};

/// Context menu commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuItem {
    Open,
    QuickLook,
    /// A terminal in the folder (the selected one, or the one shown).
    Terminal,
    Rename,
    Duplicate,
    Copy,
    Cut,
    Paste,
    CopyPath,
    Compress,
    Extract,
    /// «Свойства»: size, dates, owner and permissions.
    Info,
    Ask,
    Trash,
    /// Out of the trash, back where it was.
    Restore,
    DeleteForever,
    EmptyTrash,
    /// Opens a submenu.
    Sub(Sub),
    NewFolder,
    NewFile,
    /// A file of the templates folder, by its index in [`FilesApp::templates`].
    Template(usize),
    /// Finder's «Новая папка с объектами»: the selection moves into it.
    NewFolderWith,
    SortBy(SortBy),
    SortDown(bool),
    Hidden,
    AskFolder,
    Undo,
    /// A view, from «»» when the toolbar's views were tucked away.
    View(View),
    /// «Действия», from «»»: the action menu in its place.
    Actions,
    /// «Поиск», from «»»: the search takes the keys.
    Search,
    /// «Добавить в боковое меню»: the selected folders, or the one shown.
    Pin,
    /// «Убрать из бокового меню»: the row the menu is on.
    Unpin(SideRow),
    /// «Вернуть стандартные папки» taken out of the sidebar.
    ShowStandards,
    /// The row of tag circles (drawn as one row, each circle a `Tag`).
    TagRow,
    /// A circle of that row: the `n`th tag the sidebar shows, on or off
    /// the selection.
    Tag(u8),
    /// «Теги…»: «Свойства» with the tag field taking the keys.
    TagsMore,
    /// The sidebar's tag menu: rename, its colour (a row of circles,
    /// `TagHue`), out of the sidebar, gone.
    TagRename,
    TagHues,
    TagHue(Option<Hue>),
    TagHide,
    TagDelete,
    /// «Вернуть все теги» taken out of the sidebar.
    ShowTags,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sub {
    New,
    Sort,
}

/// What a menu was opened on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuOn {
    /// The selected items.
    Items,
    /// The empty space of the shown folder.
    Folder,
    /// Only what can be created (the «Создать» submenu on its own).
    New,
    /// The toolbar's sort button: the orders and hidden files.
    Sort,
    /// The toolbar's «»»: what did not fit a narrow window.
    Overflow(Tucked),
    /// A row of the sidebar's «Избранное».
    Side(SideRow),
    /// A tag of the sidebar, by its place in the catalog.
    Tag(u16),
}

/// An open context menu: where (window-content relative, logical px), on
/// what, the submenu shown next to it and the row under the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Menu {
    pub at: (f32, f32),
    pub on: MenuOn,
    pub sub: Option<Sub>,
    pub hot: Option<MenuItem>,
}

impl FilesApp {
    /// Right click on item `i`: the menu for the selection (the item is
    /// selected first unless it already is).
    pub fn open_menu(&mut self, pane: usize, i: usize, at: (f32, f32)) {
        if !self.panes[pane].is_selected(i) {
            self.panes[pane].select_only(i);
        }
        self.active = pane;
        self.close_overlays();
        self.menu = Some(Menu { at, on: MenuOn::Items, sub: None, hot: None });
    }

    /// Right click on the empty space of pane `pane`.
    pub fn open_folder_menu(&mut self, pane: usize, at: (f32, f32)) {
        if self.view == View::Dual {
            self.active = pane;
        }
        self.close_overlays();
        self.panes[pane].clear_selection();
        self.menu = Some(Menu { at, on: MenuOn::Folder, sub: None, hot: None });
        self.read_templates_again();
    }

    /// The toolbar's «+»: what can be created here.
    pub fn open_new_menu(&mut self, at: (f32, f32)) {
        self.close_overlays();
        self.menu = Some(Menu { at, on: MenuOn::New, sub: None, hot: None });
        self.read_templates_again();
    }

    /// The toolbar's sort button: how the folder is ordered.
    pub fn open_sort_menu(&mut self, at: (f32, f32)) {
        self.close_overlays();
        self.menu = Some(Menu { at, on: MenuOn::Sort, sub: None, hot: None });
    }

    /// The toolbar's «⋯» (Finder's action menu): what the selection's
    /// context menu offers, or the folder's when nothing is selected.
    pub fn open_action_menu(&mut self, at: (f32, f32)) {
        let on = if self.pane().selected_count() == 0 { MenuOn::Folder } else { MenuOn::Items };
        self.close_overlays();
        self.menu = Some(Menu { at, on, sub: None, hot: None });
        if on == MenuOn::Folder {
            self.read_templates_again();
        }
    }

    /// Right click on a row of «Избранное».
    pub fn open_side_menu(&mut self, row: SideRow, at: (f32, f32)) {
        self.close_overlays();
        self.menu = Some(Menu { at, on: MenuOn::Side(row), sub: None, hot: None });
    }

    /// Right click on the sidebar's tag `name`.
    pub fn open_tag_menu(&mut self, name: &str, at: (f32, f32)) {
        let Some(i) = self.tag_catalog().list().iter().position(|d| d.name == name) else { return };
        self.close_overlays();
        self.menu = Some(Menu { at, on: MenuOn::Tag(i as u16), sub: None, hot: None });
    }

    /// The tag a tag menu is open on.
    pub fn menu_tag(&self) -> Option<&crate::tags::TagDef> {
        match self.menu?.on {
            MenuOn::Tag(i) => self.tag_catalog().list().get(usize::from(i)),
            _ => None,
        }
    }

    /// The tags the menu's circles stand for: the first seven the sidebar shows.
    pub fn menu_circles(&self) -> Vec<&crate::tags::TagDef> {
        self.tag_catalog().shown().take(7).collect()
    }

    /// Show submenu `sub` next to the menu (hover or click on its row).
    pub fn open_sub(&mut self, sub: Option<Sub>) {
        if let Some(m) = &mut self.menu {
            m.sub = sub;
        }
    }

    /// The pointer is over row `item` of the menu or its submenu (`None`:
    /// over neither); true when that lit another row.
    pub fn light_menu(&mut self, item: Option<MenuItem>) -> bool {
        let Some(m) = &mut self.menu else { return false };
        let changed = m.hot != item;
        m.hot = item;
        changed
    }

    /// The open menu's commands in groups (drawn with gaps between them).
    pub fn menu_groups(&self) -> Vec<Vec<MenuItem>> {
        use MenuItem as M;
        let Some(menu) = self.menu else { return Vec::new() };
        let pane = self.pane();
        let sel: Vec<_> = pane.selected().collect();
        let one = sel.len() == 1;
        let trash = self.place == Place::Trash;
        let real = !pane.is_virtual();
        let groups = match menu.on {
            MenuOn::New => return vec![self.sub_items(Sub::New)],
            MenuOn::Sort => vec![self.sub_items(Sub::Sort), vec![M::Hidden]],
            MenuOn::Overflow(t) => self.overflow_groups(t),
            MenuOn::Side(row) => {
                let restore = if self.any_standard_hidden() { vec![M::ShowStandards] } else { Vec::new() };
                vec![vec![M::Unpin(row)], restore]
            }
            MenuOn::Tag(_) => {
                let restore = if self.tag_catalog().list().iter().any(|d| !d.shown) { vec![M::ShowTags] } else { Vec::new() };
                vec![vec![M::TagRename, M::TagHues], vec![M::TagHide], restore, vec![M::TagDelete]]
            }
            MenuOn::Items if trash => vec![vec![M::Restore], vec![M::QuickLook, M::Info, M::CopyPath], vec![M::DeleteForever]],
            MenuOn::Items => {
                // Finder's order: open, the trash, what it is and what
                // becomes of it, the clipboard, then Nova.
                let dir = one && sel[0].is_dir();
                let mut open = Vec::new();
                if one {
                    open.push(M::Open);
                }
                if dir {
                    open.push(M::Terminal);
                }
                let mut item = vec![M::Info];
                if one {
                    item.push(M::Rename);
                }
                if one && sel[0].kind == Kind::File && ops::is_archive(&sel[0].name) {
                    item.push(M::Extract);
                }
                item.extend([M::Compress, M::Duplicate]);
                if real && sel.len() > 1 {
                    item.push(M::NewFolderWith);
                }
                item.push(M::QuickLook);
                if real && sel.iter().all(|e| e.is_dir()) {
                    item.push(M::Pin);
                }
                let tags = if trash { Vec::new() } else { vec![M::TagRow, M::TagsMore] };
                vec![open, vec![M::Trash], item, vec![M::Cut, M::Copy, M::CopyPath], tags, vec![M::Ask]]
            }
            MenuOn::Folder if trash => vec![vec![M::Sub(Sub::Sort)], vec![M::EmptyTrash]],
            MenuOn::Folder => {
                // Finder's order: create, what the folder is, the
                // clipboard, how it is shown, then Nova.
                let mut new = Vec::new();
                let mut folder = Vec::new();
                let mut paste = Vec::new();
                if real {
                    new.push(M::Sub(Sub::New));
                    folder.extend([M::Info, M::Terminal, M::Pin]);
                    paste.push(M::Paste);
                }
                if self.can_undo() {
                    paste.push(M::Undo);
                }
                vec![new, folder, paste, vec![M::Sub(Sub::Sort), M::Hidden], vec![M::AskFolder]]
            }
        };
        groups.into_iter().filter(|g| !g.is_empty()).collect()
    }

    /// The commands of submenu `sub`.
    pub fn sub_items(&self, sub: Sub) -> Vec<MenuItem> {
        use MenuItem as M;
        match sub {
            Sub::New => {
                let mut v = vec![M::NewFolder, M::NewFile];
                v.extend((0..self.templates().len()).map(M::Template));
                v
            }
            Sub::Sort => {
                let mut v: Vec<MenuItem> = SortBy::ALL.iter().map(|&b| M::SortBy(b)).collect();
                v.extend([M::SortDown(false), M::SortDown(true)]);
                v
            }
        }
    }

    /// Whether `item` shows a check mark (the order chosen, hidden files shown).
    pub fn checked(&self, item: MenuItem) -> bool {
        let sort = self.pane().sort();
        match item {
            MenuItem::SortBy(b) => sort.by == b,
            MenuItem::SortDown(d) => sort.down == d,
            MenuItem::Hidden => self.pane().show_hidden,
            MenuItem::TagHue(h) => self.menu_tag().is_some_and(|d| d.hue == h),
            MenuItem::View(v) => self.view == v,
            _ => false,
        }
    }

    pub fn menu_action(&mut self, item: MenuItem) -> Option<Effect> {
        if let MenuItem::Sub(sub) = item {
            self.open_sub(Some(sub));
            return None;
        }
        let at = self.menu.map_or((0.0, 0.0), |m| m.at);
        self.tag_menu_was = match self.menu.map(|m| m.on) {
            Some(MenuOn::Tag(i)) => Some(usize::from(i)),
            _ => None,
        };
        self.menu = None;
        let pane = self.pane_index();
        match item {
            MenuItem::Open => {
                let i = self.pane().first_selected()?;
                return self.open(pane, i);
            }
            MenuItem::QuickLook => self.quicklook = true,
            MenuItem::Terminal => return self.terminal_here(),
            MenuItem::Rename => self.start_rename(),
            MenuItem::Duplicate => self.duplicate(),
            MenuItem::Copy => return self.copy_selection(false),
            MenuItem::Cut => return self.copy_selection(true),
            MenuItem::Paste => return self.paste(false),
            MenuItem::CopyPath => {
                let path = self.pane().selected().next().map(|e| e.path.clone()).unwrap_or_else(|| self.pane().cwd.clone());
                let text = self.tilde(&path);
                self.toast(format!("Путь скопирован: {text}"));
                return Some(Effect::Clipboard(path.to_string_lossy().into_owned()));
            }
            MenuItem::Compress => self.compress_selection(),
            MenuItem::Extract => self.extract_selection(),
            MenuItem::Info => self.open_props(),
            MenuItem::Ask => {
                let names: Vec<String> = self.pane().selected().map(|e| e.name.clone()).collect();
                return Some(Effect::Ask(match names.as_slice() {
                    [one] => format!("Расскажи про «{one}»"),
                    many => format!("Что общего у {}?", many.join(", ")),
                }));
            }
            MenuItem::Trash => self.trash_selection(),
            MenuItem::Restore => self.restore_selection(),
            MenuItem::DeleteForever => self.ask_delete_forever(),
            MenuItem::EmptyTrash => self.ask_empty_trash(),
            MenuItem::NewFolder => self.new_folder(),
            MenuItem::NewFile => self.new_file(None),
            MenuItem::Template(i) => self.new_file(Some(i)),
            MenuItem::NewFolderWith => self.new_folder_with_selection(),
            MenuItem::SortBy(by) => {
                let current = self.pane().sort();
                if current.by != by {
                    self.set_sort(current.clicked(by));
                }
            }
            MenuItem::SortDown(down) => {
                let by = self.pane().sort().by;
                self.set_sort(crate::Sort { by, down });
            }
            MenuItem::Hidden => self.toggle_hidden(),
            MenuItem::AskFolder => return Some(self.ask_folder()),
            MenuItem::Undo => self.undo(),
            MenuItem::View(v) => self.choose_view(v),
            MenuItem::Actions => self.open_action_menu(at),
            MenuItem::Search => self.focus_search(),
            MenuItem::Pin => self.pin_selection(),
            MenuItem::Unpin(row) => self.side_remove(row),
            MenuItem::ShowStandards => self.show_standards(),
            MenuItem::Tag(n) => {
                let name = self.menu_circles().get(usize::from(n)).map(|d| d.name.clone());
                if let Some(name) = name {
                    self.toggle_tag(&name);
                }
            }
            MenuItem::TagsMore => self.start_tag_add(),
            MenuItem::TagRename | MenuItem::TagHue(_) | MenuItem::TagHide | MenuItem::TagDelete => {
                // The menu was closed above: the tag it was on, by its place.
                let at_menu = self.tag_menu_was.take();
                let name = at_menu.and_then(|i| self.tag_catalog().list().get(i).map(|d| d.name.clone()));
                let name = name?;
                match item {
                    MenuItem::TagRename => self.start_tag_rename(&name),
                    MenuItem::TagHue(h) => self.set_tag_hue(&name, h),
                    MenuItem::TagHide => self.set_tag_shown(&name, false),
                    _ => self.ask_delete_tag(&name),
                }
            }
            MenuItem::ShowTags => self.show_all_tags(),
            MenuItem::Sub(_) | MenuItem::TagRow | MenuItem::TagHues => {}
        }
        None
    }

    /// Remember an ordinary folder's order. Two panes showing the same
    /// folder also agree while the preference is being saved.
    pub fn set_sort(&mut self, sort: crate::Sort) {
        if self.pane().is_virtual() {
            self.pane_mut().set_sort(sort);
            return;
        }
        let dir = self.pane().cwd.clone();
        for p in self.panes.iter_mut().filter(|p| !p.is_virtual() && p.cwd == dir) {
            // Listing generations start at one. Zero means explicitly chosen.
            p.sort_ticket = Some(0);
            p.set_sort(sort);
        }
        let file = crate::order_store::file(&self.home, &dir);
        if self.io.send(crate::io::Req::SaveOrder { file, sort }) {
            self.inflight += 1;
        } else {
            self.toast("Не удалось сохранить сортировку папки");
        }
    }

    /// A click on a list column head: that column, or the other direction.
    pub fn sort_by(&mut self, by: SortBy) {
        let sort = self.pane().sort().clicked(by);
        self.set_sort(sort);
    }

    /// «Открыть в терминале»: the selected folder, else the one shown.
    pub fn terminal_here(&mut self) -> Option<Effect> {
        let dir = match self.pane().selected().next() {
            Some(e) if e.is_dir() && self.pane().selected_count() == 1 => e.path.clone(),
            _ if self.pane().is_virtual() => return None,
            _ => self.pane().cwd.clone(),
        };
        Some(Effect::Terminal(dir))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{home, opened};
    use std::fs;

    #[test]
    fn items_get_their_commands_and_the_empty_space_its_own() {
        let h = home("menus");
        let mut app = opened(&h);
        let i = app.panes[0].position("projects").unwrap();
        app.open_menu(0, i, (10.0, 10.0));
        let all: Vec<MenuItem> = app.menu_groups().concat();
        for want in [MenuItem::Open, MenuItem::Terminal, MenuItem::Rename, MenuItem::Copy, MenuItem::Cut, MenuItem::Duplicate, MenuItem::Info, MenuItem::Trash] {
            assert!(all.contains(&want), "{want:?}");
        }
        assert!(!all.contains(&MenuItem::Paste), "nothing to paste onto an item");
        app.open_folder_menu(0, (10.0, 10.0));
        assert!((app.pane().selected_count() == 0));
        let all: Vec<MenuItem> = app.menu_groups().concat();
        for want in [MenuItem::Sub(Sub::New), MenuItem::Paste, MenuItem::Sub(Sub::Sort), MenuItem::Hidden, MenuItem::Terminal, MenuItem::Info] {
            assert!(all.contains(&want), "{want:?}");
        }
        app.menu_action(MenuItem::Sub(Sub::Sort));
        assert_eq!(app.menu.unwrap().sub, Some(Sub::Sort), "a submenu opens next to the menu");
        assert!(app.checked(MenuItem::SortBy(SortBy::Name)) && app.checked(MenuItem::SortDown(false)));
        app.menu_action(MenuItem::SortBy(SortBy::Size));
        assert!(app.menu.is_none());
        assert_eq!(app.pane().sort().by, SortBy::Size);
        app.open_new_menu((0.0, 0.0));
        assert_eq!(app.menu_groups(), vec![vec![MenuItem::NewFolder, MenuItem::NewFile]]);
        drop(app);
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn each_folder_keeps_its_order_across_windows_and_history() {
        let h = home("sort-folders");
        let project = h.join("projects");
        let mut app = opened(&h);
        // Queue another read, then choose before the window consumes its answer.
        let ticket = app.panes[0].sort_ticket.unwrap();
        let file = crate::order_store::file(&h, &h);
        app.send(crate::io::Req::ReadOrder { pane: 0, ticket, file });
        app.menu_action(MenuItem::SortBy(SortBy::Modified));
        app.wait_idle();
        let newest = crate::Sort { by: SortBy::Modified, down: true };
        assert_eq!(app.pane().sort(), newest);
        app.go(&project);
        app.wait_idle();
        assert_eq!(app.pane().sort(), crate::Sort::default());
        app.menu_action(MenuItem::SortBy(SortBy::Created));
        app.menu_action(MenuItem::SortDown(false));
        app.menu_action(MenuItem::SortBy(SortBy::Created));
        let oldest = crate::Sort { by: SortBy::Created, down: false };
        assert_eq!(app.pane().sort(), oldest, "choosing the same field keeps its direction");
        app.back();
        app.wait_idle();
        assert_eq!(app.pane().sort(), newest);
        drop(app);
        let mut again = opened(&h);
        assert_eq!(again.pane().sort(), newest);
        again.go(&project);
        again.wait_idle();
        assert_eq!(again.pane().sort(), oldest);
        // Close immediately after a change, before another frame.
        again.sort_by(SortBy::Created);
        drop(again);
        let mut last = opened(&h);
        last.go(&project);
        last.wait_idle();
        assert_eq!(last.pane().sort(), crate::Sort { by: SortBy::Created, down: true });
        drop(last);
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn menus_come_in_finders_order_and_the_toolbar_opens_its_own() {
        let h = home("findermenus");
        let mut app = opened(&h);
        let i = app.panes[0].position("projects").unwrap();
        app.open_menu(0, i, (10.0, 10.0));
        let groups = app.menu_groups();
        assert_eq!(groups[0][0], MenuItem::Open, "open first");
        assert_eq!(groups[1], vec![MenuItem::Trash], "then the trash");
        assert_eq!(groups[2][0], MenuItem::Info, "then what it is");
        assert_eq!(groups.last().unwrap(), &vec![MenuItem::Ask], "Nova last");
        // «⋯» acts on the selection, or on the folder when nothing is selected.
        app.open_action_menu((0.0, 0.0));
        assert_eq!(app.menu.unwrap().on, MenuOn::Items);
        app.pane_mut().clear_selection();
        app.open_action_menu((0.0, 0.0));
        assert_eq!(app.menu.unwrap().on, MenuOn::Folder);
        assert_eq!(app.menu_groups()[0], vec![MenuItem::Sub(Sub::New)], "creating comes first");
        app.open_sort_menu((0.0, 0.0));
        let sort = app.menu_groups();
        assert!(sort[0].contains(&MenuItem::SortBy(SortBy::Modified)) && sort[1] == vec![MenuItem::Hidden]);
        fs::remove_dir_all(h).unwrap();
    }

        #[test]
    fn the_trash_offers_restore_and_delete() {
        let h = home("trashmenu");
        let mut app = opened(&h);
        app.go_place(Place::Trash);
        app.open_folder_menu(0, (0.0, 0.0));
        assert!(app.menu_groups().concat().contains(&MenuItem::EmptyTrash));
        assert!(!app.menu_groups().concat().contains(&MenuItem::Sub(Sub::New)), "nothing is created in the trash");
        fs::remove_dir_all(h).unwrap();
    }
}
