// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Blocking persistence adapter. Call on a worker, never from hub/paint.
use super::{Catalog, Command, Snapshot};
use std::{io, path::PathBuf, sync::Mutex};

/// Save adapters must validate the future Get and single-entry audit response
/// before publishing a write; successful mutations cannot make their projections unreadable.
pub trait Store: Send + Sync {
    fn execute(&self, command: Command, at_ms: i64) -> Result<Snapshot, String>;
    fn startup(&self, scope: super::Scope, at_ms: i64) -> Result<super::Startup, String> {
        self.execute(Command::Get { scope }, at_ms).map(|snapshot| snapshot.startup())
    }
}

pub struct FileStore {
    path: PathBuf,
    transaction: Mutex<()>,
}

impl FileStore {
    pub fn at(path: impl Into<PathBuf>) -> Self { Self { path: path.into(), transaction: Mutex::new(()) } }
    pub fn of_user() -> Self { Self::at(nova_paths::xdg::nova_config("dispatcher-settings.json")) }

    pub fn load(&self) -> Result<Catalog, String> {
        match std::fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("Не удалось прочитать настройки диспетчера: {e}")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Catalog::default()),
            Err(e) => Err(format!("Не удалось прочитать настройки диспетчера: {e}")),
        }
    }
}

impl Store for FileStore {
    fn execute(&self, command: Command, at_ms: i64) -> Result<Snapshot, String> {
        let _guard = self.transaction.lock().map_err(|_| "Хранилище настроек остановлено после ошибки.")?;
        let mut catalog = self.load()?;
        match command {
            Command::Get { scope } | Command::BuiltIn { scope, .. } => {
                let snapshot = catalog.snapshot(&scope);
                snapshot.check_wire()?;
                Ok(snapshot)
            }
            Command::History { scope, after_revision, max_bytes } => {
                let mut snapshot = catalog.snapshot(&scope).history_shell();
                let empty = super::history::Page { items: Vec::<super::Change>::new(), next_revision: None };
                snapshot.history = Some(empty.clone());
                let budget = snapshot.page_budget(&empty, max_bytes)?;
                let history = catalog.records.iter().find(|r| r.scope == scope).map(|r| r.history.as_slice()).unwrap_or_default();
                snapshot.history = Some(super::history::page(history, after_revision, |change| change.revision, budget)?);
                snapshot.check_wire()?;
                Ok(snapshot)
            }
            Command::Save { scope, expected_revision, settings, reason } => {
                let snapshot = catalog.save(scope, expected_revision, settings, reason, at_ms)?;
                // A defaults edit can enlarge an existing project's inherited effective text.
                // Validate every affected Get before writing, not only the Save response.
                for record in &catalog.records { catalog.snapshot(&record.scope).check_wire()?; }
                snapshot.check_wire()?;
                // A single audit entry must remain retrievable through a history-only response.
                if let Some(last) = catalog.records.iter().find(|r| r.scope == snapshot.record.scope).and_then(|r| r.history.last()) {
                    let mut shell = snapshot.clone().history_shell();
                    shell.history = Some(super::history::Page { items: vec![last.clone()], next_revision: None });
                    shell.check_wire()?;
                }
                let bytes = serde_json::to_vec_pretty(&catalog).map_err(|e| e.to_string())?;
                nova_paths::file::write_atomic(&self.path, &bytes)
                    .map_err(|e| format!("Не удалось сохранить настройки диспетчера: {e}"))?;
                Ok(snapshot)
            }
            Command::ProjectGet { .. } | Command::ProjectSave { .. } | Command::ProjectHistory { .. } => {
                Err("Настройки проекта обрабатывает очередь projects.json службы.".into())
            }
        }
    }
}
