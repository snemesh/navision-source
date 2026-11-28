// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Codex asking to run NovaOS's catalog's `call_tool`
//! ([`crate::tool_catalog`]): asked, allowed and kept for the session as
//! the tool it runs. «For the session» is kept here, by that tool: Codex's
//! own `persist` would let the catalog's door run every tool unasked. Only
//! nova's `call_tool` is the door; one naming no tool is allowed once at
//! most and never kept (#1722).

use crate::{
    event::Decision,
    tool_catalog::{self, Asked},
};
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Through {
    /// Our approval id → (server, the tool `call_tool` runs; `None`: it
    /// names none, nothing to keep).
    asked: HashMap<String, (String, Option<String>)>,
    /// Tools run through `call_tool` the user allowed for the session.
    kept: Vec<(String, String)>,
}

impl Through {
    /// The tool and arguments a call of `tool` of `server` runs, and what
    /// it is: through the catalog, the one it names.
    pub(super) fn of(server: &str, tool: String, params: &Value) -> (String, Value, Asked) {
        match tool_catalog::asked(server, &tool, params) {
            Asked::Runs { tool: inner, args } => (inner.clone(), args.clone(), Asked::Runs { tool: inner, args }),
            asked => (tool, params.clone(), asked),
        }
    }

    /// Whether the user allowed `tool` of `server` for the session.
    pub(super) fn kept(&self, server: &str, tool: &str) -> bool {
        self.kept.iter().any(|(s, t)| s == server && t == tool)
    }

    /// Approval `id` asks about a call of `server`'s door, running `asked`.
    pub(super) fn asking(&mut self, id: &str, server: &str, asked: &Asked) {
        self.asked.insert(id.to_string(), (server.to_string(), asked.runs().map(String::from)));
    }

    /// The elicitation's result for approval `id` when it was one of ours.
    pub(super) fn answer(&mut self, id: &str, decision: Decision) -> Option<Value> {
        let (server, tool) = self.asked.remove(id)?;
        Some(match decision {
            Decision::Allow => json!({ "action": "accept" }),
            Decision::AllowSession => {
                self.kept.extend(tool.map(|t| (server, t)));
                json!({ "action": "accept" })
            }
            Decision::Deny => json!({ "action": "decline" }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowed_for_the_session_is_that_tool_alone_and_never_codexs_rule() {
        let mut t = Through::default();
        let (tool, args, asked) = Through::of("nova", "call_tool".into(), &json!({ "name": "run", "arguments": { "command": "x" } }));
        assert_eq!((tool.as_str(), args), ("run", json!({ "command": "x" })));
        assert!(asked.door());
        assert!(!Through::of("nova", "windows".into(), &json!({})).2.door());
        t.asking("codex-7", "nova", &asked);
        assert_eq!(t.answer("codex-7", Decision::AllowSession), Some(json!({ "action": "accept" })), "no persist");
        assert!(t.kept("nova", "run") && !t.kept("nova", "close_window"));
        assert_eq!(t.answer("codex-7", Decision::Allow), None, "answered once");
        t.asking("codex-8", "nova", &Through::of("nova", "call_tool".into(), &json!({ "name": "close_window" })).2);
        assert_eq!(t.answer("codex-8", Decision::Deny), Some(json!({ "action": "decline" })));
    }

    #[test]
    fn a_door_naming_no_tool_keeps_nothing_and_a_gateways_call_tool_is_itself() {
        let mut t = Through::default();
        let (tool, _, asked) = Through::of("nova", "call_tool".into(), &json!({ "arguments": {} }));
        assert_eq!((tool.as_str(), &asked), ("call_tool", &Asked::Unnamed));
        t.asking("codex-9", "nova", &asked);
        assert_eq!(t.answer("codex-9", Decision::AllowSession), Some(json!({ "action": "accept" })), "no persist either");
        assert!(!t.kept("nova", "") && !t.kept("nova", "call_tool"), "nothing kept");
        let (tool, args, asked) = Through::of("gw", "call_tool".into(), &json!({ "name": "close_window" }));
        assert_eq!((tool.as_str(), args, asked), ("call_tool", json!({ "name": "close_window" }), Asked::Tool));
    }
}
