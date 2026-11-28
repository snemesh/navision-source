// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The "Файлы" window: view modes, sidebar places, keys and commands, exactly
//! as the prototype's Finder behaves (design/prototype, `drawFinder`).
//!
//! The window never touches the disk: everything it shows (listings, sizes,
//! previews, free space) comes from [`crate::io`] and is picked up by
//! [`FilesApp::pump`]; until an answer is there the window shows what it
//! had or a placeholder. Commands that change files start jobs that run in
//! the background with progress, and Esc cancels them.
//!
//! This module keeps the window's state and its traffic with the workers;
//! the rest is split by what it does: `nav` (folders, clicks), `menu`
//! (context menus and their commands), `info` (titles, sizes, previews),
//! `jobs` (running copies, moves, trashing), `create` (new folders and
//! files), `clip` (copy, cut and paste of files), `undo` (⌘Z and ⇧⌘Z),
//! `props` («Свойства» and permissions), `status` (the status line),
//! `confirm` (questions before what cannot be undone), `keys` (the list's keys), `fields` (the search,
//! rename, address and save name fields), `goto` (typed addresses), `thumbs` (thumbnails in place of icons), `overflow` (the toolbar's «»» in a
//! narrow window) and `pick` (picking for another app).

mod clip;
mod clash;
mod confirm;
mod create;
mod fields;
mod goto;
mod info;
mod jobs;
mod keys;
mod menu;
mod nav;
mod overflow;
mod pick;
mod props;
mod side;
mod status;
mod tag_field;
mod tags;
mod thumbs;
mod undo;

pub use clash::{choice_label, clash_text};
pub use confirm::Confirm;
pub use fields::Focus;
pub use menu::{Menu, MenuItem, MenuOn, Sub};
pub use overflow::Tucked;
pub use props::{Perm, Props, PERMS};
pub use keys::{Key, Mods};
pub use pick::{Accept, NewFolder, PickMode, Picker};
pub use side::SideRow;
pub use tag_field::TagFor;
pub use tags::TagMark;

use crate::{
    entry::Entry,
    io::{Got, Io, Req, Res, Waker},
    listing::Listing,
    Pane,
};
use fields::Fields;
use jobs::Job;
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{atomic::Ordering, Arc},
    time::{Duration, Instant, SystemTime},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Icons,
    List,
    Columns,
    Dual,
}

impl View {
    pub const ALL: [View; 4] = [View::Icons, View::List, View::Columns, View::Dual];
}

/// What the main pane shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Dir,
    Recent,
    Trash,
    /// The files that carry every one of these tags (a tag's page, the
    /// search by tags).
    Tags(Vec<String>),
}

/// Standard user folders (xdg-user-dirs) in the sidebar's order: key in
/// `user-dirs.dirs` (where the folder is: `nova_paths::user_dirs`), sidebar icon.
pub const XDG: [(&str, &str); 8] = [
    ("DESKTOP", "monitor"),
    ("DOCUMENTS", "file"),
    ("DOWNLOAD", "down"),
    ("PICTURES", "eye"),
    ("MUSIC", "vol"),
    ("VIDEOS", "pulse"),
    ("TEMPLATES", "copy"),
    ("PUBLICSHARE", "globe"),
];

/// Something the shell has to do for the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Open with the default application.
    Open(PathBuf),
    /// Open a text file in an editor.
    Edit(PathBuf),
    /// Put text on the clipboard.
    Clipboard(String),
    /// Read the clipboard: its text goes to the field with the keys
    /// ([`FilesApp::insert`]).
    Paste,
    /// Ask the Nova assistant (command bar in ask mode).
    Ask(String),
    /// Put files on the clipboard (⌘C, ⌘X) for this and other apps.
    CopyFiles { paths: Vec<PathBuf>, cut: bool },
    /// Read the clipboard for a paste of files: what it holds goes to
    /// [`FilesApp::pasted_files`] (or `pasted_text`, `pasted_image`).
    PasteFiles,
    /// A terminal in this folder.
    Terminal(PathBuf),
}

/// Quick Look content for the focused item.
#[derive(Debug, Clone, PartialEq)]
pub enum Preview {
    /// A folder: item count and size.
    Folder { items: usize, size: Option<u64> },
    /// First lines of a text file.
    Text(Vec<String>),
    /// A picture (a PDF's first page too), fitted for the panel.
    Picture(crate::ops::Picture),
    /// A Word document's first paragraphs.
    Document(Vec<nova_office::docx::Para>),
    /// A spreadsheet's first sheet, its top left.
    Table(nova_office::sheet::Sheet),
    /// Anything else: big icon with kind and size.
    Icon,
    /// Still being read.
    Loading,
}

/// Sidebar folders, found in the background when the window opens.
#[derive(Debug, Clone, Default)]
pub(crate) struct Places {
    pub projects: Option<PathBuf>,
    /// Existing standard folders: (label, icon, path).
    pub xdg: Vec<(String, &'static str, PathBuf)>,
    /// Standard folders that do not exist yet.
    pub missing: Vec<PathBuf>,
    /// Where the second pane of the dual view starts.
    pub second: Option<PathBuf>,
    /// Files of the templates folder («Создать» lists them).
    pub templates: Vec<PathBuf>,
    /// Disks mounted for the user («Места») and the folders they appear in.
    pub disks: Vec<crate::ops::Volume>,
    pub media: Vec<PathBuf>,
    /// Filled in (false until the background answer arrives).
    pub ready: bool,
}

/// Sidebar highlight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarKey {
    Path(PathBuf),
    Recent,
    Trash,
    Tag(String),
    /// A page of several tags (the search by tags): no row of its own.
    Search,
}

/// The sidebar's sections: «Избранное», «Места», «Теги».
pub const SECTIONS: usize = 3;

/// How long a toast stays on screen.
const TOAST_FOR: Duration = Duration::from_millis(1800);

pub struct FilesApp {
    pub home: PathBuf,
    pub view: View,
    pub place: Place,
    pub panes: [Pane; 2],
    /// Active pane in the dual view.
    pub active: usize,
    pub quicklook: bool,
    /// Quick Look is a window of its own (`nova-files --look`), not a panel
    /// over the list: clicks in the list leave it open.
    pub look_apart: bool,
    /// The open context menu.
    pub menu: Option<Menu>,
    /// «Свойства» of the selection, while open.
    props: Option<Props>,
    /// A question waiting for its answer (see `confirm`).
    confirm: Option<Confirm>,
    /// Questions of running jobs about taken names (see `clash`).
    asks: clash::Asks,
    /// Files cut or pasted (see `clip`).
    clip: clip::Clip,
    /// What ⌘Z and ⇧⌘Z undo and redo.
    history: undo::History,
    /// A folder or file just created: renamed as soon as it is listed.
    rename_new: Option<PathBuf>,
    /// Letters typed on the list to jump to an item, and when the last came.
    typed: Option<(String, Instant)>,
    /// The search query and a new name being typed (see `fields`).
    fields: Fields,
    pub toast: Option<(String, Instant)>,
    /// Vertical scroll per pane (logical px), clamped by the renderer.
    pub scroll: [f32; 2],
    /// How far past an edge each pane is drawn (the rubber band of a
    /// touchpad's pull, set by the window each frame): its rows are drawn
    /// at `scroll + over`.
    pub over: [f32; 2],
    /// The sidebar's scroll and pull past its edge, as `scroll` and `over`
    /// are a pane's (a sidebar taller than a short window).
    pub side_scroll: f32,
    pub side_over: f32,
    /// How far «Свойства» are scrolled when taller than the window.
    pub props_scroll: f32,
    /// Icon grid columns, measured by the renderer for arrow keys.
    pub grid_cols: Cell<usize>,
    io: Io,
    /// Requests sent and not answered yet.
    inflight: usize,
    /// Folder sizes by path, with the folder's mtime they were taken at and
    /// when they were counted.
    sizes: HashMap<PathBuf, (Option<SystemTime>, Option<u64>, Instant)>,
    /// The sizes before `sizes` last filled up: still used, so a folder with
    /// thousands of subfolders is not counted again after a visit elsewhere.
    old_sizes: HashMap<PathBuf, (Option<SystemTime>, Option<u64>, Instant)>,
    size_pending: HashSet<PathBuf>,
    previews: HashMap<PathBuf, (Option<SystemTime>, Preview)>,
    preview_pending: HashSet<PathBuf>,
    thumbs: thumbs::Thumbs,
    /// Parent folders of the columns view.
    columns: HashMap<PathBuf, Arc<Vec<Entry>>>,
    column_pending: HashSet<PathBuf>,
    /// The disk of a folder, and whether it must be read again (a job
    /// that may have filled or freed it finished).
    free: Option<(PathBuf, crate::ops::Space)>,
    free_stale: bool,
    free_pending: bool,
    places: Places,
    /// The sidebar's sections folded away (Finder's «Скрыть»), by index.
    folded: [bool; SECTIONS],
    jobs: Vec<Job>,
    next_job: u64,
    /// Folders the watcher was last told to watch.
    watched: Vec<PathBuf>,
    /// `files` of every trash, as the last trash listing found them.
    trash_files: Vec<PathBuf>,
    /// Picking for another app: its rules (see `pick`).
    pub picker: Option<Picker>,
    /// The sidebar's arrangement: pins, standard folders taken out (see `side`).
    side: side::Side,
    /// The tag a tag menu was open on, while its command runs.
    tag_menu_was: Option<usize>,
    /// The tag catalog and index (see `tags`).
    tagging: tags::Tagging,
    /// The folders a tag's page shows files of, watched while it is open.
    tag_dirs: Vec<PathBuf>,
    status: status::Status,
}

impl FilesApp {
    /// A window whose answers are only seen on the next [`FilesApp::pump`].
    pub fn new(home: &Path) -> Self {
        Self::with_waker(home, Arc::new(|| {}))
    }

    /// `wake` is called from worker threads whenever an answer is ready, so
    /// the shell can wake up, pump and redraw.
    pub fn with_waker(home: &Path, wake: Waker) -> Self {
        let mut app = Self {
            home: home.to_owned(),
            view: View::Icons,
            place: Place::Dir,
            panes: [Pane::open(home), Pane::open(home)],
            active: 0,
            quicklook: false,
            look_apart: false,
            menu: None,
            props: None,
            confirm: None,
            asks: clash::Asks::default(),
            clip: clip::Clip::default(),
            history: undo::History::default(),
            rename_new: None,
            typed: None,
            fields: Fields::default(),
            toast: None,
            scroll: [0.0; 2],
            side_scroll: 0.0,
            side_over: 0.0,
            props_scroll: 0.0,
            over: [0.0; 2],
            grid_cols: Cell::new(1),
            io: Io::new(wake),
            inflight: 0,
            sizes: HashMap::new(),
            old_sizes: HashMap::new(),
            size_pending: HashSet::new(),
            previews: HashMap::new(),
            preview_pending: HashSet::new(),
            thumbs: thumbs::Thumbs::default(),
            columns: HashMap::new(),
            column_pending: HashSet::new(),
            free: None,
            free_stale: false,
            free_pending: false,
            places: Places::default(),
            folded: [false; SECTIONS],
            jobs: Vec::new(),
            next_job: 1,
            watched: Vec::new(),
            trash_files: crate::ops::trash_dir().map(|t| t.join("files")).into_iter().collect(),
            picker: None,
            side: side::Side::new(crate::pins::Keeper::new(crate::pins::GtkBookmarks::of_home(home))),
            tagging: tags::Tagging::new(crate::tags::TagKeeper::new(crate::tags::TagFiles::of_home(home))),
            tag_dirs: Vec::new(),
            tag_menu_was: None,
            status: status::Status::default(),
        };
        app.send(Req::Places { home: home.to_owned() });
        app.read_pins();
        app.read_tags();
        app.pump();
        app
    }

    // Background work.

    fn send(&mut self, req: Req) {
        if self.io.send(req) {
            self.inflight += 1;
        }
    }

    /// Send what the window asked for and take in every answer that has
    /// arrived. Never blocks. True when something changed (or a job is
    /// running) and the window should be redrawn.
    pub fn pump(&mut self) -> bool {
        for i in 0..self.panes.len() {
            if self.panes[i].want_load {
                self.request_listing(i);
            }
        }
        let mut changed = false;
        while let Ok(res) = self.io.results.try_recv() {
            self.apply(res);
            changed = true;
        }
        // A finished answer may have asked for more (a pane opened elsewhere).
        for i in 0..self.panes.len() {
            if self.panes[i].want_load {
                self.request_listing(i);
            }
        }
        self.update_watches();
        changed || !self.jobs.is_empty()
    }

    /// The shown folders (or the trash folders) are watched, and the
    /// folders disks appear in; nothing else.
    fn update_watches(&mut self) {
        let mut dirs: Vec<PathBuf> = Vec::new();
        for (i, p) in self.panes.iter().enumerate() {
            let shown = i == 0 || self.view == View::Dual;
            if !shown {
                continue;
            }
            if !p.is_virtual() {
                dirs.push(p.cwd.clone());
            } else if i == 0 && self.place == Place::Trash {
                dirs.extend(self.trash_files.iter().cloned());
            } else if i == 0 && matches!(self.place, Place::Tags(_)) {
                dirs.extend(self.tag_dirs.iter().cloned());
            }
        }
        dirs.dedup();
        // A disk mounted or taken away shows in «Места».
        dirs.extend(self.places.media.iter().filter(|m| !dirs.contains(m)).cloned().collect::<Vec<_>>());
        if dirs != self.watched {
            self.io.watcher.watch(dirs.clone());
            self.watched = dirs;
        }
    }

    /// Requests the workers have not answered yet (a folder, a column, a
    /// size or a preview being read).
    pub fn reading(&self) -> usize {
        self.inflight
    }

    /// Block until every request and job has been answered, or a job asks
    /// about a taken name (it waits for that answer). For tests and
    /// headless tools only: the window itself never waits.
    pub fn wait_idle(&mut self) {
        loop {
            self.pump();
            if (self.inflight == 0 && self.jobs.is_empty()) || self.clash().is_some() {
                return;
            }
            match self.io.results.recv_timeout(Duration::from_secs(30)) {
                Ok(res) => self.apply(res),
                Err(_) => return,
            }
        }
    }

    fn request_listing(&mut self, i: usize) {
        let gen = self.io.gens.bump_pane(i);
        if i == 0 && self.picker.is_none() && self.view != View::Dual && !self.panes[0].is_virtual() && self.panes[0].view_ticket.is_none() {
            self.panes[0].view_ticket = Some(gen);
            let file = crate::order_store::file(&self.home, &self.panes[0].cwd);
            self.send(Req::ReadView { ticket: gen, file });
        }
        if !self.panes[i].is_virtual() && self.panes[i].sort_ticket.is_none() {
            self.panes[i].sort_ticket = Some(gen);
            let file = crate::order_store::file(&self.home, &self.panes[i].cwd);
            self.send(Req::ReadOrder { pane: i, ticket: gen, file });
        }
        let p = &mut self.panes[i];
        p.want_load = false;
        p.gen = gen;
        p.loading.get_or_insert_with(Instant::now);
        let req = if p.is_virtual() {
            match &self.place {
                Place::Recent => Req::Recent { gen, home: self.home.clone() },
                Place::Trash => Req::Trash { gen, prev: p.listing() },
                Place::Tags(names) => return self.request_tag_page(gen, names.clone()),
                Place::Dir => {
                    p.set_virtual(Listing::default(), None);
                    return;
                }
            }
        } else {
            let stream = p.wants_batches();
            Req::List { pane: i, gen, dir: p.cwd.clone(), stream, prev: (!stream).then(|| p.listing()) }
        };
        self.send(req);
    }

    fn apply(&mut self, res: Res) {
        let res = match res {
            Res::Job { id, job, report } => return self.finish_job(id, job, report),
            Res::Ask { id, question, reply } => return self.asked(id, question, reply),
            Res::Changed { dirs } => return self.changed_outside(&dirs),
            // Not an answer: the listing it belongs to is still on its way.
            Res::Batch { pane, gen, dir, part } => {
                if let Some(p) = self.panes.get_mut(pane).filter(|p| p.gen == gen && !p.is_virtual() && p.cwd == dir) {
                    p.apply_part(part);
                }
                return;
            }
            res => res,
        };
        self.inflight = self.inflight.saturating_sub(1);
        match res {
            Res::Listed { pane, gen, dir, result } => {
                if let Some(p) = self.panes.get_mut(pane) {
                    if p.gen == gen && !p.is_virtual() && p.cwd == dir {
                        match result {
                            Ok(Got::Rest(rest)) => p.finish_parts(rest),
                            Ok(Got::Whole(listing, remap)) => p.apply_listing(Ok(listing), remap),
                            // A file gone to as a folder: its folder is being read instead.
                            Err(err) if p.file_instead(&err) => return,
                            Err(err) => p.apply_listing(Err(err), None),
                        }
                        self.listed(pane);
                        self.learn_tags(pane);
                    }
                }
            }
            Res::Info { path, info } => self.info_arrived(&path, info),
            Res::OpenWith { path, with } => self.open_with_arrived(&path, with),
            Res::Chosen { path, id, all, result } => self.program_chosen(&path, &id, all, result),
            Res::Virtual { gen, items, dirs, remap } => {
                let p = &mut self.panes[0];
                if p.is_virtual() && p.gen == gen {
                    p.set_virtual(items, remap);
                    if self.place == Place::Trash {
                        self.trash_files = dirs;
                    }
                }
            }
            Res::Column { dir, items } => {
                self.column_pending.remove(&dir);
                self.columns.insert(dir, Arc::new(items));
            }
            Res::Size { path, modified, size } => {
                self.size_pending.remove(&path);
                self.sizes.insert(path, (modified, size, Instant::now()));
                self.status.sizes_changed();
            }
            Res::SizeDropped { path } => {
                self.size_pending.remove(&path);
            }
            Res::Preview { path, modified, preview } => {
                self.preview_pending.remove(&path);
                self.previews.insert(path, (modified, preview));
            }
            Res::Thumb { path, px, modified, picture } => self.thumbs.take(path, px, modified, picture),
            Res::Free { path, space } => {
                self.free_pending = false;
                if let Some(s) = space {
                    self.free = Some((path, s));
                }
            }
            Res::Places(places) => {
                let p1 = &self.panes[1];
                if let Some(second) = places.second.as_ref().filter(|_| p1.untouched() && p1.cwd == self.home) {
                    let hidden = p1.show_hidden;
                    self.panes[1] = Pane::open(second);
                    self.panes[1].show_hidden = hidden;
                }
                self.leave_gone_disks(&places.disks);
                let labels: Vec<_> = places.xdg.iter().map(|(label, _, path)| (path.clone(), label.clone())).collect();
                self.panes.iter_mut().for_each(|p| p.set_labels(labels.clone()));
                self.places = places;
            }
            Res::FolderView { ticket, view } => {
                if self.picker.is_none() && !self.panes[0].is_virtual() && self.panes[0].view_ticket == Some(ticket) {
                    match view {
                        Ok(Some(v)) => self.view = v,
                        Ok(None) => {}
                        Err(err) => self.toast(format!("Не удалось прочитать вид папки: {err}")),
                    }
                }
            }
            Res::ViewSaved(Err(err)) => self.toast(format!("Не удалось сохранить вид папки: {err}")),
            Res::ViewSaved(Ok(())) => {}
            Res::Order { pane, ticket, sort } => {
                let p = &mut self.panes[pane];
                if !p.is_virtual() && p.sort_ticket == Some(ticket) {
                    match sort {
                        Ok(sort) => p.set_sort(sort),
                        Err(err) => self.toast(format!("Не удалось прочитать сортировку папки: {err}")),
                    }
                }
            }
            Res::OrderSaved(Err(err)) => self.toast(format!("Не удалось сохранить сортировку папки: {err}")),
            Res::OrderSaved(Ok(())) => {}
            Res::Pins(pins) => self.pins_arrived(pins),
            Res::PinsSaved(gen, result) => self.pins_saved(gen, result),
            Res::Tags(catalog, index) => self.tags_arrived(catalog, index),
            Res::TagsSaved(result) => self.tags_saved(result),
            Res::Retagged { edit, done } => self.retagged(edit, done),
            Res::TagPage { gen, items, dirs, seen } => self.tag_page_arrived(gen, items, dirs, seen),
            Res::Stale | Res::Job { .. } | Res::Ask { .. } | Res::Changed { .. } | Res::Batch { .. } => {}
        }
    }

    /// Another program changed these folders: read the panes showing them
    /// again (selection and focus stay by path).
    fn changed_outside(&mut self, dirs: &[PathBuf]) {
        if self.places.media.iter().any(|m| dirs.contains(m)) {
            self.send(Req::Places { home: self.home.clone() });
        }
        let trash = match self.place {
            Place::Trash => self.trash_files.iter().any(|t| dirs.contains(t)),
            Place::Tags(_) => self.tag_dirs.iter().any(|t| dirs.contains(t)),
            _ => false,
        };
        for (i, p) in self.panes.iter_mut().enumerate() {
            let hit = if p.is_virtual() { i == 0 && trash } else { dirs.contains(&p.cwd) };
            if hit {
                p.refresh();
            }
        }
        for dir in dirs {
            if self.columns.contains_key(dir) && self.column_pending.insert(dir.clone()) {
                self.send(Req::Column { dir: dir.clone() });
            }
        }
    }

    /// Sizes asked for so far are not needed any more (another folder is
    /// shown): the workers skip them.
    fn drop_pending_sizes(&mut self) {
        self.io.gens.sizes.fetch_add(1, Ordering::Relaxed);
        self.size_pending.clear();
    }

    /// The pane commands apply to.
    pub fn pane(&self) -> &Pane {
        &self.panes[self.pane_index()]
    }

    fn pane_mut(&mut self) -> &mut Pane {
        let i = self.pane_index();
        &mut self.panes[i]
    }

    fn pane_index(&self) -> usize {
        if self.view == View::Dual { self.active } else { 0 }
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now()));
    }

    /// The toast while it is visible (1.8 s like the prototype).
    pub fn current_toast(&self) -> Option<&str> {
        self.toast.as_ref().filter(|(_, at)| at.elapsed() < TOAST_FOR).map(|(t, _)| t.as_str())
    }

    /// When the visible toast goes away, so the window is repainted then.
    pub fn toast_ends(&self) -> Option<Instant> {
        self.toast.as_ref().map(|(_, at)| *at + TOAST_FOR).filter(|&end| end > Instant::now())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;

    /// A home folder with a project, a script and a hidden file.
    pub(crate) fn home(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-app-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("projects/NovaOS/design")).unwrap();
        fs::write(d.join("projects/NovaOS/ARCHITECTURE.md"), "# Arch\nline 2").unwrap();
        fs::write(d.join("setup.sh"), "#!/bin/sh\necho hi").unwrap();
        fs::write(d.join(".bashrc"), "x").unwrap();
        d
    }

    /// The window over `h`, its first answers in.
    pub(crate) fn opened(h: &Path) -> FilesApp {
        let mut app = FilesApp::new(h);
        app.wait_idle();
        app
    }

    #[test]
    fn a_disk_coming_or_going_reads_the_places_again() {
        let h = home("media");
        let media = h.join("media");
        fs::create_dir(&media).unwrap();
        let mut app = opened(&h);
        app.places.media = vec![media.clone()];
        app.pump();
        assert!(app.watched.contains(&media) && app.watched.contains(&h), "{:?}", app.watched);
        app.changed_outside(std::slice::from_ref(&media));
        assert_eq!(app.inflight, 1, "the places are asked for");
        app.wait_idle();
        assert!(app.places.media.iter().all(|m| *m != media), "the real roots came back");
        // A pane on a disk that is no longer there goes home.
        let disk = media.join("STICK");
        fs::create_dir(&disk).unwrap();
        app.go(&disk);
        app.wait_idle();
        app.places.disks = vec![crate::ops::Volume { name: "Мой диск".into(), path: disk.clone(), removable: true }];
        assert_eq!(app.folder_name(&disk), "Мой диск", "a disk's folder by the disk's name");
        app.leave_gone_disks(&[]);
        assert_eq!(app.pane().cwd, h);
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn changes_by_other_programs_show_up() {
        let h = home("watch");
        let mut app = opened(&h);
        // The watch is added on the watcher thread; give it a moment.
        std::thread::sleep(Duration::from_millis(200));
        fs::write(h.join("from-outside.txt"), "x").unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while app.panes[0].position("from-outside.txt").is_none() && Instant::now() < until {
            app.pump();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(app.panes[0].position("from-outside.txt").is_some(), "the folder was read again");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn outside_changes_never_starve_a_listing_on_its_way() {
        let h = home("starve");
        let mut app = opened(&h);
        app.reload();
        // Asked for and not taken in yet, however fast the worker is: a
        // `pump` here could already take the answer in (on a loaded
        // machine the test thread may sleep right after asking).
        app.request_listing(0);
        let gen = app.panes[0].gen;
        assert!(app.panes[0].loading.is_some(), "a listing is on its way");
        // The folder changes again and again before it arrives.
        for _ in 0..3 {
            app.changed_outside(std::slice::from_ref(&h));
        }
        assert!(!app.panes[0].want_load, "no new request makes the one on its way out of date");
        // Answers are taken in until the pane has nothing on its way; real
        // outside changes are left out (this test makes its own), and a
        // loaded machine gets all the time it needs.
        let until = Instant::now() + Duration::from_secs(120);
        while app.panes[0].loading.is_some() || app.panes[0].want_load || app.inflight > 0 {
            let left = until.checked_duration_since(Instant::now()).expect("the listings come");
            match app.io.results.recv_timeout(left).expect("the listings come") {
                Res::Changed { .. } => {}
                res => app.apply(res),
            }
            app.pump();
        }
        assert_eq!(app.panes[0].gen, gen + 1, "and is followed by exactly one more");
        assert!(app.panes[0].loading.is_none() && app.panes[0].position("setup.sh").is_some());
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn a_big_folder_comes_in_batches_of_the_newest_listing_only() {
        let h = home("batches");
        let big = h.join("big");
        fs::create_dir(&big).unwrap();
        for i in 0..300 {
            fs::write(big.join(format!("f{i}")), "").unwrap();
        }
        let mut app = opened(&h);
        app.go(&big);
        // Asked for, nothing taken in yet: a `pump` here could take the
        // whole listing in at once if the test thread slept after asking.
        assert!(app.panes[0].want_load);
        app.request_listing(0);
        let gen = app.panes[0].gen;
        let old = crate::listing::Merger::default().part(crate::ops::list(&h).unwrap());
        app.apply(Res::Batch { pane: 0, gen: gen - 1, dir: big.clone(), part: old });
        assert!(app.panes[0].position("setup.sh").is_none(), "a batch of an older listing is dropped");
        let mut partial = 0;
        while app.panes[0].loading.is_some() {
            let res = app.io.results.recv_timeout(Duration::from_secs(30)).unwrap();
            app.apply(res);
            if app.panes[0].is_partial() {
                partial = app.panes[0].len();
                assert!(app.status().0.ends_with('…'), "the count says more is coming");
            }
        }
        assert!((1..300).contains(&partial), "the first entries showed before the rest");
        assert_eq!(app.panes[0].len(), 300);
        assert!(!app.panes[0].is_partial() && !app.status().0.ends_with('…'));
        app.wait_idle();
        assert_eq!(app.inflight, 0);
        fs::remove_dir_all(h).unwrap();
    }
}
