// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One item of a folder listing.

use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Dir,
    File,
    /// A link whose target is missing.
    Broken,
    /// A pipe, socket or device: never opened, read or copied by content
    /// (opening a pipe blocks until someone writes into it).
    Special,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub kind: Kind,
    /// Bytes for files; folders get their size later from the size cache.
    pub size: u64,
    pub created: Option<SystemTime>,
    pub modified: Option<SystemTime>,
    pub hidden: bool,
    pub symlink: bool,
    pub executable: bool,
    /// Its tags (`crate::tags`), read with the listing.
    pub tags: Vec<String>,
}

impl Entry {
    pub fn from_path(path: &Path) -> Option<Self> {
        let link = fs::symlink_metadata(path).ok()?;
        Self::from_meta(path, link)
    }

    /// From a directory listing: one stat per item, two only for links.
    pub fn from_dir_entry(e: &fs::DirEntry) -> Option<Self> {
        let link = e.metadata().ok()?;
        Self::from_meta(&e.path(), link)
    }

    fn from_meta(path: &Path, link: fs::Metadata) -> Option<Self> {
        let name = path.file_name()?.to_string_lossy().into_owned();
        let symlink = link.file_type().is_symlink();
        let meta = if symlink { fs::metadata(path).ok() } else { Some(link.clone()) };
        let (kind, meta) = match meta {
            Some(m) if m.is_dir() => (Kind::Dir, m),
            Some(m) if m.is_file() => (Kind::File, m),
            Some(m) => (Kind::Special, m),
            None => (Kind::Broken, link),
        };
        use std::os::unix::fs::PermissionsExt;
        Some(Self {
            hidden: name.starts_with('.'),
            executable: kind == Kind::File && meta.permissions().mode() & 0o111 != 0,
            size: if kind == Kind::File { meta.len() } else { 0 },
            created: meta.created().ok(),
            modified: meta.modified().ok(),
            path: path.to_owned(),
            name,
            kind,
            symlink,
            tags: crate::tags::attr::read(path),
        })
    }

    pub fn is_dir(&self) -> bool {
        self.kind == Kind::Dir
    }

    /// Lower-case extension without the dot ("sh", "md"), empty for folders.
    pub fn ext(&self) -> String {
        if self.is_dir() {
            return String::new();
        }
        Path::new(&self.name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
    }
}

/// «1 объект», «2 объекта», «5 объектов».
pub const OBJECTS: [&str; 3] = ["объект", "объекта", "объектов"];
