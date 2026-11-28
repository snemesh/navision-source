// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Files through the clipboard: ⌘C and ⌘X put the selection there as file
//! lists other programs understand, ⌘V copies (or, after a cut, moves)
//! what is there into the folder shown, ⌥⌘V always moves (Finder), ⌘D
//! duplicates. A pasted picture becomes a PNG file; pasted text that is a
//! list of absolute paths is taken as files (a terminal's `realpath`).

use super::{Effect, FilesApp};
use crate::{io::JobKind, OBJECTS};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::Arc,
};

#[derive(Debug, Default)]
pub(super) struct Clip {
    /// Cut by this window and not pasted yet: drawn dimmed. A set, shared
    /// with the renderer: a frame looks up its rows, never copies it.
    cut: Arc<HashSet<PathBuf>>,
    /// The paste on its way moves, whatever the clipboard says.
    moving: bool,
    /// Moved by the last cut and paste: the clipboard still names them.
    moved: Vec<PathBuf>,
}

impl FilesApp {
    /// ⌘C (`cut`: ⌘X): the selection goes on the clipboard.
    pub fn copy_selection(&mut self, cut: bool) -> Option<Effect> {
        let paths = self.pane().selected_paths();
        if paths.is_empty() {
            self.toast("Сначала выберите файлы");
            return None;
        }
        self.clip.cut = Arc::new(if cut { paths.iter().cloned().collect() } else { HashSet::new() });
        self.clip.moved.clear();
        let what = nova_words::count(paths.len(), OBJECTS);
        self.toast(if cut { format!("Вырезано: {what} — вставьте в другой папке") } else { format!("Скопировано в буфер: {what}") });
        Some(Effect::CopyFiles { paths, cut })
    }

    /// ⌘V (`moving`: ⌥⌘V): read the clipboard for a paste into the folder shown.
    pub fn paste(&mut self, moving: bool) -> Option<Effect> {
        if self.pane().is_virtual() {
            self.toast("Сюда нельзя вставить");
            return None;
        }
        self.clip.moving = moving;
        Some(Effect::PasteFiles)
    }

    /// The clipboard held files: copy them here, or move them when they
    /// were cut (here or in another file manager) or ⌥⌘V asked for it.
    pub fn pasted_files(&mut self, paths: Vec<PathBuf>, cut: bool) {
        let moving = std::mem::take(&mut self.clip.moving) || cut || (!self.clip.cut.is_empty() && self.clip.cut.len() == paths.len() && paths.iter().all(|p| self.clip.cut.contains(p)));
        if moving && paths == self.clip.moved {
            self.toast("Уже перемещено");
            return;
        }
        let dest = self.pane().cwd.clone();
        self.transfer(&paths, &dest, !moving);
        if moving {
            self.clip.cut = Arc::default();
            self.clip.moved = paths;
        }
    }

    /// The clipboard held text: absolute paths, one a line, are files;
    /// anything else is not ours to paste.
    pub fn pasted_text(&mut self, text: &str) {
        let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        let paths: Option<Vec<PathBuf>> = lines.iter().map(|l| l.starts_with('/').then(|| PathBuf::from(l))).collect();
        match paths.filter(|p| !p.is_empty()) {
            Some(paths) => self.pasted_files(paths, false),
            None => {
                self.clip.moving = false;
                self.toast("В буфере обмена нет файлов");
            }
        }
    }

    /// The clipboard held a picture: it is saved here as a file.
    pub fn pasted_image(&mut self, mime: &str, bytes: Vec<u8>) {
        self.clip.moving = false;
        let ext = match mime {
            "image/jpeg" => "jpg",
            "image/webp" => "webp",
            _ => "png",
        };
        let dir = self.pane().cwd.clone();
        self.start_job(JobKind::Save { dir, name: format!("Вставленное изображение.{ext}"), bytes: bytes.into() }, 1);
    }

    /// ⌘D: copies of the selection next to it («отчёт копия.txt»). A tag's
    /// page or «Недавние» lists items of many folders: each copy goes into
    /// its own original's folder, one copy job a folder.
    pub fn duplicate(&mut self) {
        let mut by_dir: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
        for path in self.pane().selected_paths() {
            let Some(dir) = path.parent() else { continue };
            match by_dir.iter_mut().find(|(d, _)| d == dir) {
                Some((_, paths)) => paths.push(path),
                None => by_dir.push((dir.to_owned(), vec![path])),
            }
        }
        if by_dir.is_empty() {
            self.toast("Сначала выберите файлы");
            return;
        }
        for (dir, paths) in by_dir {
            self.transfer(&paths, &dir, true);
        }
    }

    /// Everything cut and not pasted yet, for a frame to look its rows up in.
    pub fn cut_paths(&self) -> Arc<HashSet<PathBuf>> {
        self.clip.cut.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{home, opened};
    use std::fs;

    #[test]
    fn copy_and_paste_copies_cut_and_paste_moves() {
        let h = home("clip");
        let mut app = opened(&h);
        let i = app.panes[0].position("setup.sh").unwrap();
        app.panes[0].select_only(i);
        let Some(Effect::CopyFiles { paths, cut: false }) = app.copy_selection(false) else { panic!() };
        assert_eq!(paths, [h.join("setup.sh")]);
        app.go(&h.join("projects"));
        app.wait_idle();
        assert_eq!(app.paste(false), Some(Effect::PasteFiles));
        app.pasted_files(paths.clone(), false);
        app.wait_idle();
        assert!(h.join("projects/setup.sh").exists() && h.join("setup.sh").exists(), "a copy");
        app.go(&h);
        app.wait_idle();
        let i = app.panes[0].position("setup.sh").unwrap();
        app.panes[0].select_only(i);
        app.copy_selection(true);
        assert!(app.cut_paths().contains(&h.join("setup.sh")), "drawn dimmed until pasted");
        app.go(&h.join("projects/NovaOS"));
        app.wait_idle();
        app.paste(false);
        // The clipboard says copy (another program read it), but this window cut them.
        app.pasted_files(paths.clone(), false);
        app.wait_idle();
        assert!(h.join("projects/NovaOS/setup.sh").exists() && !h.join("setup.sh").exists(), "moved");
        assert!(!app.cut_paths().contains(&h.join("setup.sh")));
        app.paste(false);
        app.pasted_files(paths, true);
        assert_eq!(app.current_toast(), Some("Уже перемещено"));
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn duplicates_and_pasted_text_and_pictures() {
        let h = home("dup");
        let mut app = opened(&h);
        let i = app.panes[0].position("setup.sh").unwrap();
        app.panes[0].select_only(i);
        app.duplicate();
        app.wait_idle();
        assert!(h.join("setup копия.sh").exists());
        app.paste(false);
        app.pasted_text("hello world");
        assert_eq!(app.current_toast(), Some("В буфере обмена нет файлов"));
        app.go(&h.join("projects"));
        app.wait_idle();
        app.pasted_text(&format!("{}\n", h.join("setup.sh").display()));
        app.wait_idle();
        assert!(h.join("projects/setup.sh").exists(), "a path from a terminal is a file");
        app.pasted_image("image/png", b"\x89PNG\r\n\x1a\n".to_vec());
        app.wait_idle();
        assert_eq!(fs::read(h.join("projects/Вставленное изображение.png")).unwrap(), b"\x89PNG\r\n\x1a\n");
        fs::remove_dir_all(h).unwrap();
    }

    /// A tag's page lists items of many folders: ⌘D puts each copy next
    /// to its own original, not all into the first one's folder.
    #[test]
    fn duplicates_on_a_tag_page_stay_next_to_their_originals() {
        use crate::{app::Place, tags::attr};
        let h = home("dup-tag");
        if !attr::supported(&h) {
            eprintln!("skipped: the temp disk keeps no user attributes");
            return;
        }
        attr::write(&h.join("setup.sh"), &["Отпуск".into()]).unwrap();
        attr::write(&h.join("projects/NovaOS/ARCHITECTURE.md"), &["Отпуск".into()]).unwrap();
        let mut app = opened(&h);
        // The index learns the tags from the folders it reads.
        app.go(&h.join("projects/NovaOS"));
        app.wait_idle();
        app.go_place(Place::Tags(vec!["Отпуск".into()]));
        app.wait_idle();
        let mut shown: Vec<String> = app.pane().items().map(|e| e.name.clone()).collect();
        shown.sort();
        assert_eq!(shown, ["ARCHITECTURE.md", "setup.sh"], "the tag's page lists both");
        app.panes[0].select_all();
        app.duplicate();
        app.wait_idle();
        let stray: Vec<String> = ["ARCHITECTURE.md", "ARCHITECTURE копия.md", "projects/NovaOS/setup.sh", "projects/NovaOS/setup копия.sh"]
            .into_iter()
            .filter(|p| h.join(p).exists())
            .map(String::from)
            .collect();
        let beside = (h.join("setup копия.sh").exists(), h.join("projects/NovaOS/ARCHITECTURE копия.md").exists());
        fs::remove_dir_all(&h).unwrap();
        assert!(stray.is_empty(), "a copy landed in a folder its original is not in: {stray:?}");
        assert_eq!(beside, (true, true), "each copy is next to its original");
    }
}
