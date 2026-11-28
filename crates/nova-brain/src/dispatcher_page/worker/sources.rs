// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Skill source inspection and user-requested creation, outside hub and paint.
use super::Answer;
use nova_agent::{Config, Provider, projects::Project};
use std::{collections::BTreeSet, path::PathBuf};

pub(super) fn inventory(project: Option<Project>, extra: Vec<String>) -> Result<Answer, String> {
    let home = nova_paths::xdg::home();
    let custom: BTreeSet<PathBuf> = extra.into_iter().map(PathBuf::from).collect();
    let mut roots = custom.clone();
    for provider in [Provider::CLAUDE, Provider::CODEX] { roots.extend(nova_agent::skills::user_roots(&home, provider)); }
    let folders: Vec<_> = project.as_ref().map(|p| p.folders.iter().map(PathBuf::from).collect()).unwrap_or_default();
    for folder in &folders { roots.extend(nova_agent::skills::FOLDER_ROOTS.iter().map(|p| folder.join(p))); }
    let mut rows = vec![("Менеджер · встроен · только чтение".into(), "NovaOS · SKILL.md".into(), false)];
    let mut notes = Vec::new();
    for root in &roots {
        match std::fs::read_dir(root) {
            Ok(entries) => for entry in entries {
                match entry {
                    Ok(entry) => {
                        let skill = entry.path().join("SKILL.md");
                        if skill.is_file() { rows.push((entry.file_name().to_string_lossy().into(), skill.display().to_string(), true)); }
                    }
                    Err(error) => notes.push(format!("{}: {error}", root.display())),
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if custom.contains(root) { notes.push(format!("{}: папка не найдена", root.display())); }
            }
            Err(error) => notes.push(format!("{}: {error}", root.display())),
        }
    }
    for provider in [Provider::CLAUDE, Provider::CODEX] {
        let mut config = Config::new(provider, project.as_ref().and_then(Project::folder).unwrap_or("/"));
        config.skills.folders = folders.clone(); config.skills.roots = roots.iter().cloned().collect();
        match nova_agent::skills::prepare_cli(&mut config) {
            Ok(()) => notes.push(format!("{provider}: источники подготовлены для CLI")),
            Err(error) => notes.push(format!("{provider}: не удалось подготовить — {error}")),
        }
    }
    notes.push("Проверка источников не подтверждает их применение уже работающим агентом.".into());
    Ok(Answer::Sources(rows, notes.join("\n")))
}

