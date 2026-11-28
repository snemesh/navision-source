// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A caged CLI's settings folder of its own, as its adapter describes it
//! ([`CliHome`]): Claude Code's (`CLAUDE_CONFIG_DIR`) and Codex's
//! (`CODEX_HOME`). Each keeps state in
//! the user's folder that the user's own, uncaged windows act on —
//! `~/.claude.json` lists MCP servers they start, `~/.codex/config.toml`
//! too — and those files are frozen in the cage (`nova_cage::rules`;
//! `~/.codex` is sealed, an overlay whose changes stay in the cage). So
//! caged agents get a folder each, `$XDG_DATA_HOME/nova/claude-agent` and
//! `…/codex-agent`, where the CLI's state lives, and what they share with
//! the user goes in by links into the user's folder: the login (refreshed
//! in place), the settings, skills, plugins and the conversations (so a
//! session goes on where it was). What NovaOS writes for them itself (Codex's
//! reading rules) is the folder's own, never a link into the user's.
//! The login alone is a copy for a caged CLI, kept in step with the user's
//! ([`crate::login_copy`]): a link to it would lead into the sealed folder,
//! a snapshot that never sees a later sign-in (#1683).

use nova_agent::{providers::CliHome, Provider};
use std::{
    io,
    path::{Path, PathBuf},
};

/// One CLI's folder, as its adapter describes it ([`CliHome`]).
#[derive(Clone, Copy)]
pub struct CliDir(CliHome);

impl CliDir {
    /// The folder of `provider`'s CLI; `None`: it has none to give.
    pub fn of(provider: Provider) -> Option<CliDir> {
        provider.adapter()?.home().map(CliDir)
    }

    /// The variable that points the CLI at it.
    pub fn var(&self) -> &'static str {
        self.0.var
    }

    /// The folder, made or brought up to date, its login a link (outside the
    /// cage; the service itself uses [`Self::ensure_caged`]): `data` is `$XDG_DATA_HOME`
    /// (`~/.local/share`), `user` the user's own folder of the CLI
    /// ([`Self::user_folder`]).
    #[cfg(test)]
    pub fn ensure(&self, data: &Path, user: &Path) -> io::Result<PathBuf> {
        let dir = data.join("nova").join(self.0.name);
        self.0.link(&dir, user, false)?;
        Ok(dir)
    }

    /// As `ensure` (its tests), for a caged CLI: the login a copy, followed from
    /// now on ([`crate::login_copy`]).
    pub fn ensure_caged(&self, data: &Path, user: &Path) -> io::Result<PathBuf> {
        let dir = data.join("nova").join(self.0.name);
        self.0.copy(&dir, user)?;
        if let Some((copy, user)) = self.0.login_files(&dir, user) {
            crate::login_copy::follow(copy, user);
        }
        Ok(dir)
    }

    /// The folder for this user's caged CLI, or why not.
    pub fn here(&self) -> Result<PathBuf, String> {
        let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let home = var("HOME").ok_or("no HOME")?;
        let data = var("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"));
        self.ensure_caged(&data, &self.user_folder(&home, &data, var(self.var()))).map_err(|e| e.to_string())
    }

    /// The user's own folder of the CLI: the one its variable names when
    /// set (a sandbox points it at one of its own, `scripts/nova-sandbox`,
    /// so its chats never land in the user's), else the usual one in `home`.
    pub fn user_folder(&self, home: &Path, data: &Path, set: Option<PathBuf>) -> PathBuf {
        self.0.user_folder(home, data, set)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_links_to_what_is_shared_and_keeps_its_own_state() {
        let root = std::env::temp_dir().join(format!("nova-cli-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let home = root.join("home");
        let claude = home.join(".claude");
        std::fs::create_dir_all(claude.join("projects")).unwrap();
        std::fs::write(claude.join(".credentials.json"), "{}").unwrap();
        let data = root.join("data");
        let folder = CliDir::of(Provider::CLAUDE).unwrap();
        let dir = folder.ensure(&data, &claude).unwrap();
        assert_eq!(dir, data.join("nova/claude-agent"));
        assert_eq!(std::fs::read_link(dir.join(".credentials.json")).unwrap(), claude.join(".credentials.json"));
        assert_eq!(std::fs::read_link(dir.join("projects")).unwrap(), claude.join("projects"));
        assert!(dir.join("skills").symlink_metadata().is_err(), "nothing to link to: no link");
        std::fs::write(dir.join(".claude.json"), "{}").unwrap();
        folder.ensure(&data, &claude).unwrap();
        assert!(dir.join(".claude.json").is_file(), "its own state stays");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn codex_keeps_its_databases_and_shares_the_login_and_sessions() {
        let root = std::env::temp_dir().join(format!("nova-codex-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let home = root.join("home");
        let codex = home.join(".codex");
        std::fs::create_dir_all(codex.join("sessions")).unwrap();
        for f in ["auth.json", "config.toml", "state_5.sqlite"] {
            std::fs::write(codex.join(f), "").unwrap();
        }
        let dir = CliDir::of(Provider::CODEX).unwrap().ensure(&root.join("data"), &codex).unwrap();
        assert!(dir.ends_with("nova/codex-agent"));
        for f in ["auth.json", "config.toml", "sessions"] {
            assert_eq!(std::fs::read_link(dir.join(f)).unwrap(), codex.join(f), "{f}");
        }
        assert!(dir.join("state_5.sqlite").symlink_metadata().is_err(), "its databases are its own: the user's folder is sealed in the cage");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn codex_rules_are_its_own_never_the_users() {
        let root = std::env::temp_dir().join(format!("nova-codex-rules-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let codex = root.join("home/.codex");
        std::fs::create_dir_all(codex.join("rules")).unwrap();
        let users = r#"prefix_rule(pattern=["sudo", "apt-get", "install"], decision="allow")"#;
        std::fs::write(codex.join("rules/default.rules"), users).unwrap();
        let data = root.join("data");
        // An older build linked the user's rules in.
        std::fs::create_dir_all(data.join("nova/codex-agent")).unwrap();
        std::os::unix::fs::symlink(codex.join("rules"), data.join("nova/codex-agent/rules")).unwrap();
        let dir = CliDir::of(Provider::CODEX).unwrap().ensure(&data, &codex).unwrap();
        let rules = dir.join("rules");
        assert!(!rules.symlink_metadata().unwrap().file_type().is_symlink(), "#840: what the user allowed is not the agents'");
        assert!(!rules.join("default.rules").exists());
        assert!(std::fs::read_to_string(rules.join("nova-read.rules")).unwrap().contains(r#"pattern=["cat"], decision="allow""#));
        assert_eq!(std::fs::read_to_string(codex.join("rules/default.rules")).unwrap(), users, "the user's own untouched");
        assert!(!codex.join("rules/nova-read.rules").exists());
        CliDir::of(Provider::CODEX).unwrap().ensure(&data, &codex).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_folder_named_by_its_variable_is_the_users_one() {
        let claude = CliDir::of(Provider::CLAUDE).unwrap();
        let home = Path::new("/home/u");
        assert_eq!(claude.user_folder(home, &home.join(".local/share"), None), home.join(".claude"));
        let sandbox = PathBuf::from("/s/home/claude");
        assert_eq!(claude.user_folder(home, &home.join(".local/share"), Some(sandbox.clone())), sandbox, "a sandbox's chats stay in it");
        // An agent's shell names its own subscription folder: not the user's (it looped every link, all chats failed).
        let own = home.join(".local/share/nova/claude-agent-1");
        assert_eq!(claude.user_folder(home, &home.join(".local/share"), Some(own.clone())), home.join(".claude"));
        let dir = home.join(".local/share/nova/claude-agent");
        assert!(claude.0.link(&dir, &own, false).is_err(), "never links a NovaOS folder into another");
    }

    #[test]
    fn every_login_it_shares_is_bound_writable_in_the_cage() {
        for home in nova_agent::providers::all().iter().filter_map(|a| a.home()) {
            let login = home.shared[0];
            assert!(nova_cage::rules::SHARED.contains(&format!("{}/{login}", home.user).as_str()), "{login}");
        }
    }
}
