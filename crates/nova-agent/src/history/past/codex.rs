// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Codex's session file read back: its `response_item` lines are the
//! conversation as the model saw it — `message` of the user or the
//! assistant, `reasoning` with its summary, a tool call (`function_call`
//! with JSON `arguments`, `custom_tool_call` with free `input`) and its
//! output (`…_output`, by `call_id`). The rest (`event_msg`, the turn's
//! context, token counts) repeats what these say or is not for the chat.
//! The user's messages that are context the CLI put in
//! (`<environment_context>`, instructions) are not theirs.

use super::{users_words, Transcript};
use crate::{
    history::{codex::agents_md, read, time},
    Event, Tool,
};
use serde_json::Value;

/// The session in `reader`, a JSON line per item.
pub fn transcript(reader: impl std::io::Read) -> Transcript {
    let mut out = Transcript::default();
    for line in read::stream(reader) {
        let Ok(entry) = serde_json::from_str::<Value>(&line) else { continue };
        if entry["type"].as_str() != Some("response_item") {
            continue;
        }
        let at = entry["timestamp"].as_str().and_then(time::parse).unwrap_or(0);
        let item = &entry["payload"];
        let s = |key: &str| item[key].as_str().unwrap_or("").to_string();
        match item["type"].as_str() {
            Some("message") => {
                let text = texts(&item["content"]);
                match item["role"].as_str() {
                    Some("user") if !agents_md(&text) => {
                        if let Some(words) = users_words(&text) {
                            out.user(at, &words);
                        }
                    }
                    Some("assistant") if !text.trim().is_empty() => out.agent(at, Event::Text { id: s("id"), delta: text }),
                    _ => {}
                }
            }
            Some("reasoning") => {
                let text = texts(&item["summary"]);
                if !text.trim().is_empty() {
                    out.agent(at, Event::Thinking { id: s("id"), delta: text });
                }
            }
            Some("function_call") => {
                let input = serde_json::from_str(&s("arguments")).unwrap_or(Value::String(s("arguments")));
                out.agent(at, Event::ToolStarted { id: s("call_id"), tool: tool(&s("name"), input) });
            }
            Some("custom_tool_call") => out.agent(at, Event::ToolStarted { id: s("call_id"), tool: tool(&s("name"), Value::String(s("input"))) }),
            Some("function_call_output" | "custom_tool_call_output") => {
                let (ok, output) = output(&item["output"]);
                out.agent(at, Event::ToolFinished { id: s("call_id"), ok, output });
            }
            _ => {}
        }
    }
    out
}

/// Whether a tool's call went well, and what it printed. Codex writes it
/// several ways: `{content, success}`; JSON in a string with
/// `metadata.exit_code` (older shells); a text whose header says `Exit code:
/// N` or `Process exited with code N` before `Output:`; content parts.
fn output(raw: &Value) -> (bool, String) {
    match raw {
        Value::String(text) => {
            if let Ok(Value::Object(o)) = serde_json::from_str::<Value>(text) {
                if let Some(code) = o.get("metadata").and_then(|m| m.get("exit_code")).and_then(Value::as_i64) {
                    return failed(code, o.get("output").and_then(Value::as_str).unwrap_or(""));
                }
            }
            match exit_code(text) {
                Some(code) if code != 0 => failed(code, text.split_once("\nOutput:\n").map_or(text.as_str(), |(_, out)| out)),
                _ => (true, text.clone()),
            }
        }
        Value::Object(o) => (o.get("success").and_then(Value::as_bool) != Some(false), o.get("content").and_then(Value::as_str).unwrap_or("").to_string()),
        other => (true, texts(other)),
    }
}

/// A command's end by its exit code: a failed one's output in the shared
/// shape (`tool_failure`), its code first.
fn failed(code: i64, output: &str) -> (bool, String) {
    match code {
        0 => (true, output.to_string()),
        code => (false, crate::tool_failure::with_exit_code(code, output)),
    }
}

/// The exit code a command's output says in its header, the lines before
/// `Output:`.
fn exit_code(text: &str) -> Option<i64> {
    text.lines().take_while(|l| *l != "Output:").find_map(|l| l.strip_prefix("Exit code: ").or_else(|| l.strip_prefix("Process exited with code ")))?.trim().parse().ok()
}

/// The texts of a list of content parts (`input_text`, `output_text`,
/// a reasoning summary's `summary_text`), a line between them.
fn texts(parts: &Value) -> String {
    parts.as_array().into_iter().flatten().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n")
}

/// The card of a call of Codex's tool `name`: a shell command, a patch,
/// else its name and input.
fn tool(name: &str, input: Value) -> Tool {
    match name {
        "shell" | "exec_command" | "local_shell" => {
            let command = match input.get("cmd").or(input.get("command")) {
                Some(Value::Array(argv)) => argv.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "),
                Some(Value::String(cmd)) => cmd.clone(),
                _ => String::new(),
            };
            Tool::Command { command, cwd: input.get("workdir").and_then(Value::as_str).map(String::from) }
        }
        "apply_patch" => {
            let patch = input.as_str().or(input.get("input").and_then(Value::as_str)).unwrap_or("");
            let files: Vec<&str> = patch.lines().filter_map(|l| ["*** Update File: ", "*** Add File: ", "*** Delete File: "].iter().find_map(|p| l.strip_prefix(p))).collect();
            Tool::Edit { path: files.join(", "), diff: None, files: Vec::new() }
        }
        _ => Tool::Other { name: name.into(), input },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Item;

    #[test]
    fn a_thread_reads_as_the_chat_drew_it() {
        let file = [
            r#"{"timestamp":"2026-10-27T14:06:30Z","type":"session_meta","payload":{"id":"x","cwd":"/p"}}"#,
            r#"{"timestamp":"2026-10-27T14:06:32Z","type":"response_item","payload":{"type":"message","role":"developer","content":[{"type":"input_text","text":"You are Codex"}]}}"#,
            r#"{"timestamp":"2026-10-27T14:06:32Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>…"}]}}"#,
            r##"{"timestamp":"2026-10-27T14:06:32Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"# AGENTS.md instructions for /p\n\nПиши по-русски"}]}}"##,
            r#"{"timestamp":"2026-10-27T14:06:33Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Добавь sub"}]}}"#,
            r#"{"timestamp":"2026-10-27T14:06:33Z","type":"event_msg","payload":{"type":"user_message","message":"Добавь sub"}}"#,
            r#"{"timestamp":"2026-10-27T14:06:34Z","type":"response_item","payload":{"type":"reasoning","id":"r","summary":[{"type":"summary_text","text":"Думаю"}]}}"#,
            r#"{"timestamp":"2026-10-27T14:06:34Z","type":"response_item","payload":{"type":"function_call","name":"exec_command","arguments":"{\"cmd\":\"cat calc.py\"}","call_id":"c1"}}"#,
            r#"{"timestamp":"2026-10-27T14:06:35Z","type":"response_item","payload":{"type":"function_call_output","call_id":"c1","output":"def add"}}"#,
            r#"{"timestamp":"2026-10-27T14:06:36Z","type":"response_item","payload":{"type":"custom_tool_call","name":"apply_patch","input":"*** Begin Patch\n*** Update File: calc.py\n@@","call_id":"c2"}}"#,
            r#"{"timestamp":"2026-10-27T14:06:37Z","type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"c2","output":[{"type":"input_text","text":"Done"}]}}"#,
            r#"{"timestamp":"2026-10-27T14:06:38Z","type":"response_item","payload":{"type":"message","role":"assistant","id":"m","content":[{"type":"output_text","text":"Добавил"}]}}"#,
        ]
        .join("\n");
        let items = transcript(file.as_bytes()).finish();
        assert_eq!(items[0].1, Item::user("Добавь sub"), "the CLI's context and AGENTS.md (#493) are not the user's");
        let events: Vec<&Event> = items[1..].iter().map(|(_, i)| match i {
            Item::Agent { event } => event,
            other => panic!("{other:?}"),
        }).collect();
        assert!(matches!(events[0], Event::Thinking { delta, .. } if delta == "Думаю"));
        assert!(matches!(events[1], Event::ToolStarted { id, tool: Tool::Command { command, .. } } if id == "c1" && command == "cat calc.py"));
        assert!(matches!(events[2], Event::ToolFinished { output, .. } if output == "def add"));
        assert!(matches!(events[3], Event::ToolStarted { tool: Tool::Edit { path, .. }, .. } if path == "calc.py"));
        assert!(matches!(events[4], Event::ToolFinished { output, .. } if output == "Done"));
        assert!(matches!(events[5], Event::Text { delta, .. } if delta == "Добавил"));
        assert!(matches!(events[6], Event::TurnFinished { .. }));
        assert_eq!(events.len(), 7);
    }

    #[test]
    fn a_failed_command_reads_as_failed() {
        let ok = |raw: Value| output(&raw).0;
        assert!(!ok(Value::String("Exit code: 1\nWall time: 0.1 seconds\nOutput:\nno such file".into())), "#493");
        assert!(!ok(Value::String("Chunk ID: a\nWall time: 0.1 seconds\nProcess exited with code 2\nOutput:\n".into())));
        assert!(ok(Value::String("Exit code: 0\nOutput:\nExit code: 1".into())), "only the header counts");
        assert_eq!(output(&serde_json::json!(r#"{"output":"boom","metadata":{"exit_code":127}}"#)), (false, "Exit code 127\nboom".to_string()));
        assert_eq!(output(&Value::String("Exit code: 1\nWall time: 0.1 seconds\nOutput:\nno such file".into())), (false, "Exit code 1\nno such file".to_string()));
        assert!(!ok(serde_json::json!({"content": "x", "success": false})));
        assert!(ok(Value::String("def add".into())) && ok(serde_json::json!([{"type": "input_text", "text": "Done"}])));
    }
}
