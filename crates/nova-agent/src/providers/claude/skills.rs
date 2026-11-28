// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Claude's native project folders and plugin packs, plus plain skill roots
//! exposed as plugins. Preparation runs only in the CLI launch worker, never
//! on the hub. Links preserve supporting files and edits to the source skills.

use crate::{skills::Skills, Event};
use std::{path::{Path, PathBuf}, os::unix::fs::symlink};

/// Remote discovery belongs to the remote CLI. Config's automatic sources
/// name local paths, even if they do not exist: never probe or send them over
/// SSH. Keep native remote discovery and explicitly tell the model what was
/// skipped; the CLI's real command catalog remains the availability report.
const REMOTE_SOURCES: &str = "Навыки удалённого Claude: локальные источники NovaOS (папки проекта, пользовательские корни и наборы) \
    не подключены через SSH. Доступны только навыки, фактически перечисленные удалённым CLI; локальный manager не гарантирован.";

pub(super) fn remote_config(config: &crate::Config) -> Option<crate::Config> {
    if crate::remote::of(&config.cwd.to_string_lossy()).is_none() || config.skills.is_empty() {
        return None;
    }
    tracing::warn!(folders = config.skills.folders.len(), roots = config.skills.roots.len(), packs = config.skills.packs.len(),
        "remote Claude uses native discovery; local skill sources skipped");
    let mut remote = config.clone();
    remote.skills = Skills::default();
    let words = remote.instructions.get_or_insert_with(String::new);
    if !words.contains(REMOTE_SOURCES) {
        if !words.is_empty() { words.push_str("\n\n"); }
        words.push_str(REMOTE_SOURCES);
    }
    Some(remote)
}

/// Blocking adapter preparation, explicitly invoked by the startup executor.
pub(crate) fn prepare_cli(config: &mut crate::Config) -> std::io::Result<()> {
    if let Some(remote) = remote_config(config) {
        *config = remote;
        return Ok(());
    }
    if config.aside || config.skills.is_empty() {
        return Ok(());
    }
    let cache = nova_paths::xdg::data_home().join("nova/skills/claude-roots");
    let mut sources = config.skills.clone();
    // A task may work in its own checkout, beside the project's main folders.
    if !sources.folders.contains(&config.cwd) { sources.folders.insert(0, config.cwd.clone()); }
    let (skills, errors) = prepare(&sources, &cache);
    if !errors.is_empty() {
        let errors = errors.into_iter().filter_map(|e| match e { crate::Event::Error(s) => Some(s), _ => None }).collect::<Vec<_>>();
        return Err(std::io::Error::other(errors.join("\n")));
    }
    config.skills = skills;
    Ok(())
}

/// Convert plain roots to Claude plugins without reading their contents.
/// Each absolute root has a distinct namespace, including when skill names
/// collide. Native cwd/.claude skills retain Claude's native precedence.
/// Missing roots are normal; other failures are reported in the chat.
pub(crate) fn prepare(skills: &Skills, cache: &Path) -> (Skills, Vec<Event>) {
    let mut prepared = skills.clone();
    let mut errors = Vec::new();
    let roots = skills.folders.iter().map(|f| f.join(".agents/skills")).chain(skills.roots.iter().cloned());
    let mut seen = Vec::new();
    for root in roots {
        if seen.contains(&root) { continue; }
        seen.push(root.clone());
        match plugin(&root, cache) {
            Ok(Some(pack)) if !prepared.packs.contains(&pack) => prepared.packs.push(pack),
            Ok(Some(_)) => {},
            Ok(None) => {},
            Err(err) => {
                tracing::warn!(root = %root.display(), %err, "claude skill root unavailable");
                errors.push(Event::Error(format!("Не удалось подключить навыки {}: {err}. Проверьте путь и права доступа.", root.display())));
            }
        }
    }
    prepared.roots.clear();
    (prepared, errors)
}

fn plugin(root: &Path, cache: &Path) -> std::io::Result<Option<PathBuf>> {
    if !root.is_absolute() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "skill root must be absolute"));
    }
    match std::fs::metadata(root) {
        Ok(m) if m.is_dir() => {},
        Ok(_) => return Err(std::io::Error::new(std::io::ErrorKind::NotADirectory, "skill root is not a directory")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    }
    // Stable FNV-1a, independent of Rust's unspecified DefaultHasher.
    let hash = root.as_os_str().as_encoded_bytes().iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100000001b3));
    let name = format!("nova-root-{hash:016x}");
    let dir = cache.join(&name);
    let manifest = serde_json::json!({ "name": name, "version": "1.0.0" }).to_string();
    // Concurrent starts may prepare the same root. Never publish a partial
    // manifest or follow a replaced manifest directory into user files.
    let metadata = dir.join(".claude-plugin");
    for folder in [&dir, &metadata] {
        if folder.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(std::io::Error::other("skill plugin directory is a symlink"));
        }
    }
    let file = metadata.join("plugin.json");
    if std::fs::read_to_string(&file).ok().as_deref() != Some(&manifest) {
        nova_paths::file::write_atomic(&file, manifest.as_bytes())?;
    }
    let link = dir.join("skills");
    match symlink(root, &link) {
        Ok(()) => {},
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && std::fs::read_link(&link)? == root => {},
        Err(e) => return Err(e),
    }
    Ok(Some(dir))
}

/// Pure arguments: preparation has already supplied any root plugins.
pub(super) fn args(skills: &Skills, cwd: &Path) -> Vec<String> {
    let mut args = Vec::new();
    if crate::remote::of(&cwd.to_string_lossy()).is_some() { return args; }
    for folder in skills.folders.iter().filter(|f| f.as_path() != cwd) {
        args.extend(["--add-dir".to_string(), folder.to_string_lossy().into_owned()]);
    }
    for pack in &skills.packs {
        args.extend(["--plugin-dir".to_string(), pack.to_string_lossy().into_owned()]);
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote_task() -> crate::Config {
        let mut config = crate::Config::new(super::super::ID, "ssh://build/~/projects/web");
        config.skills = Skills {
            folders: vec!["/local/project".into()],
            roots: crate::skills::user_roots(Path::new("/local/user"), super::super::ID),
            packs: vec!["/local/nova/skills/novaos".into(), "/local/claude-roots/wrapper".into()],
        };
        config.instructions = Some("Project instructions".into());
        // launch's optional feature probe must not execute the user's CLI.
        config.program = Some("/nova-tests/no-local-claude".into());
        config
    }

    #[test]
    fn automatic_sources_do_not_prevent_remote_start_or_send_local_paths() {
        let mut config = remote_task();
        assert!(!config.skills.is_empty(), "automatic sources exist without any files on disk");
        crate::skills::prepare_cli(&mut config).unwrap();
        assert!(config.skills.is_empty());
        let words = config.instructions.as_deref().unwrap();
        assert!(words.starts_with("Project instructions"));
        assert!(words.contains(REMOTE_SOURCES), "skipped availability is explicit");
        assert!(!words.contains("/local/"));
        let once = config.instructions.clone();
        crate::skills::prepare_cli(&mut config).unwrap();
        assert_eq!(config.instructions, once, "repeated preparation is harmless");
        let args = super::super::ClaudeProtocol::args(&config);
        assert!(!args.iter().any(|a| a == "--plugin-dir" || a == "--add-dir" || a.contains("/local/")));
        assert!(args.iter().any(|a| a.contains(REMOTE_SOURCES)));
    }

    #[test]
    fn remote_launch_is_safe_even_without_preparation_hook() {
        use crate::providers::CliAdapter;
        let config = remote_task();
        assert!(args(&config.skills, &config.cwd).is_empty(), "pure argument builder never sends local sources");
        let launch = super::super::Claude.launch(&config);
        assert!(!launch.args.iter().any(|a| a == "--plugin-dir" || a == "--add-dir" || a.contains("/local/")));
        assert!(launch.args.iter().any(|a| a.contains(REMOTE_SOURCES)), "launch reports skipped sources too");
        assert!(!config.skills.is_empty(), "launch does not mutate caller inputs");
    }

    #[test]
    fn plain_roots_and_agents_become_live_namespaced_plugins() {
        let dir = std::env::temp_dir().join(format!("nova-claude-skill-roots-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let project = dir.join("project");
        let agents = project.join(".agents/skills");
        let user = dir.join("user/skills");
        for root in [&agents, &user] {
            std::fs::create_dir_all(root.join("same/references")).unwrap();
            std::fs::write(root.join("same/SKILL.md"), "---\nname: same\ndescription: probe\n---\n").unwrap();
            std::fs::write(root.join("same/references/data"), "before").unwrap();
        }
        let skills = Skills { folders: vec![project], roots: vec![user.clone(), user.clone()], packs: Vec::new() };
        let cache = dir.join("cache");
        let (prepared, errors) = prepare(&skills, &cache);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(prepared.packs.len(), 2, "duplicate roots loaded once");
        assert_ne!(prepared.packs[0], prepared.packs[1], "same skill names have distinct qualified names");
        for pack in &prepared.packs {
            assert!(pack.join("skills/same/SKILL.md").is_file());
            assert!(pack.join("skills/same/references/data").is_file());
        }
        std::fs::write(user.join("same/references/data"), "after").unwrap();
        assert_eq!(std::fs::read_to_string(prepared.packs[1].join("skills/same/references/data")).unwrap(), "after");
        let manifest = prepared.packs[0].join(".claude-plugin/plugin.json");
        let before = manifest.metadata().unwrap().modified().unwrap();
        assert_eq!(prepare(&skills, &cache).0, prepared);
        assert_eq!(prepare(&prepared, &cache).0, prepared, "retries reuse wrappers without duplicate plugins");
        assert_eq!(manifest.metadata().unwrap().modified().unwrap(), before);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unavailable_roots_are_not_advertised_and_failures_are_visible() {
        let dir = std::env::temp_dir().join(format!("nova-claude-skill-errors-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("file");
        std::fs::write(&file, "not a directory").unwrap();
        let skills = Skills { roots: vec![dir.join("missing"), file, "relative".into()], ..Skills::default() };
        let (prepared, errors) = prepare(&skills, &dir.join("cache"));
        assert!(prepared.packs.is_empty() && prepared.roots.is_empty());
        assert_eq!(errors.len(), 2, "missing is normal, invalid and unreadable roots are errors");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn folders_beside_the_working_one_and_packs_as_plugins() {
        let skills = Skills { folders: vec!["/p/main".into(), "/p/docs".into()], packs: vec!["/d/novaos".into()], roots: vec!["/home/u/.codex/skills".into()] };
        let args = args(&skills, Path::new("/p/main"));
        assert_eq!(args, ["--add-dir", "/p/docs", "--plugin-dir", "/d/novaos"], "pure arguments use only prepared packs; root preparation is a separate blocking step");
        assert!(super::args(&Skills::default(), Path::new("/p")).is_empty());
    }

    #[test]
    fn the_cli_is_started_with_them_but_a_side_question_is_not() {
        let mut config = crate::Config::new(super::super::ID, "/p/main");
        config.skills = Skills { folders: vec!["/p/docs".into()], packs: vec!["/d/novaos".into()], roots: vec![] };
        let line = super::super::ClaudeProtocol::args(&config).join(" ");
        assert!(line.contains("--add-dir /p/docs --plugin-dir /d/novaos"), "{line}");
        config.aside = true;
        assert!(!super::super::ClaudeProtocol::args(&config).join(" ").contains("--plugin-dir"), "an aside has no tools");
    }
}
