// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Places v1 (docs/phone/b2-media-places.md): every span of the agent's words that leads somewhere — a file (file links
//! v1), a folder, or a site running on the computer itself — and what the phone may do with a folder: look into it and
//! open a file in it. The phone never names a path: it repeats a pair (`entry`, `text`) `Places` gave, and at most the
//! shown names below that folder; each is checked again by the file links policy (`links::Reach`), and what it leads
//! to must stay inside the folder the agent named.
use super::{links::{self, Reach}, media_store::MediaStore, site};
use nova_phone::app::{media::{FileRef, FolderItem, MediaError, Place, PlaceKind, MAX_LINKS, MAX_LISTING, MAX_NAME}, Id};
use std::path::{Path, PathBuf};

/// Where a copy for the phone goes: the media store, the asking scope and the capability the copy is offered as.
pub(crate) struct Copy<'a> { pub store: &'a MediaStore, pub scope: Id, pub blob: Id }

/// The spans of the session's agent words that lead somewhere a phone may go, the newest entries first, at most
/// `MAX_LINKS`. A session on another host (`reach` is `None`) has none: neither its files nor its sites are here.
pub(crate) fn places(journals: &Path, session: u64, reach: Option<&Reach>) -> Result<Vec<Place>, MediaError> {
    let Some(reach) = reach else { return Ok(Vec::new()) };
    let mut out: Vec<Place> = Vec::new();
    for (entry, text) in links::words(journals, session)? {
        let mut found: Vec<(String, PlaceKind)> = Vec::new();
        for (span, path) in links::spans(&text, &reach.cwd) {
            if reach.file(&path).is_ok() { found.push((span, PlaceKind::File)); } else if reach.folder(&path).is_ok() { found.push((span, PlaceKind::Folder)); }
        }
        found.extend(site::spans(&text).into_iter().map(|(span, _)| (span, PlaceKind::Site)));
        for (text, kind) in found {
            if out.len() == MAX_LINKS { return Ok(out); }
            if links::sayable(&text) && !out.iter().any(|p| p.entry == entry && p.text == text) { out.push(Place { entry, text, kind }); }
        }
    }
    Ok(out)
}

/// The folder the span `text` of entry `entry` leads to, as the policy lets the phone look into it.
fn named(journals: &Path, session: u64, reach: &Reach, (entry, text): (u64, &str)) -> Result<PathBuf, MediaError> {
    let (_, words) = links::words(journals, session)?.into_iter().find(|(seq, _)| *seq == entry).ok_or(MediaError::NotFound)?;
    let (_, path) = links::spans(&words, &reach.cwd).into_iter().find(|(span, _)| span == text).ok_or(MediaError::NotFound)?;
    reach.folder(&path)
}

/// The path `below` names inside `folder`: shown names only (the contract checked them; checked again here).
fn below_of(folder: &Path, below: &[String]) -> Result<PathBuf, MediaError> {
    let mut path = folder.to_path_buf();
    for name in below {
        if name.is_empty() || name.starts_with('.') || name.contains('/') { return Err(MediaError::NotFound); }
        path.push(name);
    }
    Ok(path)
}

/// What is in the folder the span leads to, or in the one `below` names inside it: what the policy shows, folders first,
/// then files, each by name; at most `MAX_LISTING`. Links leading out of the named folder are left out.
pub(crate) fn listing(journals: &Path, session: u64, reach: Option<&Reach>, span: (u64, &str), below: &[String])
    -> Result<Vec<FolderItem>, MediaError> {
    let reach = reach.ok_or(MediaError::NotFound)?;
    let top = named(journals, session, reach, span)?;
    let dir = reach.folder(&below_of(&top, below)?)?;
    if !dir.starts_with(&top) { return Err(MediaError::NotFound); }
    let mut items: Vec<FolderItem> = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(|_| MediaError::NotFound)?.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
        if name.starts_with('.') || name.len() > MAX_NAME || name.chars().any(|c| c.is_control() || c == '\\') { continue; }
        let Ok(real) = entry.path().canonicalize() else { continue };
        if !real.starts_with(&top) || !reach.allows(&real) { continue; }
        let Ok(meta) = real.metadata() else { continue };
        if meta.is_dir() { items.push(FolderItem { name, folder: true, size: 0 }); }
        else if meta.is_file() && meta.len() > 0 { items.push(FolderItem { name, folder: false, size: meta.len() }); }
    }
    items.sort_by(|a, b| b.folder.cmp(&a.folder).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    items.truncate(MAX_LISTING);
    Ok(items)
}

/// Opens the file `below` names inside the folder the span leads to, copied now into `store` as the capability `blob`.
pub(crate) fn open_below(to: Copy<'_>, journals: &Path, session: u64, reach: Option<&Reach>, span: (u64, &str), below: &[String])
    -> Result<FileRef, MediaError> {
    let reach = reach.ok_or(MediaError::NotFound)?;
    if below.is_empty() { return Err(MediaError::NotFound); }
    let top = named(journals, session, reach, span)?;
    links::copy_out(to.store, to.scope, reach, &below_of(&top, below)?, Some(&top), to.blob)
}

#[cfg(test)]
#[path = "places_tests.rs"]
mod tests;
