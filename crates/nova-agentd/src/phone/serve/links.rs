// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! File links v1 (docs/phone/b2-media-links.md): the phone opens a file the session's agent named in its words. Which
//! spans are links is the Помощник window's own rule (`nova_markdown`, `Doc::path_links`): Markdown links and code
//! spans or plain text that are paths, and names found from the session's folder. The phone never names a path: it
//! repeats a pair (`entry`, `text`) `Links` gave, and `Open` finds that span again in that entry of the journal.
//!
//! The policy — what a phone may have of the files an agent named, the «new policy» `session_files` left out:
//! - a regular file, not empty, of at most `FILE_MAX` bytes, its links resolved (`canonicalize`), and the very file
//!   opened checked again (`/proc/self/fd`), so a link swapped in after the check leads nowhere;
//! - inside the session's working folder or one of its project's folders, or else under the user's home; below
//!   that folder no hidden component (`~/.ssh`, `~/.config`, `~/.local`, `.git`, `.env`, …). A folder as wide as
//!   the home or wider (`/`, `/home`, `~`) is no session folder: there the home's rule holds;
//! - not a name that looks like a secret ([`secret`]).
//!
//! A refusal does not tell why: `NotFound` (not a link of that entry, gone, outside the policy), `TooLarge`. The file
//! is copied into the media store at `Open` (`MediaStore::opened`), so what the phone downloads stays what it opened.
use super::{media_store::{MediaStore, FILE_MAX}, session_files};
use nova_agent::{wire::Item, Event};
use nova_phone::app::{media::{FileLink, FileRef, MediaError, MAX_LINKS, MAX_LINK_TEXT}, Id};
use std::{fs::{File, Metadata}, os::{fd::AsRawFd, unix::fs::OpenOptionsExt}, path::{Component, Path, PathBuf}};

/// Where a phone may open files of one session from: the session's folders and the user's home.
pub(crate) struct Reach { pub(super) cwd: String, roots: Vec<PathBuf>, home: PathBuf }

impl Reach {
    /// The reach of a session working in `cwd` whose project has `project` folders, the user's home `home`. `None`: a
    /// session on another host (`ssh://…`), whose files are not on this computer.
    pub fn new(cwd: &str, project: &[String], home: &Path) -> Option<Self> {
        if nova_agent::remote::of(cwd).is_some() { return None; }
        let home = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
        // A folder in the home's own hidden ones (`~/.ssh`, `~/.config`) is no session folder; one deeper (a task's
        // worktree in `~/projects/x/.nova/worktrees/`) is.
        let session = |r: &PathBuf| !home.starts_with(r) && r.strip_prefix(&home).map_or(true, |rest| rest.components().next().is_none_or(shown));
        let roots = std::iter::once(cwd).chain(project.iter().map(String::as_str))
            .filter_map(|f| Path::new(&nova_paths::xdg::expand_tilde(f)).canonicalize().ok()).filter(session).collect();
        Some(Self { cwd: cwd.to_string(), roots, home })
    }

    /// Whether the policy lets a phone have the file at `real` (links resolved): inside a session folder or the home,
    /// with no hidden component below it, and not a secret's name.
    pub(super) fn allows(&self, real: &Path) -> bool {
        let clean = |base: &PathBuf| real.strip_prefix(base).is_ok_and(|rest| rest.components().next().is_some() && rest.components().all(shown));
        (self.roots.iter().any(clean) || clean(&self.home)) && real.file_name().is_some_and(|n| !secret(&n.to_string_lossy()))
    }

    /// The file `path` leads to, as the policy lets a phone have it: its real path and what it is now.
    /// The folder `path` leads to, as the policy lets a phone look into it (places v1): its real path.
    pub(super) fn folder(&self, path: &Path) -> Result<PathBuf, MediaError> {
        let real = path.canonicalize().map_err(|_| MediaError::NotFound)?;
        if self.allows(&real) && real.is_dir() { Ok(real) } else { Err(MediaError::NotFound) }
    }

    pub(super) fn file(&self, path: &Path) -> Result<(PathBuf, Metadata), MediaError> {
        let real = path.canonicalize().map_err(|_| MediaError::NotFound)?;
        if !self.allows(&real) { return Err(MediaError::NotFound); }
        let meta = real.metadata().map_err(|_| MediaError::NotFound)?;
        fits(&meta).map(|()| (real, meta))
    }
}

/// A path's component a person sees in a file manager: a name, not a hidden one.
pub(super) fn shown(c: Component) -> bool { matches!(c, Component::Normal(n) if !n.to_string_lossy().starts_with('.')) }

/// A regular file, not empty, of at most `FILE_MAX` bytes.
fn fits(meta: &Metadata) -> Result<(), MediaError> {
    if !meta.is_file() || meta.len() == 0 { return Err(MediaError::NotFound); }
    if meta.len() > FILE_MAX { return Err(MediaError::TooLarge); }
    Ok(())
}

/// A file name that looks like a key, a password or a token: never opened for a phone, wherever it lies. Wider than
/// needed on purpose (`keyboard.md` too): a file a phone cannot open the person opens on the computer.
pub(crate) fn secret(name: &str) -> bool {
    let n = name.to_lowercase();
    const WORDS: [&str; 5] = ["key", "secret", "token", "passw", "credential"];
    const ENDS: [&str; 8] = [".pem", ".p12", ".pfx", ".kdbx", ".jks", ".gpg", ".asc", ".ovpn"];
    n.starts_with(".env") || n.starts_with("id_") || WORDS.iter().any(|w| n.contains(w)) || ENDS.iter().any(|e| n.ends_with(e))
}

/// The agent's words of each entry of `session`, newest first: what the phone shows as its messages (`Content::Text`).
/// An entry the journal holds twice (the same `seq` written again) is one: the phone is told of each span once, or the
/// contract refuses the whole answer and none of the session's links open.
pub(crate) fn words(journals: &Path, session: u64) -> Result<Vec<(u64, String)>, MediaError> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    session_files::each_entry(journals, session, |e| if let Item::Agent { event: Event::Text { delta, .. } } = e.item {
        if seen.insert(e.seq) { out.push((e.seq, delta)) }
    })
        .map_err(|e| { tracing::warn!(session, %e, "phone: the session's journal is not read for links"); MediaError::Storage })?;
    out.reverse();
    Ok(out)
}

/// A span the phone can be told of: one line, not blank, at most `MAX_LINK_TEXT` bytes (the contract's rule).
pub(super) fn sayable(text: &str) -> bool { !text.trim().is_empty() && text.len() <= MAX_LINK_TEXT && !text.chars().any(char::is_control) }

/// The paths the spans of `text` lead to, each span text with the one path it names; a text naming two paths in one
/// entry (`[тут](/a)` and `[тут](/b)`) names none: the phone could not tell which it opens.
pub(super) fn spans(text: &str, cwd: &str) -> Vec<(String, PathBuf)> {
    let links = nova_markdown::parse(text).path_links(cwd, &|p| p.exists());
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    let mut twice: Vec<String> = Vec::new();
    for l in links {
        match out.iter().find(|(t, _)| *t == l.text) {
            Some((_, p)) if *p != l.path => twice.push(l.text),
            Some(_) => {}
            None => out.push((l.text, l.path)),
        }
    }
    out.retain(|(t, _)| !twice.contains(t));
    out
}

/// The spans of the session's agent words that a phone may open, the newest entries first, at most `MAX_LINKS`.
pub(crate) fn links(journals: &Path, session: u64, reach: Option<&Reach>) -> Result<Vec<FileLink>, MediaError> {
    let Some(reach) = reach else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for (entry, text) in words(journals, session)? {
        for (span, path) in spans(&text, &reach.cwd) {
            if out.len() == MAX_LINKS { return Ok(out); }
            if sayable(&span) && reach.file(&path).is_ok() { out.push(FileLink { entry, text: span }); }
        }
    }
    Ok(out)
}

/// Opens the span `text` of entry `entry`: the file it leads to, if the policy lets the phone have it, copied now into
/// `store` as the capability `blob` of `scope`.
pub(crate) fn open(store: &MediaStore, scope: Id, journals: &Path, session: u64, reach: Option<&Reach>, (entry, text): (u64, &str), blob: Id)
    -> Result<FileRef, MediaError> {
    let reach = reach.ok_or(MediaError::NotFound)?;
    let (_, words) = words(journals, session)?.into_iter().find(|(seq, _)| *seq == entry).ok_or(MediaError::NotFound)?;
    let (_, path) = spans(&words, &reach.cwd).into_iter().find(|(span, _)| span == text).ok_or(MediaError::NotFound)?;
    copy_out(store, scope, reach, &path, None, blob)
}

/// The file at `path`, if the policy lets the phone have it — and, with `inside`, if it lies in that folder — copied now
/// into `store` as the capability `blob` of `scope`.
pub(super) fn copy_out(store: &MediaStore, scope: Id, reach: &Reach, path: &Path, inside: Option<&Path>, blob: Id) -> Result<FileRef, MediaError> {
    let (real, _) = reach.file(path)?;
    if inside.is_some_and(|folder| !real.starts_with(folder)) { return Err(MediaError::NotFound); }
    let mut file = File::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&real).map_err(|_| MediaError::NotFound)?;
    // What was opened is what was checked: a folder of the path swapped for a link since leads elsewhere.
    let opened = std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).map_err(|_| MediaError::NotFound)?;
    if opened != real || !reach.allows(&opened) { return Err(MediaError::NotFound); }
    fits(&file.metadata().map_err(|_| MediaError::NotFound)?)?;
    store.opened(scope, blob, &session_files::name(&real), session_files::kind(&real), &mut file)
}

#[cfg(test)]
#[path = "links_tests.rs"]
mod tests;
