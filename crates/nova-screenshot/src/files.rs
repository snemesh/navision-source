// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where screenshots are saved and under what name, and the worker that
//! makes the PNG and the thumbnail's picture off the main thread (a 4K
//! PNG takes longer than a frame).

use std::{
    collections::HashMap,
    fs::OpenOptions,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, RwLock,
    },
};

/// The subfolder of the pictures folder screenshots go to by default.
pub const SUBFOLDER: &str = "Снимки экрана";

/// `user-dirs.dirs` as a worker last read it ([`reread_user_dirs`]):
/// Settings shows its folders in every frame it is drawn, and the main
/// thread only takes this copy, it never waits for the disk.
static DIRS: RwLock<Option<Arc<HashMap<String, PathBuf>>>> = RwLock::new(None);
/// A worker reads the file now: the next ask waits for it, not a second one.
static READING: AtomicBool = AtomicBool::new(false);

/// The standard folder `key` by the last copy of `user-dirs.dirs`, else by
/// its Russian name in the home folder (also until the first read is done):
/// never an English twin of it (`nova_paths::user_dirs`).
fn user_dir(key: &str) -> PathBuf {
    let home = nova_paths::xdg::home();
    let dirs = DIRS.read().ok().and_then(|d| d.clone()).unwrap_or_default();
    nova_paths::user_dirs::folder_in(&dirs, &home, key)
}

/// Read `user-dirs.dirs` again in a worker: at the start and when Settings
/// opens, where its folders show (the file changes at login if ever).
pub fn reread_user_dirs() {
    if READING.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = nova_panic::spawn("nova-user-dirs", || {
        let dirs = nova_paths::xdg::user_dirs();
        if let Ok(mut d) = DIRS.write() {
            *d = Some(Arc::new(dirs));
        }
        READING.store(false, Ordering::Release);
    });
    if let Err(err) = spawned {
        READING.store(false, Ordering::Release);
        tracing::warn!(%err, "cannot read user-dirs.dirs, the default folders stay");
    }
}

/// The subfolder of the videos folder screen recordings go to by default.
pub const VIDEOS_SUBFOLDER: &str = "Записи экрана";

/// The last folder Settings offers: one chosen in Files.
pub const OTHER: &str = "Другая…";

/// What a folder of Settings is for: screenshots or screen recordings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Shots,
    Videos,
}

impl Kind {
    /// «Снимки экрана» in the user's pictures folder (`XDG_PICTURES_DIR`
    /// of `user-dirs.dirs`, else `~/Изображения`); «Записи экрана» in the
    /// videos folder.
    pub fn default_folder(self) -> PathBuf {
        match self {
            Kind::Shots => user_dir("PICTURES").join(SUBFOLDER),
            Kind::Videos => user_dir("VIDEOS").join(VIDEOS_SUBFOLDER),
        }
    }

    /// Where they go: the folder of the settings (`~/` is the home
    /// folder), else [`Self::default_folder`].
    pub fn folder(self, setting: Option<&Path>) -> PathBuf {
        let Some(path) = setting.filter(|p| !p.as_os_str().is_empty()) else { return self.default_folder() };
        match path.strip_prefix("~") {
            Ok(rest) => nova_paths::xdg::home().join(rest),
            _ => path.to_owned(),
        }
    }

    /// The folders Settings offers, the default (`None` in the settings)
    /// first: for screenshots the desktop and downloads after it, for
    /// recordings the screenshots' own and the desktop.
    fn presets(self) -> [(&'static str, Option<PathBuf>); 3] {
        let desktop = ("Рабочий стол", Some(user_dir("DESKTOP")));
        match self {
            Kind::Shots => [(SUBFOLDER, None), desktop, ("Загрузки", Some(user_dir("DOWNLOAD")))],
            Kind::Videos => [("Видео", None), (SUBFOLDER, Some(Kind::Shots.default_folder())), desktop],
        }
    }

    /// The setting for preset `i` of [`Self::choice`]; `None` past them
    /// (the folder of `settings.json` is kept).
    pub fn preset(self, i: usize) -> Option<Option<PathBuf>> {
        self.presets().into_iter().nth(i).map(|(_, path)| path)
    }

    /// What Settings shows: the presets and «Другая…» after them (chosen
    /// when `settings.json` names another folder; a press on it opens
    /// Files to choose one), which one is chosen, and the folder's path
    /// with `~` for the home folder.
    pub fn choice(self, setting: Option<&Path>) -> (Vec<String>, usize, String) {
        let presets = self.presets();
        let current = self.folder(setting);
        let mut names: Vec<String> = presets.iter().map(|(n, _)| n.to_string()).collect();
        names.push(OTHER.into());
        let chosen = presets.iter().position(|(_, p)| p.clone().unwrap_or_else(|| self.default_folder()) == current).unwrap_or(presets.len());
        (names, chosen, nova_paths::xdg::tilde(&current))
    }
}

/// [`Kind::default_folder`] of screenshots.
pub fn default_folder() -> PathBuf {
    Kind::Shots.default_folder()
}

/// [`Kind::folder`] of screenshots.
pub fn folder(setting: Option<&Path>) -> PathBuf {
    Kind::Shots.folder(setting)
}

/// «Снимок экрана 2026-10-24 в 15.30.12», as macOS names them in Russian;
/// `tag` (a monitor's name) when one capture makes several files.
pub fn base_name(time: jiff::civil::DateTime, tag: Option<&str>) -> String {
    let name = time.strftime("Снимок экрана %Y-%m-%d в %H.%M.%S").to_string();
    match tag {
        Some(tag) => format!("{name} ({tag})"),
        None => name,
    }
}

/// Write `png` as `base.png` in `dir`, or `base 2.png`, `base 3.png`… when
/// taken; never over another file. The folder is made when missing. The
/// user's own screenshots: made by `O_EXCL` and written in place, so a
/// folder on any file system (SMB, FUSE) takes them.
pub fn write_new(dir: &Path, base: &str, png: &[u8]) -> std::io::Result<PathBuf> {
    numbered(dir, base, |path| {
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
        file.write_all(png).and_then(|()| file.sync_data()).inspect_err(|_| {
            let _ = std::fs::remove_file(path);
        })
    })
}

/// [`write_new`] for a finished picture published from a capture (an
/// agent's marked or blurred one): it appears whole under its name or not
/// at all ([`nova_paths::file::write_new`]); a file system that cannot
/// give a name that way refuses (`Unsupported`), nothing written.
pub fn write_new_whole(dir: &Path, base: &str, png: &[u8]) -> std::io::Result<PathBuf> {
    numbered(dir, base, |path| nova_paths::file::write_new(path, png))
}

/// The first free one of `base.png`, `base 2.png`… in `dir` that `place`
/// takes; `place` fails with `AlreadyExists` on a taken name.
fn numbered(dir: &Path, base: &str, place: impl Fn(&Path) -> std::io::Result<()>) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    for n in 1..1000 {
        let path = if n == 1 { dir.join(format!("{base}.png")) } else { dir.join(format!("{base} {n}.png")) };
        match place(&path) {
            Ok(()) => return Ok(path),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(std::io::Error::new(ErrorKind::AlreadyExists, "too many screenshots with the same name"))
}

/// What the worker is given: a capture's pixels and where they go.
pub struct Job {
    pub id: u64,
    /// Tightly packed RGBA rows.
    pub rgba: Vec<u8>,
    pub size: (u32, u32),
    pub dir: PathBuf,
    pub base: String,
    /// The thumbnail's picture: its size in pixels, when one is shown.
    pub thumb: Option<(u32, u32)>,
    /// The radius of the thumbnail picture's corners, in its pixels.
    pub corner: f32,
    /// A PNG for an agent too, its longest side at most this.
    pub inline: Option<u32>,
}

/// What the worker made of a [`Job`].
pub struct Saved {
    pub id: u64,
    pub size: (u32, u32),
    /// The file, or why there is none.
    pub path: Result<PathBuf, String>,
    pub png: Vec<u8>,
    /// The thumbnail's picture: (width, height, RGBA rows).
    pub thumb: Option<(u32, u32, Vec<u8>)>,
    /// The agent's PNG: (width, height, PNG bytes).
    pub inline: Option<(u32, u32, Vec<u8>)>,
}

/// Encode, write and shrink: the worker thread's part.
pub fn save(job: Job) -> Saved {
    let (w, h) = job.size;
    let png = crate::pixels::encode_png(w, h, &job.rgba).map_err(|e| format!("encoding the PNG: {e}"));
    let (png, path) = match png {
        Ok(png) => {
            let path = write_new(&job.dir, &job.base, &png).map_err(|e| format!("{}: {e}", job.dir.display()));
            (png, path)
        }
        Err(err) => (Vec::new(), Err(err)),
    };
    let thumb = job.thumb.map(|(tw, th)| {
        let (tw, th, mut px) = crate::pixels::shrink(w, h, &job.rgba, tw, th);
        crate::corners::round(&mut px, tw, th, job.corner);
        (tw, th, px)
    });
    let inline = job.inline.and_then(|max| {
        let long = w.max(h).max(1);
        let side = |v: u32| if long <= max { v } else { ((v as u64 * max as u64 / long as u64) as u32).max(1) };
        let (iw, ih, px) = crate::pixels::shrink(w, h, &job.rgba, side(w), side(h));
        crate::pixels::encode_png(iw, ih, &px).ok().map(|png| (iw, ih, png))
    });
    Saved { id: job.id, size: job.size, path, png, thumb, inline }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_offers_its_folders_and_a_chosen_one_of_its_own() {
        let (names, chosen, _) = Kind::Videos.choice(None);
        assert_eq!((names[0].as_str(), chosen, names.len()), ("Видео", 0, 4), "videos by default");
        assert_eq!(Kind::Videos.preset(1), Some(Some(Kind::Shots.default_folder())), "or beside the screenshots");
        let (names, chosen, path) = Kind::Shots.choice(Some(Path::new("/srv/shots")));
        assert_eq!((names[3].as_str(), chosen, path.as_str()), (OTHER, 3, "/srv/shots"), "«Другая…» for another folder");
        assert_eq!(Kind::Shots.preset(3), None);
        assert_eq!(Kind::Shots.folder(Some(Path::new("~/x"))), nova_paths::xdg::home().join("x"));
    }

    #[test]
    fn names_are_like_the_macs_and_never_overwrite() {
        let t = jiff::civil::date(2026, 10, 24).at(15, 30, 2, 0);
        assert_eq!(base_name(t, None), "Снимок экрана 2026-10-24 в 15.30.02");
        assert_eq!(base_name(t, Some("HDMI-A-1")), "Снимок экрана 2026-10-24 в 15.30.02 (HDMI-A-1)");
        let dir = std::env::temp_dir().join(format!("nova-shot-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (way, write) in [("in place", write_new as fn(&Path, &str, &[u8]) -> _), ("whole", write_new_whole)] {
            let sub = dir.join(way);
            let a = write(&sub, "x", b"one").unwrap();
            let b = write(&sub, "x", b"two").unwrap();
            assert_eq!(a.file_name().unwrap(), "x.png", "{way}");
            assert_eq!(b.file_name().unwrap(), "x 2.png", "{way}: a taken name is passed by");
            assert_eq!(std::fs::read(&a).unwrap(), b"one", "{way}: the first file is kept");
            assert_eq!(std::fs::read_dir(&sub).unwrap().count(), 2, "{way}: no temporary file is left");
            // Nowhere to write (a file where the folder goes): an error, nothing made.
            std::fs::write(dir.join(format!("{way}-file")), b"").unwrap();
            assert!(write(&dir.join(format!("{way}-file")), "x", b"one").is_err(), "{way}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_worker_writes_the_png_and_shrinks_the_picture() {
        let dir = std::env::temp_dir().join(format!("nova-shot-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rgba = vec![200u8; 8 * 4 * 4];
        let saved = save(Job { id: 7, rgba, size: (8, 4), dir: dir.clone(), base: "s".into(), thumb: Some((4, 2)), corner: 0.0, inline: Some(4) });
        let path = saved.path.unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), saved.png);
        let (tw, th, px) = saved.thumb.unwrap();
        assert_eq!((tw, th, px.len()), (4, 2, 4 * 2 * 4));
        let (iw, ih, png) = saved.inline.unwrap();
        assert_eq!((iw, ih), (4, 2), "the agent's picture fits its size");
        assert!(png.starts_with(b"\x89PNG"));
        // Nowhere to write: an error, and still the picture.
        let bad = save(Job { id: 8, rgba: vec![0; 16], size: (2, 2), dir: PathBuf::from("/proc/nova-no"), base: "s".into(), thumb: Some((1, 1)), corner: 0.0, inline: None });
        assert!(bad.path.is_err() && bad.thumb.is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
