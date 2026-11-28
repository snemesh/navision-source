// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Text not saved yet, kept on the disk while the editor runs, so that an
//! editor that ends without asking — a crash, the session gone, the power
//! — does not take it along: the next editor opens it again.
//!
//! Each running editor has a folder of its own under
//! `$XDG_STATE_HOME/nova-editor/recovery` and holds an exclusive `flock`
//! on the `lock` in it for its whole life (the kernel drops it when the
//! process dies, however it dies). A document with changes is written
//! there every few seconds (`crate::window`, on the disk's worker) and
//! removed once it is saved or closed. An editor that starts takes over
//! the folders nobody holds any more ([`Store::adopt`]): what is in them
//! is what an editor that is gone never got to save.
//!
//! A kept file is a line that says what it is, a line with the path of
//! the document's file (empty: it had none), and the text. A text whose
//! file has CRLF line ends or a byte order mark is kept as format 2: a line
//! of words (`crlf`, `bom`) comes before the path, so a save after
//! recovery writes the file as it was. The rest stay format 1, which
//! editors before format 2 read too; format 1 reads as LF without a BOM.

use crate::doc::text::Eol;
use nova_text::Rope;
use std::ffi::OsString;
use std::fs::{self, DirBuilder, File};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// The first line of a kept file.
const HEAD: &[u8] = b"nova-editor recovery 1\n";
/// The first line of a kept file that says its [`Form`] next.
const HEAD_FORM: &[u8] = b"nova-editor recovery 2\n";
/// A text longer than this is not kept: writing it again every few
/// seconds would cost more disk than the editing is worth.
pub const MAX: usize = 32 << 20;

/// Where the editors keep them.
pub fn root() -> PathBuf {
    nova_paths::xdg::state_home().join("nova-editor").join("recovery")
}

/// How the document's file is written, which its text (edited with `\n`)
/// does not say: its line ends and its byte order mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Form {
    pub eol: Eol,
    pub bom: bool,
}

/// What an editor that is gone left of one document.
#[derive(Debug, PartialEq, Eq)]
pub struct Kept {
    /// Where it is kept now: in the folder of the editor that took it over.
    pub file: PathBuf,
    /// The document's own file; None: it never had one.
    pub path: Option<PathBuf>,
    pub text: String,
    pub form: Form,
}

/// This editor's folder of kept texts.
pub struct Store {
    dir: PathBuf,
    _lock: File,
}

impl Store {
    /// A folder of this process's own under `root`, held.
    pub fn open(root: &Path) -> io::Result<Store> {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = root.join(format!("{}-{nanos}", std::process::id()));
        DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
        let lock = held(&dir)?.ok_or_else(|| io::Error::other("the folder made just now is held by another"))?;
        Ok(Store { dir, _lock: lock })
    }

    /// Where document `id` is kept.
    pub fn file(&self, id: u64) -> PathBuf {
        self.dir.join(format!("{id}.txt"))
    }

    /// Take over what the editors that are gone left under `root`: their
    /// files move into this folder (so they are still kept if this editor
    /// ends the same way) and their folders go. A folder whose editor
    /// runs is left alone.
    pub fn adopt(&self, root: &Path) -> Vec<Kept> {
        let mut found = Vec::new();
        let Ok(dirs) = fs::read_dir(root) else { return found };
        let mut dirs: Vec<PathBuf> = dirs.filter_map(Result::ok).map(|e| e.path()).filter(|d| *d != self.dir && d.is_dir()).collect();
        dirs.sort();
        for dir in dirs {
            // Held for as long as the folder is emptied: two editors starting at once take it once.
            let Ok(Some(_lock)) = held(&dir) else { continue };
            let mut files: Vec<PathBuf> = fs::read_dir(&dir).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).collect();
            files.sort();
            for from in files.into_iter().filter(|f| f.extension().is_some_and(|e| e == "txt")) {
                let Some((path, text, form)) = fs::read(&from).ok().and_then(|b| parse(&b)) else { continue };
                let file = self.dir.join(format!("a{}.txt", found.len()));
                if fs::rename(&from, &file).is_ok() {
                    found.push(Kept { file, path, text, form });
                }
            }
            let _ = fs::remove_dir_all(&dir);
        }
        found
    }

    /// Nothing is to be kept any more (the window closes, by the user's
    /// own answer): the folder goes now.
    pub fn discard(self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Drop for Store {
    /// The folder goes when nothing is kept in it; with a text in it, it
    /// stays for the next editor.
    fn drop(&mut self) {
        let kept = fs::read_dir(&self.dir).into_iter().flatten().filter_map(Result::ok).any(|e| e.file_name() != "lock");
        if !kept {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

/// The `lock` of `dir`, taken; None: another process holds it.
fn held(dir: &Path) -> io::Result<Option<File>> {
    let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(dir.join("lock"))?;
    // Safety: a plain syscall on a descriptor we own.
    Ok((unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0).then_some(lock))
}

/// Keep `text` of the document whose file is `path`, written in `form`,
/// at `file`, whole or not at all. Blocks: on the disk's worker.
pub fn write(file: &Path, path: Option<&Path>, text: &Rope, form: Form) -> io::Result<()> {
    let mut bytes = Vec::with_capacity(HEAD_FORM.len() + text.len_bytes() + 256);
    if form == Form::default() {
        bytes.extend_from_slice(HEAD);
    } else {
        bytes.extend_from_slice(HEAD_FORM);
        let words = [(form.eol == Eol::CrLf).then_some("crlf"), form.bom.then_some("bom")];
        bytes.extend_from_slice(words.into_iter().flatten().collect::<Vec<_>>().join(" ").as_bytes());
        bytes.push(b'\n');
    }
    // A path with a line break in it would not read back: kept as a text with no file.
    if let Some(p) = path.map(|p| p.as_os_str().as_bytes()).filter(|p| !p.contains(&b'\n')) {
        bytes.extend_from_slice(p);
    }
    bytes.push(b'\n');
    for chunk in text.chunks() {
        bytes.extend_from_slice(chunk.as_bytes());
    }
    nova_paths::file::write_private(file, &bytes)
}

/// No longer kept. Blocks: on the disk's worker.
pub fn forget(file: &Path) {
    let _ = fs::remove_file(file);
}

/// The path, the text and the form of a kept file; None: it is not one,
/// or not whole. Words of the form it does not know are passed by.
fn parse(bytes: &[u8]) -> Option<(Option<PathBuf>, String, Form)> {
    let (rest, form) = match bytes.strip_prefix(HEAD) {
        Some(rest) => (rest, Form::default()),
        None => {
            let rest = bytes.strip_prefix(HEAD_FORM)?;
            let end = rest.iter().position(|&b| b == b'\n')?;
            let words: Vec<&[u8]> = rest[..end].split(|&b| b == b' ').collect();
            let eol = if words.contains(&&b"crlf"[..]) { Eol::CrLf } else { Eol::Lf };
            (&rest[end + 1..], Form { eol, bom: words.contains(&&b"bom"[..]) })
        }
    };
    let end = rest.iter().position(|&b| b == b'\n')?;
    let path = (end > 0).then(|| PathBuf::from(OsString::from_vec(rest[..end].to_vec())));
    Some((path, String::from_utf8(rest[end + 1..].to_vec()).ok()?, form))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-editor-recover-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn what_an_editor_that_is_gone_kept_is_taken_over_once() {
        let root = root("adopt");
        // An editor that ended without a word: its folder stays, nobody holds it.
        let gone = Store::open(&root).unwrap();
        write(&gone.file(3), Some(Path::new("/home/u/notes.md")), &Rope::from_str("# заметки\nне сохранено\n"), Form::default()).unwrap();
        write(&gone.file(7), None, &Rope::from_str(""), Form::default()).unwrap();
        fs::write(gone.dir.join("9.txt"), "half a fi").unwrap();
        let gone_dir = gone.dir.clone();
        std::mem::forget(gone);
        fs::remove_file(gone_dir.join("lock")).unwrap();
        // One that runs: its folder is not touched.
        let runs = Store::open(&root).unwrap();
        write(&runs.file(1), None, &Rope::from_str("в работе"), Form::default()).unwrap();

        let mine = Store::open(&root).unwrap();
        let found = mine.adopt(&root);
        let said: Vec<_> = found.iter().map(|k| (k.path.as_deref(), k.text.as_str())).collect();
        assert_eq!(said, [(Some(Path::new("/home/u/notes.md")), "# заметки\nне сохранено\n"), (None, "")], "both documents, not the torn file");
        assert!(!gone_dir.exists(), "its folder is gone");
        assert!(found.iter().all(|k| k.file.starts_with(&mine.dir) && k.file.exists()), "kept on, in the folder of the one that took them");
        assert!(runs.file(1).exists(), "a running editor keeps its own");
        assert_eq!(Store::open(&root).unwrap().adopt(&root), [], "taken once");

        // Ended the same way again: the next editor still finds them.
        let mine_dir = mine.dir.clone();
        drop(mine);
        assert!(mine_dir.exists(), "a folder with a text in it stays");
        let next = Store::open(&root).unwrap();
        assert_eq!(next.adopt(&root).len(), 2);
        // The user's own answer: nothing is left.
        let next_dir = next.dir.clone();
        next.discard();
        assert!(!next_dir.exists());
        let empty = Store::open(&root).unwrap();
        let empty_dir = empty.dir.clone();
        drop(empty);
        assert!(!empty_dir.exists(), "nothing kept: the folder goes with its editor");
        drop(runs);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_kept_file_reads_back_as_it_was_written() {
        let root = root("format");
        let s = Store::open(&root).unwrap();
        let odd = PathBuf::from(OsString::from_vec(b"/tmp/caf\xe9 \xd1\x84.txt".to_vec()));
        let lf = Form::default();
        write(&s.file(1), Some(&odd), &Rope::from_str("a\n\nb"), lf).unwrap();
        assert_eq!(parse(&fs::read(s.file(1)).unwrap()), Some((Some(odd), "a\n\nb".into(), lf)), "a name that is not text, too");
        write(&s.file(2), Some(Path::new("/tmp/two\nlines")), &Rope::from_str("x"), lf).unwrap();
        assert_eq!(parse(&fs::read(s.file(2)).unwrap()), Some((None, "x".into(), lf)), "a path that would not read back: a text with no file");
        assert_eq!(parse(b"something else\n\ntext"), None);
        assert_eq!(parse(HEAD), None, "cut short");
        assert_eq!(parse(HEAD_FORM), None, "cut short");
        forget(&s.file(1));
        assert!(!s.file(1).exists());
        s.discard();
        fs::remove_dir_all(root).unwrap();
    }

    /// A CRLF file with a BOM is kept with its form; a file kept by an
    /// editor before the form was (format 1) reads as LF without a BOM,
    /// and an LF file is still kept as format 1, which such editors read.
    #[test]
    fn line_ends_and_the_bom_are_kept_and_old_files_still_read() {
        let root = root("form");
        let s = Store::open(&root).unwrap();
        let path = Path::new("/home/u/win.txt");
        for form in [Form { eol: Eol::CrLf, bom: true }, Form { eol: Eol::CrLf, bom: false }, Form { eol: Eol::Lf, bom: true }] {
            write(&s.file(1), Some(path), &Rope::from_str("one\ntwo\n"), form).unwrap();
            assert_eq!(parse(&fs::read(s.file(1)).unwrap()), Some((Some(path.to_path_buf()), "one\ntwo\n".into(), form)));
        }
        write(&s.file(2), Some(path), &Rope::from_str("x"), Form::default()).unwrap();
        assert!(fs::read(s.file(2)).unwrap().starts_with(HEAD), "LF without a BOM: format 1");
        let old = b"nova-editor recovery 1\n/home/u/old.txt\nkept before\n";
        assert_eq!(parse(old), Some((Some(PathBuf::from("/home/u/old.txt")), "kept before\n".into(), Form::default())));
        let unknown = b"nova-editor recovery 2\ncrlf tabs\n\nx";
        assert_eq!(parse(unknown), Some((None, "x".into(), Form { eol: Eol::CrLf, bom: false })), "a word it does not know is passed by");
        s.discard();
        fs::remove_dir_all(root).unwrap();
    }

    /// A Windows file (CRLF, a BOM) edited and not saved, the editor gone:
    /// the next editor opens the kept text as a document of that file, and
    /// saving it gives the file its line ends and its BOM back.
    #[test]
    fn a_recovered_crlf_file_is_saved_as_it_was() {
        use crate::doc::text::{decode, encode};
        let root = root("crlf");
        let original = b"\xEF\xBB\xBFone\r\ntwo\r\n".to_vec();
        let decoded = decode(&original).unwrap();
        let file = Path::new("/home/u/notes.txt");
        let gone = Store::open(&root).unwrap();
        write(&gone.file(1), Some(file), &decoded.text, Form { eol: decoded.eol, bom: decoded.bom }).unwrap();
        let gone_dir = gone.dir.clone();
        std::mem::forget(gone);
        fs::remove_file(gone_dir.join("lock")).unwrap();
        let next = Store::open(&root).unwrap();
        let kept = next.adopt(&root);
        assert_eq!(kept.len(), 1);
        let k = &kept[0];
        let doc = crate::doc::Doc::recovered(1, 1, k.path.clone(), &k.text, k.form);
        assert_eq!(String::from_utf8_lossy(&encode(doc.buf.rope(), doc.eol, doc.bom)), String::from_utf8_lossy(&original));
        next.discard();
        fs::remove_dir_all(root).unwrap();
    }
}
