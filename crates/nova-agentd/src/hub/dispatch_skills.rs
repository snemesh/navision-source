// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What skills a dispatcher is given, and what it is told of them: its
//! project's (the skill folders of the project's folders), the user's of
//! the other CLIs and NovaOS's pack with its «manager» skill
//! ([`nova_agent::skills`]); each CLI's adapter gives them the way that CLI
//! loads skills. A project's dispatcher may also rewrite its project's
//! instructions with its tool [`TOOL`] ([`super::project_instructions`]).
//!
//! NovaOS's pack is written out once, at the service's start ([`unpack`]),
//! never on the hub's actor; the hub only names the folder it was written to.

use nova_agent::{projects::Project, skills, Config, Provider};
use std::{path::PathBuf, sync::OnceLock};

/// `nova-dispatch`'s tool that rewrites the dispatcher's project's instructions.
pub const TOOL: &str = "set_project_instructions";

/// Where NovaOS's pack was written, once it was.
static PACK: OnceLock<PathBuf> = OnceLock::new();

/// Write NovaOS's pack of skills for the dispatchers' CLIs. At the
/// service's start, before the hub runs: it writes files. Unwritten, the
/// dispatchers go without it and the log says why.
pub fn unpack() {
    match skills::unpack(&skills::pack_dir()) {
        Ok(dir) => {
            let _ = PACK.set(dir);
        }
        Err(err) => tracing::warn!(%err, "NovaOS's skills are not written: the dispatchers go without the manager skill"),
    }
}

/// Give dispatcher `config` (on `provider`, of `project` if a project's)
/// its skills, and a project's its tool for the project's instructions.
pub fn give(provider: Provider, project: Option<&Project>, config: &mut Config) {
    give_task(provider, project, config);
    config.skills.packs.extend(PACK.get().cloned());
    if project.is_some() {
        config.allowed.push((crate::dispatcher::SERVER.into(), TOOL.into()));
    }
}

/// Project and user skills for an ordinary project chat or task. Pure paths,
/// no I/O, no manager pack and no dispatcher tools. Existing explicit roots
/// (including future settings) are preserved; duplicate paths occur once.
pub fn give_task(provider: Provider, project: Option<&Project>, config: &mut Config) {
    if let Some(project) = project {
        for folder in project.folders.iter().map(PathBuf::from) {
            if !config.skills.folders.contains(&folder) { config.skills.folders.push(folder); }
        }
    }
    for root in skills::user_roots(&nova_paths::xdg::home(), provider) {
        if !config.skills.roots.contains(&root) { config.skills.roots.push(root); }
    }
}

/// What a dispatcher on `provider` is told of its skills: which it has,
/// that it loads them when the work matches, and how it makes and improves
/// them — itself with `hands`, else by a task — and, a project's, its
/// project's instructions.
pub fn skills_words(provider: Provider, project: Option<&Project>, hands: bool) -> String {
    let manager = match provider == Provider::CLAUDE {
        true => format!("{}:{} (load it with the Skill tool)", skills::PACK, skills::MANAGER),
        false => format!("{} (read its SKILL.md, as your list of skills says)", skills::MANAGER),
    };
    let folder = project.and_then(|p| p.folder()).unwrap_or("the project's main folder");
    let mut words = format!(
        "Skill sources requested for this launch are the project folders (.claude/skills and .agents/skills), user roots and NovaOS's pack. \
         Use only skills actually listed by your CLI; missing or rejected sources are unavailable. The manager is {manager}: load it, if listed, \
         before you start, judge or close a task. Load other listed skills whenever the work matches their descriptions. \
         Claude namespaces additional roots as nova-root-<stable-path-hash>:<skill>; use the qualified name on collisions. \
         Codex keeps its native name resolution: use the listed SKILL.md path to select a source on collisions. "
    );
    words.push_str(&match hands {
        true => format!(
            "A skill you lack or one that falls short you write yourself, as {folder}/.claude/skills/<name>/SKILL.md with name and \
             description in its front matter, and commit it like any change."
        ),
        false => "You do not write files yourself: a new or better skill is a task's work, committed like any change.".to_string(),
    });
    if project.is_some() {
        words.push_str(&format!(" Your project's instructions, which every agent of the project is told, you rewrite with {TOOL}."));
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        Project { id: "p1".into(), name: "Веб".into(), folders: vec!["/p/web".into(), "/p/docs".into()], ..Project::default() }
    }

    #[test]
    fn ordinary_tasks_get_sources_without_dispatcher_powers_and_preserve_settings() {
        for provider in [Provider::CLAUDE, Provider::CODEX] {
            let mut config = Config::new(provider, "/p/web");
            config.skills.roots.push("/custom/skills".into());
            give_task(provider, Some(&project()), &mut config);
            let once = config.skills.clone();
            give_task(provider, Some(&project()), &mut config);
            assert_eq!(config.skills, once);
            assert_eq!(config.skills.folders, [PathBuf::from("/p/web"), PathBuf::from("/p/docs")]);
            assert_eq!(config.skills.roots[0], PathBuf::from("/custom/skills"));
            assert!(config.skills.packs.is_empty() && config.allowed.is_empty());
        }
    }

    #[test]
    fn a_projects_dispatcher_gets_its_folders_skills_the_pack_and_its_tool() {
        let _ = PACK.set("/d/nova/skills/novaos".into());
        for provider in [Provider::CLAUDE, Provider::CODEX] {
            let mut config = Config::new(provider, "/p/web");
            give(provider, Some(&project()), &mut config);
            assert_eq!(config.skills.folders, [PathBuf::from("/p/web"), PathBuf::from("/p/docs")]);
            assert_eq!(config.skills.packs, [PACK.get().unwrap().clone()]);
            assert!(config.skills.roots.iter().all(|r| r.ends_with("skills")) && !config.skills.roots.is_empty());
            assert!(config.allowed.contains(&(crate::dispatcher::SERVER.to_string(), TOOL.to_string())), "{:?}", config.allowed);
        }
        let mut system = Config::new(Provider::CODEX, "/home/u");
        give(Provider::CODEX, None, &mut system);
        assert!(system.skills.folders.is_empty() && system.allowed.is_empty(), "the system's dispatcher has no project");
    }

    #[test]
    fn the_words_say_what_it_has_and_how_it_changes_it() {
        let claude = skills_words(Provider::CLAUDE, Some(&project()), true);
        assert!(claude.contains("novaos:manager") && claude.contains("/p/web/.claude/skills/<name>/SKILL.md") && claude.contains(TOOL), "{claude}");
        let codex = skills_words(Provider::CODEX, Some(&project()), false);
        assert!(codex.contains("manager (read its SKILL.md") && codex.contains("a task's work") && !codex.contains("novaos:"), "{codex}");
        assert!(!skills_words(Provider::CODEX, None, true).contains(TOOL), "no project, no instructions of one");
    }
}
