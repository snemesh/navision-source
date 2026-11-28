// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A project's knowledge base: the files and folders where its rules,
//! architecture and lessons are written (`CLAUDE.md`, `ARCHITECTURE.md`,
//! `docs/`, a skill's notes…), and what its agents are told about it. The
//! user's list ([`super::Project::knowledge`]) wins; without one it is
//! found in the main folder by the usual names ([`found`], pure, over a
//! list of paths; [`scan`], the thin adapter that reads the folder). The
//! dispatcher checks each task against it and keeps it ([`knowledge_words`]);
//! a task reads it before changing anything ([`task_words`]).
//!
//! [`scan`] reads the disk: a few directory listings, made as an agent
//! starts (as Settings are read then), never on an agent's event.

use std::path::Path;

/// Files at the top of the main folder that hold a project's rules, by
/// priority; matched without regard to case.
const FILES: [&str; 6] = ["CLAUDE.md", "AGENTS.md", "ARCHITECTURE.md", "CONTRIBUTING.md", "CONVENTIONS.md", "README.md"];

/// Folders at the top of the main folder that hold its documents.
const FOLDERS: [&str; 3] = ["docs", "doc", "adr"];

/// Where the CLIs' skills live: a skill's folder with notes in it counts.
const SKILLS: &str = ".claude/skills";

/// The knowledge base among `entries`, paths relative to the main folder
/// as [`scan`] lists them: a folder ends with `/`, a skill's file is
/// `.claude/skills/<name>/<file>`. Answers relative paths, rules first,
/// then documents, then skills (by name), each once.
pub fn found(entries: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for name in FILES {
        if let Some(e) = entries.iter().find(|e| e.eq_ignore_ascii_case(name)) {
            out.push(e.to_string());
        }
    }
    for name in FOLDERS {
        if let Some(e) = entries.iter().find(|e| e.strip_suffix('/').is_some_and(|d| d.eq_ignore_ascii_case(name))) {
            out.push(e.to_string());
        }
    }
    let mut skills: Vec<String> = entries
        .iter()
        .filter_map(|e| e.strip_prefix(SKILLS)?.strip_prefix('/'))
        .filter_map(|rest| {
            let (skill, file) = rest.split_once('/')?;
            let md = !file.contains('/') && file.len() > 3 && file.to_ascii_lowercase().ends_with(".md");
            (md && !skill.is_empty()).then(|| format!("{SKILLS}/{skill}/"))
        })
        .collect();
    skills.sort();
    skills.dedup();
    out.extend(skills);
    out
}

/// What [`found`] finds in `folder`, as absolute paths. A folder that
/// cannot be read has none.
pub fn scan(folder: &Path) -> Vec<String> {
    let mut entries = Vec::new();
    for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        entries.push(if e.path().is_dir() { format!("{name}/") } else { name });
    }
    for skill in std::fs::read_dir(folder.join(SKILLS)).into_iter().flatten().flatten() {
        let name = skill.file_name().to_string_lossy().into_owned();
        for file in std::fs::read_dir(skill.path()).into_iter().flatten().flatten() {
            if file.path().is_file() {
                entries.push(format!("{SKILLS}/{name}/{}", file.file_name().to_string_lossy()));
            }
        }
    }
    let entries: Vec<&str> = entries.iter().map(String::as_str).collect();
    found(&entries).into_iter().map(|p| absolute(folder, &p)).collect()
}

/// `path` as an absolute one: a relative path lies in `folder`.
pub fn absolute(folder: &Path, path: &str) -> String {
    if path.starts_with('/') {
        path.to_string()
    } else {
        folder.join(path).to_string_lossy().into_owned()
    }
}

/// What a project's dispatcher is told about the knowledge base at
/// `paths`: check every task's goal against it when setting the task and
/// its result when accepting it, and keep it — a new rule, lesson or
/// decision a task brings is written down, by the dispatcher itself when
/// it has `hands` (full access) or else by the task in its PR, without
/// repeating what is there.
pub fn knowledge_words(paths: &[String], hands: bool) -> String {
    let keep = if hands {
        "write it there yourself, or have the task add it in its own PR"
    } else {
        "have the task add it in its own PR"
    };
    if paths.is_empty() {
        return format!(
            "The project has no knowledge base yet (CLAUDE.md, AGENTS.md, ARCHITECTURE.md, docs/). When a task brings a rule of the project, \
             a lesson or an architectural decision worth keeping, start one: {keep}."
        );
    }
    format!(
        "The project's knowledge base — its rules, architecture and lessons: {}. You see that every task fits it. Before you set a task, \
         read what concerns it there and check that its goal fits the project's architecture and rules; name in the task's brief the parts \
         it must follow. When a task is done, check its result against them the same way before you accept it: a change that goes \
         against them goes back with what to fix. You also keep the knowledge base: when a task brings a new rule, a lesson (a bug's \
         cause and how not to repeat it) or a decision, {keep}, in the place where it belongs and without repeating what is already \
         written there.",
        paths.join(", ")
    )
}

/// What a task of the project is told about the knowledge base at
/// `paths`; nothing when there is none.
pub fn task_words(paths: &[String]) -> String {
    if paths.is_empty() {
        return String::new();
    }
    format!(" The project's knowledge base: {}. Before you change anything, read what concerns your change there and follow it.", paths.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usual_names_are_found_rules_first() {
        let entries = [
            "src/",
            "readme.md",
            "docs/",
            "CLAUDE.md",
            "Cargo.toml",
            "ARCHITECTURE.md",
            ".claude/skills/novaos-dev/lessons.md",
            ".claude/skills/novaos-dev/SKILL.md",
            ".claude/skills/check-live/run.sh",
            ".claude/skills/fan-out/SKILL.md",
            "adr/",
            "AGENTS.md/",
        ];
        assert_eq!(
            found(&entries),
            ["CLAUDE.md", "ARCHITECTURE.md", "readme.md", "docs/", "adr/", ".claude/skills/fan-out/", ".claude/skills/novaos-dev/"],
            "a folder named like a file is not one; a skill with no notes is not"
        );
        assert!(found(&["src/", "docs", "notes.md", ".claude/skills/x/.md", ".claude/skills/x/d/a.md"]).is_empty(), "a file named docs is not the folder");
    }

    #[test]
    fn a_relative_path_lies_in_the_main_folder() {
        assert_eq!(absolute(Path::new("/p/x"), "docs/"), "/p/x/docs/");
        assert_eq!(absolute(Path::new("/p/x"), "/srv/kb"), "/srv/kb");
    }

    #[test]
    fn a_folder_is_scanned_for_its_knowledge_base() {
        let dir = std::env::temp_dir().join(format!("nova-knowledge-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        std::fs::create_dir_all(dir.join(".claude/skills/dev")).unwrap();
        std::fs::write(dir.join("AGENTS.md"), "").unwrap();
        std::fs::write(dir.join(".claude/skills/dev/lessons.md"), "").unwrap();
        let root = dir.to_string_lossy().into_owned();
        let found = scan(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found, [format!("{root}/AGENTS.md"), format!("{root}/docs/"), format!("{root}/.claude/skills/dev/")]);
        assert!(scan(Path::new("/no/such/folder")).is_empty());
    }

    #[test]
    fn the_dispatcher_checks_tasks_against_it_and_keeps_it() {
        let paths = ["/p/CLAUDE.md".to_string(), "/p/docs/".to_string()];
        let told = knowledge_words(&paths, true);
        assert!(told.contains("/p/CLAUDE.md, /p/docs/"), "{told}");
        assert!(told.contains("Before you set a task") && told.contains("before you accept it"), "goal and result: {told}");
        assert!(told.contains("write it there yourself") && told.contains("without repeating"), "{told}");
        let eyes = knowledge_words(&paths, false);
        assert!(!eyes.contains("yourself") && eyes.contains("in its own PR"), "without hands the task writes it: {eyes}");
        assert!(knowledge_words(&[], false).contains("no knowledge base yet"));
    }

    #[test]
    fn a_task_reads_it_before_a_change() {
        let told = task_words(&["/p/AGENTS.md".to_string()]);
        assert!(told.starts_with(' ') && told.contains("/p/AGENTS.md") && told.contains("Before you change anything"), "{told}");
        assert_eq!(task_words(&[]), "");
    }
}
