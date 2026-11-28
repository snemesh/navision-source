// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the tag catalog and the index are kept: behind [`TagStore`]
//! (the adapter here writes two text files in Files' state folder), and
//! [`TagKeeper`], which reads them and writes only the newest change of
//! the window's (saves run on worker threads and may arrive out of
//! order), never over files it could not read.

use super::{Catalog, Index};
use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, PoisonError,
    },
};

pub trait TagStore: Send + Sync {
    /// The catalog's and the index's text (empty: none kept yet).
    fn load(&self) -> io::Result<(String, String)>;
    fn save(&self, catalog: &str, index: &str) -> io::Result<()>;
}

/// The two files in `~/.local/state/nova-files/`.
pub struct TagFiles {
    pub catalog: PathBuf,
    pub index: PathBuf,
}

impl TagFiles {
    pub fn of_home(home: &Path) -> Self {
        let state = if home == nova_paths::xdg::home() { nova_paths::xdg::state_home() } else { home.join(".local/state") };
        let dir = state.join("nova-files");
        Self { catalog: dir.join("tags"), index: dir.join("tags-index") }
    }
}

fn read_or_empty(path: &Path) -> io::Result<String> {
    match std::fs::read_to_string(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        other => other,
    }
}

impl TagStore for TagFiles {
    fn load(&self) -> io::Result<(String, String)> {
        Ok((read_or_empty(&self.catalog)?, read_or_empty(&self.index)?))
    }

    fn save(&self, catalog: &str, index: &str) -> io::Result<()> {
        nova_paths::file::write_atomic(&self.catalog, catalog.as_bytes())?;
        nova_paths::file::write_atomic(&self.index, index.as_bytes())
    }
}

pub struct TagKeeper {
    store: Box<dyn TagStore>,
    done: Mutex<u64>,
    unread: AtomicBool,
}

impl TagKeeper {
    pub fn new(store: impl TagStore + 'static) -> Self {
        Self { store: Box::new(store), done: Mutex::new(0), unread: AtomicBool::new(false) }
    }

    /// What is kept; the seven colour tags and no index when nothing is.
    pub fn load(&self) -> (Catalog, Index) {
        let read = self.store.load();
        self.unread.store(read.is_err(), Ordering::Release);
        match read {
            Ok((catalog, index)) => (Catalog::parse(&catalog), Index::parse(&index)),
            Err(err) => {
                tracing::warn!(%err, "files: cannot read the tags");
                (Catalog::default(), Index::default())
            }
        }
    }

    /// Keep change number `gen`; an older one than kept already is skipped.
    pub fn save(&self, gen: u64, catalog: &Catalog, index: &Index) -> io::Result<()> {
        if self.unread.load(Ordering::Acquire) {
            return Err(io::Error::other("теги не прочитаны: файл не тронут"));
        }
        let mut done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
        if gen <= *done {
            return Ok(());
        }
        self.store.save(&catalog.text(), &index.text())?;
        *done = gen;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_change_is_kept_and_an_older_one_arriving_late_is_not() {
        let home = std::env::temp_dir().join(format!("nova-files-tag-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let k = TagKeeper::new(TagFiles::of_home(&home));
        let (mut c, mut i) = k.load();
        assert_eq!(c, Catalog::default());
        c.learn(&["Работа".to_owned()]);
        i.note(Path::new("/x"), &["Работа".to_owned()]);
        k.save(2, &c, &i).unwrap();
        k.save(1, &Catalog::default(), &Index::default()).unwrap();
        let (c2, i2) = k.load();
        assert_eq!((c2, i2), (c, i));
        let _ = std::fs::remove_dir_all(&home);
    }
}
