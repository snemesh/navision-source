// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The MCP servers NovaOS supplies to Claude Code and the ones it connected,
//! as its `init` line says at each
//! start (`mcp_servers`: a name and a status each): told to the window as
//! [`Event::Mcp`] when what it says changes, not at every turn. Also what
//! the user asks of one while the CLI runs — `/mcp reconnect|enable|disable`
//! as its `control_request`s `mcp_reconnect {serverName}` and `mcp_toggle
//! {serverName, enabled}` (tried in 2.1.319, 2026-11-12: a toggle is kept in
//! the profile's `.claude.json`, `projects[cwd].disabledMcpServers`; a
//! server that needs a sign-in answers «Server status: needs-auth») — and,
//! after each, `mcp_status` (`{mcpServers: [{name, status, …}]}`), whose
//! states are told the same way. The same is asked when a server's tool
//! fails: «connected» is the link, not the sign-in behind it. A claude.ai
//! connector reconnects from the CLI's cache with no network, and the CLI
//! learns that the sign-in is gone only from the call the server refuses
//! (401): it then says `needs-auth` (tried in 2.1.332, 2026-11-28), which
//! the window would otherwise hear only at the next turn's `init`.

use crate::{Config, Event, McpAction, McpServer, McpState};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// Run in the startup executor. A remote CLI's version is unknown here.
/// Before Claude Code 2.1.121 a server could not exempt its own tools from
/// search. Keep all schemas available to those dispatchers as before.
pub(super) fn prepare_loading(config: &mut Config) {
    if !config.tools_up_front || config.endpoint.is_some() || config.aside || config.mcp.is_empty() {
        return;
    }
    if all_up_front(config) {
        return;
    }
    let remote = config.cwd.to_str().and_then(crate::remote::of).is_some();
    if remote || !config.program.clone().or_else(|| crate::detect::find(super::ID)).as_deref().is_some_and(can_load_servers) {
        config.env.push((super::TOOL_SEARCH_VAR.into(), "false".into()));
    }
}

fn can_load_servers(program: &std::path::Path) -> bool {
    // The native installer's symlink points to claude/versions/X.Y.Z.
    // Follow it for each start: an upgrade or a rollback changes the target.
    let installed = program.canonicalize().ok().filter(|path| path.parent().is_some_and(|dir| dir.ends_with("claude/versions")));
    let release = installed.as_deref().and_then(std::path::Path::file_name).and_then(|s| s.to_str());
    if let Some(known) = release.and_then(supports_server_loading) {
        return known;
    }
    // A wrapper can run a different CLI without changing its own file.
    crate::providers::update::version(program).as_deref()
        .and_then(|line| line.split_whitespace().next()).and_then(supports_server_loading).unwrap_or(false)
}

fn supports_server_loading(version: &str) -> Option<bool> {
    let mut parts = version.split('.');
    let numbers = (parts.next()?.parse::<u32>().ok()?, parts.next()?.parse::<u32>().ok()?, parts.next()?.parse::<u32>().ok()?);
    parts.next().is_none().then_some(numbers >= (2, 1, 121))
}

fn all_up_front(config: &Config) -> bool {
    config.env.iter().rev().find(|(k, _)| k == super::TOOL_SEARCH_VAR).is_some_and(|(_, v)| v == "false")
}

pub(super) fn load_servers(config: &Config) -> bool {
    config.tools_up_front && config.prepared && config.endpoint.is_none() && !all_up_front(config)
}

/// Only the servers NovaOS adds via `--mcp-config`. Claude loads the
/// person's other servers from its own settings, with their own policy.
pub(super) fn servers(config: &Config) -> Value {
    // An endpoint's key is in the CLI's environment; the MCP servers
    // must not inherit it. Per-server settings apply only to their owner.
    let hidden = config.endpoint_for(super::ID).map_or(&[][..], |_| &super::server::SERVER_VARS[..]);
    let hidden: serde_json::Map<String, Value> = hidden.iter().map(|v| (v.to_string(), json!(""))).collect();
    let eager = load_servers(config);
    let servers: serde_json::Map<String, Value> = config.mcp.iter().map(|(name, program)| {
        let mut server = json!({ "type": "stdio", "command": program, "args": [] });
        if eager {
            server["alwaysLoad"] = json!(true);
        }
        let mut env = hidden.clone();
        env.extend(config.mcp_env.iter().filter(|(s, _, _)| s == name).map(|(_, k, v)| (k.clone(), json!(v))));
        if !env.is_empty() {
            server["env"] = Value::Object(env);
        }
        (name.clone(), server)
    }).collect();
    json!({ "mcpServers": servers })
}

/// Ids of our requests: what their answers are about.
const ASK: &str = "nova-mcp-";
const STATUS: &str = "nova-mcp-status-";

/// What was told last, and the requests waiting for an answer.
#[derive(Default)]
pub(super) struct Mcp {
    told: Option<Vec<McpServer>>,
    next: u64,
    asked: HashMap<String, (String, McpAction)>,
    /// The servers' tools running now, by the id of their `tool_use`.
    calls: HashSet<String>,
    /// A `mcp_status` asked after a failed call and not answered yet.
    checking: bool,
}

/// How Claude Code names a server's tool: `mcp__<server>__<tool>`.
const SERVER_TOOL: &str = "mcp__";

impl Mcp {
    /// The servers of `init`, when they are news.
    pub(super) fn heard(&mut self, init: &Value) -> Option<Event> {
        // A turn starts: what the last one left unanswered is not waited for.
        self.calls.clear();
        self.checking = false;
        self.servers(&init["mcp_servers"])
    }

    /// The tool `name` is called as `id`.
    pub(super) fn called(&mut self, id: &str, name: &str) {
        if name.starts_with(SERVER_TOOL) {
            self.calls.insert(id.to_string());
        }
    }

    /// The call `id` ended. After a server's tool failed, the request for
    /// the servers' states, once for the failures of one step: the failure
    /// may have changed them.
    pub(super) fn ended(&mut self, id: &str, ok: bool) -> Option<String> {
        if !self.calls.remove(id) || ok || self.checking {
            return None;
        }
        self.checking = true;
        Some(self.status())
    }

    fn status(&mut self) -> String {
        self.next += 1;
        json!({ "type": "control_request", "request_id": format!("{STATUS}{}", self.next), "request": { "subtype": "mcp_status" } }).to_string()
    }

    /// The request that does `action` with `server`.
    pub(super) fn request(&mut self, server: &str, action: McpAction) -> Vec<String> {
        self.next += 1;
        let id = format!("{ASK}{}", self.next);
        let request = match action {
            // Nothing to ask the CLI: a newer window's action.
            McpAction::Unknown => return Vec::new(),
            McpAction::Reconnect => json!({ "subtype": "mcp_reconnect", "serverName": server }),
            McpAction::Enable | McpAction::Disable => json!({ "subtype": "mcp_toggle", "serverName": server, "enabled": action == McpAction::Enable }),
        };
        self.asked.insert(id.clone(), (server.to_string(), action));
        vec![json!({ "type": "control_request", "request_id": id, "request": request }).to_string()]
    }

    /// Whether the response `id` answers one of ours.
    pub(super) fn ours(id: &str) -> bool {
        id.starts_with(ASK)
    }

    /// The answer to one of ours: what it means, and what to ask next (the
    /// servers' states after a request).
    pub(super) fn answered(&mut self, response: &Value) -> (Vec<Event>, Vec<String>) {
        let id = response["request_id"].as_str().unwrap_or("");
        if id.starts_with(STATUS) {
            self.checking = false;
            return (self.servers(&response["response"]["mcpServers"]).into_iter().collect(), Vec::new());
        }
        let Some((server, action)) = self.asked.remove(id) else { return (Vec::new(), Vec::new()) };
        let error = (response["subtype"].as_str() == Some("error")).then(|| response["error"].as_str().unwrap_or("").to_string());
        (vec![Event::McpDone { server, action, error }], vec![self.status()])
    }

    /// The servers of a list of `{name, status}`, when they are news.
    fn servers(&mut self, list: &Value) -> Option<Event> {
        let servers: Vec<McpServer> = list
            .as_array()?
            .iter()
            .filter_map(|s| {
                let name = s["name"].as_str()?.to_string();
                let state = serde_json::from_value::<McpState>(s["status"].clone()).unwrap_or_default();
                Some(McpServer { name, state })
            })
            .collect();
        if self.told.as_ref() == Some(&servers) {
            return None;
        }
        self.told = Some(servers.clone());
        Some(Event::Mcp { servers })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn native_upgrades_and_rollbacks_use_the_current_server_loading_support() {
        use std::{fs, os::unix::fs::symlink};
        let dir = tempfile::tempdir().unwrap();
        let versions = dir.path().join("claude/versions");
        fs::create_dir_all(&versions).unwrap();
        let program = dir.path().join("bin");
        for (version, supported) in [("2.1.120", false), ("2.1.121", true), ("2.1.119", false)] {
            let binary = versions.join(version);
            fs::write(&binary, "").unwrap();
            symlink(binary, &program).unwrap();
            assert_eq!(can_load_servers(&program), supported, "no executable probe on the native layout");
            fs::remove_file(&program).unwrap();
        }
        assert_eq!(supports_server_loading("unknown"), None);
    }

    #[test]
    fn a_dispatchers_own_servers_are_ready_on_the_first_turn_and_on_resume() {
        use crate::ApiKind;
        use std::{fs, os::unix::fs::PermissionsExt};
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("wrapper");
        let set_version = |version: &str| {
            fs::write(&program, format!("#!/bin/sh\ntest \"$1\" = --version || exit 1\necho '{version} (Claude Code)'\n")).unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        };
        let base = Config {
            program: Some(program.clone()),
            tools_up_front: true,
            mcp: vec![("dispatch".into(), "/opt/nova-dispatch".into()), ("nova".into(), "/opt/nova-system".into())],
            allowed: vec![("dispatch".into(), "start_task".into()), ("nova".into(), "windows".into())],
            ..Config::new(super::super::ID, dir.path())
        };
        let launch = |mut config: Config, eager: bool, global: bool| {
            let resume = config.resume.clone();
            crate::Session::prepare(&mut config).unwrap();
            let args = super::super::ClaudeProtocol::args(&config);
            let flag = |name: &str| args.windows(2).find(|pair| pair[0] == name).map(|pair| pair[1].as_str());
            let mcp: Value = serde_json::from_str(flag("--mcp-config").unwrap()).unwrap();
            for name in ["dispatch", "nova"] {
                assert_eq!(mcp["mcpServers"][name].get("alwaysLoad").and_then(Value::as_bool), eager.then_some(true));
            }
            // Custom endpoints also expose the pre-existing read-only catalog lookup.
            let allowed = if config.endpoint.is_some() {
                "mcp__dispatch__start_task,mcp__nova__windows,mcp__nova__tool_info"
            } else {
                "mcp__dispatch__start_task,mcp__nova__windows"
            };
            assert_eq!(flag("--allowedTools"), Some(allowed));
            assert_eq!(flag("--resume"), resume.as_deref());
            let env = super::super::env(&config);
            assert_eq!(env.set.iter().any(|(k, v)| k == super::super::TOOL_SEARCH_VAR && v == "false"), global);
        };
        set_version("2.1.332");
        launch(base.clone(), true, false);
        launch(Config { resume: Some("same-conversation".into()), ..base.clone() }, true, false);
        launch(Config { tools_up_front: false, ..base.clone() }, false, false);
        set_version("2.1.120");
        launch(base.clone(), false, true);
        fs::remove_file(&program).unwrap();
        launch(base.clone(), false, true);
        set_version("2.1.332");
        launch(Config { cwd: "ssh://host/project".into(), ..base.clone() }, false, true);
        let endpoint = crate::Endpoint { window: None, kind: ApiKind::Anthropic, base_url: "http://gateway".into(), model: None, key: None };
        launch(Config { endpoint: Some(endpoint), ..base }, false, true);
    }

    #[test]
    fn the_servers_are_told_when_they_change() {
        let mut m = Mcp::default();
        let init = json!({"mcp_servers": [{"name": "nova", "status": "connected"}, {"name": "sentry", "status": "needs-auth"}, {"name": "x", "status": "odd"}]});
        let Some(Event::Mcp { servers }) = m.heard(&init) else { panic!("told") };
        let states: Vec<McpState> = servers.iter().map(|s| s.state).collect();
        assert_eq!(states, [McpState::Connected, McpState::NeedsAuth, McpState::Other]);
        assert_eq!(m.heard(&init), None, "the same again is not news");
        assert!(m.heard(&json!({"mcp_servers": [{"name": "nova", "status": "failed"}]})).is_some());
        assert_eq!(m.heard(&json!({"model": "m"})), None, "an init without them says nothing");
    }

    #[test]
    fn a_request_is_answered_then_the_states_follow() {
        let mut m = Mcp::default();
        m.heard(&json!({"mcp_servers": [{"name": "plugin:engineering:linear", "status": "connected"}]}));
        let asked: Value = serde_json::from_str(&m.request("plugin:engineering:linear", McpAction::Disable)[0]).unwrap();
        assert_eq!(asked["request"], json!({"subtype": "mcp_toggle", "serverName": "plugin:engineering:linear", "enabled": false}));
        let id = asked["request_id"].as_str().unwrap();
        assert!(Mcp::ours(id));
        let (told, next) = m.answered(&json!({"subtype": "success", "request_id": id}));
        assert_eq!(told, [Event::McpDone { server: "plugin:engineering:linear".into(), action: McpAction::Disable, error: None }]);
        let status: Value = serde_json::from_str(&next[0]).unwrap();
        assert_eq!(status["request"]["subtype"], "mcp_status");
        let sid = status["request_id"].as_str().unwrap();
        let (told, next) = m.answered(&json!({"subtype": "success", "request_id": sid, "response": {"mcpServers": [{"name": "plugin:engineering:linear", "status": "disabled"}]}}));
        assert!(next.is_empty());
        assert!(matches!(&told[..], [Event::Mcp { servers }] if servers[0].state == McpState::Disabled), "{told:?}");
        // A reconnect refused: said with the CLI's words.
        let asked: Value = serde_json::from_str(&m.request("slack", McpAction::Reconnect)[0]).unwrap();
        assert_eq!(asked["request"], json!({"subtype": "mcp_reconnect", "serverName": "slack"}));
        let (told, _) = m.answered(&json!({"subtype": "error", "request_id": asked["request_id"], "error": "Server status: needs-auth"}));
        assert_eq!(told, [Event::McpDone { server: "slack".into(), action: McpAction::Reconnect, error: Some("Server status: needs-auth".into()) }]);
    }

    /// The user's «Переподключить» on a connector whose sign-in is gone is
    /// answered «connected»; the call the server then refuses must not
    /// leave that word in the window until the next turn (chat 195, 2026-11-28).
    #[test]
    fn a_servers_failed_call_asks_the_states_again() {
        let mut m = Mcp::default();
        m.heard(&json!({"mcp_servers": [{"name": "claude.ai Gmail", "status": "connected"}]}));
        m.called("t1", "Bash");
        assert_eq!(m.ended("t1", false), None, "not a server's tool");
        m.called("t2", "mcp__claude_ai_Gmail__search_threads");
        assert_eq!(m.ended("t2", true), None, "nothing to ask after a call that worked");
        m.called("t3", "mcp__claude_ai_Gmail__search_threads");
        m.called("t4", "mcp__claude_ai_Gmail__search_threads");
        let asked: Value = serde_json::from_str(&m.ended("t3", false).expect("asked")).unwrap();
        assert_eq!(asked["request"]["subtype"], "mcp_status");
        assert_eq!(m.ended("t4", false), None, "one question for the failures of one step");
        let id = asked["request_id"].as_str().unwrap();
        assert!(Mcp::ours(id));
        let answer = json!({"subtype": "success", "request_id": id, "response": {"mcpServers": [{"name": "claude.ai Gmail", "status": "needs-auth"}]}});
        let (told, next) = m.answered(&answer);
        assert!(next.is_empty());
        assert!(matches!(&told[..], [Event::Mcp { servers }] if servers[0].state == McpState::NeedsAuth), "{told:?}");
        m.called("t5", "mcp__claude_ai_Gmail__search_threads");
        assert!(m.ended("t5", false).is_some(), "the next failure asks again");
        m.called("t6", "mcp__claude_ai_Gmail__search_threads");
        m.heard(&json!({"mcp_servers": []}));
        assert!(m.ended("t6", false).is_none(), "a call of the turn before is forgotten");
        m.called("t7", "mcp__nova__windows");
        assert!(m.ended("t7", false).is_some(), "an answer that never came does not silence the next turn");
    }
}
