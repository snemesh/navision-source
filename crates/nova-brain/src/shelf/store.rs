// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the Помощник keeps the CLI sessions it put away ([`super`]):
//! behind [`ShelfStore`], a file of its state by default ([`FileStore`]),
//! read once as the window opens and written whole, off the window's
//! thread, whenever a session is put away or brought back.

use std::{collections::BTreeMap, path::PathBuf};

/// The sessions put away: by the CLI's session id, its time (`Past::updated`)
/// when it was put away.
pub type Shelved = BTreeMap<String, i64>;

/// Keeps what was put away.
pub trait ShelfStore: Send + Sync {
    /// What was kept; nothing when nothing was.
    fn load(&self) -> Shelved;
    /// Keep `shelved` (on a thread of its own: the window does not wait).
    fn save(&self, shelved: &Shelved);
}

/// `$XDG_STATE_HOME/nova/brain-shelved.json`.
pub struct FileStore {
    pub path: PathBuf,
    /// The latest save asked for: a save's thread that comes after a later
    /// one's writes nothing, so two quick presses never leave the older list.
    latest: std::sync::Arc<std::sync::Mutex<u64>>,
}

impl FileStore {
    pub fn at(path: PathBuf) -> Self {
        Self { path, latest: Default::default() }
    }

    pub fn of_user() -> Self {
        Self::at(nova_paths::xdg::state_home().join("nova/brain-shelved.json"))
    }
}

/// The file's shape; a newer one's fields we do not know are left out.
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct File {
    #[serde(default)]
    sessions: Shelved,
}

impl ShelfStore for FileStore {
    fn load(&self) -> Shelved {
        match std::fs::read(&self.path) {
            Ok(bytes) => match serde_json::from_slice::<File>(&bytes) {
                Ok(f) => f.sessions,
                Err(err) => {
                    tracing::warn!(%err, path = %self.path.display(), "brain: the sessions put away cannot be read: none");
                    Shelved::new()
                }
            },
            Err(_) => Shelved::new(),
        }
    }

    fn save(&self, shelved: &Shelved) {
        let (path, shelved, latest) = (self.path.clone(), shelved.clone(), self.latest.clone());
        let mine = {
            let mut n = latest.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            *n += 1;
            *n
        };
        let spawned = std::thread::Builder::new().name("nova-brain-shelf-save".into()).spawn(move || {
            // Held while writing: the next save waits, then sees it is the latest.
            let n = latest.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if *n == mine {
                write(&path, &shelved);
            }
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "brain: no thread to keep the sessions put away");
        }
    }
}

/// Write `shelved` to `path` whole; blocks on the disk.
fn write(path: &std::path::Path, shelved: &Shelved) {
    let bytes = serde_json::to_vec_pretty(&File { sessions: shelved.clone() }).unwrap_or_default();
    if let Err(err) = nova_paths::file::write_atomic(path, &bytes) {
        tracing::warn!(%err, path = %path.display(), "brain: the sessions put away are not kept");
    }
}

/// Kept in memory only: tests, and a window that keeps nothing.
#[derive(Default)]
pub struct MemoryStore(pub std::sync::Mutex<Shelved>);

impl ShelfStore for MemoryStore {
    fn load(&self) -> Shelved {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    fn save(&self, shelved: &Shelved) {
        *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = shelved.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_keeps_them_and_a_missing_or_broken_one_is_none() {
        let dir = std::env::temp_dir().join(format!("nova-brain-shelf-{}", std::process::id()));
        let store = FileStore::at(dir.join("nova/brain-shelved.json"));
        assert!(store.load().is_empty());
        let kept: Shelved = [("cli-a".to_string(), 5), ("cli-b".to_string(), 9)].into();
        write(&store.path, &kept);
        assert_eq!(store.load(), kept);
        std::fs::write(&store.path, "{ broken").unwrap();
        assert!(store.load().is_empty());
        std::fs::write(&store.path, r#"{"sessions":{"x":1},"later":true}"#).unwrap();
        assert_eq!(store.load().len(), 1, "a newer file's fields are left out");
        let _ = std::fs::remove_dir_all(dir);
    }
}
