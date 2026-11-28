// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Per-folder sort preferences. Independent files let different windows edit
//! different folders without a read-modify-write race or writing to the folder.

use crate::{Sort, SortBy, View};
use md5::{Digest, Md5};
use std::{fs, io, os::unix::ffi::OsStrExt, path::{Path, PathBuf}};

pub(crate) fn file(home: &Path, dir: &Path) -> PathBuf {
    let state = if home == nova_paths::xdg::home() { nova_paths::xdg::state_home() } else { home.join(".local/state") };
    let digest = Md5::digest(dir.as_os_str().as_bytes());
    state.join("nova-files/order").join(format!("{digest:x}"))
}

fn key(by: SortBy) -> &'static str {
    match by {
        SortBy::Name => "name",
        SortBy::Modified => "modified",
        SortBy::Created => "created",
        SortBy::Size => "size",
        SortBy::Kind => "kind",
    }
}

pub(crate) fn load(file: &Path) -> io::Result<Sort> {
    let text = match fs::read_to_string(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Sort::default()),
        result => result?,
    };
    let parsed = text.trim().split_once(' ').and_then(|(word, direction)| {
        let by = SortBy::ALL.into_iter().find(|&by| key(by) == word)?;
        let down = match direction { "desc" => true, "asc" => false, _ => return None };
        Some(Sort { by, down })
    });
    parsed.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "неизвестная сортировка"))
}

pub(crate) fn save(file: &Path, sort: Sort) -> io::Result<()> {
    let key = key(sort.by);
    let direction = if sort.down { "desc" } else { "asc" };
    nova_paths::file::write_private(file, format!("{key} {direction}\n").as_bytes())
}

// Separate atomic files allow two windows to change view and sort independently.
fn view_key(view: View) -> &'static str {
    match view {
        View::Icons => "icons",
        View::List => "list",
        View::Columns => "columns",
        View::Dual => "dual",
    }
}

pub(crate) fn load_view(file: &Path) -> io::Result<Option<View>> {
    let text = match fs::read_to_string(file.with_extension("view")) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    View::ALL.into_iter().find(|&v| view_key(v) == text.trim()).map(Some)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "неизвестный вид папки"))
}

pub(crate) fn save_view(file: &Path, view: View) -> io::Result<()> {
    nova_paths::file::write_private(&file.with_extension("view"), view_key(view).as_bytes())
}
