// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What Claude Code's subagents do, as [`Event::Sub`]s of the call that
//! started them. Their messages are the main agent's kinds (`assistant`,
//! `user`) with `parent_tool_use_id` set to that call; their text and
//! thinking come only with `--forward-subagent-text`, whole (no partial
//! `stream_event`s), and their first `user` message is the prompt the
//! call already shows.

use super::protocol::tool;
use crate::event::Event;
use serde_json::Value;

/// The events of subagent message `msg`, each wrapped in its `parent`.
pub(super) fn read(msg: &Value, parent: &str) -> Vec<Event> {
    let mut events = Vec::new();
    let blocks = msg["message"]["content"].as_array().map(Vec::as_slice).unwrap_or_default();
    let message = msg["message"]["id"].as_str().or(msg["uuid"].as_str()).unwrap_or("");
    match msg["type"].as_str() {
        Some("assistant") => {
            for (i, block) in blocks.iter().enumerate() {
                match block["type"].as_str() {
                    Some("text") => {
                        let text = block["text"].as_str().unwrap_or("");
                        if !text.trim().is_empty() {
                            events.push(Event::Text { id: format!("{message}:{i}"), delta: text.into() });
                        }
                    }
                    Some("tool_use") => {
                        let (id, name) = (block["id"].as_str().unwrap_or(""), block["name"].as_str().unwrap_or(""));
                        events.push(Event::ToolStarted { id: id.into(), tool: tool(name, &block["input"]) });
                    }
                    _ => {}
                }
            }
        }
        Some("user") => {
            for block in blocks.iter().filter(|b| b["type"].as_str() == Some("tool_result")) {
                let (ok, output) = super::tool_result::ended(block);
                events.push(Event::ToolFinished { id: block["tool_use_id"].as_str().unwrap_or("").into(), ok, output });
            }
        }
        _ => {}
    }
    events.into_iter().map(|event| Event::Sub { parent: parent.into(), event: Box::new(event) }).collect()
}
