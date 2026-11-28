// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Worker-side project read/modify/write candidates; only the actor publishes durable results.
use super::project_io::Operation;
use nova_agent::{
    dispatcher_settings::{self as settings, Command, Scope, project::{Edit, Snapshot as ProjectSnapshot}},
    projects::{Catalog, Project, new_id}, wire::Message,
};

pub(super) fn execute(mut catalog: Catalog, operation: &Operation) -> Result<(Option<Catalog>, Message), String> {
    let at = super::now_ms();
    let (project, message) = match operation {
        // What is on disk now is the catalog ([`super::project_io`]); nothing to write.
        Operation::Reload => return Ok((None, Message::Ok)),
        Operation::Save(proposed) => {
            let mut project = proposed.as_ref().clone().checked()?;
            // Filesystem validation belongs here on the worker, never in Hub::handle.
            if let Some(folder) = project.folders.iter().find(|f| !std::path::Path::new(f).is_dir()) {
                return Err(format!("{folder} is not a folder"));
            }
            if project.id.is_empty() {
                if project.revision != 0 { return Err("Новый проект не имеет базовой ревизии.".into()); }
                let taken: Vec<_> = catalog.projects.iter().map(|p| p.id.as_str()).collect();
                project.id = new_id(at, &taken);
                // Creation is also an auditable instruction change from an empty text.
                catalog.projects.push(Project { instructions: String::new(), ..project.clone() });
                project = catalog.replace_project(project, "Создание проекта пользователем", "user", at)?;
            } else {
                project = catalog.replace_project(project, "Изменение через форму проекта (SaveProject)", "user", at)?;
            }
            let message = Message::Project { project: Box::new(project.clone()) };
            check_message(&message)?;
            (project, message)
        }
        Operation::Delete { id, expected } => {
            let project = catalog.get(id).ok_or("Проект не найден.")?;
            settings::project::checked_revision(project, *expected)?;
            catalog.projects.retain(|p| p.id != *id);
            // Audit remains durable after deletion; ids are never reused by normal creation.
            return Ok((Some(catalog), Message::Ok));
        }
        Operation::Instructions { id, expected, text, why, author } => {
            let before = catalog.get(id).ok_or("Проект не найден.")?.clone();
            let text = text.trim();
            if before.instructions == text {
                settings::project::checked_revision(&before, *expected)?;
                return Ok((None, Message::Said { text: format!(
                    "The instructions of project «{}» are already that text: nothing changed.", before.name
                ) }));
            }
            let project = catalog.edit_settings(id, *expected, Edit::Instructions { text: text.into() }, why, author, at)?;
            let was = if before.instructions.is_empty() { "(none)".into() } else { format!("«{}»", before.instructions) };
            let message = Message::Said { text: format!(
                "The instructions of project «{}» are changed; every agent receives them at its next start. Why: {}. They were: {was}",
                project.name, why.trim()
            ) };
            check_message(&message)?;
            (project, message)
        }
        Operation::Settings { command, author } => {
            let Scope::Project { id } = command.scope() else { return Err("Выберите проект для его базы знаний и общих инструкций.".into()) };
            // Project replies carry only the project version, not a second file's role texts.
            // Independent version domains must not be disguised as an atomic cross-file snapshot.
            let mut snapshot = settings::Catalog::default().snapshot(command.scope()).history_shell();
            let project = match command {
                Command::ProjectGet { .. } | Command::ProjectHistory { .. } => catalog.get(id).cloned().ok_or("Проект не найден.")?,
                Command::ProjectSave { expected_revision, edit, reason, .. } => {
                    catalog.edit_settings(id, *expected_revision, edit.clone(), reason, author, at)?
                }
                _ => return Err("Неизвестная операция настроек проекта.".into()),
            };
            snapshot.project = Some(ProjectSnapshot { project: project.clone(), history: None });
            if let Command::ProjectHistory { after_revision, max_bytes, .. } = command {
                snapshot = snapshot.history_shell();
                // A page carries identity/revision only, not another copy of the current prompt.
                let identity = Project { id: id.clone(), revision: project.revision, ..Project::default() };
                let empty = settings::history::Page { items: Vec::new(), next_revision: None };
                snapshot.project = Some(ProjectSnapshot { project: identity, history: Some(empty.clone()) });
                let budget = snapshot.page_budget(&empty, *max_bytes)?;
                let entries = catalog.instruction_history.get(id).map(Vec::as_slice).unwrap_or_default();
                let page = settings::history::page(entries, *after_revision, |change| change.revision, budget)?;
                snapshot.project.as_mut().expect("project snapshot").history = Some(page);
            }
            snapshot.check_wire()?;
            let writes = matches!(command, Command::ProjectSave { .. });
            let message = Message::DispatcherSettings { snapshot: Box::new(snapshot) };
            check_audit(&catalog, &project)?;
            return Ok((writes.then_some(catalog), message));
        }
    };
    check_audit(&catalog, &project)?;
    Ok((Some(catalog), message))
}

fn check_audit(catalog: &Catalog, project: &Project) -> Result<(), String> {
    if let Some(last) = catalog.instruction_history.get(&project.id).and_then(|entries| entries.last()) {
        let mut snapshot = settings::Catalog::default().snapshot(&Scope::Project { id: project.id.clone() }).history_shell();
        snapshot.project = Some(ProjectSnapshot {
            project: Project { id: project.id.clone(), revision: project.revision, ..Project::default() },
            history: Some(settings::history::Page { items: vec![last.clone()], next_revision: None }),
        });
        snapshot.check_wire()?;
    }
    Ok(())
}

fn check_message(message: &Message) -> Result<(), String> {
    if serde_json::to_vec(message).map_err(|e| e.to_string())?.len() > nova_agent::wire::MAX_LINE {
        return Err("Ответ проекта превышает размер строки протокола. Уменьшите текст настройки.".into());
    }
    Ok(())
}
