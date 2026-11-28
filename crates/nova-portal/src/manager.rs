// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `org.freedesktop.FileManager1`: the file manager other apps ask to show
//! a folder, or a file in its folder — Chrome's "Show in folder", Electron's
//! `shell.showItemInFolder`, xdg-desktop-portal's OpenDirectory. Every call
//! shows NovaOS Files there through a [`Shower`]; its adapter [`FilesShower`]
//! launches `nova-files --folder`, which a running Files window takes over.

use crate::idle::Idle;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// The bus name and object apps call.
pub const NAME: &str = "org.freedesktop.FileManager1";
pub const PATH: &str = "/org/freedesktop/FileManager1";

/// Shows a folder, or a file selected in its folder.
pub trait Shower: Send + Sync {
    fn show(&self, path: &Path) -> Result<(), String>;
}

/// The Files window.
pub struct FilesShower {
    pub program: PathBuf,
}

impl Shower for FilesShower {
    fn show(&self, path: &Path) -> Result<(), String> {
        let argv = [self.program.as_os_str(), "--folder".as_ref(), path.as_os_str()];
        // No activation token: the caller's may be X11's or stale, and Files
        // comes forward by itself (a new window is focused, a running one
        // asks the compositor).
        let env = nova_launch::Env { socket: None, workspace: None, activation: None };
        nova_launch::launch(&argv, &env).map(|_| ()).map_err(|e| format!("cannot start {}: {e}", self.program.display()))
    }
}

pub struct FileManager {
    pub shower: Arc<dyn Shower>,
    pub idle: Arc<Idle>,
}

impl FileManager {
    /// One Files window shows one place: the first URI that is a local path.
    fn show(&self, uris: &[String], what: &str) -> zbus::fdo::Result<()> {
        let _busy = self.idle.begin();
        let Some(path) = uris.iter().find_map(|u| nova_paths::uri::path_or_uri(u).filter(|p| p.is_absolute())) else {
            tracing::warn!(?uris, "nothing local to show");
            return Err(zbus::fdo::Error::InvalidArgs("no local file:// URI".into()));
        };
        tracing::info!(what, path = %path.display(), more = uris.len() - 1, "showing in Files");
        self.shower.show(&path).map_err(|e| {
            tracing::warn!("{e}");
            zbus::fdo::Error::Failed(e)
        })
    }
}

#[zbus::interface(name = "org.freedesktop.FileManager1")]
impl FileManager {
    fn show_folders(&self, uris: Vec<String>, _startup_id: &str) -> zbus::fdo::Result<()> {
        self.show(&uris, "folder")
    }

    fn show_items(&self, uris: Vec<String>, _startup_id: &str) -> zbus::fdo::Result<()> {
        self.show(&uris, "item")
    }

    /// Files has no properties window: the item, selected in its folder.
    fn show_item_properties(&self, uris: Vec<String>, _startup_id: &str) -> zbus::fdo::Result<()> {
        self.show(&uris, "properties")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Shown(Mutex<Vec<PathBuf>>);

    impl Shower for Shown {
        fn show(&self, path: &Path) -> Result<(), String> {
            self.0.lock().unwrap().push(path.to_owned());
            Ok(())
        }
    }

    fn manager() -> (FileManager, Arc<Shown>) {
        let shown = Arc::new(Shown::default());
        (FileManager { shower: shown.clone(), idle: Arc::default() }, shown)
    }

    #[test]
    fn the_first_local_uri_is_shown() {
        let (m, shown) = manager();
        let uris = ["https://x/y".to_string(), "file:///home/u/Downloads/a%20b.zip".into(), "file:///tmp/c".into()];
        m.show_items(uris.to_vec(), "").unwrap();
        assert_eq!(*shown.0.lock().unwrap(), [PathBuf::from("/home/u/Downloads/a b.zip")]);
    }

    #[test]
    fn nothing_local_is_an_error() {
        let (m, shown) = manager();
        assert!(m.show_folders(vec!["smb://nas/share".into()], "").is_err());
        assert!(m.show_folders(Vec::new(), "").is_err());
        assert!(shown.0.lock().unwrap().is_empty());
    }
}
