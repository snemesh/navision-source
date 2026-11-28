// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Files given with the message being typed: the list the composer's chips
//! show, and where a pasted picture is written down before it joins them
//! (`$XDG_CACHE_HOME/nova/brain/pastes/`, on a thread of its own: the
//! window's thread never waits for the disk).
//!
//! The service copies every file when the message is sent, so a paste in
//! the cache is needed only until then; pastes older than [`PASTE_DAYS`]
//! are removed when the next one is written.

use crate::BrainApp;
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// How long a pasted picture stays in the cache.
pub const PASTE_DAYS: u64 = 7;

/// What a chip shows for a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Image,
    File,
}

impl Kind {
    /// By the name: the window does not open files to look. (The service
    /// tells a picture by its bytes.)
    pub fn of(path: &Path) -> Kind {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if ["png", "jpg", "jpeg", "webp", "gif"].contains(&ext.as_str()) {
            Kind::Image
        } else {
            Kind::File
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub path: PathBuf,
    pub kind: Kind,
}

impl Attachment {
    pub fn new(path: PathBuf) -> Attachment {
        Attachment { kind: Kind::of(&path), path }
    }

    /// The file's name, for its chip.
    pub fn name(&self) -> String {
        self.path.file_name().map_or_else(|| self.path.display().to_string(), |n| n.to_string_lossy().into_owned())
    }
}

/// The files of the draft, and how many pasted pictures are still being
/// written down.
#[derive(Debug, Default)]
pub struct Attachments {
    list: Vec<Attachment>,
    writing: usize,
}

impl Attachments {
    /// Add a file (once).
    pub fn add(&mut self, path: PathBuf) {
        if !self.list.iter().any(|a| a.path == path) {
            self.list.push(Attachment::new(path));
        }
    }

    /// Remove the `i`-th file; nothing when there is none.
    pub fn remove(&mut self, i: usize) {
        if i < self.list.len() {
            self.list.remove(i);
        }
    }

    pub fn list(&self) -> &[Attachment] {
        &self.list
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// A pasted picture is still being written: sending waits for it.
    pub fn writing(&self) -> bool {
        self.writing > 0
    }

    /// How many pasted pictures are still being written (their tiles wait).
    pub fn pending(&self) -> usize {
        self.writing
    }

    pub(crate) fn begin_write(&mut self) {
        self.writing += 1;
    }

    pub(crate) fn end_write(&mut self) {
        self.writing = self.writing.saturating_sub(1);
    }

    /// The paths, for the message being sent; the list is empty after.
    pub(crate) fn take(&mut self) -> Vec<String> {
        std::mem::take(&mut self.list).into_iter().map(|a| a.path.to_string_lossy().into_owned()).collect()
    }
}

impl BrainApp {
    /// Give the draft the files at `paths` (pasted or dropped).
    pub fn attach_files(&mut self, paths: Vec<PathBuf>) {
        for path in paths {
            self.composer.attachments.add(path);
        }
    }

    /// A pasted picture: written down on a thread of its own, then given to
    /// the draft ([`BrainApp::pump`] takes it in).
    pub fn paste_image(&mut self, mime: &str, bytes: Vec<u8>) {
        let (dir, mime, tx, wake) = (self.pastes_dir.clone(), mime.to_string(), self.pastes.0.clone(), self.wake.clone());
        self.composer.attachments.begin_write();
        let spawned = nova_jobs::spawn("nova-brain-paste", wake, move || {
            let written = write_paste(&dir, &mime, &bytes, std::time::SystemTime::now()).map_err(|e| format!("{}: {e}", dir.display()));
            let _ = tx.send(written);
        });
        if let Err(err) = spawned {
            self.composer.attachments.end_write();
            self.status = Some(crate::words::chat::picture_not_saved(&err));
        }
    }

    /// Write pasted pictures into `dir` from now on (tests).
    pub fn set_pastes_dir(&mut self, dir: PathBuf) {
        self.pastes_dir = dir;
    }

    /// Take in the pasted pictures written down since. True when any was.
    pub(crate) fn take_pastes(&mut self) -> bool {
        let mut changed = false;
        while let Ok(written) = self.pastes.1.try_recv() {
            changed = true;
            self.composer.attachments.end_write();
            match written {
                Ok(path) => self.composer.attachments.add(path),
                Err(err) => self.status = Some(crate::words::chat::picture_not_saved(&err)),
            }
        }
        changed
    }
}

/// `$XDG_CACHE_HOME/nova/brain/pastes`.
pub fn pastes_dir() -> PathBuf {
    nova_paths::xdg::cache_home().join("nova/brain/pastes")
}

/// Write a pasted picture of type `mime` into `dir` as `<time>.<ext>`, and
/// remove pastes older than [`PASTE_DAYS`]. Blocks: run it off the
/// window's thread.
pub fn write_paste(dir: &Path, mime: &str, bytes: &[u8], now: SystemTime) -> io::Result<PathBuf> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    forget_old(dir, now);
    let ext = match mime {
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "png",
    };
    let stamp = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    for n in 0..1000 {
        let name = if n == 0 { format!("{stamp}.{ext}") } else { format!("{stamp}-{n}.{ext}") };
        let path = dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                return match file.write_all(bytes) {
                    Ok(()) => Ok(path),
                    Err(err) => {
                        let _ = fs::remove_file(&path);
                        Err(err)
                    }
                };
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("too many pastes at once"))
}

/// Remove pastes older than [`PASTE_DAYS`].
fn forget_old(dir: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let limit = Duration::from_secs(PASTE_DAYS * 24 * 3600);
    for entry in entries.filter_map(Result::ok) {
        let old = entry.metadata().and_then(|m| m.modified()).is_ok_and(|t| now.duration_since(t).is_ok_and(|age| age > limit));
        if old {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_added_once_removed_and_taken() {
        let mut a = Attachments::default();
        a.add("/home/u/shot.PNG".into());
        a.add("/home/u/notes.txt".into());
        a.add("/home/u/shot.PNG".into());
        assert_eq!(a.list().iter().map(|x| (x.name(), x.kind)).collect::<Vec<_>>(), [("shot.PNG".to_string(), Kind::Image), ("notes.txt".to_string(), Kind::File)]);
        a.remove(5);
        a.remove(0);
        assert_eq!(a.take(), ["/home/u/notes.txt"]);
        assert!(a.is_empty());
        a.begin_write();
        assert!(a.writing());
        a.end_write();
        a.end_write();
        assert!(!a.writing());
    }

    #[test]
    fn a_paste_is_written_under_its_time_and_old_ones_go() {
        let dir = std::env::temp_dir().join(format!("nova-brain-pastes-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let now = UNIX_EPOCH + Duration::from_secs(1_790_000_000);
        let a = write_paste(&dir, "image/png", b"png", now).unwrap();
        let b = write_paste(&dir, "image/jpeg", b"jpg", now).unwrap();
        assert_eq!(a, dir.join("1790000000000.png"));
        assert_eq!(b, dir.join("1790000000000.jpg"));
        let c = write_paste(&dir, "image/png", b"again", now).unwrap();
        assert_eq!(c, dir.join("1790000000000-1.png"), "the same moment: a name of its own");
        // A week and a day later the old pastes are gone.
        let later = SystemTime::now() + Duration::from_secs((PASTE_DAYS + 1) * 24 * 3600);
        let d = write_paste(&dir, "image/webp", b"new", later).unwrap();
        assert!(!a.exists() && !b.exists() && d.exists());
        let _ = fs::remove_dir_all(dir);
    }
}
