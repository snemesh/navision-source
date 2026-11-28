// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Claude Code in stream-json, as 2.1 writes it: no opening of its own
//! (the session opens with the first message), a resume it cannot do is a
//! `result` naming the session, a sign-in it lacks fails each turn.

use super::{FakeCli, Mood};
use serde_json::{json, Value};

pub(super) struct Cli {
    /// Messages not answered while silent.
    held: Vec<String>,
    ran: Vec<String>,
    /// The session it goes on with, once one is open.
    session: Option<String>,
}

fn result(subtype: &str, is_error: bool, extra: Value) -> Value {
    let mut r = json!({ "type": "result", "subtype": subtype, "is_error": is_error, "session_id": "s" });
    r.as_object_mut().into_iter().for_each(|o| o.extend(extra.as_object().cloned().unwrap_or_default()));
    r
}

impl Cli {
    /// Claude Code started with `--resume` of `resume`.
    pub(super) fn new(resume: Option<String>) -> Cli {
        Cli { held: Vec::new(), ran: Vec::new(), session: resume }
    }

    /// A turn of `text`, answered.
    fn turn(&mut self, text: &str) -> Vec<Value> {
        self.ran.push(text.to_string());
        let session = self.session.get_or_insert_with(|| "s-new".into()).clone();
        let delta = json!({ "type": "text_delta", "text": "ok" });
        vec![
            json!({ "type": "system", "subtype": "init", "session_id": session, "model": "m", "cwd": "/tmp/contract" }),
            json!({ "type": "stream_event", "api_message_id": "a", "event": { "type": "content_block_delta", "index": 0, "delta": delta } }),
            result("success", false, json!({ "result": "ok" })),
        ]
    }
}

impl FakeCli for Cli {
    fn answer(&mut self, line: &Value, mood: Mood) -> Vec<Value> {
        match (line["type"].as_str(), line["request"]["subtype"].as_str()) {
            (Some("control_request"), Some("initialize")) if mood == Mood::RefuseHandshake => {
                vec![json!({ "type": "control_response", "response": { "subtype": "error", "request_id": line["request_id"], "error": "bad version" } })]
            }
            (Some("control_request"), Some("interrupt")) => {
                let ok = json!({ "type": "control_response", "response": { "subtype": "success", "request_id": line["request_id"] } });
                // A message it had not begun is ended as a stopped turn.
                match std::mem::take(&mut self.held).is_empty() {
                    true => vec![ok],
                    false => vec![ok, result("error_during_execution", true, json!({}))],
                }
            }
            (Some("control_request"), _) => {
                vec![json!({ "type": "control_response", "response": { "subtype": "success", "request_id": line["request_id"], "response": {} } })]
            }
            (Some("user"), _) => {
                let text = line["message"]["content"].as_str().unwrap_or_default().to_string();
                match mood {
                    Mood::Silent => {
                        self.held.push(text);
                        Vec::new()
                    }
                    Mood::Gone => {
                        let gone = self.session.clone().unwrap_or_default();
                        let errors = [format!("No conversation found with session ID: {gone}")];
                        vec![result("error_during_execution", true, json!({ "num_turns": 0, "errors": errors }))]
                    }
                    Mood::RefuseOpen => {
                        self.ran.push(text);
                        vec![result("success", true, json!({ "result": "Invalid API key · Please run /login" }))]
                    }
                    Mood::Fine | Mood::RefuseHandshake => self.turn(&text),
                }
            }
            _ => Vec::new(),
        }
    }

    fn release(&mut self) -> Vec<Value> {
        let held = std::mem::take(&mut self.held);
        held.iter().flat_map(|text| self.turn(text)).collect()
    }

    fn ran(&self) -> Vec<String> {
        self.ran.clone()
    }
}
