// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Claude Code as «Настроить» reads and drives it: which of its settings
//! folders the shown chat runs on ([`Profile`]: the agents' own, a
//! subscription's, or the user's), and the CLI itself behind a trait
//! ([`ClaudeKit`], the real one is [`Cli`]), so the page lists what the CLI
//! lists and changes things the way the CLI does, and tests put a stand-in
//! in its place.

mod run;

pub use run::Cli;

use crate::BrainApp;
use nova_agent::Provider;
use std::path::{Path, PathBuf};

/// One settings folder of Claude Code (`CLAUDE_CONFIG_DIR`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// What `CLAUDE_CONFIG_DIR` is set to; `None`: left as the window's,
    /// the user's own folder.
    pub dir: Option<PathBuf>,
    /// Where its settings, skills and plugins are.
    pub home: PathBuf,
    /// Its `.claude.json`: the MCP servers of the user and of each folder,
    /// the account signed in.
    pub json: PathBuf,
}

/// Where the folders are looked for.
#[derive(Debug, Clone)]
pub struct Places {
    /// The home folder.
    pub home: PathBuf,
    /// `$XDG_DATA_HOME`.
    pub data: PathBuf,
    /// `CLAUDE_CONFIG_DIR` of this process, if set.
    pub set: Option<PathBuf>,
}

impl Places {
    /// This process's.
    pub fn here() -> Places {
        let set = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty()).map(PathBuf::from);
        Places { home: nova_paths::xdg::home(), data: nova_paths::xdg::data_home(), set }
    }
}

impl Profile {
    /// The folder a chat runs in, as `nova-agentd` points its CLI: a
    /// subscription of its own (`account`) has its folder
    /// (`nova-agentd/src/account.rs`); else a caged agent gets the agents'
    /// own (`cli_dir.rs`); else (full access, no cage) the CLI keeps the
    /// user's — the one `CLAUDE_CONFIG_DIR` names, else `~/.claude` with
    /// `~/.claude.json` beside it.
    pub fn pick(account: Option<u32>, caged: bool, at: &Places) -> Profile {
        let home = Provider::CLAUDE.adapter().and_then(|a| a.home());
        let user = || match home {
            Some(h) => h.user_folder(&at.home, &at.data, at.set.clone()),
            None => at.home.join(".claude"),
        };
        let own = |dir: PathBuf| Profile { home: dir.clone(), json: dir.join(".claude.json"), dir: Some(dir) };
        let agents = home.map(|h| at.data.join("nova").join(h.name));
        match (account, agents) {
            (Some(id), Some(agents)) => own(PathBuf::from(format!("{}-{id}", agents.display()))),
            (None, Some(agents)) if caged => own(agents),
            _ => {
                let dir = user();
                // With no variable Claude Code keeps `.claude.json` in the home, not in `.claude`.
                let json = if dir == at.home.join(".claude") { at.home.join(".claude.json") } else { dir.join(".claude.json") };
                let set = (dir != at.home.join(".claude")).then(|| dir.clone());
                Profile { dir: set, home: dir, json }
            }
        }
    }
}

impl BrainApp {
    /// The settings folder of the shown chat's Claude Code (or of the next
    /// new chat's; a chat of another CLI: Claude's main subscription).
    pub fn kit_profile(&self) -> Profile {
        if let Some(pinned) = &self.projects.kit.servers.pinned {
            return pinned.clone();
        }
        let account = match self.who_now().0 {
            Provider::CLAUDE => self.who_login(),
            _ => self.menu.agents.logins().main_of(Provider::CLAUDE),
        };
        Profile::pick(account, !nova_root::full::on(), &Places::here())
    }
}

/// What a run of the CLI came to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ran {
    /// It ended with 0.
    pub ok: bool,
    pub out: String,
    pub err: String,
}

impl Ran {
    /// Why it failed, in its own words: its last error line, else its output's.
    pub fn why(&self) -> String {
        let last = |t: &str| t.lines().rev().map(str::trim).find(|l| !l.is_empty()).map(str::to_string);
        last(&self.err).or_else(|| last(&self.out)).unwrap_or_else(|| crate::words::kit::cli_failed().into())
    }
}

/// Claude Code's command line, as the page runs it.
pub trait ClaudeKit: Send + Sync {
    /// `claude <args>` in `folder` on `profile`. Blocks until it ends: run
    /// on a thread of its own.
    fn run(&self, profile: &Profile, folder: &Path, args: &[&str]) -> Ran;
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A CLI that answers each command line as told and keeps what it was asked.
    #[derive(Default)]
    pub(crate) struct Stand {
        pub answers: Mutex<Vec<(String, Ran)>>,
        pub asked: Mutex<Vec<String>>,
    }

    impl Stand {
        /// `args` (joined by spaces, a prefix of what is asked) answer `out`.
        pub(crate) fn says(self: &Arc<Self>, args: &str, ok: bool, out: &str) -> Arc<Self> {
            self.answers.lock().unwrap().push((args.into(), Ran { ok, out: out.into(), err: String::new() }));
            self.clone()
        }
        pub(crate) fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
    }

    impl ClaudeKit for Stand {
        fn run(&self, _: &Profile, _: &Path, args: &[&str]) -> Ran {
            let line = args.join(" ");
            self.asked.lock().unwrap().push(line.clone());
            let answers = self.answers.lock().unwrap();
            answers.iter().rev().find(|(a, _)| line.starts_with(a.as_str())).map(|(_, r)| r.clone()).unwrap_or_default()
        }
    }

    #[test]
    fn a_chat_runs_where_nova_agentd_points_its_cli() {
        let at = Places { home: "/h".into(), data: "/h/.local/share".into(), set: None };
        let sub = Profile::pick(Some(1), true, &at);
        assert_eq!(sub.dir.as_deref(), Some(Path::new("/h/.local/share/nova/claude-agent-1")));
        assert_eq!(sub.json, Path::new("/h/.local/share/nova/claude-agent-1/.claude.json"));
        assert_eq!(Profile::pick(Some(1), false, &at), sub, "a subscription's folder, caged or not");
        let caged = Profile::pick(None, true, &at);
        assert_eq!(caged.home, Path::new("/h/.local/share/nova/claude-agent"));
        let free = Profile::pick(None, false, &at);
        assert_eq!((free.dir, free.home, free.json), (None, "/h/.claude".into(), "/h/.claude.json".into()), "the user's own");
        let sandbox = Places { set: Some("/s/claude".into()), ..at.clone() };
        let free = Profile::pick(None, false, &sandbox);
        assert_eq!((free.dir.as_deref(), free.json.as_path()), (Some(Path::new("/s/claude")), Path::new("/s/claude/.claude.json")));
        let managed = Places { set: Some("/h/.local/share/nova/claude-agent".into()), ..at };
        assert_eq!(Profile::pick(None, false, &managed).home, Path::new("/h/.claude"), "a NovaOS folder is not the user's");
    }

    #[test]
    fn a_failure_says_its_last_line() {
        let ran = Ran { ok: false, out: "a\nb\n".into(), err: "warning\n✘ No such plugin\n\n".into() };
        assert_eq!(ran.why(), "✘ No such plugin");
        assert_eq!(Ran { ok: false, out: "only out\n".into(), err: String::new() }.why(), "only out");
    }
}
