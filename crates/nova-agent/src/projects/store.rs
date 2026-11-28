// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where projects are kept, behind [`ProjectStore`]: a file of the user's
//! ([`FileStore`], `~/.config/nova/projects.json`) or memory for tests
//! ([`MemoryStore`]). The file is written whole and atomically (a copy
//! beside it, fsync, rename): a crash leaves the old file or the new one,
//! never half of either. Fields this build does not know are kept
//! ([`Catalog::extra`], [`super::Project::extra`]). A file that cannot be
//! read is never written over: the user's projects in it are not lost to
//! a typo; [`StoreError::Broken`] says what is wrong, and saving moves it
//! aside first ([`FileStore::save`]).
//!
//! Reading and writing touch the disk: call them off a window's thread.

use crate::words::agents as w;
use super::Project;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    fmt, io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

/// The file's whole content.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Catalog {
    pub projects: Vec<Project>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub instruction_history: std::collections::BTreeMap<String, Vec<crate::dispatcher_settings::project::InstructionChange>>,
    /// Per project, older instruction changes the audit no longer keeps ([`crate::dispatcher_settings::history::keep`]).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub instruction_dropped: std::collections::BTreeMap<String, u64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Catalog {
    pub fn get(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|p| p.id == id)
    }
}

/// Why the projects could not be read or kept.
#[derive(Debug)]
pub enum StoreError {
    /// The file is there but is not a catalog: the parser's word.
    Broken { path: PathBuf, why: String },
    Io(io::Error),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Broken { path, why } => f.write_str(&w::unreadable(&path.display().to_string(), why)),
            StoreError::Io(err) => write!(f, "{err}"),
        }
    }
}

impl From<io::Error> for StoreError {
    fn from(err: io::Error) -> Self {
        StoreError::Io(err)
    }
}

/// Where projects are kept. Blocking: off a window's thread.
pub trait ProjectStore: Send {
    /// Every project; none when nothing was kept yet.
    fn load(&self) -> Result<Catalog, StoreError>;
    /// Keep `catalog` whole in place of what was there.
    fn save(&self, catalog: &Catalog) -> Result<(), StoreError>;
}

/// `projects.json` in NovaOS's settings folder.
pub struct FileStore {
    path: PathBuf,
}

/// The file's name in `$XDG_CONFIG_HOME/nova`.
pub const FILE: &str = "projects.json";

impl FileStore {
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// `$XDG_CONFIG_HOME/nova/projects.json` (default `~/.config/nova`).
    pub fn of_user() -> Self {
        Self::at(nova_paths::xdg::nova_config(FILE))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn read(&self) -> Result<Option<String>, io::Error> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => Ok(Some(text)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err),
        }
    }
}

/// The catalog in `text`; an empty file is an empty catalog.
pub fn parse(text: &str, path: &Path) -> Result<Catalog, StoreError> {
    if text.trim().is_empty() {
        return Ok(Catalog::default());
    }
    serde_json::from_str(text).map_err(|e| StoreError::Broken { path: path.to_path_buf(), why: e.to_string() })
}

impl ProjectStore for FileStore {
    fn load(&self) -> Result<Catalog, StoreError> {
        match self.read()? {
            Some(text) => parse(&text, &self.path),
            None => Ok(Catalog::default()),
        }
    }

    /// A file that does not read as a catalog is renamed
    /// `projects.json.broken-<Unix s>` first (and the log says so), so the
    /// user can still take what was in it.
    fn save(&self, catalog: &Catalog) -> Result<(), StoreError> {
        if let Some(text) = self.read()? {
            if parse(&text, &self.path).is_err() {
                let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let aside = self.path.with_file_name(format!("{FILE}.broken-{secs}"));
                std::fs::rename(&self.path, &aside)?;
                tracing::warn!(from = %self.path.display(), to = %aside.display(), "an unreadable projects file is moved aside before writing");
            }
        }
        let mut bytes = serde_json::to_vec_pretty(catalog).map_err(io::Error::other)?;
        bytes.push(b'\n');
        nova_paths::file::write_atomic(&self.path, &bytes)?;
        Ok(())
    }
}

/// Projects in memory: tests, and a service told to keep no file.
#[derive(Default)]
pub struct MemoryStore(Mutex<Catalog>);

impl MemoryStore {
    pub fn with(catalog: Catalog) -> Self {
        Self(Mutex::new(catalog))
    }
}

impl ProjectStore for MemoryStore {
    fn load(&self) -> Result<Catalog, StoreError> {
        Ok(self.0.lock().unwrap_or_else(PoisonError::into_inner).clone())
    }

    fn save(&self, catalog: &Catalog) -> Result<(), StoreError> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = catalog.clone();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::{AgentChoice, Project};
    use crate::Provider;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-projects-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn one() -> Catalog {
        let mut p = Project { id: "p1".into(), name: "Веб".into(), folders: vec!["/home/u/web".into()], ..Project::default() };
        p.roles.tasks = Some(AgentChoice::new(Provider::CODEX));
        Catalog { projects: vec![p], ..Catalog::default() }
    }

    #[test]
    fn kept_and_read_back_nothing_kept_is_no_projects() {
        let dir = scratch("round");
        let store = FileStore::at(dir.join("nova/projects.json"));
        assert_eq!(store.load().unwrap(), Catalog::default(), "no file yet");
        store.save(&one()).unwrap();
        assert_eq!(store.load().unwrap(), one());
        assert!(std::fs::read_dir(dir.join("nova")).unwrap().count() == 1, "no temporary copy left beside it");
        std::fs::write(store.path(), "  \n").unwrap();
        assert_eq!(store.load().unwrap(), Catalog::default(), "an empty file");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_broken_file_is_said_so_and_moved_aside_not_written_over() {
        let dir = scratch("broken");
        let store = FileStore::at(dir.join("projects.json"));
        std::fs::write(store.path(), r#"{"projects":[{"id":"p1","name":"Веб",}]}"#).unwrap();
        let err = store.load().unwrap_err();
        assert!(matches!(err, StoreError::Broken { .. }) && err.to_string().contains("projects.json"), "{err}");
        store.save(&one()).unwrap();
        assert_eq!(store.load().unwrap(), one());
        let aside: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("projects.json.broken-")).collect();
        assert_eq!(aside.len(), 1, "the user's text is still there");
        assert!(std::fs::read_to_string(dir.join(&aside[0])).unwrap().contains("Веб"));
        std::fs::write(store.path(), r#"{"projects":7}"#).unwrap();
        assert!(matches!(store.load(), Err(StoreError::Broken { .. })), "well-formed JSON of the wrong shape is broken too");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn fields_it_does_not_know_are_kept_through_a_save() {
        let dir = scratch("foreign");
        let store = FileStore::at(dir.join("projects.json"));
        std::fs::write(store.path(), r#"{"version":3,"projects":[{"id":"p1","name":"x","folders":["/x"],"pinned":true}]}"#).unwrap();
        let mut catalog = store.load().unwrap();
        catalog.projects[0].name = "y".into();
        store.save(&catalog).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(store.path()).unwrap()).unwrap();
        assert_eq!((v["version"].as_i64(), v["projects"][0]["pinned"].as_bool(), v["projects"][0]["name"].as_str()), (Some(3), Some(true), Some("y")));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_unreadable_folder_is_an_error_not_no_projects() {
        let dir = scratch("dir");
        let store = FileStore::at(&dir);
        assert!(matches!(store.load(), Err(StoreError::Io(_))), "a folder in its place");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn memory_keeps_what_it_is_given() {
        let store = MemoryStore::default();
        store.save(&one()).unwrap();
        assert_eq!(store.load().unwrap().get("p1").map(|p| p.name.as_str()), Some("Веб"));
    }
}
