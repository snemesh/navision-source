// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where [`Arrange`] is kept between windows: behind [`ArrangeStore`],
//! a file of the Помощник's state by default ([`FileStore`]). It is read
//! once as the window opens and written whole, off the window's thread,
//! whenever the user moves, hides or shows a group.

use super::Arrange;
use std::path::PathBuf;

/// Keeps the sidebar's arrangement.
pub trait ArrangeStore: Send + Sync {
    /// What was kept; the grouping's own order when nothing was.
    fn load(&self) -> Arrange;
    /// Keep `arrange` (on a thread of its own: the window does not wait).
    fn save(&self, arrange: &Arrange);
}

/// `$XDG_STATE_HOME/nova/brain-sidebar.json`.
pub struct FileStore {
    pub path: PathBuf,
}

impl FileStore {
    pub fn of_user() -> Self {
        Self { path: nova_paths::xdg::state_home().join("nova/brain-sidebar.json") }
    }
}

impl ArrangeStore for FileStore {
    fn load(&self) -> Arrange {
        match std::fs::read(&self.path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(v) => Arrange::from_json(&v),
                Err(err) => {
                    tracing::warn!(%err, path = %self.path.display(), "the sidebar's order cannot be read: the grouping's own");
                    Arrange::default()
                }
            },
            Err(_) => Arrange::default(),
        }
    }

    fn save(&self, arrange: &Arrange) {
        let (path, bytes) = (self.path.clone(), serde_json::to_vec_pretty(&arrange.to_json()).unwrap_or_default());
        let spawned = std::thread::Builder::new().name("nova-brain-arrange".into()).spawn(move || {
            if let Err(err) = nova_paths::file::write_atomic(&path, &bytes) {
                tracing::warn!(%err, path = %path.display(), "the sidebar's order is not kept");
            }
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "no thread to keep the sidebar's order");
        }
    }
}

/// Kept in memory only: tests, and a window that keeps nothing.
#[derive(Default)]
pub struct MemoryStore(pub std::sync::Mutex<Arrange>);

impl ArrangeStore for MemoryStore {
    fn load(&self) -> Arrange {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    fn save(&self, arrange: &Arrange) {
        *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = arrange.clone();
    }
}

/// The store the sidebar keeps its arrangement in: in memory until the
/// window gives it its file ([`crate::BrainApp::keep_arrange`]).
pub struct Keeper(pub Box<dyn ArrangeStore>);

impl Default for Keeper {
    fn default() -> Self {
        Self(Box::new(MemoryStore::default()))
    }
}

impl std::fmt::Debug for Keeper {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Keeper")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_keeps_it_and_a_missing_one_is_the_default() {
        let dir = std::env::temp_dir().join(format!("nova-brain-arrange-{}", std::process::id()));
        let store = FileStore { path: dir.join("nova/brain-sidebar.json") };
        assert_eq!(store.load(), Arrange::default());
        let a = Arrange { order: vec!["site".into(), "NovaOS".into()], hidden: vec!["web".into()] };
        store.save(&a);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while store.load() != a && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(store.load(), a, "written off the caller's thread");
        let _ = std::fs::remove_dir_all(dir);
    }
}
