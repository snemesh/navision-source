// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Dispatcher-only rules and their revision history, independent of role/model choices.
pub mod store;
pub mod history;
pub mod project;
pub mod built_in;
mod apply;
pub use apply::{skills_dir, Startup};
mod response;
mod newer;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Scope {
    Defaults,
    System,
    Project { id: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub instructions: String,
    pub inherit_defaults: bool,
    pub skill_roots: Vec<String>,
    /// User text; never written into the packaged manager skill.
    pub manager_additions: String,
    /// «Настройка души»; `None`: this scope has none of its own (a project takes the general one, else the starting soul).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soul: Option<crate::soul::Soul>,
    /// The person's edits of the built-in text («Встроенные», [`built_in`]): the system's Dispatcher's in
    /// [`Scope::System`], every project's Dispatcher's in [`Scope::Defaults`]; a project has none of its own.
    #[serde(default, skip_serializing_if = "built_in::Wording::is_empty")]
    pub built_in: Box<built_in::Wording>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { instructions: String::new(), inherit_defaults: true, skill_roots: Vec::new(),
            manager_additions: String::new(), soul: None, built_in: Default::default(), extra: Map::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub revision: u64,
    pub at_ms: i64,
    pub reason: String,
    pub before: Settings,
    pub after: Settings,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub scope: Scope,
    pub settings: Settings,
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<Change>,
    /// Older changes the audit no longer keeps ([`history::keep`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dropped: u64,
}

fn is_zero(n: &u64) -> bool { *n == 0 }

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(from = "newer::Raw", into = "newer::Raw")]
pub struct Catalog {
    pub records: Vec<Record>,
    pub extra: Map<String, Value>,
    /// Records this build cannot read (a newer build's scope): kept as they are, written back ([`newer`]).
    pub newer: Vec<Value>,
}

/// Both components matter: editing defaults can invalidate a project's running revision.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Revision {
    pub own: u64,
    pub defaults: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Running {
    pub session: u64,
    pub revision: Option<Revision>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub record: Record,
    pub effective: Settings,
    pub saved: Revision,
    #[serde(default)]
    pub running: Vec<Running>,
    /// Ephemeral status did not fit beside the complete settings/page. Never infer application then.
    #[serde(default)]
    pub running_unavailable: bool,
    /// Read-only packaged skill; additions are in Settings.
    #[serde(default)]
    pub built_in_manager: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<history::Page<Change>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<project::Snapshot>,
    /// The built-in text of this scope's Dispatcher as this build makes it, without the person's edits: only in the
    /// answer to [`Command::BuiltIn`], which the service fills (`nova-agentd` makes the text).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub built_in: Option<BuiltIn>,
}

/// The built-in text of a variant, as the service gave it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BuiltIn {
    pub variant: built_in::Variant,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Command {
    Get { scope: Scope },
    History { scope: Scope, after_revision: u64, #[serde(default)] max_bytes: Option<usize> },
    ProjectGet { scope: Scope },
    ProjectSave { scope: Scope, expected_revision: u64, edit: project::Edit, reason: String },
    ProjectHistory { scope: Scope, after_revision: u64, #[serde(default)] max_bytes: Option<usize> },
    Save { scope: Scope, expected_revision: u64, settings: Settings, reason: String },
    /// [`Command::Get`] with the built-in text of the scope's Dispatcher in `variant` ([`Snapshot::built_in`]).
    BuiltIn { scope: Scope, #[serde(default)] variant: built_in::Variant },
}

impl Command {
    pub fn scope(&self) -> &Scope {
        match self {
            Self::Get { scope } | Self::Save { scope, .. } | Self::History { scope, .. } | Self::BuiltIn { scope, .. }
            | Self::ProjectGet { scope } | Self::ProjectSave { scope, .. } | Self::ProjectHistory { scope, .. } => scope,
        }
    }
}

impl Catalog {
    pub fn record(&self, scope: &Scope) -> Record {
        self.records.iter().find(|r| &r.scope == scope).cloned().unwrap_or_else(|| Record {
            scope: scope.clone(), settings: Settings::default(), revision: 0, history: Vec::new(), dropped: 0,
        })
    }

    pub fn snapshot(&self, scope: &Scope) -> Snapshot {
        let record = self.records.iter().find(|r| &r.scope == scope).map(|r| Record {
            scope: r.scope.clone(), settings: r.settings.clone(), revision: r.revision, history: Vec::new(), dropped: r.dropped,
        }).unwrap_or_else(|| Record { scope: scope.clone(), settings: Settings::default(), revision: 0, history: Vec::new(), dropped: 0 });
        let mut effective = record.settings.clone();
        let mut saved = Revision { own: record.revision, defaults: 0 };
        if matches!(scope, Scope::Project { .. }) {
            // Its built-in text's edits are the defaults' whatever it inherits, so their revision is its too.
            saved.defaults = self.records.iter().find(|r| r.scope == Scope::Defaults).map_or(0, |r| r.revision);
        }
        if matches!(scope, Scope::Project { .. }) && effective.inherit_defaults {
            let defaults = self.snapshot(&Scope::Defaults).record;
            effective.instructions = join(&defaults.settings.instructions, &effective.instructions);
            effective.manager_additions = join(&defaults.settings.manager_additions, &effective.manager_additions);
            let mut roots = defaults.settings.skill_roots;
            for root in effective.skill_roots {
                if !roots.contains(&root) { roots.push(root); }
            }
            effective.skill_roots = roots;
            if effective.soul.is_none() { effective.soul = defaults.settings.soul; }
        }
        // Every project's Dispatcher has the edits of the built-in text of all projects, whatever it inherits.
        if matches!(scope, Scope::Project { .. }) {
            effective.built_in = self.records.iter().find(|r| r.scope == Scope::Defaults).map(|r| r.settings.built_in.clone()).unwrap_or_default();
        }
        Snapshot { record, effective, saved, running: Vec::new(), built_in_manager: crate::skills::PACK_FILES[1].1.into(),
            history: None, project: None, running_unavailable: false, built_in: None }
    }

    /// Pure validation and history update. Persist the candidate before publishing it.
    pub fn save(&mut self, scope: Scope, expected: u64, settings: Settings, reason: String, at_ms: i64) -> Result<Snapshot, String> {
        let before = self.record(&scope);
        if expected != before.revision { return Err("Настройки уже изменены. Обновите страницу перед сохранением.".into()); }
        if reason.trim().is_empty() { return Err("Укажите причину изменения инструкций.".into()); }
        if matches!(&scope, Scope::Project { id } if id.trim().is_empty()) { return Err("Не указан проект.".into()); }
        if settings.skill_roots.iter().any(|p| !std::path::Path::new(p).is_absolute()) {
            return Err("Папка навыков должна иметь абсолютный путь.".into());
        }
        if let Some(soul) = &settings.soul { soul.check()?; }
        let mut settings = settings;
        if settings.built_in.is_empty() { settings.built_in = Default::default(); }
        if !settings.built_in.is_empty() && matches!(scope, Scope::Project { .. }) {
            return Err("Встроенные правила Диспетчеров проектов правятся в области «Все проекты».".into());
        }
        if settings.built_in.touches_machine() {
            return Err("Строку «This machine: …» подставляет служба, её не поправить. Верните её как была.".into());
        }
        if before.settings == settings { return Ok(self.snapshot(&scope)); }
        let revision = before.revision.checked_add(1).ok_or("Исчерпаны номера ревизий.")?;
        let mut change = Change { revision, at_ms, reason: reason.trim().into(), before: before.settings, after: settings.clone() };
        // The history keeps what the edits were, not the whole text they were made on each time.
        change.before.built_in.base.clear();
        change.after.built_in.base.clear();
        let (mut history, mut dropped) = (before.history, before.dropped);
        history.push(change);
        history::keep(&mut history, &mut dropped);
        let record = Record { scope: scope.clone(), settings, revision, history, dropped };
        self.records.retain(|r| r.scope != scope);
        self.records.push(record);
        Ok(self.snapshot(&scope))
    }
}

fn join(a: &str, b: &str) -> String {
    [a.trim(), b.trim()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n")
}

impl Change {
    /// Reuse the common line diff, computed on demand, never in paint.
    pub fn diff(&self) -> crate::FileDiff {
        crate::FileDiff::edits("dispatcher instructions", &[
            (&self.before.instructions, &self.after.instructions),
            (&self.before.manager_additions, &self.after.manager_additions),
            (&soul_text(&self.before), &soul_text(&self.after)),
            (&built_in_text(&self.before), &built_in_text(&self.after)),
        ], crate::DIFF_LIMIT)
    }
}

/// The edits of the built-in text as lines of the history's diff: each place, what stood there and what stands.
fn built_in_text(settings: &Settings) -> String {
    settings.built_in.edits.iter().map(|e| {
        let was = if e.was.is_empty() { "(новое)".to_string() } else { e.was.join(" ") };
        let now = if e.now.is_empty() { "(убрано)".to_string() } else { e.now.join(" ") };
        format!("Встроенные, было: {was}\nВстроенные, стало: {now}")
    }).collect::<Vec<_>>().join("\n")
}

/// A soul as lines of the history's diff: its summary and description.
fn soul_text(settings: &Settings) -> String {
    settings.soul.as_ref().map_or(String::new(), |s| format!("Душа: {}\n{}", s.summary(), s.description()))
}

impl Settings {
    /// The soul in force for these (effective) settings: their own, else the one NovaOS starts with.
    pub fn soul_in_force(&self) -> crate::soul::Soul { self.soul.clone().unwrap_or_default() }
}
