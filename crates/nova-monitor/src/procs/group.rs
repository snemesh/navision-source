// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which program a process belongs to, what kind of program that is, and
//! who started it. An agent's CLI (Claude Code, Codex) and all it runs are
//! one group, wherever it was started; the rest go by their systemd unit
//! (`app-nova-chrome-88.scope`, `pipewire.service`), else by their name.

use super::read::Identity;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// An agent's CLI and what it runs.
    Agent,
    /// The user's programs.
    App,
    /// NovaOS's own processes.
    Nova,
    /// Services: the user's (sound) and the system's (root).
    System,
}

/// The command names of agents' CLIs, and what to call them.
const AGENTS: &[(&str, &str)] = &[("claude", "Claude Code"), ("codex", "Codex"), ("gemini", "Gemini CLI"), ("opencode", "OpenCode"), ("aider", "Aider")];

/// Programs better known by another name.
const NAMES: &[(&str, &str)] = &[
    ("claude-desktop", "Claude"),
    ("chrome", "Chrome"),
    ("google-chrome", "Chrome"),
    ("chromium", "Chromium"),
    ("firefox", "Firefox"),
    ("steam", "Steam"),
    ("foot", "Терминал"),
    ("nova-keeper", "Терминал"),
    ("nova-files", "Файлы"),
    ("nova-brain", "Помощник"),
    ("nova-editor", "Редактор"),
    ("nova-settings", "Настройки"),
    ("nova-disks", "Диски"),
    ("nova-monitor", "Мониторинг"),
    ("nova-programs", "Программы"),
    ("nova-agentd", "Помощник: служба"),
    ("code", "VS Code"),
    ("telegram-desktop", "Telegram"),
    ("Xwayland", "Xwayland"),
];

/// User services that are one thing to the user.
const SOUND: &[&str] = &["pipewire", "pipewire-pulse", "wireplumber"];

/// NovaOS's processes that are the session itself: restarting one is
/// restarting NovaOS.
pub const SESSION: &[&str] = &["nova-comp", "nova-hold", "novaos", "greetd"];

/// Programs that hold the user's work for them: the terminal keeps every
/// open shell and what runs in it, so ending it ends all of them. They are
/// ended on purpose only, never restarted with a click.
pub const KEEPERS: &[&str] = &["nova-keeper", "foot", "nova-foot"];

/// Where the Claude app (Claude Desktop, over SSH too) keeps the Claude
/// Code it runs: `~/.claude/remote/ccd-cli/2.1.317-a5bf08b`. Its process
/// is named after the version, not `claude` (#962).
const CLAUDE_APP_CLI: &str = "/.claude/remote/ccd-cli/";
/// The Claude app's own server on this machine (`~/.claude/remote/srv/<hash>/server`),
/// started over SSH: it starts those CLIs.
const CLAUDE_APP_SERVER: &str = "/.claude/remote/srv/";

pub fn agent_name(comm: &str) -> Option<&'static str> {
    AGENTS.iter().find(|(c, _)| *c == comm).map(|(_, n)| *n)
}

/// The agent CLI a process is, if it is one: by its name, else by the
/// program it runs — the Claude app's Claude Code is named after its version.
pub fn agent_of(id: &Identity) -> Option<&'static str> {
    let program = id.cmdline.first().map_or("", String::as_str);
    let file = program.rsplit('/').next().unwrap_or("");
    agent_name(&id.comm).or_else(|| agent_name(file)).or_else(|| program.contains(CLAUDE_APP_CLI).then_some("Claude Code"))
}

pub fn pretty(name: &str) -> String {
    NAMES.iter().find(|(c, _)| *c == name).map_or_else(|| name.to_string(), |(_, n)| n.to_string())
}

/// `app-nova-claude-desktop-1234.scope` → `claude-desktop`.
pub fn scope_program(unit: &str) -> Option<&str> {
    let stem = unit.strip_prefix("app-nova-")?.strip_suffix(".scope")?;
    let (name, pid) = stem.rsplit_once('-')?;
    pid.bytes().all(|b| b.is_ascii_digit()).then_some(name)
}

/// Units that hold whatever happened to start there, not one program.
fn generic(unit: &str) -> bool {
    unit.is_empty() || unit.starts_with("session-") || unit.starts_with("user@") || unit == "init.scope" || unit.ends_with(".slice")
}

/// Where a process goes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Place {
    /// Processes with the same key are one group.
    pub key: String,
    pub kind: Kind,
    pub name: String,
    /// For an agent: the pid of its CLI, the group's head.
    pub head: Option<u32>,
}

/// The processes the classifier looks at: identity and parent of each.
pub struct Tree<'a> {
    pub procs: &'a HashMap<u32, (u32, &'a Identity)>,
    pub own_uid: u32,
}

impl Tree<'_> {
    fn parent(&self, pid: u32) -> Option<(u32, &Identity)> {
        let (ppid, _) = self.procs.get(&pid)?;
        let (_, id) = self.procs.get(ppid)?;
        Some((*ppid, id))
    }

    /// The topmost agent CLI among `pid` and its ancestors.
    fn agent(&self, pid: u32) -> Option<u32> {
        let mut found = None;
        let mut at = pid;
        for _ in 0..64 {
            let Some((_, id)) = self.procs.get(&at) else { break };
            if id.uid == self.own_uid && agent_of(id).is_some() {
                found = Some(at);
            }
            match self.parent(at) {
                Some((ppid, _)) if ppid > 1 => at = ppid,
                _ => break,
            }
        }
        found
    }

    pub fn place(&self, pid: u32) -> Option<Place> {
        let (_, id) = self.procs.get(&pid)?;
        if id.kernel {
            return None;
        }
        if let Some(head) = self.agent(pid) {
            let name = agent_of(self.procs[&head].1).unwrap_or("Агент");
            return Some(Place { key: format!("agent:{head}"), kind: Kind::Agent, name: name.to_string(), head: Some(head) });
        }
        let program = scope_program(&id.unit);
        let service = id.unit.strip_suffix(".service");
        let (key, name) = if let Some(p) = program {
            (format!("unit:{}", id.unit), pretty(p))
        } else if service.is_some_and(|s| SOUND.contains(&s)) {
            ("sound".to_string(), "Звук".to_string())
        } else if let Some(s) = service.filter(|_| !generic(&id.unit)) {
            (format!("unit:{}", id.unit), pretty(s))
        } else {
            (format!("comm:{}:{}", id.uid, id.comm), pretty(&id.comm))
        };
        let nova = |n: &str| n.starts_with("nova-") || n.starts_with("novaos") || n == "Xwayland";
        let kind = if id.uid != self.own_uid {
            Kind::System
        } else if service.is_some() && program.is_none() {
            if nova(service.unwrap_or("")) { Kind::Nova } else { Kind::System }
        } else if nova(program.unwrap_or(&id.comm)) || SESSION.contains(&id.comm.as_str()) {
            Kind::Nova
        } else {
            Kind::App
        };
        Some(Place { key, kind, name, head: None })
    }

    /// Who started the group whose head process is `pid`, in words.
    pub fn starter(&self, pid: u32, kind: Kind) -> String {
        let mut at = pid;
        for _ in 0..64 {
            let Some((ppid, id)) = self.parent(at) else { break };
            if id.cmdline.first().is_some_and(|p| p.contains(CLAUDE_APP_SERVER)) {
                return "приложение Claude, по SSH".into();
            }
            match id.comm.as_str() {
                "nova-agentd" => return "Помощник (nova-agentd)".into(),
                "claude-desktop" => return "приложение Claude".into(),
                "sshd" | "sshd-session" => return "вход по SSH".into(),
                "foot" | "nova-keeper" => return "ты, в Терминале".into(),
                "nova-comp" => return "ты, из NovaOS".into(),
                "systemd" if kind == Kind::System => return "systemd".into(),
                "systemd" | "greetd" => break,
                _ if agent_of(id).is_some() => return agent_of(id).unwrap_or_default().into(),
                _ => {}
            }
            at = ppid;
        }
        match kind {
            Kind::System => "systemd".into(),
            Kind::Nova => "сеанс NovaOS".into(),
            _ => "ты, из NovaOS".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(comm: &str, uid: u32, unit: &str) -> Identity {
        Identity { comm: comm.into(), uid, cmdline: vec![comm.into()], unit: unit.into(), kernel: false }
    }

    #[test]
    fn scope_names() {
        assert_eq!(scope_program("app-nova-claude-desktop-1234.scope"), Some("claude-desktop"));
        assert_eq!(scope_program("app-nova-nova-files-4242.scope"), Some("nova-files"));
        assert_eq!(scope_program("pipewire.service"), None);
    }

    #[test]
    fn an_agent_and_what_it_runs_are_one_group_and_the_rest_go_by_unit() {
        let ids = [
            (1, 0, id("systemd", 1000, "user@1000.service")),
            (100, 1, id("nova-agentd", 1000, "nova-agentd.service")),
            (110, 100, id("bwrap", 1000, "nova-agentd.service")),
            (120, 110, id("claude", 1000, "nova-agentd.service")),
            (130, 120, id("cargo", 1000, "nova-agentd.service")),
            (131, 130, id("rustc", 1000, "nova-agentd.service")),
            (200, 1, id("foot", 1000, "app-nova-foot-200.scope")),
            (210, 200, id("bash", 1000, "app-nova-foot-200.scope")),
            (220, 210, id("claude", 1000, "app-nova-foot-200.scope")),
            (300, 1, id("chrome", 1000, "app-nova-chrome-300.scope")),
            (301, 300, id("chrome", 1000, "app-nova-chrome-300.scope")),
            (400, 1, id("pipewire", 1000, "pipewire.service")),
            (401, 1, id("wireplumber", 1000, "wireplumber.service")),
            (500, 1, id("systemd-udevd", 0, "systemd-udevd.service")),
            (600, 1, id("nova-comp", 1000, "session-2.scope")),
        ];
        let map: HashMap<u32, (u32, &Identity)> = ids.iter().map(|(p, pp, i)| (*p, (*pp, i))).collect();
        let tree = Tree { procs: &map, own_uid: 1000 };
        let place = |pid| tree.place(pid).expect("placed");
        assert_eq!(place(131).key, "agent:120", "the build the agent runs is the agent's");
        assert_eq!(place(131).kind, Kind::Agent);
        assert_eq!(place(120).name, "Claude Code");
        assert_eq!(place(100).kind, Kind::Nova, "the service itself is NovaOS");
        assert_eq!(place(220).key, "agent:220", "an agent in a terminal is its own group");
        assert_eq!(place(210).key, "unit:app-nova-foot-200.scope", "the shell stays the terminal's");
        assert_eq!(place(210).name, "Терминал");
        assert_eq!(place(301), place(300), "a program's processes are one");
        assert_eq!(place(301).kind, Kind::App);
        assert_eq!(place(400).key, place(401).key, "pipewire and wireplumber are «Звук»");
        assert_eq!(place(400).kind, Kind::System);
        assert_eq!(place(500).kind, Kind::System);
        assert_eq!(place(600).kind, Kind::Nova);
        assert_eq!(tree.starter(120, Kind::Agent), "Помощник (nova-agentd)");
        assert_eq!(tree.starter(220, Kind::Agent), "ты, в Терминале");
        assert_eq!(tree.starter(500, Kind::System), "systemd");
    }

    /// #962: the Claude app's sessions over SSH run Claude Code named after
    /// its version; they are agents, with what they run, started by the app.
    #[test]
    fn the_claude_apps_claude_code_is_an_agent_whatever_its_name() {
        let cmd = |comm: &str, path: &str, unit: &str| Identity { cmdline: vec![path.into(), "--serve".into()], ..id(comm, 1000, unit) };
        let ids = [
            (1, 0, id("systemd", 1000, "user@1000.service")),
            (700, 1, cmd("sshd-session", "sshd-session: demo", "session-5631.scope")),
            (710, 1, cmd("server", "/home/u/.claude/remote/srv/e767/server", "session-5631.scope")),
            (720, 710, cmd("2.1.317-a5bf08b", "/home/u/.claude/remote/ccd-cli/2.1.317-a5bf08b", "session-5631.scope")),
            (730, 720, id("nova-mcp", 1000, "session-5631.scope")),
            (740, 720, id("bash", 1000, "session-5631.scope")),
            (750, 700, id("bash", 1000, "session-5631.scope")),
        ];
        let map: HashMap<u32, (u32, &Identity)> = ids.iter().map(|(p, pp, i)| (*p, (*pp, i))).collect();
        let tree = Tree { procs: &map, own_uid: 1000 };
        let place = |pid| tree.place(pid).expect("placed");
        assert_eq!(place(720).kind, Kind::Agent, "not a program named «2.1.317-a5bf08b»");
        assert_eq!(place(720).name, "Claude Code");
        assert_eq!(place(730).key, "agent:720", "what it runs is the agent's");
        assert_eq!(place(740).key, "agent:720");
        assert_eq!(tree.starter(720, Kind::Agent), "приложение Claude, по SSH", "not «ты, из NovaOS»");
        assert_eq!(tree.starter(750, Kind::App), "вход по SSH");
    }
}
