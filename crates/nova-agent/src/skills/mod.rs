// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The skills an agent sees besides those its CLI finds by itself: the
//! skill folders of its project's folders, NovaOS's own pack (its
//! «manager» skill) and the user's skills kept for other CLIs. What the
//! agent is to see is said here once, CLI-agnostic ([`Skills`]); each
//! provider's adapter gives it the way its CLI loads skills (Claude Code:
//! `--add-dir` and `--plugin-dir`; Codex: `skills/extraRoots/set`).
//!
//! A skill is a folder with a `SKILL.md` (front matter `name` and
//! `description`), as both CLIs and the open Agent Skills format have it.
//! NovaOS's pack is laid out as a Claude Code plugin (`skills/<name>/SKILL.md`
//! beside `.claude-plugin/plugin.json`), whose `skills` folder is a plain
//! root of skills for Codex. Its files are built into the program and
//! written out by [`unpack`] (the installed service has no repository).

use std::path::{Path, PathBuf};

/// The skills an agent is given besides its CLI's own finds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Skills {
    /// Project folders: their `.claude/skills` and `.agents/skills`.
    pub folders: Vec<PathBuf>,
    /// Packs of skills laid out as [`PACK_FILES`] are: `<pack>/skills/<name>/SKILL.md`.
    pub packs: Vec<PathBuf>,
    /// Plain roots of skills (`<root>/<name>/SKILL.md`): the user's,
    /// kept for other CLIs ([`user_roots`]). Claude exposes these as
    /// namespaced plugins; Codex uses extraRoots.
    pub roots: Vec<PathBuf>,
}

impl Skills {
    pub fn is_empty(&self) -> bool {
        self.folders.is_empty() && self.packs.is_empty() && self.roots.is_empty()
    }

    /// Every root of skills of [`Self::folders`]: their `.claude/skills`
    /// (Claude Code's) and `.agents/skills` (the open format's, Codex's).
    pub fn folder_roots(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.folders.iter().flat_map(|f| FOLDER_ROOTS.iter().map(move |r| f.join(r)))
    }

    /// The root of skills of each pack.
    pub fn pack_roots(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.packs.iter().map(|p| p.join(PACK_SKILLS))
    }
}

/// Prepare sources in the real CLI's format before launch. Blocking: call
/// in the startup executor, never in the hub. Claude's root wrappers contain
/// no copies of user files. A preparation error fails startup explicitly;
/// callers must surface it instead of claiming all sources are available.
/// Codex needs no disk preparation: its protocol negotiates extraRoots.
/// The CLI's own files are set later, on its final environment
/// ([`crate::Session::prepare`]).
pub fn prepare_cli(config: &mut crate::Config) -> std::io::Result<()> {
    let adapter = config.provider.adapter().ok_or_else(|| std::io::Error::other(format!("Неизвестный CLI: {}", config.provider)))?;
    adapter.prepare_skills(config)
}

/// Where a folder keeps its skills, by the CLIs that read them.
pub const FOLDER_ROOTS: [&str; 2] = [".claude/skills", ".agents/skills"];

/// The folder of a pack's skills.
const PACK_SKILLS: &str = "skills";

/// NovaOS's pack: its name (a Claude Code plugin's, so its skills are
/// `novaos:<name>` there) and its files.
pub const PACK: &str = "novaos";

/// The skill of a project's dispatcher: how it runs the project's work.
pub const MANAGER: &str = "manager";

/// The pack's files, (path in it, contents), from `crates/nova-agent/skills/novaos`.
pub const PACK_FILES: [(&str, &str); 2] = [
    (".claude-plugin/plugin.json", include_str!("../../skills/novaos/.claude-plugin/plugin.json")),
    ("skills/manager/SKILL.md", include_str!("../../skills/novaos/skills/manager/SKILL.md")),
];

/// Where NovaOS's pack is written: `$XDG_DATA_HOME/nova/skills/novaos`.
pub fn pack_dir() -> PathBuf {
    nova_paths::xdg::data_home().join("nova").join("skills").join(PACK)
}

/// Write NovaOS's pack into `dir`, each file only when it differs: the
/// pack, for the CLIs. Blocking: at the service's start, not on its actor.
pub fn unpack(dir: &Path) -> std::io::Result<PathBuf> {
    for (path, text) in PACK_FILES {
        crate::providers::own_file(dir, path, text)?;
    }
    Ok(dir.to_path_buf())
}

/// The user's skills of every CLI NovaOS ships but `provider`, whose own
/// its CLI finds by itself, and those of the open format (`~/.agents/skills`),
/// under `home`. Paths only, no file read: one that is not there is no skill.
pub fn user_roots(home: &Path, provider: crate::Provider) -> Vec<PathBuf> {
    let homes = || crate::providers::built_in().filter_map(|a| a.home().map(|h| (a.id(), h.user)));
    let others = homes().filter(|(id, _)| *id != provider).map(|(_, user)| user);
    let mut roots: Vec<PathBuf> = others.map(|u| home.join(u).join(PACK_SKILLS)).collect();
    roots.push(home.join(".agents").join(PACK_SKILLS));
    roots.dedup();
    roots
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Provider;

    #[test]
    fn cli_preparation_skips_codex_and_asides_without_changing_sources() {
        let mut config = crate::Config::new(Provider::CODEX, "/p");
        config.skills.roots.push("/not-scanned/skills".into());
        let before = config.skills.clone();
        prepare_cli(&mut config).unwrap();
        assert_eq!(config.skills, before);
        config.provider = Provider::CLAUDE;
        config.aside = true;
        prepare_cli(&mut config).unwrap();
        assert_eq!(config.skills, before);
    }

    #[test]
    fn the_manager_skill_is_a_skill_both_clis_read() {
        let (_, text) = PACK_FILES.iter().find(|(p, _)| p.ends_with("SKILL.md")).unwrap();
        let front = text.strip_prefix("---\n").and_then(|t| t.split_once("\n---\n")).map(|(f, _)| f).expect("front matter");
        assert!(front.lines().any(|l| l == format!("name: {MANAGER}")), "{front}");
        let about = front.lines().find_map(|l| l.strip_prefix("description: ")).expect("a description");
        // Codex and Claude Code both cut a description over 1024 characters.
        assert!(about.chars().count() <= 1024, "{}", about.chars().count());
        let (_, manifest) = PACK_FILES[0];
        let manifest: serde_json::Value = serde_json::from_str(manifest).unwrap();
        assert_eq!(manifest["name"], PACK, "Claude Code names its skills by the plugin: novaos:manager");
    }

    #[test]
    fn the_manager_says_what_a_project_is_run_by() {
        let text = PACK_FILES[1].1;
        for words in ["reached when", "risk", "issue", "CI or the merge train", "sandbox", "architecture", "set_project_instructions"] {
            assert!(text.contains(words), "{words}");
        }
    }

    #[test]
    fn unpacked_once_and_left_alone_when_it_is_the_same() {
        let dir = std::env::temp_dir().join(format!("nova-skills-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let pack = unpack(&dir).unwrap();
        let skill = pack.join("skills/manager/SKILL.md");
        assert_eq!(std::fs::read_to_string(&skill).unwrap(), PACK_FILES[1].1);
        let before = std::fs::metadata(&skill).unwrap().modified().unwrap();
        unpack(&dir).unwrap();
        assert_eq!(std::fs::metadata(&skill).unwrap().modified().unwrap(), before, "not written again");
        std::fs::write(&skill, "old").unwrap();
        unpack(&dir).unwrap();
        assert_eq!(std::fs::read_to_string(&skill).unwrap(), PACK_FILES[1].1, "an older pack is written over");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn roots_of_folders_and_packs() {
        let skills = Skills { folders: vec!["/p/a".into()], packs: vec!["/d/novaos".into()], roots: vec![] };
        let roots: Vec<PathBuf> = skills.folder_roots().collect();
        assert_eq!(roots, [PathBuf::from("/p/a/.claude/skills"), PathBuf::from("/p/a/.agents/skills")]);
        assert_eq!(skills.pack_roots().collect::<Vec<_>>(), [PathBuf::from("/d/novaos/skills")]);
        assert!(!skills.is_empty() && Skills::default().is_empty());
    }

    #[test]
    fn the_users_skills_of_the_other_clis() {
        let home = Path::new("/home/u");
        assert_eq!(user_roots(home, Provider::CODEX), [PathBuf::from("/home/u/.claude/skills"), PathBuf::from("/home/u/.agents/skills")]);
        assert_eq!(user_roots(home, Provider::CLAUDE), [PathBuf::from("/home/u/.codex/skills"), PathBuf::from("/home/u/.agents/skills")]);
    }
}
