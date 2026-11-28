// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Narrow project settings and durable audit, committed atomically with projects.json.
use super::history::Page;
use crate::projects::{Catalog, Project};
use serde::{Deserialize, Serialize};

// serde: closed — unknown edits must fail, never guess a mutation or overwrite another project field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "field", rename_all = "snake_case")]
pub enum Edit {
    Knowledge { auto: bool, paths: Vec<String> },
    Instructions { text: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstructionChange {
    pub revision: u64,
    pub at_ms: i64,
    pub reason: String,
    pub author: String,
    pub before: String,
    pub after: String,
}

impl InstructionChange {
    pub fn diff(&self) -> crate::FileDiff {
        crate::FileDiff::edits("Project.instructions", &[(&self.before, &self.after)], crate::DIFF_LIMIT)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub project: Project,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<Page<InstructionChange>>,
}

pub fn checked_revision(project: &Project, expected: u64) -> Result<(), String> {
    if project.revision != expected {
        return Err("Проект уже изменён. Обновите снимок перед сохранением; ваши правки не записаны.".into());
    }
    Ok(())
}

impl Catalog {
    /// Merge only the chosen field into the latest committed project; never replace its roles.
    pub fn edit_settings(&mut self, id: &str, expected: u64, edit: Edit, reason: &str, author: &str, at_ms: i64) -> Result<Project, String> {
        if reason.trim().is_empty() { return Err("Укажите причину изменения проекта.".into()); }
        let mut project = self.get(id).cloned().ok_or("Проект не найден.")?;
        checked_revision(&project, expected)?;
        match edit {
            Edit::Knowledge { auto, paths } => {
                project.knowledge_auto = Some(auto);
                let mut normalized = Vec::new();
                for path in paths.into_iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()) {
                    if !normalized.contains(&path) { normalized.push(path); }
                }
                project.knowledge = normalized;
            }
            Edit::Instructions { text } => project.instructions = text.trim().into(),
        }
        self.commit_project(project, reason, author, at_ms)
    }

    /// Full legacy forms also compare their base revision and cannot overwrite a newer narrow edit.
    pub fn replace_project(&mut self, project: Project, reason: &str, author: &str, at_ms: i64) -> Result<Project, String> {
        self.commit_project(project.checked()?, reason, author, at_ms)
    }

    fn commit_project(&mut self, mut project: Project, reason: &str, author: &str, at_ms: i64) -> Result<Project, String> {
        let before = self.get(&project.id).cloned().ok_or("Проект не найден.")?;
        checked_revision(&before, project.revision)?;
        if project == before { return Ok(before); }
        project.revision = before.revision.checked_add(1).ok_or("Исчерпаны ревизии проекта.")?;
        if before.instructions != project.instructions {
            if reason.trim().is_empty() { return Err("Укажите причину изменения инструкций.".into()); }
            let history = self.instruction_history.entry(project.id.clone()).or_default();
            history.push(InstructionChange {
                revision: project.revision, at_ms, reason: reason.trim().into(), author: author.into(),
                before: before.instructions, after: project.instructions.clone(),
            });
            super::history::keep(history, self.instruction_dropped.entry(project.id.clone()).or_default());
        }
        let kept = self.projects.iter_mut().find(|p| p.id == project.id).ok_or("Проект не найден.")?;
        *kept = project.clone();
        Ok(project)
    }
}
