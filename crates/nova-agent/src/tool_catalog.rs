// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether a session's NovaOS tools come as a catalog: the everyday ones
//! whole, the rest a line each, loaded when the agent asks
//! (`nova_mcp::tools::catalog`). For a CLI that does not defer MCP tools
//! by itself: every schema of every tool would ride in every request.
//! Claude Code defers them behind its tool search, and OpenAI's servers do
//! not count Codex's namespaces whole (a first turn there is ~18 000
//! tokens with them), but neither holds on the user's own model server,
//! and an ACP agent never defers (a Codex chat on a 64 000-token
//! server asked 289 000 tokens before its first word, 2026-11-15).

use crate::Config;
use serde_json::{json, Value};

/// The variable that asks `nova-mcp` for the catalog; it reaches only the
/// MCP server [`SERVER`], through [`Config::mcp_env`]: in the CLI's own
/// environment everything the agent starts would inherit it (a `claude` or
/// `codex` of its own, a `check-*` with its `nova-mcp`) and get the catalog
/// without NovaOS's adapter around it (#1722).
pub const VAR: &str = "NOVA_MCP_TOOLS";
/// Its value for the catalog; anything else (or none): every tool whole.
pub const CATALOG: &str = "catalog";

/// The catalog's tool that tells tools of it whole; it only reads.
pub const INFO: &str = "tool_info";
/// The catalog's tool that runs one of its tools by name.
pub const CALL: &str = "call_tool";
/// The MCP server that serves the catalog (`nova-mcp`).
pub const SERVER: &str = "nova";

/// Gives [`VAR`] to `config`'s [`SERVER`] when its CLI (`defers`: it
/// loads MCP tools on demand by itself) would carry every schema, and
/// lets [`INFO`] run without asking: it only reads. A session without
/// [`SERVER`] (a dispatcher's secretary, a chat's voice: `subtasks` alone)
/// has no catalog to be told of: «ask tool_info» would name a tool it
/// does not have (#2177).
pub fn apply(config: &mut Config, defers: bool) {
    let told = |k: &String| k == VAR;
    let served = config.mcp.iter().any(|(server, _)| server == SERVER);
    if defers || !served || config.env.iter().any(|(k, _)| told(k)) || config.mcp_env.iter().any(|(s, k, _)| s == SERVER && told(k)) {
        return;
    }
    config.mcp_env.push((SERVER.to_string(), VAR.to_string(), CATALOG.to_string()));
    config.allowed.push((SERVER.to_string(), INFO.to_string()));
    let told = config.instructions.take().filter(|t| !t.is_empty());
    config.instructions = Some(match told {
        Some(t) => format!("{t}\n\n{HOW}"),
        None => HOW.to_string(),
    });
}

/// What the agent is told of the catalog besides it: a tool its
/// instructions name may not be loaded yet, and is not missing.
const HOW: &str = "NovaOS's MCP tools come as a catalog: the everyday ones are loaded; tool_info lists every other one \
                   (desk_open, test_start, record_start and the rest the instructions name) and gives its arguments, \
                   and call_tool runs it by name. A NovaOS tool not loaded is never missing: ask tool_info.";

/// The tool a call of [`CALL`] runs and its arguments, as `nova-mcp`
/// serves it; `None`: `tool` is not [`CALL`]. Asking and allowing go by
/// [`asked`], which also knows whose `call_tool` it is.
pub fn through(tool: &str, input: &Value) -> Option<(String, Value)> {
    (tool == CALL).then(|| (input["name"].as_str().unwrap_or("").to_string(), arguments(input)))
}

fn arguments(input: &Value) -> Value {
    match &input["arguments"] {
        Value::Null => json!({}),
        a => a.clone(),
    }
}

/// What a request to run `tool` of MCP server `server` is about, for
/// asking, allowing and keeping «for the session». Only [`SERVER`]'s
/// [`CALL`] is the catalog's door; another server's `call_tool` (a
/// gateway's) is that tool itself, shown and kept as it is (#1722).
#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    /// Not the door: the tool itself.
    Tool,
    /// The door running `tool` with `args`: asked, allowed and kept as
    /// that tool, never as the door to all of them.
    Runs { tool: String, args: Value },
    /// The door naming no tool (or itself): asked as itself, allowed once
    /// at most, never kept and never allowed without asking.
    Unnamed,
}

impl Asked {
    /// Whether it goes through the door, named or not: an answer to it is
    /// never one the agent keeps by the door's name (#1715).
    pub fn door(&self) -> bool {
        !matches!(self, Asked::Tool)
    }

    /// The tool it runs through the door.
    pub fn runs(&self) -> Option<&str> {
        match self {
            Asked::Runs { tool, .. } => Some(tool),
            _ => None,
        }
    }
}

/// [`Asked`] of `tool` of MCP server `server` called with `input`.
pub fn asked(server: &str, tool: &str, input: &Value) -> Asked {
    if server != SERVER || tool != CALL {
        return Asked::Tool;
    }
    // The door naming itself names no tool either (`nova-mcp` refuses it).
    match input["name"].as_str().filter(|n| !n.trim().is_empty() && *n != CALL) {
        Some(name) => Asked::Runs { tool: name.to_string(), args: arguments(input) },
        None => Asked::Unnamed,
    }
}

/// [`asked`] for a CLI's full name of an MCP tool, `mcp__SERVER__TOOL`;
/// the tool it runs by its full name too.
pub fn asked_named(name: &str, input: &Value) -> Asked {
    let Some((server, tool)) = name.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")) else { return Asked::Tool };
    match asked(server, tool, input) {
        Asked::Runs { tool, args } => Asked::Runs { tool: format!("mcp__{server}__{tool}"), args },
        other => other,
    }
}

/// Whether `nova-mcp` was asked for the catalog (its own environment).
pub fn wanted() -> bool {
    std::env::var(VAR).is_ok_and(|v| v == CATALOG)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::Provider;

    #[test]
    fn a_cli_that_defers_keeps_every_tool_and_one_that_does_not_gets_the_catalog() {
        let nova = || Config { mcp: vec![(SERVER.into(), "/opt/nova-mcp".into())], ..Config::new(Provider::new("codex"), "/w") };
        let mut c = nova();
        apply(&mut c, true);
        assert!(c.env.is_empty() && c.mcp_env.is_empty());
        apply(&mut c, false);
        apply(&mut c, false);
        assert!(c.env.is_empty(), "never the CLI's own environment: what it starts would inherit it");
        assert_eq!(c.mcp_env, [(SERVER.to_string(), VAR.to_string(), CATALOG.to_string())], "once, for nova alone");
        assert_eq!(c.allowed, [(SERVER.to_string(), INFO.to_string())]);
        assert!(c.instructions.as_deref().is_some_and(|t| t.contains("call_tool")), "told how");
        let mut told = Config { instructions: Some("Be brief.".into()), ..nova() };
        apply(&mut told, false);
        assert!(told.instructions.as_deref().is_some_and(|t| t.starts_with("Be brief.\n\nNovaOS's MCP tools")));
    }

    /// #2177: a secretary or a chat's voice has `subtasks` alone.
    #[test]
    fn a_session_without_novas_server_is_told_of_no_catalog() {
        let mut c = Config { mcp: vec![("subtasks".into(), "/opt/nova-subtasks".into())], ..Config::new(Provider::new("codex"), "/w") };
        apply(&mut c, false);
        assert!(c.mcp_env.is_empty() && c.allowed.is_empty() && c.instructions.is_none(), "{c:?}");
    }

    #[test]
    fn a_call_through_the_catalog_is_the_tool_it_names() {
        let input = json!({ "name": "run", "arguments": { "command": "terminal" } });
        assert_eq!(through("call_tool", &input), Some(("run".into(), json!({ "command": "terminal" }))));
        assert_eq!(through("windows", &input), None);
        let runs = |tool: &str, args: Value| Asked::Runs { tool: tool.into(), args };
        assert_eq!(asked("nova", "call_tool", &input), runs("run", json!({ "command": "terminal" })));
        assert_eq!(asked_named("mcp__nova__call_tool", &json!({ "name": "windows" })), runs("mcp__nova__windows", json!({})));
        assert_eq!(asked_named("mcp__nova__windows", &input), Asked::Tool);
        assert_eq!(asked_named("call_tool", &input), Asked::Tool);
    }

    #[test]
    fn only_novas_door_is_the_door_and_one_naming_no_tool_is_never_a_tool() {
        let input = json!({ "name": "close_window", "arguments": { "id": 3 } });
        // A gateway's own `call_tool` is that tool, shown and kept as it is (#1722).
        assert_eq!(asked("gw", "call_tool", &input), Asked::Tool);
        assert_eq!(asked_named("mcp__gw__call_tool", &json!({ "tool": "x" })), Asked::Tool);
        assert_eq!(asked_named("mcp__gw__call_tool", &input), Asked::Tool);
        for unnamed in [json!({}), json!({ "name": "" }), json!({ "name": "  " }), json!({ "name": 3 }), json!({ "tool": "run" }), json!({ "name": "call_tool" })] {
            let a = asked("nova", "call_tool", &unnamed);
            assert_eq!(a, Asked::Unnamed, "{unnamed}");
            assert!(a.door() && a.runs().is_none());
        }
        assert!(asked("nova", "call_tool", &input).door() && !asked("nova", "windows", &input).door());
    }
}
