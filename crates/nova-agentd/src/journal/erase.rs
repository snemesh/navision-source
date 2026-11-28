// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A closed session erased for good («Удалить навсегда», `hub/erase`):
//! its description, its journal and its folder (the tools' output, the
//! files given), on the writer thread after the writes before it, so no
//! late write makes a file of it again. Its id is never given again: the
//! highest id erased is kept in [`LAST`], which [`Store::last_id`] reads
//! beside the sessions' own files.

use super::Store;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// The highest id ever given whose files may be gone.
pub(super) const LAST: &str = "last-id";

/// What erasing a session took off the disk.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Gone {
    pub paths: Vec<PathBuf>,
    pub bytes: u64,
}

impl Store {
    /// Erase session `id`'s files on the writer thread; `done` gets what
    /// went, there. A file that will not go is logged and left.
    pub fn erase(&self, id: u64, done: impl FnOnce(Gone) + Send + 'static) {
        let dir = self.dir.clone();
        // What the disk refused for it earlier is not written after it is gone.
        for path in [dir.join(format!("{id}.json")), dir.join(format!("{id}.jsonl")), dir.join(id.to_string())] {
            self.writer.forget(path);
        }
        self.writer.after(move || done(erase_in(&dir, id)));
    }
}

/// The highest id in [`LAST`], 0 with no such file.
pub(super) fn last_erased(dir: &Path) -> u64 {
    fs::read_to_string(dir.join(LAST)).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

fn erase_in(dir: &Path, id: u64) -> Gone {
    if id > last_erased(dir) {
        if let Err(err) = keep_last(dir, id) {
            tracing::warn!(%err, id, "erase: the last id is not kept");
        }
    }
    let mut gone = Gone::default();
    for path in [dir.join(format!("{id}.json")), dir.join(format!("{id}.jsonl")), dir.join(id.to_string())] {
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        let bytes = if meta.is_dir() { nova_paths::size::dir_size(&path, usize::MAX, &|| true).unwrap_or(0) } else { meta.len() };
        let removed = if meta.is_dir() { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };
        match removed {
            Ok(()) => {
                gone.bytes += bytes;
                gone.paths.push(path);
            }
            Err(err) => tracing::warn!(%err, path = %path.display(), "erase: not removed"),
        }
    }
    tracing::info!(id, bytes = gone.bytes, files = gone.paths.len(), "session erased");
    gone
}

/// Write [`LAST`] whole or not at all: a new file renamed over the old.
fn keep_last(dir: &Path, id: u64) -> io::Result<()> {
    let fresh = dir.join(format!("{LAST}.new"));
    fs::write(&fresh, id.to_string())?;
    fs::rename(&fresh, dir.join(LAST))
}

#[cfg(test)]
mod tests {
    use super::super::tests::scratch;
    use super::*;

    #[test]
    fn a_session_leaves_no_file_and_its_id_is_not_given_again() {
        let dir = scratch();
        fs::create_dir_all(&dir).unwrap();
        for name in ["7.json", "7.jsonl", "8.json"] {
            fs::write(dir.join(name), "{}").unwrap();
        }
        fs::create_dir_all(dir.join("7").join("files")).unwrap();
        fs::write(dir.join("7").join("files").join("a.txt"), "abc").unwrap();
        let gone = erase_in(&dir, 7);
        assert_eq!(gone.paths.len(), 3);
        assert_eq!(gone.bytes, 2 + 2 + 3, "the files' bytes, the folder's too");
        assert!(!dir.join("7.jsonl").exists() && !dir.join("7").exists() && dir.join("8.json").exists());
        assert_eq!(last_erased(&dir), 7);
        erase_in(&dir, 3);
        assert_eq!(last_erased(&dir), 7, "a lower id erased keeps the highest");
        assert_eq!(erase_in(&dir, 99), Gone::default(), "nothing there: nothing went");
    }
}
