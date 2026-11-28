// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Requests of the agent to NovaOS: `session/request_permission`, answered
//! at once where the mode or the allowed MCP tools say, else an
//! [`Event::Approval`]; anything else (file system, terminal: NovaOS offers
//! neither) is refused. A call through nova's catalog is asked about,
//! allowed and kept as the tool it runs ([`super::grant`]).

use super::{grant, AcpProtocol};
use crate::{
    event::{Approval, Decision, Event},
    providers::acp::{
        modes,
        wire::{names_mcp_tool, selected},
    },
    tool_catalog::{self, Asked},
    Step,
};
use serde_json::{json, Value};

impl AcpProtocol {
    pub(super) fn server_request(&mut self, msg: &Value, step: &mut Step) {
        if msg["method"] != "session/request_permission" {
            step.replies.push(json!({ "jsonrpc": "2.0", "id": msg["id"], "error": { "code": -32601, "message": "not supported by NovaOS" } }).to_string());
            return;
        }
        let p = &msg["params"];
        let options = p["options"].as_array().cloned().unwrap_or_default();
        let asking = self.calls.asked(&p["toolCall"]);
        let listed = match &asking.door {
            Asked::Runs { tool, .. } => {
                self.kept.has(tool) || self.allowed.iter().any(|(server, t)| server == tool_catalog::SERVER && t == tool)
            }
            Asked::Unnamed => false,
            Asked::Tool => self.allowed.iter().any(|(server, tool)| asking.names.iter().any(|n| names_mcp_tool(n, server, tool))),
        };
        let answer = if listed { modes::Answer::Allow } else { modes::answer(self.autonomy, self.read_only, &asking.kind) };
        match answer {
            modes::Answer::Allow => step.replies.push(selected(&msg["id"], &options, grant::kinds(Decision::Allow, &asking.door, &options))),
            modes::Answer::Deny => step.replies.push(selected(&msg["id"], &options, grant::kinds(Decision::Deny, &asking.door, &options))),
            modes::Answer::Ask => {
                if self.turn.is_some() {
                    self.announce(&mut step.events);
                }
                let id = format!("acp-{}", msg["id"]);
                self.approvals.insert(id.clone(), (msg["id"].clone(), options, asking.door));
                step.events.push(Event::Approval(Approval { id, tool: asking.tool, reason: None }));
            }
        }
    }
}
