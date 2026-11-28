// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An agent of the Agent Client Protocol as the spec has it: a session it
//! does not have is refused with -32002 «Resource not found» (OpenCode
//! says -32602 «session not found»), a sign-in it wants with -32000.

use super::{FakeCli, Mood};
use crate::providers::{
    acp::{AcpAgent, AgentSpec},
    CliAdapter,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

/// The ACP adapter, as an entry of `agents.json` makes it.
pub(super) fn adapter() -> &'static dyn CliAdapter {
    static AGENT: OnceLock<AcpAgent> = OnceLock::new();
    AGENT.get_or_init(|| AcpAgent::new(AgentSpec { id: "acp-fake".into(), command: "acp-fake".into(), ..AgentSpec::default() }))
}

#[derive(Default)]
pub(super) struct Cli {
    /// Openings not answered while silent.
    held: Vec<Value>,
    ran: Vec<String>,
}

fn ok(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn refused(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

impl Cli {
    fn opened(line: &Value) -> Value {
        match line["method"].as_str() {
            Some("session/new") => ok(&line["id"], json!({ "sessionId": "s-new" })),
            _ => ok(&line["id"], json!({})),
        }
    }
}

impl FakeCli for Cli {
    fn answer(&mut self, line: &Value, mood: Mood) -> Vec<Value> {
        let id = &line["id"];
        match (line["method"].as_str().unwrap_or_default(), mood) {
            ("initialize", Mood::RefuseHandshake) => vec![refused(id, -32603, "unsupported protocol version")],
            ("initialize", _) => vec![ok(id, json!({ "protocolVersion": 1, "agentCapabilities": { "loadSession": true } }))],
            ("session/new" | "session/load" | "session/resume", Mood::Silent) => {
                self.held.push(line.clone());
                Vec::new()
            }
            ("session/load" | "session/resume", Mood::Gone) => vec![refused(id, -32002, "Resource not found")],
            ("session/new" | "session/load" | "session/resume", Mood::RefuseOpen) => vec![refused(id, -32000, "Authentication required")],
            ("session/new" | "session/load" | "session/resume", _) => vec![Self::opened(line)],
            ("session/prompt", _) => {
                let blocks = line["params"]["prompt"].as_array().cloned().unwrap_or_default();
                let text = blocks.iter().rev().find_map(|b| b["text"].as_str()).unwrap_or_default();
                self.ran.push(text.to_string());
                let session = &line["params"]["sessionId"];
                let chunk = json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "ok" } });
                vec![
                    json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": session, "update": chunk } }),
                    ok(id, json!({ "stopReason": "end_turn" })),
                ]
            }
            (method, _) if !id.is_null() && !method.is_empty() => vec![ok(id, json!({}))],
            _ => Vec::new(),
        }
    }

    fn release(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.held).iter().map(Self::opened).collect()
    }

    fn ran(&self) -> Vec<String> {
        self.ran.clone()
    }
}
