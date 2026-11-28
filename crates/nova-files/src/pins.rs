// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The folders pinned to the sidebar's «Избранное» and the standard folders
//! taken out of it, as Finder lets you arrange its sidebar. The pins are
//! kept where GTK keeps its bookmarks (`~/.config/gtk-3.0/bookmarks`, a
//! `file://` URI and an optional label a line), so the file choosers of
//! GTK programs show them too; what Files keeps of its own (the standard
//! folders taken out) lives in its state folder. Both through [`PinStore`]:
//! the rules here are pure, the store is the adapter.

mod store;
pub use store::{GtkBookmarks, Keeper, PinStore};

use std::{
    path::{Path, PathBuf},
};

/// A pinned folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    pub path: PathBuf,
    /// The bookmark's own label (GTK lets one be given), else its name.
    pub label: Option<String>,
    /// The folder is there (as last read): a moved or deleted one stays
    /// in the list, greyed, until it is taken out.
    pub present: bool,
}

impl Pin {
    /// What the sidebar calls it.
    pub fn name(&self) -> String {
        self.label.clone().unwrap_or_else(|| self.path.file_name().map_or_else(|| self.path.display().to_string(), |n| n.to_string_lossy().into_owned()))
    }
}

/// The sidebar's arrangement: the pins in order and the keys of the
/// standard folders taken out (`DOWNLOAD`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pins {
    list: Vec<Pin>,
    hidden: Vec<String>,
    /// Lines of the bookmarks file that are not local folders (`sftp://`,
    /// `smb://`): kept as they were when the file is written again.
    others: Vec<String>,
    // Edits since the last acknowledged save. A queued snapshot may overtake an older one.
    edits: Vec<Change>,
    revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Change {
    Place(PathBuf, Option<PathBuf>),
    Remove(PathBuf),
    Show(String, bool),
}

impl Pins {
    /// From the bookmarks file's `text` and the hidden keys' `hidden`
    /// (one a line); `present` says whether a folder is there.
    pub fn parse(text: &str, hidden: &str, present: impl Fn(&Path) -> bool) -> Self {
        let mut pins = Pins::default();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let (uri, label) = line.split_once(' ').map_or((line, None), |(u, l)| (u, Some(l.trim().to_owned()).filter(|l| !l.is_empty())));
            match nova_paths::uri::file_path(uri) {
                Some(path) if !pins.has(&path) => {
                    let present = present(&path);
                    pins.list.push(Pin { path, label, present });
                }
                Some(_) => {}
                None => pins.others.push(line.to_owned()),
            }
        }
        pins.hidden = hidden.lines().map(str::trim).filter(|k| !k.is_empty()).map(str::to_owned).collect();
        pins
    }

    /// The bookmarks file's text: the pins in order, then the lines that
    /// are not local folders.
    pub fn bookmarks(&self) -> String {
        let pins = self.list.iter().map(|p| match &p.label {
            Some(label) => format!("{} {label}", nova_paths::uri::file_uri(&p.path)),
            None => nova_paths::uri::file_uri(&p.path),
        });
        pins.chain(self.others.iter().cloned()).map(|l| l + "\n").collect()
    }

    /// The hidden keys' text, one a line.
    pub fn hidden_text(&self) -> String {
        self.hidden.iter().map(|k| format!("{k}\n")).collect()
    }

    pub fn list(&self) -> &[Pin] {
        &self.list
    }

    pub fn has(&self, path: &Path) -> bool {
        self.list.iter().any(|p| p.path == path)
    }

    /// Pin folder `path` at `at` (the end when None or past it); a folder
    /// pinned already moves there. False when nothing changed.
    pub fn pin(&mut self, path: &Path, at: Option<usize>) -> bool {
        let old = self.list.iter().position(|p| p.path == path);
        let pin = match old {
            Some(i) => self.list.remove(i),
            None => Pin { path: path.to_owned(), label: None, present: true },
        };
        // Moving down past itself: the slot was counted with it still there.
        let at = at.map(|a| if old.is_some_and(|o| o < a) { a - 1 } else { a }).unwrap_or(self.list.len()).min(self.list.len());
        self.list.insert(at, pin);
        if old == Some(at) { return false; }
        self.edits.push(Change::Place(path.to_owned(), self.list.get(at + 1).map(|p| p.path.clone())));
        self.revision += 1;
        true
    }

    /// Take folder `path` out of the sidebar (the folder itself stays).
    pub fn unpin(&mut self, path: &Path) -> bool {
        let before = self.list.len();
        self.list.retain(|p| p.path != path);
        if self.list.len() == before { return false; }
        self.edits.push(Change::Remove(path.to_owned()));
        self.revision += 1;
        true
    }

    /// The standard folder `key` is shown in the sidebar.
    pub fn shows(&self, key: &str) -> bool {
        !self.hidden.iter().any(|k| k == key)
    }

    /// Take the standard folder `key` out of the sidebar, or put it back.
    pub fn set_shown(&mut self, key: &str, shown: bool) -> bool {
        if shown == self.shows(key) {
            return false;
        }
        self.edits.push(Change::Show(key.to_owned(), shown));
        self.revision += 1;
        if shown {
            self.hidden.retain(|k| k != key);
        } else {
            self.hidden.push(key.to_owned());
        }
        true
    }

    /// Some standard folder is taken out.
    pub fn any_hidden(&self) -> bool {
        !self.hidden.is_empty()
    }

    /// Every standard folder back in the sidebar.
    pub fn show_all(&mut self) -> bool {
        let any = self.any_hidden();
        for key in std::mem::take(&mut self.hidden) {
            self.edits.push(Change::Show(key, true));
            self.revision += 1;
        }
        any
    }
}

impl Pins {
    /// Replay only this window's outstanding actions on what GTK currently has.
    fn apply_since(&self, saved: u64, current: &mut Self) {
        let first = self.revision - self.edits.len() as u64;
        for change in self.edits.iter().skip(saved.saturating_sub(first) as usize) {
            match change {
                Change::Place(path, before) => {
                    let at = before.as_ref().and_then(|p| current.list.iter().position(|pin| pin.path == *p));
                    current.pin(path, at);
                }
                Change::Remove(path) => { current.unpin(path); }
                Change::Show(key, shown) => { current.set_shown(key, *shown); }
            }
        }
        current.edits.clear();
        current.revision = self.revision;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pins(text: &str) -> Pins {
        Pins::parse(text, "", |p| !p.ends_with("gone"))
    }

    fn paths(p: &Pins) -> Vec<&str> {
        p.list().iter().map(|p| p.path.to_str().unwrap()).collect()
    }

    #[test]
    fn bookmarks_are_read_as_gtk_writes_them_and_written_back_alike() {
        let text = "file:///home/u/projects/NovaOS\nfile:///home/u/%D0%A1%D1%87%D0%B5%D1%82%D0%B0 Счета\nsftp://host/x Сервер\n\nfile:///home/u/gone\n";
        let p = pins(text);
        assert_eq!(paths(&p), ["/home/u/projects/NovaOS", "/home/u/Счета", "/home/u/gone"]);
        assert_eq!(p.list()[1].name(), "Счета");
        assert_eq!(p.list()[0].name(), "NovaOS");
        assert!(!p.list()[2].present, "a folder that is not there is marked");
        let back = p.bookmarks();
        assert!(back.starts_with("file:///home/u/projects/NovaOS\nfile:///home/u/%D0%A1%D1%87%D0%B5%D1%82%D0%B0 Счета\n"), "{back}");
        assert!(back.contains("sftp://host/x Сервер\n"), "a remote bookmark is kept: {back}");
    }

    #[test]
    fn pins_go_where_they_are_dropped_and_move_without_twins() {
        let mut p = Pins::default();
        assert!(p.pin(Path::new("/a"), None));
        assert!(p.pin(Path::new("/b"), None));
        assert!(p.pin(Path::new("/c"), Some(0)));
        assert_eq!(paths(&p), ["/c", "/a", "/b"]);
        assert!(p.pin(Path::new("/c"), Some(3)), "dragged to the end");
        assert_eq!(paths(&p), ["/a", "/b", "/c"]);
        assert!(!p.pin(Path::new("/a"), Some(1)), "dropped right under itself: no change");
        assert!(p.pin(Path::new("/b"), Some(0)));
        assert_eq!(paths(&p), ["/b", "/a", "/c"]);
        assert!(!p.pin(Path::new("/a"), Some(1)) && !p.pin(Path::new("/a"), Some(2)), "either side of itself");
        assert!(p.unpin(Path::new("/a")) && !p.unpin(Path::new("/a")));
        assert_eq!(paths(&p), ["/b", "/c"]);
    }

    #[test]
    fn standard_folders_are_taken_out_and_put_back() {
        let mut p = Pins::parse("", "DOWNLOAD\n\nMUSIC\n", |_| true);
        assert!(!p.shows("DOWNLOAD") && !p.shows("MUSIC") && p.shows("DESKTOP"));
        assert!(p.set_shown("MUSIC", true) && !p.set_shown("MUSIC", true));
        assert_eq!(p.hidden_text(), "DOWNLOAD\n");
        assert!(p.set_shown("VIDEOS", false));
        assert!(p.show_all() && !p.any_hidden() && !p.show_all());
    }

    #[test]
    fn the_store_reads_nothing_as_empty_and_writes_both_files() {
        let d = std::env::temp_dir().join(format!("nova-files-pins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let store = GtkBookmarks { bookmarks: d.join("gtk-3.0/bookmarks"), hidden: d.join("state/sidebar-hidden") };
        assert_eq!(store.load().unwrap(), (String::new(), String::new()));
        let mut first = Pins::default();
        first.pin(Path::new("/x"), None);
        first.set_shown("MUSIC", false);
        store.update(&|current| first.apply_since(0, current)).unwrap();
        assert_eq!(store.load().unwrap(), ("file:///x\n".into(), "MUSIC\n".into()));
        let keeper = Keeper::new(GtkBookmarks { bookmarks: d.join("b"), hidden: d.join("h") });
        let (mut newer, mut older) = (Pins::default(), Pins::default());
        newer.pin(&d, None);
        older.pin(Path::new("/old"), None);
        keeper.save(2, &newer).unwrap();
        keeper.save(1, &older).unwrap();
        assert_eq!(keeper.load().list()[0].path, d, "a write that came late is skipped");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn pinning_after_an_external_edit_preserves_the_shared_bookmarks() {
        let d = std::env::temp_dir().join(format!("nova-files-pins-external-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let path = d.join("bookmarks");
        std::fs::write(&path, "file:///old\nfile:///work Old name\n").unwrap();
        let keeper = Keeper::new(GtkBookmarks { bookmarks: path.clone(), hidden: d.join("hidden") });
        let mut window = keeper.load();
        std::fs::write(&path, "file:///archive Archive\nfile:///work New name\nsftp://server/docs Remote\n").unwrap();
        window.pin(Path::new("/projects"), None);
        keeper.save(1, &window).unwrap();
        let kept = std::fs::read_to_string(path).unwrap();
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(kept, "file:///archive Archive\nfile:///work New name\nfile:///projects\nsftp://server/docs Remote\n");
    }

    #[test]
    fn two_windows_keep_each_others_edits_and_never_replay_an_acknowledged_pin() {
        let d = std::env::temp_dir().join(format!("nova-files-pins-two-{}", std::process::id()));
        let window = || Keeper::new(GtkBookmarks { bookmarks: d.join("bookmarks"), hidden: d.join("hidden") });
        let (a, b) = (window(), window());
        let (mut left, mut right) = (a.load(), b.load());
        left.pin(Path::new("/first"), None);
        a.save(1, &left).unwrap();
        right.pin(Path::new("/second"), None);
        let mut merged = b.save(1, &right).unwrap().unwrap();
        assert!(merged.unpin(Path::new("/first")));
        b.save(2, &merged).unwrap();
        // A second request queued before A received the first acknowledgment.
        left.pin(Path::new("/third"), None);
        a.save(2, &left).unwrap();
        assert_eq!(a.load().bookmarks(), "file:///second\nfile:///third\n");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn bookmarks_that_cannot_be_read_are_not_written_over() {
        let d = std::env::temp_dir().join(format!("nova-files-pins-unread-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        // A label in an old 8-bit encoding: bytes that are no UTF-8 text.
        let kept = b"file:///home/u/work \xd0\xe0\xe1\xee\xf2\xe0\nsftp://host/x\n";
        std::fs::write(d.join("b"), kept).unwrap();
        let keeper = Keeper::new(GtkBookmarks { bookmarks: d.join("b"), hidden: d.join("h") });
        let mut pins = keeper.load();
        assert!(pins.list().is_empty(), "nothing could be read");
        pins.pin(Path::new("/home/u/new"), None);
        assert!(keeper.save(1, &pins).is_err(), "the write is refused");
        assert_eq!(std::fs::read(d.join("b")).unwrap(), kept, "what the user had is still there");
        // Read once it is text again: writes go on.
        std::fs::write(d.join("b"), "file:///home/u/work\n").unwrap();
        let mut pins = keeper.load();
        pins.pin(Path::new("/home/u/new"), None);
        keeper.save(2, &pins).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("b")).unwrap(), "file:///home/u/work\nfile:///home/u/new\n");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
