// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the window shows about its folders: titles, breadcrumbs, the
//! sidebar's places, sizes and free space, the status line and Quick Look
//! previews. Sizes and previews come from caches, asked of the workers
//! when missing.

use super::{FilesApp, Place, Preview, SidebarKey, View};
use crate::{entry::Entry, io::Req, Kind};
use std::{
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

/// Folder sizes kept in `sizes`; the generation before stays in
/// `old_sizes`, so up to twice this many are known. Why: each is a path
/// and a few numbers, and a folder with tens of thousands of subfolders
/// must not grow the window's memory without end. If it is hit, the older
/// half is dropped and counted again when shown (a walk on the size pool,
/// off the window's thread). The status line counts at most this many
/// folders (`status.rs`) so its own sizes never push each other out.
pub(super) const SIZES_KEPT: usize = 4096;

/// How old a folder size may get before it is counted again.
pub(super) const SIZE_REFRESH: Duration = Duration::from_secs(30);

impl FilesApp {
    // Titles.

    /// Toolbar title: folder name, "Компьютер", or the special place.
    pub fn title(&self) -> String {
        match &self.place {
            Place::Recent if self.view != View::Dual => "Недавние".into(),
            Place::Trash if self.view != View::Dual => "Корзина".into(),
            Place::Tags(names) if self.view != View::Dual => names.join(" и "),
            _ => self.folder_name(&self.pane().cwd),
        }
    }

    /// What the window calls folder `p`: «Компьютер» for `/`, a standard
    /// folder by its Russian label («Документы» for `~/Documents`), a
    /// disk's folder by the disk's name (its label, as in «Места»), any
    /// other by its name.
    pub fn folder_name(&self, p: &Path) -> String {
        if p == Path::new("/") {
            "Компьютер".into()
        } else if let Some(disk) = self.places.disks.iter().find(|d| d.path == p) {
            disk.name.clone()
        } else if let Some(label) = self.standard_label(p) {
            label.to_owned()
        } else {
            p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        }
    }

    /// The name an item is shown by: a standard folder by its Russian
    /// label («Документы» for `~/Documents`, as Finder shows its
    /// folders), anything else by its own name.
    pub fn shown_name<'a>(&'a self, e: &'a Entry) -> &'a str {
        e.is_dir().then(|| self.standard_label(&e.path)).flatten().unwrap_or(&e.name)
    }

    /// The Russian label of `p` when it is one of the standard folders.
    pub fn standard_label(&self, p: &Path) -> Option<&str> {
        self.places.xdg.iter().find(|(_, _, path)| path == p).map(|(label, _, _)| label.as_str())
    }

    /// Breadcrumb segments: (label, path, is_home_root). Paths under home
    /// start at the home folder, everything else at "Компьютер".
    pub fn crumbs(&self, path: &Path) -> Vec<(String, PathBuf, bool)> {
        let (start, home_root) = if path.starts_with(&self.home) { (self.home.clone(), true) } else { (PathBuf::from("/"), false) };
        let mut out = vec![(self.folder_name(&start), start.clone(), home_root)];
        if let Ok(rest) = path.strip_prefix(&start) {
            let mut cur = start;
            for c in rest.components() {
                cur = cur.join(c);
                out.push((self.folder_name(&cur), cur.clone(), false));
            }
        }
        out
    }

    /// Whether the sidebar's section `i` ([`super::SECTIONS`]) is folded away.
    pub fn folded(&self, i: usize) -> bool {
        self.folded.get(i).copied().unwrap_or(false)
    }

    /// Fold the sidebar's section `i` away, or open it again.
    pub fn fold(&mut self, i: usize) {
        if let Some(f) = self.folded.get_mut(i) {
            *f = !*f;
        }
    }

    /// Sidebar row that is highlighted.
    pub fn sidebar_key(&self) -> SidebarKey {
        match &self.place {
            Place::Recent if self.view != View::Dual => SidebarKey::Recent,
            Place::Trash if self.view != View::Dual => SidebarKey::Trash,
            Place::Tags(names) if self.view != View::Dual && names.len() == 1 => SidebarKey::Tag(names[0].clone()),
            Place::Tags(_) if self.view != View::Dual => SidebarKey::Search,
            _ => SidebarKey::Path(self.pane().cwd.clone()),
        }
    }

    /// Disks mounted for the user, by name.
    pub fn disks(&self) -> &[crate::ops::Volume] {
        &self.places.disks
    }

    /// New places arrived: a pane on a disk that went away (taken out,
    /// unmounted) goes home, as Finder leaves an ejected disk.
    pub(super) fn leave_gone_disks(&mut self, now: &[crate::ops::Volume]) {
        let gone: Vec<PathBuf> = self.places.disks.iter().filter(|d| !now.iter().any(|n| n.path == d.path)).map(|d| d.path.clone()).collect();
        let home = self.home.clone();
        for p in &mut self.panes {
            if !p.is_virtual() && gone.iter().any(|g| p.cwd.starts_with(g)) {
                p.go(&home);
            }
        }
    }

    /// Existing standard folders, in XDG order: (label, icon, path).
    pub fn xdg_dirs(&self) -> Vec<(String, &'static str, PathBuf)> {
        self.places.xdg.clone()
    }

    /// The sidebar folders are known (until then the sidebar shows none and
    /// no "create standard folders" button).
    pub fn places_ready(&self) -> bool {
        self.places.ready
    }

    /// `~/projects`, when it exists.
    pub fn projects_dir(&self) -> Option<PathBuf> {
        self.places.projects.clone()
    }

    // Sizes, previews, free space: from the cache, asked for when missing.

    /// Size of an entry: files directly, folders once their size has been
    /// counted in the background (None until then, or when too big).
    pub fn size_of(&mut self, e: &Entry) -> Option<u64> {
        if e.kind != Kind::Dir {
            return Some(e.size);
        }
        match self.cached_size(e) {
            Some((s, at)) => {
                // A file deep inside may have changed without touching the
                // folder itself: count again now and then, showing the old
                // size meanwhile.
                if at.elapsed() >= SIZE_REFRESH {
                    self.request_size(e);
                }
                s
            }
            None => {
                self.request_size(e);
                None
            }
        }
    }

    /// Size for a column: "4,2 МБ", "…" while counting, "—" when too big.
    pub fn size_text(&mut self, e: &Entry) -> String {
        let known = self.cached_size(e).is_some();
        match self.size_of(e) {
            Some(b) => nova_words::size(b),
            None if !known && self.size_pending.contains(&e.path) => "…".into(),
            None => "—".into(),
        }
    }

    /// The counted size of folder `e` (None inside: too big to count) and
    /// when it was counted, if that was at the folder's current mtime.
    pub(super) fn cached_size(&self, e: &Entry) -> Option<(Option<u64>, Instant)> {
        let &(m, size, at) = self.sizes.get(&e.path).or_else(|| self.old_sizes.get(&e.path))?;
        (m == e.modified).then_some((size, at))
    }

    /// A job changed what is under `paths`: the sizes of the folders
    /// holding them, and of folders among them, are counted again when
    /// shown. A size counted while a copy was still writing into the
    /// folder would otherwise stay, as the folder's own mtime does not
    /// change when a file inside it grows. The old size shows meanwhile.
    pub(super) fn sizes_changed_under(&mut self, paths: &[&Path]) {
        let Some(stale) = Instant::now().checked_sub(SIZE_REFRESH) else { return };
        for (dir, (_, _, at)) in self.sizes.iter_mut().chain(self.old_sizes.iter_mut()) {
            if paths.iter().any(|p| p.starts_with(dir) || dir.starts_with(p)) {
                *at = (*at).min(stale);
            }
        }
    }

    pub(super) fn request_size(&mut self, e: &Entry) {
        // Never a second count of the same folder at once.
        if self.size_pending.contains(&e.path) {
            return;
        }
        if self.sizes.len() > SIZES_KEPT {
            self.old_sizes = std::mem::take(&mut self.sizes);
        }
        self.size_pending.insert(e.path.clone());
        let gen = self.io.gens.sizes.load(Ordering::Relaxed);
        self.send(Req::Size { path: e.path.clone(), modified: e.modified, gen });
    }

    /// The disk of the shown folder (the last known value while a fresh
    /// one is read on the I/O thread). Read again only when the folder
    /// changes or a job finishes, never on a clock.
    pub fn disk(&mut self) -> Option<crate::ops::Space> {
        let cwd = self.pane().cwd.clone();
        let fresh = !self.free_stale && matches!(&self.free, Some((p, _)) if *p == cwd);
        if !fresh && !self.free_pending {
            self.free_pending = true;
            self.free_stale = false;
            self.send(Req::Free { path: cwd });
        }
        self.free.as_ref().map(|(_, s)| *s)
    }

    /// Free bytes on the disk of the shown folder ([`Self::disk`]).
    pub fn free_space(&mut self) -> Option<u64> {
        self.disk().map(|s| s.free)
    }

    /// "~/projects" style path.
    pub fn tilde(&self, p: &Path) -> String {
        nova_paths::xdg::tilde_in(p, &self.home)
    }

    /// The item Quick Look shows.
    pub fn quicklook_entry(&self) -> Option<&Entry> {
        self.pane().cursor_entry().or_else(|| self.pane().selected().next())
    }

    /// Quick Look content: from the cache, [`Preview::Loading`] while read.
    pub fn preview(&mut self, e: &Entry) -> Preview {
        let cached = self.previews.get(&e.path).filter(|(m, _)| *m == e.modified).map(|(_, p)| p.clone());
        match cached {
            Some(Preview::Folder { items, .. }) => Preview::Folder { items, size: self.size_of(e) },
            Some(p) => p,
            None => {
                if !self.preview_pending.contains(&e.path) {
                    if self.previews.len() > 256 {
                        self.previews.clear();
                    }
                    self.preview_pending.insert(e.path.clone());
                    self.send(Req::Preview { path: e.path.clone(), modified: e.modified, kind: e.kind });
                }
                Preview::Loading
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{home, opened};
    use std::fs;

    #[test]
    fn folder_sizes_survive_a_full_cache() {
        let h = home("sizecache");
        let mut app = opened(&h);
        let projects = app.panes[0].items().find(|e| e.name == "projects").unwrap().clone();
        app.size_text(&projects);
        app.wait_idle();
        assert_eq!(app.size_text(&projects), "13 Б");
        // Thousands of folders counted elsewhere since (a big node_modules).
        for i in 0..5000 {
            app.sizes.insert(PathBuf::from(format!("/elsewhere/{i}")), (None, Some(1), Instant::now()));
        }
        let other = Entry { name: "new".into(), path: h.join("new"), kind: Kind::Dir, size: 0, created: None, modified: None, hidden: false, symlink: false, executable: false, tags: Vec::new() };
        app.size_of(&other);
        assert_eq!(app.size_text(&projects), "13 Б", "still known, not counted again");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn a_copy_into_a_folder_counts_its_size_again() {
        let h = home("sizejob");
        let mut app = opened(&h);
        let projects = app.panes[0].items().find(|e| e.name == "projects").unwrap().clone();
        app.size_text(&projects);
        app.wait_idle();
        assert_eq!(app.size_text(&projects), "13 Б");
        // A file inside grows; the folder's mtime stays.
        fs::write(h.join("projects/NovaOS/ARCHITECTURE.md"), "# Arch\nline 2\nline 3, much longer").unwrap();
        let mtime = |p: &Path| fs::metadata(p).unwrap().modified().unwrap();
        assert_eq!(mtime(&h.join("projects")), projects.modified.unwrap());
        app.size_text(&projects);
        app.wait_idle();
        assert_eq!(app.size_text(&projects), "13 Б", "cached: nothing says it changed");
        app.transfer(&[h.join("setup.sh")], &h.join("projects/NovaOS/design"), true);
        app.wait_idle();
        let projects = app.panes[0].items().find(|e| e.name == "projects").unwrap().clone();
        app.size_text(&projects);
        app.wait_idle();
        assert_eq!(app.size_text(&projects), "50 Б", "the copy's folder and those above it are counted again");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn folder_sizes_and_places_come_from_the_background() {
        let h = home("sizes");
        let mut app = opened(&h);
        let projects = app.panes[0].items().find(|e| e.name == "projects").unwrap().clone();
        assert_eq!(app.size_text(&projects), "…", "counting");
        app.wait_idle();
        assert_eq!(app.size_text(&projects), "13 Б");
        assert_eq!(app.projects_dir(), Some(h.join("projects")));
        app.go_place(Place::Recent);
        app.wait_idle();
        assert!(app.panes[0].items().any(|e| e.name == "setup.sh"), "changed today");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn statuses_and_previews() {
        let h = home("status");
        let mut app = opened(&h);
        let (lead, _, hidden) = app.status();
        assert_eq!((lead.as_str(), hidden), ("2 объекта", 1));
        assert_eq!(app.crumbs(&h.join("projects/NovaOS")).iter().map(|c| c.0.as_str()).collect::<Vec<_>>()[1..], ["projects", "NovaOS"]);
        let setup = Entry::from_path(&h.join("setup.sh")).unwrap();
        assert_eq!(app.preview(&setup), Preview::Loading, "read in the background");
        app.wait_idle();
        assert!(matches!(app.preview(&setup), Preview::Text(l) if l[1] == "echo hi"));
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn the_disk_is_read_again_only_for_another_folder_or_after_a_job() {
        let h = home("diskspace");
        let mut app = opened(&h);
        assert!(app.disk().is_none() && app.free_pending, "asked on the I/O thread");
        app.wait_idle();
        let space = app.disk().expect("read");
        assert!(space.total >= space.free && space.total > 0);
        assert!(!app.free_pending, "the same folder: nothing asked again");
        app.free_stale = true;
        assert_eq!(app.disk(), Some(space), "the last value while a fresh one comes");
        assert!(app.free_pending, "a finished job asks again");
        app.wait_idle();
        let sub = app.panes[0].items().find(|e| e.is_dir()).unwrap().path.clone();
        app.go(&sub);
        app.wait_idle();
        app.disk();
        assert!(app.free_pending, "another folder asks again");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn sidebar_sections_fold_and_open_again() {
        let h = home("fold");
        let mut app = opened(&h);
        assert!(!app.folded(1));
        app.fold(1);
        assert!(app.folded(1) && !app.folded(0));
        app.fold(1);
        assert!(!app.folded(1));
        app.fold(9);
        assert!(!app.folded(9), "no such section: nothing folds");
        fs::remove_dir_all(h).unwrap();
    }
}
