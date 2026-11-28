// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Files given with a message: copied into the session's own folder
//! (`<state>/<id>/files/`) before the agent sees them, so the agent reads
//! a copy that stays with the journal even when the original moves, and a
//! pasted picture in a cache folder may be cleaned away.
//!
//! Runs on the client's thread ([`crate::server`]), never on the hub's:
//! copying may take a while. Pictures (PNG, JPEG, WebP, GIF, told by their
//! first bytes) small enough to go inside the message are read here too,
//! so the hub only hands their bytes to the agent.
//!
//! A chat on another computer ([`nova_agent::remote`]) cannot read this
//! computer's copy: every file but a picture inside the message is sent
//! on to the host ([`send_to`]), and the agent is told the path there.
//!
//! Only files: a folder is refused (the agent can be told its path in
//! words and look inside itself). A file is at most [`FILE_MAX`], a
//! message's files together at most [`MESSAGE_MAX`].

use nova_agent::{sniff_file, Picture};
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};

/// The largest file taken.
pub const FILE_MAX: u64 = 50 * 1024 * 1024;
/// The most a message's files take together.
pub const MESSAGE_MAX: u64 = 200 * 1024 * 1024;
/// The largest picture that goes inside the message: Claude's API takes
/// no larger one. A larger picture is listed by path like any file, and
/// the agent opens it with its own tools.
pub const INLINE_PICTURE_MAX: u64 = 5 * 1024 * 1024;

/// A file copied for the agent.
#[derive(Debug, Clone, PartialEq)]
pub struct Stored {
    /// The copy, in the session's folder.
    pub path: PathBuf,
    /// Its bytes, when it is a picture that goes inside the message.
    pub picture: Option<Picture>,
    /// Where the agent reads it when not at [`Stored::path`]: on its host.
    pub told: Option<String>,
}

/// Where a host keeps a session's files, from its home.
const ON_HOST: &str = ".cache/nova/attachments";

/// Copy the files at `sources` (absolute paths) into `dir`: under their own
/// names, `name-2.ext` and so on when taken. All or nothing: on an error
/// the copies made so far are removed and the error names the file.
pub fn store(dir: &Path, sources: &[String]) -> Result<Vec<Stored>, String> {
    let mut total = 0u64;
    let mut checked = Vec::new();
    for source in sources {
        let path = PathBuf::from(source);
        let name = display_name(&path);
        if !path.is_absolute() {
            return Err(crate::words::chat::needs_full_path(source));
        }
        let meta = fs::metadata(&path).map_err(|e| crate::words::chat::does_not_open(&name, &e))?;
        if meta.is_dir() {
            return Err(crate::words::chat::is_folder(&name));
        }
        if !meta.is_file() {
            return Err(crate::words::chat::not_a_file(&name));
        }
        if meta.len() > FILE_MAX {
            return Err(crate::words::chat::file_too_big(&name, FILE_MAX >> 20));
        }
        total += meta.len();
        if total > MESSAGE_MAX {
            return Err(crate::words::chat::files_too_big(MESSAGE_MAX >> 20));
        }
        checked.push((path, meta.len()));
    }
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut done: Vec<Stored> = Vec::new();
    for (path, len) in checked {
        match copy(dir, &path, len) {
            Ok(stored) => done.push(stored),
            Err(err) => {
                remove(&done);
                return Err(crate::words::chat::not_copied(&display_name(&path), &err));
            }
        }
    }
    Ok(done)
}

/// Remove copies the hub did not take (the message was refused).
pub fn remove(stored: &[Stored]) {
    for s in stored {
        let _ = fs::remove_file(&s.path);
    }
}

/// Copy one file into `dir` under a name of its own; a small picture is
/// read whole and kept for the message.
fn copy(dir: &Path, source: &Path, len: u64) -> io::Result<Stored> {
    let (mut out, path) = claim(dir, source)?;
    let media_type = sniff_file(source);
    let written = match media_type {
        Some(media_type) if len <= INLINE_PICTURE_MAX => fs::read(source).and_then(|bytes| {
            io::Write::write_all(&mut out, &bytes)?;
            Ok(Some(Picture { path: path.clone(), media_type, bytes }))
        }),
        _ => File::open(source).and_then(|mut input| io::copy(&mut input, &mut out)).map(|_| None),
    };
    match written {
        Ok(picture) => Ok(Stored { path, picture, told: None }),
        Err(err) => {
            let _ = fs::remove_file(&path);
            Err(err)
        }
    }
}

/// This computer's name, as a host's folder of attachments is named: two
/// computers' sessions of the same number keep their files apart there.
fn this_computer() -> String {
    let name = fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let name: String = name.trim().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '.').collect();
    if name.is_empty() { "nova".into() } else { name }
}

/// Send session `id`'s files but its pictures inside the message to the
/// folder's host `r`, one `ssh` each with the file on its stdin, and
/// tell the agent their paths there. No timeout: a file is at most
/// [`FILE_MAX`] and goes as fast as the link takes it; ssh's own
/// keep-alive ([`nova_agent::remote::Remote::ask`]) ends one whose host
/// went away. The first that fails stops the rest and names it.
pub fn send_to(r: nova_agent::remote::Remote<'_>, id: u64, stored: &mut [Stored]) -> Result<(), String> {
    use nova_agent::remote::quote;
    for s in stored.iter_mut().filter(|s| s.picture.is_none()) {
        let name = display_name(&s.path);
        let place = format!("{ON_HOST}/{}-{id}", this_computer());
        let line = format!("cd \"$HOME\" && mkdir -p {} && exec cat > {}", quote(&place), quote(&format!("{place}/{name}")));
        let file = File::open(&s.path).map_err(|e| crate::words::chat::does_not_open(&name, &e))?;
        let out = r.ask(&line).stdin(file).stdout(std::process::Stdio::null()).output();
        let out = out.map_err(|e| crate::words::chat::not_sent(&name, r.host, &e.to_string()))?;
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(crate::words::chat::not_sent(&name, r.host, &said));
        }
        s.told = Some(format!("~/{place}/{name}"));
    }
    Ok(())
}

/// A new file in `dir` named after `source`, made at once so two messages
/// copying files of the same name never take the same one.
fn claim(dir: &Path, source: &Path) -> io::Result<(File, PathBuf)> {
    let stem = source.file_stem().map_or("file".into(), |s| s.to_string_lossy().into_owned());
    let ext = source.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for n in 1..10_000 {
        let name = if n == 1 { format!("{stem}{ext}") } else { format!("{stem}-{n}{ext}") };
        let path = dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("too many files of this name"))
}

fn display_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-agentd-files-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        dir
    }

    fn put(dir: &Path, name: &str, bytes: &[u8]) -> String {
        let p = dir.join("src").join(name);
        fs::write(&p, bytes).unwrap();
        p.to_string_lossy().into_owned()
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

    #[test]
    fn files_are_copied_under_names_of_their_own_and_pictures_told_by_their_bytes() {
        let dir = scratch("copy");
        let shot = put(&dir, "shot.png", PNG);
        let fake = put(&dir, "fake.png", b"just text");
        let photo = put(&dir, "photo", &[0xFF, 0xD8, 0xFF, 0xE0, 1, 2]);
        let notes = put(&dir, "notes.txt", b"hello");
        let to = dir.join("7/files");
        let stored = store(&to, &[shot.clone(), fake, photo, notes]).unwrap();
        let names: Vec<String> = stored.iter().map(|s| s.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["shot.png", "fake.png", "photo", "notes.txt"]);
        let types: Vec<Option<&str>> = stored.iter().map(|s| s.picture.as_ref().map(|p| p.media_type)).collect();
        assert_eq!(types, [Some("image/png"), None, Some("image/jpeg"), None], "by the bytes, not the name");
        assert_eq!(stored[0].picture.as_ref().unwrap().path, stored[0].path, "the agent is shown the copy");
        assert_eq!(fs::read(&stored[3].path).unwrap(), b"hello");
        // The same name again, in a later message: a name of its own.
        let again = store(&to, &[shot]).unwrap();
        assert_eq!(again[0].path, to.join("shot-2.png"));
        let _ = fs::remove_dir_all(dir);
    }

    /// A host's chat gets its files there: `scripts/check-agent-ssh` runs
    /// it with an `ssh` whose host is this computer, in a home of its own.
    #[test]
    #[ignore = "needs the fake ssh of scripts/check-agent-ssh"]
    fn a_hosts_chat_gets_its_files_on_the_host() {
        let dir = scratch("host");
        let to = dir.join("files");
        let (notes, shot) = (put(&dir, "it's notes.md", b"# plan\n"), put(&dir, "shot.png", b"\x89PNG\r\n\x1a\n...."));
        let mut stored = store(&to, &[notes, shot]).unwrap();
        let r = nova_agent::remote::of("ssh://fake/~/projects/x").unwrap();
        send_to(r, 7, &mut stored).unwrap();
        let place = format!(".cache/nova/attachments/{}-7", this_computer());
        assert_eq!(stored[0].told, Some(format!("~/{place}/it's notes.md")));
        assert_eq!(stored[1].told, None, "a picture goes inside the message");
        let home = PathBuf::from(std::env::var_os("NOVA_FAKE_SSH_HOME").unwrap());
        assert_eq!(fs::read(home.join(place).join("it's notes.md")).unwrap(), b"# plan\n");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn folders_relative_paths_and_big_files_are_refused_and_nothing_is_left() {
        let dir = scratch("refuse");
        let to = dir.join("1/files");
        let ok = put(&dir, "a.txt", b"a");
        let folder = dir.join("src").to_string_lossy().into_owned();
        assert!(store(&to, &[ok.clone(), folder]).unwrap_err().contains("папка"));
        assert!(!to.join("a.txt").exists(), "all or nothing");
        assert!(store(&to, &["a.txt".into()]).unwrap_err().contains("полный путь"));
        assert!(store(&to, &[dir.join("missing").to_string_lossy().into_owned()]).unwrap_err().contains("не открывается"));
        let big = dir.join("src/big.bin");
        File::create(&big).unwrap().set_len(FILE_MAX + 1).unwrap();
        assert!(store(&to, &[big.to_string_lossy().into_owned()]).unwrap_err().contains("50 МБ"));
        // Five files of 45 MB: each fits, together they do not.
        let parts: Vec<String> = (0..5)
            .map(|i| {
                let p = dir.join(format!("src/part{i}.bin"));
                File::create(&p).unwrap().set_len(45 * 1024 * 1024).unwrap();
                p.to_string_lossy().into_owned()
            })
            .collect();
        assert!(store(&to, &parts).unwrap_err().contains("200 МБ"));
        assert_eq!(fs::read_dir(&to).map(|d| d.count()).unwrap_or(0), 0);
        // A picture too large for the message goes as a file.
        let large = dir.join("src/large.png");
        fs::write(&large, PNG).unwrap();
        File::options().append(true).open(&large).unwrap().set_len(INLINE_PICTURE_MAX + 1).unwrap();
        let stored = store(&to, &[large.to_string_lossy().into_owned()]).unwrap();
        assert_eq!((stored[0].picture.as_ref(), fs::metadata(&stored[0].path).unwrap().len()), (None, INLINE_PICTURE_MAX + 1));
        remove(&stored);
        assert!(!stored[0].path.exists());
        let _ = fs::remove_dir_all(dir);
    }
}
