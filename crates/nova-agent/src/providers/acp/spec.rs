// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! ACP agents as data: the `agents` list of `$XDG_CONFIG_HOME/nova/agents.json`
//! (the file [`crate::github`] keeps its choice in too). Each entry is one
//! agent that speaks the Agent Client Protocol: how to start it and what
//! NovaOS needs to know about it that the protocol does not say. Fields this
//! build does not know, and the rest of the file, stay as they are when the
//! list is written ([`save`]).
//!
//! ```json
//! { "github": "own",
//!   "agents": [
//!     { "id": "opencode", "label": "OpenCode", "command": "opencode", "args": ["acp"],
//!       "login": "opencode auth login", "install": "npm install -g opencode-ai" },
//!     { "id": "goose", "label": "goose", "command": "goose", "args": ["acp"],
//!       "env": { "GOOSE_PROVIDER": "claude-code", "GOOSE_MODEL": "sonnet" } } ] }
//! ```

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{collections::BTreeMap, path::Path};

/// The key of the list in `agents.json`.
const KEY: &str = "agents";

/// One ACP agent.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentSpec {
    /// What settings and journals keep («opencode»): a word of lower-case
    /// letters, digits, `-` and `_`.
    pub id: String,
    /// Its name for people; empty: the id.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// The program: a name looked up on `PATH` and in `~/.local/bin`, or a
    /// path (`~/` is the home).
    pub command: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// Its environment beyond NovaOS's: which model provider it runs on, keys.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// What the user runs to sign in, shown while signed out; empty: what
    /// the agent itself says (its `authMethods`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login: Option<String>,
    /// What the user runs to install it, shown while it is not installed;
    /// empty: the program's name is all that is said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install: Option<String>,
    /// The `authMethods` id to `authenticate` with before a session, for an
    /// agent that wants it even when signed in (Gemini CLI's
    /// `oauth-personal`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth: Option<String>,
    /// NovaOS's permission modes («ask», «accept_edits», «plan», «auto») to
    /// the agent's own mode ids, where the guess ([`super::modes`]) is wrong.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub modes: BTreeMap<String, String>,
    /// What else the entry says: kept as it is.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl AgentSpec {
    /// Its name for people.
    pub fn label(&self) -> &str {
        if self.label.trim().is_empty() {
            &self.id
        } else {
            &self.label
        }
    }

    /// Why NovaOS cannot run it; `None`: it can.
    pub fn invalid(&self) -> Option<String> {
        let id_ok = !self.id.is_empty() && self.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
        if !id_ok {
            return Some(format!("id «{}» is not a word of a-z, 0-9, - and _", self.id));
        }
        if self.command.trim().is_empty() {
            return Some(format!("«{}» has no command", self.id));
        }
        None
    }

    /// Whether it runs goose (by its id or its program's name), whose own
    /// files NovaOS sets right before it starts ([`super::goose`]).
    pub fn is_goose(&self) -> bool {
        let program = self.program();
        self.id == "goose" || Path::new(&program).file_name().is_some_and(|n| n == "goose")
    }

    /// The program with `~/` expanded.
    pub fn program(&self) -> String {
        let command = self.command.trim();
        if command.starts_with("~/") {
            nova_paths::xdg::expand_tilde(command).to_string_lossy().into_owned()
        } else {
            command.to_string()
        }
    }
}

/// `$XDG_CONFIG_HOME/nova/agents.json`.
pub fn path() -> std::path::PathBuf {
    crate::github::settings_path()
}

/// The agents `path` lists that NovaOS can run, in its order. A missing or
/// unreadable file lists none; an entry that cannot be read or run is left
/// out and said in the log, the others still count.
pub fn read(path: &Path) -> Vec<AgentSpec> {
    let Ok(bytes) = std::fs::read(path) else { return Vec::new() };
    let file = match serde_json::from_slice::<Value>(&bytes) {
        Ok(file) => file,
        Err(err) => {
            tracing::warn!(path = %path.display(), %err, "agents.json is not JSON: no ACP agents");
            return Vec::new();
        }
    };
    parse(&file)
}

/// The runnable agents of the file's JSON.
pub fn parse(file: &Value) -> Vec<AgentSpec> {
    let mut out: Vec<AgentSpec> = Vec::new();
    for entry in file.get(KEY).and_then(Value::as_array).into_iter().flatten() {
        let spec = match serde_json::from_value::<AgentSpec>(entry.clone()) {
            Ok(spec) => spec,
            Err(err) => {
                tracing::warn!(%err, %entry, "an ACP agent of agents.json cannot be read: left out");
                continue;
            }
        };
        if let Some(why) = spec.invalid() {
            tracing::warn!(why, "an ACP agent of agents.json is left out");
        } else if out.iter().any(|s| s.id == spec.id) {
            tracing::warn!(id = spec.id, "an ACP agent's id is listed twice: the first counts");
        } else {
            out.push(spec);
        }
    }
    out
}

/// Keep `agents` as the list in `path`, beside whatever else the file says.
pub fn save(path: &Path, agents: &[AgentSpec]) -> Result<(), String> {
    let mut file = std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).filter(Value::is_object).unwrap_or_else(|| serde_json::json!({}));
    file[KEY] = serde_json::to_value(agents).map_err(|e| e.to_string())?;
    let mut bytes = serde_json::to_vec_pretty(&file).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    nova_paths::file::write_atomic(path, &bytes).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runnable_entries_are_read_and_the_rest_left_out() {
        let file = serde_json::json!({
            "github": "own",
            "agents": [
                { "id": "opencode", "label": "OpenCode", "command": "opencode", "args": ["acp"], "colour": "teal" },
                { "id": "goose", "command": "goose", "args": ["acp"], "env": { "GOOSE_PROVIDER": "claude-code" } },
                { "id": "Bad Id", "command": "x" },
                { "id": "nothing" },
                { "id": "opencode", "command": "other" },
                { "id": 5 }
            ]
        });
        let agents = parse(&file);
        assert_eq!(agents.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["opencode", "goose"]);
        assert_eq!((agents[0].label(), agents[1].label()), ("OpenCode", "goose"), "no label: the id");
        assert_eq!(agents[0].other.get("colour"), Some(&Value::from("teal")));
        assert_eq!(agents[1].env.get("GOOSE_PROVIDER").map(String::as_str), Some("claude-code"));
        assert!(parse(&serde_json::json!({ "github": "own" })).is_empty(), "no list: no agents");
    }

    #[test]
    fn saving_keeps_the_rest_of_the_file_and_unknown_fields() {
        let dir = std::env::temp_dir().join(format!("nova-acp-spec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agents.json");
        assert!(read(&path).is_empty(), "no file: no agents");
        std::fs::write(&path, r#"{"github": "token", "agents": [{"id": "kimi", "command": "kimi", "args": ["acp"], "future": {"x": 1}}]}"#).unwrap();
        let mut agents = read(&path);
        agents.push(AgentSpec { id: "goose".into(), command: "~/bin/goose".into(), args: vec!["acp".into()], ..AgentSpec::default() });
        save(&path, &agents).unwrap();
        let v: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(v["github"], "token", "the GitHub choice stays");
        assert_eq!(v["agents"][0]["future"]["x"], 1, "a field this build does not know stays");
        assert_eq!(read(&path), agents);
        assert!(agents[1].program().ends_with("/bin/goose") && !agents[1].program().starts_with('~'));
        std::fs::write(&path, "not json").unwrap();
        assert!(read(&path).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
