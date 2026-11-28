// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The name of a marked copy, taken by its first write. A picture that is
//! not a PNG gets its marks in `name (пометки).png` beside it, picked as
//! the first name with no file. Picked when the window opens, two windows
//! on one picture got the same name, and the second save replaced the
//! first one's marks. So the name is only a wish until the first write
//! makes the file with `create_new` (another name if one was made
//! meanwhile); later writes of the window go to that file. A window closed
//! without marks leaves nothing behind, nor does a first write that failed.
//! The AI arrow's answer, written as `name.md` beside the picture, takes
//! its name the same way ([`Claim::numbered`]): a `name.md` it did not
//! write (the user's notes, an answer of another window or session) is
//! never replaced; the answer goes to `name (2).md` and on.

use nova_shot::image::marked_path;
use std::{
    fs::OpenOptions,
    io,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// Names tried before giving up: as many as [`marked_path`] has.
const TRIES: usize = 1000;

/// The file of one window (its marked copy, its answer), shared by its
/// save jobs.
#[derive(Debug)]
pub struct Claim {
    /// What comes after a wanted name that is not free.
    names: Names,
    /// The copy's file once a write made it.
    taken: Mutex<Option<PathBuf>>,
}

/// The names a claim tries after the one it wants.
#[derive(Debug)]
enum Names {
    /// The next free marked copy of the picture ([`marked_path`]).
    Marked(PathBuf),
    /// `name (2).ext`, `name (3).ext`… of the wanted name.
    Numbered,
}

impl Claim {
    /// The marked copy of the picture at `source`.
    pub fn new(source: PathBuf) -> Self {
        Self { names: Names::Marked(source), taken: Mutex::new(None) }
    }

    /// A file that takes the wanted name or a numbered one beside it.
    pub fn numbered() -> Self {
        Self { names: Names::Numbered, taken: Mutex::new(None) }
    }

    /// The file made for this window already, if any.
    #[cfg(test)]
    pub fn taken(&self) -> Option<PathBuf> {
        self.taken.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Where the copy is written: the window's own file, or a new empty
    /// one, `want` when no other window made it first; `true` when it is
    /// made now (nothing was there before it). Runs on the saver's thread.
    pub fn take(&self, want: &Path) -> io::Result<(PathBuf, bool)> {
        let mut taken = self.taken.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(path) = taken.as_ref() {
            return Ok((path.clone(), false));
        }
        let path = self.make(want)?;
        *taken = Some(path.clone());
        Ok((path, true))
    }

    /// The first write into `path`, made by [`Self::take`], failed: its
    /// empty file goes, and the next write takes a name again.
    pub fn release(&self, path: &Path) {
        let _ = std::fs::remove_file(path);
        *self.taken.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// A new empty file: `want`, or the next free name after it.
    fn make(&self, want: &Path) -> io::Result<PathBuf> {
        let mut path = want.to_path_buf();
        for n in 2..TRIES + 2 {
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => return Ok(path),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => path = self.names.after(want, n),
                Err(err) => return Err(err),
            }
        }
        Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{}: no free name", want.display())))
    }
}

impl Names {
    /// The `n`th name to try for `want` (`n` from 2).
    fn after(&self, want: &Path, n: usize) -> PathBuf {
        match self {
            Self::Marked(source) => marked_path(source),
            Self::Numbered => {
                let stem = want.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let name = match want.extension() {
                    Some(ext) => format!("{stem} ({n}).{}", ext.to_string_lossy()),
                    None => format!("{stem} ({n})"),
                };
                want.with_file_name(name)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-shot-claim-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Writes `text` as a save job does: into the taken file, given back
    /// when a first write fails.
    fn write(c: &Claim, want: &Path, text: Option<&str>) -> io::Result<PathBuf> {
        let (path, made) = c.take(want)?;
        match text {
            Some(text) => std::fs::write(&path, text).map(|()| path),
            None => {
                if made {
                    c.release(&path);
                }
                Err(io::Error::other("disk full"))
            }
        }
    }

    #[test]
    fn two_claims_on_one_name_write_two_files() {
        let d = dir("two");
        let source = d.join("photo.jpg");
        let want = marked_path(&source);
        let (a, b) = (Claim::new(source.clone()), Claim::new(source.clone()));
        let pa = write(&a, &want, Some("a")).unwrap();
        let pb = write(&b, &want, Some("b")).unwrap();
        assert_eq!(pa, want);
        assert_eq!(pb, d.join("photo (пометки 2).png"));
        // A window's next write goes to its own file.
        assert_eq!(a.take(&want).unwrap(), (pa.clone(), false));
        assert_eq!(write(&a, &want, Some("a2")).unwrap(), pa);
        assert_eq!((std::fs::read_to_string(&pa).unwrap(), std::fs::read_to_string(&pb).unwrap()), ("a2".into(), "b".into()));
        std::fs::remove_dir_all(d).unwrap();
    }

    /// The answer's `.md`: a file of that name already there is not
    /// written over; the next free numbered name is taken, and kept.
    #[test]
    fn a_numbered_claim_passes_files_it_did_not_make() {
        let d = dir("numbered");
        let want = d.join("design.md");
        std::fs::write(&want, "notes").unwrap();
        std::fs::write(d.join("design (2).md"), "old").unwrap();
        let c = Claim::numbered();
        let path = write(&c, &want, Some("answer")).unwrap();
        assert_eq!(path, d.join("design (3).md"));
        assert_eq!(write(&c, &want, Some("answer 2")).unwrap(), path);
        assert_eq!(std::fs::read_to_string(&want).unwrap(), "notes");
        assert_eq!(std::fs::read_to_string(d.join("design (2).md")).unwrap(), "old");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "answer 2");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_failed_first_write_leaves_no_file() {
        let d = dir("failed");
        let source = d.join("photo.jpg");
        let want = marked_path(&source);
        let c = Claim::new(source);
        assert!(write(&c, &want, None).is_err());
        assert!(!want.exists() && c.taken().is_none());
        assert_eq!(write(&c, &want, Some("ok")).unwrap(), want);
        std::fs::remove_dir_all(d).unwrap();
    }
}
