// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Claude Code's session file read back: a line per entry, the agent's
//! message split into a line per block (`text`, `thinking`, `tool_use`,
//! the same `message.id`), the tools' results in `user` entries.
//!
//! Tool calls and their results go through [`ClaudeProtocol`], as when the
//! CLI streams them: the same cards, edits with their hunks, the plan from
//! `TodoWrite` and the task tools. Its text and thoughts come whole here
//! (the stream gives them in pieces). A subagent's work is in files of its
//! own and stays there; a subagent's entry kept beside the session
//! (`isSidechain`) is skipped.

use super::{users_words, Transcript};
use crate::{
    history::{read, time},
    providers::claude::ClaudeProtocol,
    Event, Protocol,
};
use serde_json::Value;

/// The session in `reader`, a JSON line per entry.
pub fn transcript(reader: impl std::io::Read) -> Transcript {
    let mut out = Transcript::default();
    let mut protocol = ClaudeProtocol::new();
    for line in read::stream(reader) {
        let Ok(entry) = serde_json::from_str::<Value>(&line) else { continue };
        if entry["isSidechain"].as_bool() == Some(true) {
            continue;
        }
        let at = entry["timestamp"].as_str().and_then(time::parse).unwrap_or(0);
        let content = &entry["message"]["content"];
        match entry["type"].as_str() {
            Some("user") => {
                if let Some(text) = said(&entry) {
                    out.user(at, &text);
                } else if has(content, "tool_result") {
                    tools(&mut protocol, &line, at, &mut out);
                }
            }
            Some("assistant") => {
                let id = entry["message"]["id"].as_str().or(entry["uuid"].as_str()).unwrap_or("").to_string();
                for block in content.as_array().into_iter().flatten() {
                    let text = |key: &str| block[key].as_str().unwrap_or("").to_string();
                    match block["type"].as_str() {
                        Some("text") if !text("text").trim().is_empty() => out.agent(at, Event::Text { id: id.clone(), delta: text("text") }),
                        Some("thinking") if !text("thinking").trim().is_empty() => out.agent(at, Event::Thinking { id: id.clone(), delta: text("thinking") }),
                        _ => {}
                    }
                }
                if has(content, "tool_use") {
                    tools(&mut protocol, &line, at, &mut out);
                }
            }
            _ => {}
        }
    }
    out
}

/// The tool calls or results of `line`, as the CLI's stream reads them.
fn tools(protocol: &mut ClaudeProtocol, line: &str, at: i64, out: &mut Transcript) {
    for event in protocol.read(line).events {
        if matches!(event, Event::ToolStarted { .. } | Event::ToolFinished { .. } | Event::Plan { .. }) {
            out.agent(at, event);
        }
    }
}

fn has(content: &Value, kind: &str) -> bool {
    content.as_array().is_some_and(|blocks| blocks.iter().any(|b| b["type"].as_str() == Some(kind)))
}

/// What the user typed in a `user` entry: none for the CLI's notes, a
/// compacted summary, a tool's result.
fn said(entry: &Value) -> Option<String> {
    if entry["isMeta"].as_bool() == Some(true) || entry["isCompactSummary"].as_bool() == Some(true) {
        return None;
    }
    let text = match &entry["message"]["content"] {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks.iter().filter(|b| b["type"].as_str() == Some("text")).filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => return None,
    };
    users_words(&text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{wire::Item, Tool};

    #[test]
    fn a_session_reads_as_the_chat_drew_it() {
        let file = [
            r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-10-25T18:01:07Z"}"#,
            r#"{"type":"user","isMeta":true,"message":{"content":[{"type":"text","text":"Base directory for this skill"}]},"timestamp":"2026-10-25T18:01:07Z"}"#,
            r#"{"type":"user","message":{"role":"user","content":"Почини вход"},"timestamp":"2026-10-25T18:01:08Z"}"#,
            r#"{"type":"assistant","message":{"id":"m1","content":[{"type":"thinking","thinking":"Смотрю","signature":"s"}]},"timestamp":"2026-10-25T18:01:09Z"}"#,
            r#"{"type":"assistant","message":{"id":"m1","content":[{"type":"thinking","thinking":"","signature":"s"}]}}"#,
            r#"{"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}]},"timestamp":"2026-10-25T18:01:10Z"}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"a.rs"}]},"timestamp":"2026-10-25T18:01:11Z"}"#,
            r#"{"type":"assistant","isSidechain":true,"message":{"id":"x","content":[{"type":"text","text":"чужое"}]}}"#,
            "{broken",
            "\u{fffd}",
            r#"{"type":"assistant","message":{"id":"m2","content":[{"type":"text","text":"Готово"}]},"timestamp":"2026-10-25T18:01:12Z"}"#,
            r#"{"type":"user","message":{"content":"<system-reminder>заметка</system-reminder>"}}"#,
            r#"{"type":"custom-title","customTitle":"Вход"}"#,
        ]
        .join("\n");
        // #493: a line that is no UTF-8 is passed over, not the end of the session.
        let (before, after) = file.split_once('\u{fffd}').unwrap();
        let file = [before.as_bytes(), b"\xff\xfe", after.as_bytes()].concat();
        let items = transcript(&file[..]).finish();
        let at = time::parse("2026-10-25T18:01:08Z").unwrap();
        assert_eq!(items[0], (at, Item::user("Почини вход")));
        let events: Vec<&Event> = items[1..].iter().map(|(_, i)| match i {
            Item::Agent { event } => event,
            other => panic!("{other:?}"),
        }).collect();
        assert!(matches!(events[0], Event::Thinking { id, delta } if id == "m1" && delta == "Смотрю"), "an empty thought is not drawn");
        assert!(matches!(events[1], Event::ToolStarted { id, tool: Tool::Command { command, .. } } if id == "t1" && command == "ls"));
        assert!(matches!(events[2], Event::ToolFinished { id, ok: true, output } if id == "t1" && output == "a.rs"));
        assert!(matches!(events[3], Event::Text { id, delta } if id == "m2" && delta == "Готово"));
        assert!(matches!(events[4], Event::TurnFinished { ok: true, .. }));
        assert_eq!(events.len(), 5, "no subagent's text, no note of the CLI: {events:?}");
    }

    #[test]
    fn the_plan_is_the_plan_not_a_card() {
        let file = [
            r#"{"type":"user","message":{"content":[{"type":"text","text":"План"},{"type":"image","source":{}}]}}"#,
            r#"{"type":"assistant","message":{"id":"m","content":[{"type":"tool_use","id":"p","name":"TodoWrite","input":{"todos":[{"content":"Шаг","status":"pending","activeForm":"Шаг"}]}}]}}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"p","content":"Todos have been modified"}]}}"#,
        ]
        .join("\n");
        let items = transcript(file.as_bytes()).finish();
        assert_eq!(items[0].1, Item::user("План"));
        assert!(matches!(&items[1].1, Item::Agent { event: Event::Plan { items } } if items.len() == 1));
        assert_eq!(items.len(), 3, "the plan's result is no card: {items:?}");
    }
}
