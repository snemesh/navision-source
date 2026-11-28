// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The MCP tools the user allowed for the rest of the session where Claude
//! Code keeps no such answer itself.
//!
//! A tool under an `ask` rule of the user's settings (`permissions.ask`)
//! is asked about at every call: the CLI's `can_use_tool` then carries no
//! `permission_suggestions`, and a session rule sent back anyway does not
//! outrank the `ask` rule (tried on 2.1.319, 2026-11-14: four calls, four
//! requests either way). «Для этой команды» on such a card allowed one
//! call and the next card came all the same — 24 cards for 24 notes.
//!
//! So that answer is kept here: one tool of one MCP server, by its full
//! name (`mcp__<server>__<tool>`), until the CLI's process ends or the
//! user chooses to be asked again ([`Grants::revoke`]). Another tool of
//! the same server (deleting, editing) and the same tool of another
//! server are still asked about. Claude's own tools (Bash, Edit) are not
//! kept: a name alone says nothing of what such a call does.

use serde_json::Value;
use std::collections::HashSet;

/// How the CLI names an MCP server's tool: `mcp__<server>__<tool>`.
const MCP: &str = "mcp__";
/// `decision_reason_type` of a request a permission rule caused.
const RULE: &str = "rule";

#[derive(Default)]
pub(super) struct Grants {
    tools: HashSet<String>,
}

impl Grants {
    /// Whether «for the session» on a card of `request` (a `can_use_tool`)
    /// is ours to keep: an MCP server's tool the CLI asks about because a
    /// rule says so, suggesting no rule of its own. Asked for another
    /// reason (a hook, a safety check), it is asked again.
    pub(super) fn ours(request: &Value) -> bool {
        let tool = request["tool_name"].as_str().unwrap_or_default();
        let named = tool.strip_prefix(MCP).and_then(|rest| rest.split_once("__")).is_some_and(|(server, name)| !server.is_empty() && !name.is_empty());
        let by_rule = request["decision_reason_type"].as_str() == Some(RULE);
        named && by_rule && request["permission_suggestions"].as_array().is_none_or(|s| s.is_empty())
    }

    /// The user allowed `tool` for the rest of the session.
    pub(super) fn allow(&mut self, tool: &str) {
        tracing::info!(tool, "claude: allowed for the session, kept by NovaOS");
        self.tools.insert(tool.to_string());
    }

    /// Whether a call of `tool` is already allowed.
    pub(super) fn allowed(&self, tool: &str) -> bool {
        self.tools.contains(tool)
    }

    /// The user wants to be asked again: nothing stays allowed.
    pub(super) fn revoke(&mut self) {
        self.tools.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_an_mcp_tool_asked_about_by_a_rule_with_no_suggestion_is_kept_here() {
        let asked = |tool: &str| json!({ "tool_name": tool, "decision_reason_type": "rule" });
        let kb = "mcp__claude_ai_demo-knowledge__add_text";
        assert!(Grants::ours(&asked(kb)));
        let mut empty = asked(kb);
        empty["permission_suggestions"] = json!([]);
        assert!(Grants::ours(&empty));
        let mut own = asked(kb);
        own["permission_suggestions"] = json!([{ "type": "addRules", "destination": "session" }]);
        assert!(!Grants::ours(&own), "the CLI keeps its own");
        assert!(!Grants::ours(&json!({ "tool_name": kb })), "no reason told");
        assert!(!Grants::ours(&json!({ "tool_name": kb, "decision_reason_type": "hook" })), "a hook asks each time");
        for tool in ["Bash", "Edit", "mcp__", "mcp__server", "mcp____tool"] {
            assert!(!Grants::ours(&asked(tool)), "{tool}");
        }
    }

    #[test]
    fn a_grant_is_for_one_tool_of_one_server_until_revoked() {
        let mut g = Grants::default();
        g.allow("mcp__claude_ai_demo-knowledge__add_text");
        assert!(g.allowed("mcp__claude_ai_demo-knowledge__add_text"));
        assert!(!g.allowed("mcp__claude_ai_demo-knowledge__delete_document"), "another tool of the server");
        assert!(!g.allowed("mcp__claude_ai_other-knowledge__add_text"), "the same tool of another server");
        g.revoke();
        assert!(!g.allowed("mcp__claude_ai_demo-knowledge__add_text"));
    }
}
