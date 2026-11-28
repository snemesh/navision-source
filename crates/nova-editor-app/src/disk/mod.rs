// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Reading and saving files, on the worker (`worker`), never on the
//! window's thread; and which version of each file the editor holds
//! (`stamp`), so a save never writes blindly over what someone else
//! changed on the disk meanwhile. How a save writes is `save`.

mod in_place;
mod keep;
mod memory;
mod save;
mod stamp;

use crate::doc::text::{self, Decoded, Eol};
use nova_text::Rope;
use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

pub use save::save;
pub use stamp::{Expect, Stamp};

/// Why a file is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// It is being opened.
    Open,
    /// It changed on the disk: taken if the text has no changes of its own.
    Changed,
    /// The user chose to read it again, letting the text's changes go.
    Asked,
}

pub enum Job {
    Load { id: u64, path: PathBuf, why: Why },
    /// `text`: a snapshot of the document, encoded here with `eol` (and
    /// its byte order mark); `state`: the state of the text it is;
    /// `expect`: what must be on the disk for it to be written; `lossy`:
    /// the file the text was read from with letters lost (not UTF-8),
    /// never written over, under any name.
    Save { id: u64, path: PathBuf, text: Rope, eol: Eol, bom: bool, state: u64, expect: Expect, lossy: Option<Stamp> },
    /// What version of the file is on the disk now (something changed it).
    Look { id: u64, path: PathBuf },
    /// Keep `text`, not saved yet, of the document whose file is `path`,
    /// at `file` (`crate::recover`).
    Keep { file: PathBuf, path: Option<PathBuf>, text: Rope, form: crate::recover::Form },
    /// What is kept at `file` is kept no longer.
    Forget { file: PathBuf },
}

/// A file read and the version it was.
pub type Got = (Decoded, Stamp);

/// Why a save did not write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The file on the disk is not the one the editor holds.
    Changed,
    Failed(String),
}

pub enum Done {
    /// None: the file does not exist (yet).
    Loaded { id: u64, why: Why, result: Result<Option<Got>, String> },
    Saved { id: u64, path: PathBuf, state: u64, result: Result<Stamp, Refused> },
    /// The version on the disk; None: no file there.
    Looked { id: u64, stamp: Option<Stamp> },
    /// A text was kept or let go, or why it could not be kept.
    Kept(Result<(), String>),
}

pub fn run(job: Job) -> Done {
    match job {
        Job::Load { id, path, why } => Done::Loaded { id, why, result: load(&path) },
        Job::Save { id, path, text, eol, bom, state, expect, lossy } => {
            let result = guarded(&path, expect, lossy).and_then(|()| save(&path, &text::encode(&text, eol, bom)).map_err(|e| Refused::Failed(words(&e))));
            Done::Saved { id, path, state, result }
        }
        Job::Look { id, path } => Done::Looked { id, stamp: Stamp::read(&path).ok().flatten() },
        Job::Keep { file, path, text, form } => Done::Kept(crate::recover::write(&file, path.as_deref(), &text, form).map_err(|e| words(&e))),
        Job::Forget { file } => {
            crate::recover::forget(&file);
            Done::Kept(Ok(()))
        }
    }
}

/// Ok when what is at `path` is what the save expects, and not the file
/// `lossy` (the letters it has that the text lost would be gone).
fn guarded(path: &Path, expect: Expect, lossy: Option<Stamp>) -> Result<(), Refused> {
    let now = Stamp::read(path).map_err(|e| Refused::Failed(words(&e)))?;
    if let (Some(now), Some(lossy)) = (now, lossy) {
        if now.same_file(lossy) {
            return Err(Refused::Failed(NOT_UTF8.into()));
        }
    }
    if expect.holds(now) { Ok(()) } else { Err(Refused::Changed) }
}

/// Why a file read with letters lost is not saved over.
pub const NOT_UTF8: &str = "файл не в UTF-8, и его знаки вне UTF-8 пропали бы; сохраните под другим именем";

/// The file as text and its version; None when it is not there (a new file).
pub fn load(path: &Path) -> Result<Option<Got>, String> {
    // A FIFO opened for reading would otherwise stall the whole disk worker
    // until a writer connects. Check the kind on the open descriptor.
    let mut f = match File::options().read(true).custom_flags(libc::O_NONBLOCK).open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(words(&e)),
    };
    // The version of what is read: the open file's own, so a file
    // replaced meanwhile is not taken for the one read.
    let meta = f.metadata().map_err(|e| words(&e))?;
    if meta.is_dir() {
        return Err("Это папка".into());
    }
    if !meta.is_file() {
        return Err("Это не обычный файл".into());
    }
    memory::room_for(meta.len())?;
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    f.read_to_end(&mut bytes).map_err(|e| words(&e))?;
    let stamp = Stamp::of(&f.metadata().map_err(|e| words(&e))?);
    text::decode_owned(bytes).map(|d| Some((d, stamp)))
}

/// An error as the window says it.
pub fn words(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::PermissionDenied => "нет прав на запись".into(),
        io::ErrorKind::NotFound => "папки нет".into(),
        io::ErrorKind::StorageFull => "диск заполнен".into(),
        io::ErrorKind::ReadOnlyFilesystem => "диск только для чтения".into(),
        _ => e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-editor-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn saving(path: &Path, text: &str, expect: Expect) -> Result<Stamp, Refused> {
        let Done::Saved { result, .. } = run(Job::Save { id: 1, path: path.into(), text: Rope::from_str(text), eol: Eol::Lf, bom: false, state: 1, expect, lossy: None }) else { panic!() };
        result
    }

    #[test]
    fn the_editor_refuses_non_regular_files() {
        let d = dir("special");
        let link = d.join("device.txt");
        std::os::unix::fs::symlink("/dev/null", &link).unwrap();
        assert_eq!(load(&link), Err("Это не обычный файл".into()));
    }

    #[test]
    fn reading_says_what_it_found() {
        let d = dir("load");
        assert_eq!(load(&d.join("none.txt")), Ok(None));
        assert_eq!(load(&d), Err("Это папка".into()));
        fs::write(d.join("a.txt"), "hi\n").unwrap();
        let (text, stamp) = load(&d.join("a.txt")).unwrap().unwrap();
        assert_eq!((text.text.to_string().as_str(), Some(stamp)), ("hi\n", Stamp::read(&d.join("a.txt")).unwrap()));
        fs::write(d.join("bin"), b"\0\0").unwrap();
        assert!(load(&d.join("bin")).is_err());
        let Done::Saved { result, state, .. } = run(Job::Save { id: 1, path: d.join("s.txt"), text: Rope::from_str("a\nb"), eol: Eol::CrLf, bom: true, state: 4, expect: Expect::Absent, lossy: None }) else { panic!() };
        assert!(result.is_ok() && state == 4);
        assert_eq!(fs::read(d.join("s.txt")).unwrap(), b"\xEF\xBB\xBFa\r\nb", "encoded on the worker, the BOM and CRLF as read");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_save_over_a_file_changed_meanwhile_is_refused() {
        let d = dir("changed");
        let f = d.join("a.rs");
        fs::write(&f, "mine").unwrap();
        let (_, read) = load(&f).unwrap().unwrap();
        // An agent writes the file after the editor read it.
        fs::write(&f, "agent's work").unwrap();
        assert_eq!(saving(&f, "editor", Expect::Same(read)), Err(Refused::Changed));
        assert_eq!(fs::read_to_string(&f).unwrap(), "agent's work", "nothing written over");
        assert_eq!(saving(&d.join("new.txt"), "x", Expect::Absent).map(|_| ()), Ok(()));
        assert_eq!(saving(&d.join("new.txt"), "y", Expect::Absent), Err(Refused::Changed), "made by someone else meanwhile");
        let now = Stamp::read(&f).unwrap().unwrap();
        let saved = saving(&f, "editor", Expect::Same(now)).unwrap();
        assert_eq!(fs::read_to_string(&f).unwrap(), "editor");
        assert_eq!(saving(&f, "again", Expect::Same(saved)).map(|_| ()), Ok(()), "its own save is the version it holds");
        assert_eq!(saving(&f, "over", Expect::Any).map(|_| ()), Ok(()));
        let Done::Looked { stamp, .. } = run(Job::Look { id: 1, path: d.join("gone") }) else { panic!() };
        // A file read with letters lost: not written over, by a link or a hard link either.
        fs::write(&f, b"caf\xe9").unwrap();
        let lossy = Stamp::read(&f).unwrap();
        let (link, hard) = (d.join("link"), d.join("hard"));
        std::os::unix::fs::symlink(&f, &link).unwrap();
        fs::hard_link(&f, &hard).unwrap();
        for p in [&f, &link, &hard] {
            let Done::Saved { result, .. } = run(Job::Save { id: 1, path: p.clone(), text: Rope::from_str("caf\u{FFFD}"), eol: Eol::Lf, bom: false, state: 1, expect: Expect::Any, lossy }) else { panic!() };
            assert_eq!(result, Err(Refused::Failed(NOT_UTF8.into())));
        }
        assert_eq!(fs::read(&f).unwrap(), b"caf\xe9");
        assert_eq!(stamp, None);
        fs::remove_dir_all(d).unwrap();
    }
}
