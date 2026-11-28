// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! ACP tool calls in NovaOS's terms. A call comes as `tool_call` and then
//! `tool_call_update`s, each carrying only what changed; [`Calls`] merges
//! them and says when the window learns of it:
//!
//! - started ([`Event::ToolStarted`]) once it leaves `pending`: OpenCode
//!   first sends a pending call with no input, the input with
//!   `in_progress`; a call that waits for permission is shown by its
//!   approval card;
//! - its output ([`Event::ToolOutput`]) as its text content grows (the
//!   agents send it whole each time);
//! - finished with its status `completed` or `failed`.
//!
//! The kind (`execute`, `edit`, `read`, `search`, `fetch`, `switch_mode`…)
//! picks the [`Tool`]; input names differ by agent, so several are tried.
//! A to-do tool (OpenCode's `todowrite`: `rawInput.todos`) is the agent's
//! plan ([`Event::Plan`]), not a card.

use super::wire::names_mcp_tool;
use crate::{
    diff::{ChangeKind, FileDiff, DIFF_LIMIT},
    event::{Event, PlanItem, PlanStatus, Tool, PLAN_TOOL},
    tool_catalog::{self, Asked},
};
use serde_json::{json, Value};
use std::collections::HashMap;

/// One call as merged so far.
#[derive(Debug, Default, Clone)]
struct Call {
    kind: String,
    title: String,
    /// The tool's own name where the agent tells it besides the title
    /// ([`own_name`]).
    name: String,
    status: String,
    input: Value,
    locations: Vec<String>,
    content: Vec<Value>,
    started: bool,
    /// Text output already told.
    told: String,
}

/// What a permission request is about.
#[derive(Debug)]
pub struct Asking {
    /// As the card shows it.
    pub tool: Tool,
    /// Its ACP kind (`execute`, `edit`, `read`…).
    pub kind: String,
    /// Through NovaOS's catalog or not ([`tool_catalog::Asked`]).
    pub door: Asked,
    /// The names the agent gives the tool: its own, its title.
    pub names: Vec<String>,
}

/// The calls of a session.
#[derive(Debug, Default)]
pub struct Calls {
    calls: HashMap<String, Call>,
    /// The plan last told: a to-do call repeats it with every update.
    plan: Vec<PlanItem>,
}

impl Calls {
    /// A `tool_call` or `tool_call_update`: what the window learns of it.
    pub fn update(&mut self, u: &Value, events: &mut Vec<Event>) {
        let Some(id) = u["toolCallId"].as_str().map(String::from) else { return };
        let call = self.calls.entry(id.clone()).or_default();
        merge(call, u);
        if let Some(items) = todos(&call.input) {
            // The plan, whole each time; no card.
            if !items.is_empty() && items != self.plan {
                self.plan.clone_from(&items);
                events.push(Event::Plan { items });
            }
            if matches!(call.status.as_str(), "completed" | "failed") {
                self.calls.remove(&id);
            }
            return;
        }
        if !call.started && !call.status.is_empty() && call.status != "pending" {
            call.started = true;
            events.push(Event::ToolStarted { id: id.clone(), tool: tool(call) });
        }
        let ended = matches!(call.status.as_str(), "completed" | "failed");
        if !call.started {
            // Denied or failed before it ran: nothing was shown of it.
            if ended {
                self.calls.remove(&id);
            }
            return;
        }
        let text = text_of(&call.content);
        // Output that grew is streamed; output replaced by other text is
        // only in the finished card.
        if let Some(delta) = text.strip_prefix(call.told.as_str()).filter(|d| !d.is_empty()) {
            events.push(Event::ToolOutput { id: id.clone(), delta: delta.to_string() });
        }
        call.told.clone_from(&text);
        if ended {
            let ok = call.status == "completed";
            let output = if text.is_empty() { raw_output(&u["rawOutput"]) } else { text };
            let output = match exit_code(&u["rawOutput"]).filter(|c| !ok && *c != 0) {
                Some(code) => crate::tool_failure::with_exit_code(code, &output),
                None => output,
            };
            let pictures = Value::Array(call.content.iter().filter(|c| c["type"] == "content").map(|c| c["content"].clone()).collect());
            self.calls.remove(&id);
            let shots = crate::shot::event(&id, &pictures);
            events.push(Event::ToolFinished { id, ok, output });
            events.extend(shots);
        }
    }

    /// The call a permission request is about (`toolCall`, merged into
    /// what is known of it).
    pub fn asked(&mut self, call: &Value) -> Asking {
        let id = call["toolCallId"].as_str().unwrap_or("").to_string();
        let mut merged = self.calls.get(&id).cloned().unwrap_or_default();
        merge(&mut merged, call);
        // The request's status is its own: the call itself has not started.
        let names = [&merged.name, &merged.title].into_iter().filter(|n| !n.is_empty()).cloned().collect();
        Asking { tool: tool(&merged), kind: merged.kind.clone(), door: door(&merged), names }
    }

    /// The turn ended: what never finished is dropped.
    pub fn clear(&mut self) {
        self.calls.clear();
    }
}

fn merge(call: &mut Call, u: &Value) {
    let s = |k: &str| u[k].as_str().filter(|v| !v.is_empty()).map(String::from);
    if let Some(kind) = s("kind") {
        call.kind = kind;
    }
    if let Some(title) = s("title") {
        call.title = title;
    }
    if let Some(name) = own_name(u) {
        call.name = name;
    }
    if let Some(status) = s("status") {
        call.status = status;
    }
    // Input comes in parts (OpenCode: the folder first, the command
    // later; a permission request names the command alone): kept key by key.
    match (&mut call.input, &u["rawInput"]) {
        (Value::Object(kept), Value::Object(new)) => kept.extend(new.iter().map(|(k, v)| (k.clone(), v.clone()))),
        (_, Value::Null) => {}
        (kept, new) => *kept = new.clone(),
    }
    if let Some(list) = u["locations"].as_array().filter(|l| !l.is_empty()) {
        call.locations = list.iter().filter_map(|l| l["path"].as_str().map(String::from)).collect();
    }
    if let Some(content) = u["content"].as_array() {
        call.content = content.clone();
    }
}

/// The first of `keys` the input has as text.
fn input_str(input: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| match &input[*k] {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        // A command as argv.
        Value::Array(a) if !a.is_empty() => Some(a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")),
        _ => None,
    })
}

const PATH_KEYS: [&str; 5] = ["path", "filePath", "file_path", "abs_path", "filepath"];

fn tool(call: &Call) -> Tool {
    let path = || call.locations.first().cloned().or_else(|| input_str(&call.input, &PATH_KEYS)).unwrap_or_else(|| call.title.clone());
    match call.kind.as_str() {
        "execute" => Tool::Command {
            command: input_str(&call.input, &["command", "cmd", "commandLine"]).unwrap_or_else(|| call.title.clone()),
            cwd: input_str(&call.input, &["cwd", "workdir", "directory"]),
        },
        "edit" | "delete" | "move" => {
            let files = diffs(&call.content, call.kind == "delete");
            let path = if files.is_empty() { path() } else { files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>().join(", ") };
            Tool::Edit { path, diff: None, files }
        }
        "read" => Tool::Read { path: path() },
        "search" => Tool::Search { query: input_str(&call.input, &["pattern", "query", "regex", "glob"]).unwrap_or_else(|| call.title.clone()) },
        "fetch" => Tool::Web { query: input_str(&call.input, &["url", "query"]).unwrap_or_else(|| call.title.clone()) },
        // Leaving plan mode (Claude's ExitPlanMode through its ACP
        // adapter): the plan card, its plan the call's text.
        "switch_mode" => Tool::Other { name: PLAN_TOOL.into(), input: json!({ "plan": input_str(&call.input, &["plan"]).unwrap_or_else(|| text_of(&call.content)) }) },
        // nova's catalog: the tool its `call_tool` runs ([`crate::tool_catalog`]).
        _ => match door(call) {
            Asked::Runs { tool, args } => Tool::Other { name: tool, input: args },
            _ => Tool::Other { name: if call.title.is_empty() { call.kind.clone() } else { call.title.clone() }, input: call.input.clone() },
        },
    }
}

/// The tool's own name in an update, as each agent tells it (read in
/// their sources 2026-11-17): OpenCode's `name`; goose 1.56's
/// `_meta.goose.toolCall.toolName` (`nova__call_tool`); Qwen Code's
/// `_meta.toolName` (`mcp__nova__call_tool`, `acp-tool-batch.ts`); Gemini
/// CLI's `_meta["gemini-cli"].mcp` server and tool (`acpSession.ts`), joined
/// here as `nova__call_tool`. Their titles are the call's description.
fn own_name(u: &Value) -> Option<String> {
    let text = |v: &Value| v.as_str().map(str::trim).filter(|v| !v.is_empty()).map(String::from);
    let meta = &u["_meta"];
    let gemini = &meta["gemini-cli"]["mcp"];
    let joined = text(&gemini["server_name"]).zip(text(&gemini["tool_name"])).map(|(server, tool)| format!("{server}__{tool}"));
    text(&u["name"]).or_else(|| text(&meta["goose"]["toolCall"]["toolName"])).or_else(|| text(&meta["toolName"])).or(joined)
}

/// Whether `call` is nova's catalog's `call_tool`, by any name the agent
/// gives it, and what it runs. Another server's `call_tool` is itself; a
/// `call_tool` of no server known — a door, perhaps, not named in a way
/// known here — is [`Asked::Unnamed`]: allowed once at most and never kept,
/// so a misreading neither widens nor lends a tool of nova's to another.
fn door(call: &Call) -> Asked {
    let names = [&call.name, &call.title];
    if names.iter().any(|n| names_mcp_tool(n, tool_catalog::SERVER, tool_catalog::CALL)) {
        return tool_catalog::asked(tool_catalog::SERVER, tool_catalog::CALL, &call.input);
    }
    let called = |n: &str| ["call_tool", "call tool", "call-tool", "calltool"].iter().any(|d| n.split(" · ").next().unwrap_or(n).trim().ends_with(d));
    let other = names.iter().any(|n| known_other(n));
    if !other && names.iter().any(|n| called(n)) { Asked::Unnamed } else { Asked::Tool }
}

/// Whether `name` names `call_tool` of a server that is plainly not nova
/// (`gw__call_tool`, `mcp__gw__call_tool`, `gw_call_tool`, `gw: call tool`).
fn known_other(name: &str) -> bool {
    let base = name.split(" · ").next().unwrap_or(name).trim();
    let server = base.strip_prefix("mcp__").unwrap_or(base);
    let server = ["__call_tool", "_call_tool", "/call_tool", ": call tool"].iter().find_map(|d| server.strip_suffix(d));
    server.is_some_and(|s| !s.is_empty() && s != tool_catalog::SERVER && !s.contains(' '))
}

/// Its `diff` contents as NovaOS's diffs.
fn diffs(content: &[Value], delete: bool) -> Vec<FileDiff> {
    let mut budget = DIFF_LIMIT;
    let mut out = Vec::new();
    for d in content.iter().filter(|c| c["type"] == "diff") {
        let (Some(path), Some(new)) = (d["path"].as_str(), d["newText"].as_str()) else { continue };
        let diff = match d["oldText"].as_str() {
            _ if delete => FileDiff::whole(path, ChangeKind::Delete, d["oldText"].as_str().unwrap_or(new), budget),
            None => FileDiff::whole(path, ChangeKind::Add, new, budget),
            Some(old) => FileDiff::edits(path, &[(old, new)], budget),
        };
        budget = budget.saturating_sub(diff.hunks.len());
        out.push(diff);
    }
    out
}

/// The text of its `content` contents.
pub fn text_of(content: &[Value]) -> String {
    content.iter().filter(|c| c["type"] == "content").filter_map(|c| c["content"]["text"].as_str()).collect::<Vec<_>>().join("\n")
}

/// `rawOutput` when there is no text content: its `output`, else its JSON.
fn raw_output(raw: &Value) -> String {
    match raw {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        v => v["output"].as_str().map(String::from).unwrap_or_else(|| v.to_string()),
    }
}

/// The exit code a command's raw output tells, by the names agents give
/// it: `exit_code`, `exitCode`, OpenCode's `metadata.exit`.
fn exit_code(raw: &Value) -> Option<i64> {
    raw["exit_code"].as_i64().or(raw["exitCode"].as_i64()).or(raw["metadata"]["exit"].as_i64()).or(raw["metadata"]["exit_code"].as_i64())
}

/// A to-do list in a tool's input: OpenCode's `todowrite`.
fn todos(input: &Value) -> Option<Vec<PlanItem>> {
    let list = input["todos"].as_array()?;
    Some(list.iter().filter_map(|t| Some(PlanItem { text: t["content"].as_str()?.to_string(), status: status(&t["status"]) })).collect())
}

/// A plan entry's (or to-do's) status.
pub fn status(s: &Value) -> PlanStatus {
    match s.as_str() {
        Some("completed") => PlanStatus::Done,
        Some("in_progress") => PlanStatus::InProgress,
        _ => PlanStatus::Pending,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(calls: &mut Calls, updates: &[Value]) -> Vec<Event> {
        let mut events = Vec::new();
        for u in updates {
            calls.update(u, &mut events);
        }
        events
    }

    #[test]
    fn a_call_through_novas_catalog_shows_the_tool_it_runs() {
        let mut calls = Calls::default();
        let events = run(&mut calls, &[json!({ "toolCallId": "c", "title": "nova_call_tool", "kind": "other", "status": "in_progress",
            "rawInput": { "name": "close_window", "arguments": { "id": 3 } } })]);
        assert_eq!(events, [Event::ToolStarted { id: "c".into(), tool: Tool::Other { name: "close_window".into(), input: json!({ "id": 3 }) } }]);
        // goose 1.56 titles it «nova: call tool · close_window» and names it in `_meta`.
        let goose = run(&mut calls, &[json!({ "toolCallId": "g", "title": "nova: call tool · close_window", "status": "in_progress",
            "_meta": { "goose": { "toolCall": { "toolName": "nova__call_tool", "extensionName": "nova" } } },
            "rawInput": { "name": "close_window", "arguments": { "id": 4 } } })]);
        assert_eq!(goose, [Event::ToolStarted { id: "g".into(), tool: Tool::Other { name: "close_window".into(), input: json!({ "id": 4 }) } }]);
        // A gateway's `call_tool` is its own tool, not nova's close_window (#1722).
        let gw = run(&mut calls, &[json!({ "toolCallId": "w", "title": "gw_call_tool", "kind": "other", "status": "in_progress",
            "rawInput": { "name": "close_window" } })]);
        assert_eq!(gw, [Event::ToolStarted { id: "w".into(), tool: Tool::Other { name: "gw_call_tool".into(), input: json!({ "name": "close_window" }) } }]);
    }

    #[test]
    fn a_command_starts_with_its_input_and_streams_its_output() {
        let mut calls = Calls::default();
        let events = run(&mut calls, &[
            json!({ "toolCallId": "t", "title": "bash", "kind": "execute", "status": "pending", "rawInput": {} }),
            json!({ "toolCallId": "t", "status": "in_progress", "title": "ls", "rawInput": { "command": "ls", "cwd": "/w" } }),
            json!({ "toolCallId": "t", "status": "in_progress", "content": [{ "type": "content", "content": { "type": "text", "text": "a\n" } }] }),
            json!({ "toolCallId": "t", "status": "in_progress", "content": [{ "type": "content", "content": { "type": "text", "text": "a\nb\n" } }] }),
            json!({ "toolCallId": "t", "status": "completed", "content": [{ "type": "content", "content": { "type": "text", "text": "a\nb\n" } }] }),
        ]);
        assert_eq!(events, [
            Event::ToolStarted { id: "t".into(), tool: Tool::Command { command: "ls".into(), cwd: Some("/w".into()) } },
            Event::ToolOutput { id: "t".into(), delta: "a\n".into() },
            Event::ToolOutput { id: "t".into(), delta: "b\n".into() },
            Event::ToolFinished { id: "t".into(), ok: true, output: "a\nb\n".into() },
        ]);
    }

    #[test]
    fn diffs_todos_and_plan_mode() {
        let mut calls = Calls::default();
        let events = run(&mut calls, &[json!({ "toolCallId": "e", "title": "Edit", "kind": "edit", "status": "in_progress",
            "content": [{ "type": "diff", "path": "/w/a", "oldText": "x\n", "newText": "y\n" }, { "type": "diff", "path": "/w/b", "newText": "new\n" }] })]);
        let Event::ToolStarted { tool: Tool::Edit { path, files, .. }, .. } = &events[0] else { panic!("{events:?}") };
        assert_eq!((path.as_str(), files[0].kind, files[1].kind), ("/w/a, /w/b", ChangeKind::Update, ChangeKind::Add));
        let events = run(&mut calls, &[json!({ "toolCallId": "p", "title": "todowrite", "kind": "other", "status": "in_progress",
            "rawInput": { "todos": [{ "content": "one", "status": "completed" }, { "content": "two", "status": "in_progress" }] } })]);
        assert_eq!(events, [Event::Plan { items: vec![PlanItem { text: "one".into(), status: PlanStatus::Done }, PlanItem { text: "two".into(), status: PlanStatus::InProgress }] }]);
        let Asking { tool, kind, .. } = calls.asked(&json!({ "toolCallId": "x", "title": "Ready to code?", "kind": "switch_mode", "rawInput": { "plan": "1. build" } }));
        assert_eq!((tool.plan(), kind.as_str()), (Some("1. build"), "switch_mode"));
    }

    #[test]
    fn a_failed_call_says_its_raw_output() {
        let mut calls = Calls::default();
        let events = run(&mut calls, &[
            json!({ "toolCallId": "r", "title": "Read a", "kind": "read", "status": "in_progress", "locations": [{ "path": "/w/a" }] }),
            json!({ "toolCallId": "r", "status": "failed", "rawOutput": { "output": "no such file" } }),
        ]);
        assert_eq!(events[0], Event::ToolStarted { id: "r".into(), tool: Tool::Read { path: "/w/a".into() } });
        assert_eq!(events[1], Event::ToolFinished { id: "r".into(), ok: false, output: "no such file".into() });
        let failed = run(&mut calls, &[
            json!({ "toolCallId": "c", "title": "ls", "kind": "execute", "status": "in_progress" }),
            json!({ "toolCallId": "c", "status": "failed", "rawOutput": { "output": "a\nboom", "metadata": { "exit": 2 } } }),
        ]);
        let failed = failed[1..].to_vec();
        assert_eq!(failed, vec![Event::ToolFinished { id: "c".into(), ok: false, output: "Exit code 2\na\nboom".into() }], "the shared shape");
    }
}
