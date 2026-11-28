// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The screenshot as it was before Разметка first wrote over it. Saving
//! (and closing, which saves) replaces the file with the picture and its
//! marks; the first time, the file as it was is kept in
//! `$XDG_STATE_HOME/nova/shots/originals`, and «Вернуть исходный снимок»
//! puts it back, in this session or a later one. The most recent
//! [`KEEP`] originals are kept; older ones go.
//!
//! An original is kept by the file's path, and a path can come to hold
//! another picture (a new screenshot under the old name). So next to each
//! original lies a note of what Разметка last wrote at that path
//! ([`wrote`]): a file that is not that is a picture of its own, kept anew
//! before it is written over, and never «put back» to somebody else's.

use crate::window::ShotWindow;
use nova_app::Cx;
use nova_paths::file::write_atomic;
use nova_shot::{image::load_png, Document, Image};
use std::{
    io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
};

/// Originals kept, the most recently kept ones.
const KEEP: usize = 100;

/// The originals of the screenshots this window edits.
pub struct Originals {
    /// Where they are kept (another folder in tests).
    pub dir: PathBuf,
    /// One is kept for this window's screenshot.
    pub kept: bool,
    /// The original is being put back, off the main thread.
    putting_back: Option<Receiver<Result<Image, String>>>,
}

impl Originals {
    /// For the screenshot at `path`, kept in `dir`.
    pub fn new(dir: PathBuf, path: &Path) -> Self {
        let kept = stored(&dir, path).exists() && std::fs::read(path).is_ok_and(|now| ours(&dir, path, &now));
        Self { dir, kept, putting_back: None }
    }

    /// `$XDG_STATE_HOME/nova/shots/originals`.
    pub fn default_dir() -> PathBuf {
        nova_paths::xdg::state_home().join("nova").join("shots").join("originals")
    }

    /// The original is being put back.
    pub fn busy(&self) -> bool {
        self.putting_back.is_some()
    }
}

/// Where the original of `path` is kept: its name and a hash of its whole
/// path, so two «Снимок экрана.png» of different folders keep apart.
fn stored(dir: &Path, path: &Path) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    // FNV-1a: the same name in every build, unlike the std hasher.
    let hash = path.as_os_str().as_bytes().iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3));
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    dir.join(format!("{stem}-{hash:016x}.png"))
}

/// The note next to an original: what Разметка last wrote at its path.
fn note(dir: &Path, path: &Path) -> PathBuf {
    stored(dir, path).with_extension("wrote")
}

/// What tells one file's bytes from another's: their length and FNV-1a.
fn print(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3));
    format!("{} {hash:016x}", bytes.len())
}

/// The file at `path`, being `now`, is the picture the kept original is of:
/// what Разметка wrote there last. An original kept before the notes were
/// (it has none) is taken to be this file's, as it always was.
fn ours(dir: &Path, path: &Path, now: &[u8]) -> bool {
    match std::fs::read_to_string(note(dir, path)) {
        Ok(wrote) => wrote.trim() == print(now),
        Err(err) => err.kind() == io::ErrorKind::NotFound,
    }
}

/// Разметка wrote `bytes` at `path`: the next save and the next window
/// know the file by them. Without an original there is nothing to note.
pub fn wrote(dir: &Path, path: &Path, bytes: &[u8]) {
    if !stored(dir, path).exists() {
        return;
    }
    if let Err(err) = write_atomic(&note(dir, path), print(bytes).as_bytes()) {
        tracing::warn!(%err, path = %path.display(), "cannot note what was written over the screenshot");
    }
}

/// Keep the file at `path` as it is now, unless its original is kept
/// already: the first version is the one worth going back to. A file that
/// is not what Разметка wrote there is another picture, and its own
/// original. Runs on the saver's thread, before the file is written over.
pub fn keep(dir: &Path, path: &Path) -> io::Result<()> {
    let now = match std::fs::read(path) {
        Ok(now) => now,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    let to = stored(dir, path);
    if to.exists() && ours(dir, path, &now) {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    write_atomic(&to, &now)?;
    // Nothing of Разметка's is at the path yet: the file is its own original.
    write_atomic(&note(dir, path), print(&now).as_bytes())?;
    prune(dir);
    Ok(())
}

/// Only the [`KEEP`] most recently kept originals stay.
fn prune(dir: &Path) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    let mut kept: Vec<(std::time::SystemTime, PathBuf)> = read
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "png"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    if kept.len() <= KEEP {
        return;
    }
    kept.sort();
    for (_, old) in &kept[..kept.len() - KEEP] {
        let _ = std::fs::remove_file(old);
        let _ = std::fs::remove_file(old.with_extension("wrote"));
    }
}

/// Write the kept original of `path` over it, and read it back.
fn put_back(dir: &Path, path: &Path) -> Result<Image, String> {
    let from = stored(dir, path);
    let bytes = std::fs::read(&from).map_err(|e| format!("{}: {e}", from.display()))?;
    write_atomic(path, &bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    wrote(dir, path, &bytes);
    load_png(path)
}

impl ShotWindow {
    /// «Вернуть исходный снимок»: the file as it was before Разметка, and a
    /// document of it without marks.
    pub(crate) fn revert(&mut self) {
        if !self.originals.kept || self.originals.busy() || self.saver.busy() {
            return;
        }
        let (dir, path, waker) = (self.originals.dir.clone(), self.path.clone(), self.waker.clone());
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new().name("nova-shot-revert".into()).spawn(move || {
            let _ = tx.send(put_back(&dir, &path));
            waker();
        });
        match spawned {
            Ok(_) => self.originals.putting_back = Some(rx),
            Err(err) => self.say(format!("Не удалось вернуть снимок: {err}")),
        }
    }

    /// The original is back in the file: the window shows it.
    pub(crate) fn poll_revert(&mut self, cx: &mut Cx) {
        let Some(answer) = self.originals.putting_back.as_ref().and_then(|rx| rx.try_recv().ok()) else { return };
        self.originals.putting_back = None;
        match answer {
            Ok(image) => {
                let family = self.doc.as_ref().map(|d| d.family().to_owned()).unwrap_or_else(|| nova_app::look::load_theme().fonts.ui.clone());
                self.doc = Some(Document::new(image, &family));
                self.view = None;
                self.zoom = None;
                self.say("Исходный снимок возвращён");
            }
            Err(err) => self.say(format!("Не удалось вернуть снимок: {err}")),
        }
        cx.redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-shot-original-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_first_version_is_kept_and_put_back() {
        let dir = scratch("keep");
        let shot = dir.join("shot.png");
        let png = |v: u8| nova_shot::image::encode_png(2, 1, &[v; 8]).unwrap();
        std::fs::write(&shot, png(10)).unwrap();
        keep(&dir.join("kept"), &shot).unwrap();
        std::fs::write(&shot, png(20)).unwrap();
        wrote(&dir.join("kept"), &shot, &png(20));
        keep(&dir.join("kept"), &shot).unwrap();
        assert_eq!(std::fs::read(stored(&dir.join("kept"), &shot)).unwrap(), png(10), "a second save keeps the first version");
        let image = put_back(&dir.join("kept"), &shot).unwrap();
        assert_eq!(std::fs::read(&shot).unwrap(), png(10), "the file is as it was");
        assert_eq!((image.width, image.height, image.rgba[0]), (2, 1, 10));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn another_picture_at_the_same_path_gets_its_own_original() {
        // #930: the original was kept by the path alone, so a new screenshot
        // under the old name was written over without one, and «Вернуть
        // исходный снимок» put the old, other picture in its place.
        let dir = scratch("other");
        let (kept, shot) = (dir.join("kept"), dir.join("shot.png"));
        let png = |v: u8| nova_shot::image::encode_png(2, 1, &[v; 8]).unwrap();
        std::fs::write(&shot, png(10)).unwrap();
        keep(&kept, &shot).unwrap();
        std::fs::write(&shot, png(11)).unwrap();
        wrote(&kept, &shot, &png(11));
        assert!(Originals::new(kept.clone(), &shot).kept, "the marked picture has its original");
        // Another screenshot takes the name.
        std::fs::write(&shot, png(50)).unwrap();
        assert!(!Originals::new(kept.clone(), &shot).kept, "the kept one is not this picture's: nothing to put back");
        keep(&kept, &shot).unwrap();
        std::fs::write(&shot, png(51)).unwrap();
        wrote(&kept, &shot, &png(51));
        put_back(&kept, &shot).unwrap();
        assert_eq!(std::fs::read(&shot).unwrap(), png(50), "its own original, not the old picture");
        assert!(Originals::new(kept.clone(), &shot).kept, "and it can be marked and put back again");
        keep(&kept, &shot).unwrap();
        assert_eq!(std::fs::read(stored(&kept, &shot)).unwrap(), png(50));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_original_kept_before_the_notes_is_still_the_files() {
        let dir = scratch("legacy");
        let (kept, shot) = (dir.join("kept"), dir.join("shot.png"));
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::write(stored(&kept, &shot), b"first").unwrap();
        std::fs::write(&shot, b"marked").unwrap();
        assert!(Originals::new(kept.clone(), &shot).kept);
        keep(&kept, &shot).unwrap();
        assert_eq!(std::fs::read(stored(&kept, &shot)).unwrap(), b"first", "not replaced by the marked one");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn closing_keeps_the_original_and_the_button_brings_it_back() {
        use crate::{
            ui::Act,
            window::tests::{drag, draw, settle, window},
        };
        use nova_app::App;
        use nova_shot::ToolKind;
        let (mut w, path) = window();
        let before = std::fs::read(&path).unwrap();
        assert!(!w.originals.kept, "nothing written over yet");
        draw(&mut w);
        let v = w.view.unwrap();
        w.act(&mut Cx::default(), Act::Tool(ToolKind::Box));
        drag(&mut w, (v.rect.x + 20.0, v.rect.y + 20.0), (v.rect.x + 200.0, v.rect.y + 120.0));
        w.closing(&mut Cx::default());
        settle(&mut w);
        assert_ne!(std::fs::read(&path).unwrap(), before, "the file has the box");
        assert!(w.originals.kept, "and the screenshot as it was is kept");
        w.act(&mut Cx::default(), Act::Revert);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while w.originals.busy() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(10));
            w.poll_revert(&mut Cx::default());
        }
        assert_eq!(std::fs::read(&path).unwrap(), before, "the original is back in the file");
        assert!(w.doc.as_ref().is_some_and(|d| d.marks().is_empty() && !d.dirty()), "shown without marks");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_screenshot_whose_original_cannot_be_kept_is_not_written_over() {
        // #930: the failure was only logged, and the file was written over
        // with the marks: the screenshot as it was existed nowhere.
        use crate::{
            ui::Act,
            window::tests::{drag, draw, settle, window},
        };
        use nova_app::App;
        use nova_shot::ToolKind;
        let (mut w, path) = window();
        let before = std::fs::read(&path).unwrap();
        // A file where the folder of originals should be: nothing can be kept.
        let blocked = path.with_file_name("not-a-folder");
        std::fs::write(&blocked, b"x").unwrap();
        w.originals = Originals::new(blocked.join("originals"), &path);
        draw(&mut w);
        let v = w.view.unwrap();
        w.act(&mut Cx::default(), Act::Tool(ToolKind::Box));
        drag(&mut w, (v.rect.x + 20.0, v.rect.y + 20.0), (v.rect.x + 200.0, v.rect.y + 120.0));
        w.closing(&mut Cx::default());
        settle(&mut w);
        assert_eq!(std::fs::read(&path).unwrap(), before, "the only copy of the screenshot stays as it was");
        assert!(!w.originals.kept);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn same_names_in_other_folders_keep_apart_and_old_ones_go() {
        let dir = scratch("names");
        assert_ne!(stored(&dir, Path::new("/a/Снимок.png")), stored(&dir, Path::new("/b/Снимок.png")));
        for i in 0..KEEP + 3 {
            std::fs::write(dir.join(format!("{i}.png")), b"x").unwrap();
        }
        prune(&dir);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), KEEP);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
