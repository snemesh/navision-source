// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which of an ACP agent's permission options NovaOS picks, and what
//! «Для этой команды» keeps here instead of in the agent.
//!
//! An agent keeps `allow_always` by the name it asked with: goose 1.56
//! writes it to its `permission.yaml` for good (`config/permission.rs`),
//! OpenCode 1.19 approves that permission for the rest of its process. For
//! nova's catalog door that name is `call_tool`, the way to every NovaOS
//! tool, so an answer about a door call is never one it keeps: «for the
//! session» is kept here by the tool the door runs ([`Kept`]), as Codex's
//! `through.rs` and Claude's `grants.rs` keep theirs (#1715).
//!
//! An agent that offers more than one `allow_always` keeps them for scopes
//! the client cannot tell apart (ACP's `PermissionOptionKind` has no scope):
//! Gemini CLI's first is «all tools of the server for this session», Qwen
//! Code's «always in this project». There «for the session» is answered
//! once, as at the door, and nothing is given to keep.

use crate::{event::Decision, tool_catalog::Asked};
use serde_json::Value;

/// The option kinds to pick from among `options`, the first one offered
/// wins; none of them offered: the request is answered cancelled, nothing runs.
pub(super) fn kinds(decision: Decision, asked: &Asked, options: &[Value]) -> &'static [&'static str] {
    let many = |kind: &str| options.iter().filter(|o| o["kind"] == kind).count() > 1;
    let narrow = asked.door() || many("allow_always") || many("reject_always");
    match (decision, narrow) {
        (Decision::Allow, false) => &["allow_once", "allow_always"],
        (Decision::AllowSession, false) => &["allow_always", "allow_once"],
        (Decision::Deny, false) => &["reject_once", "reject_always"],
        // The door, or scopes unknown: never an answer the agent would keep.
        (Decision::Allow | Decision::AllowSession, true) => &["allow_once"],
        (Decision::Deny, true) => &["reject_once"],
    }
}

/// Tools of nova run through the door that the user allowed for the
/// session, by their own names; as long as the protocol lives (the CLI's
/// process).
#[derive(Default)]
pub(super) struct Kept(Vec<String>);

impl Kept {
    /// The user answered `decision` about `asked`.
    pub(super) fn answered(&mut self, decision: Decision, asked: &Asked) {
        if let (Decision::AllowSession, Some(tool)) = (decision, asked.runs()) {
            if !self.has(tool) {
                tracing::info!(tool, "acp: allowed for the session through the catalog, kept by NovaOS");
                self.0.push(tool.to_string());
            }
        }
    }

    /// Whether `tool` run through the door is allowed for the session.
    pub(super) fn has(&self, tool: &str) -> bool {
        self.0.iter().any(|t| t == tool)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_door_is_never_answered_with_what_the_agent_keeps() {
        let runs = Asked::Runs { tool: "close_window".into(), args: json!({}) };
        let one = [json!({ "kind": "allow_once" }), json!({ "kind": "allow_always" }), json!({ "kind": "reject_once" })];
        for decision in [Decision::Allow, Decision::AllowSession, Decision::Deny] {
            for asked in [&runs, &Asked::Unnamed] {
                assert!(!kinds(decision, asked, &one).iter().any(|k| k.ends_with("_always")), "{decision:?} {asked:?}");
            }
        }
        assert_eq!(kinds(Decision::AllowSession, &Asked::Tool, &one)[0], "allow_always", "another tool: as the card showed it");
        // Gemini CLI's and Qwen Code's scopes of «always»: not ours to pick.
        let many = [json!({ "kind": "allow_always" }), json!({ "kind": "allow_always" }), json!({ "kind": "allow_once" })];
        assert_eq!(kinds(Decision::AllowSession, &Asked::Tool, &many), ["allow_once"]);
        assert_eq!(kinds(Decision::Allow, &Asked::Tool, &many), ["allow_once"]);
        let mut kept = Kept::default();
        kept.answered(Decision::Allow, &runs);
        kept.answered(Decision::AllowSession, &Asked::Unnamed);
        assert!(!kept.has("close_window") && !kept.has("call_tool") && !kept.has(""));
        kept.answered(Decision::AllowSession, &runs);
        kept.answered(Decision::AllowSession, &runs);
        assert!(kept.has("close_window") && !kept.has("run"));
        assert_eq!(kept.0.len(), 1);
    }
}
