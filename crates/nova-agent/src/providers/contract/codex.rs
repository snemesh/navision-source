// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `codex app-server` as 0.164 answers: JSON-RPC by lines; a thread to
//! resume whose rollout is gone is refused with «no rollout found for
//! thread id …» (-32600, `thread_store_resume_read_error`).

use super::{FakeCli, Mood};
use serde_json::{json, Value};

#[derive(Default)]
pub(super) struct Cli {
    /// Openings not answered while silent.
    held: Vec<Value>,
    ran: Vec<String>,
    turns: u64,
}

fn ok(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn refused(id: &Value, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32600, "message": message } })
}

impl Cli {
    fn opened(line: &Value) -> Value {
        let thread = line["params"]["threadId"].as_str().unwrap_or("th-new");
        ok(&line["id"], json!({ "thread": { "id": thread }, "model": "m", "cwd": "/tmp/contract" }))
    }
}

impl FakeCli for Cli {
    fn answer(&mut self, line: &Value, mood: Mood) -> Vec<Value> {
        let id = &line["id"];
        match (line["method"].as_str().unwrap_or_default(), mood) {
            ("initialize", Mood::RefuseHandshake) => vec![refused(id, "unsupported client version")],
            ("initialize", _) => vec![ok(id, json!({}))],
            ("thread/start" | "thread/resume", Mood::Silent) => {
                self.held.push(line.clone());
                Vec::new()
            }
            ("thread/resume", Mood::Gone) => {
                let thread = line["params"]["threadId"].as_str().unwrap_or_default();
                vec![refused(id, &format!("no rollout found for thread id {thread}"))]
            }
            ("thread/start" | "thread/resume", Mood::RefuseOpen) => vec![refused(id, "model is not supported when using Codex with a ChatGPT account")],
            ("thread/start" | "thread/resume", _) => vec![Self::opened(line)],
            ("turn/start", _) => {
                self.turns += 1;
                self.ran.push(line["params"]["input"][0]["text"].as_str().unwrap_or_default().to_string());
                let (thread, turn) = (line["params"]["threadId"].clone(), format!("t{}", self.turns));
                vec![
                    ok(id, json!({ "turn": { "id": turn } })),
                    json!({ "method": "turn/started", "params": { "threadId": thread, "turn": { "id": turn } } }),
                    json!({ "method": "item/agentMessage/delta", "params": { "threadId": thread, "itemId": "i", "delta": "ok" } }),
                    json!({ "method": "turn/completed", "params": { "threadId": thread, "turn": { "id": turn, "status": "completed" } } }),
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
