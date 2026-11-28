// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Codex through `codex app-server`: JSON-RPC 2.0, one message per line.
//!
//! Handshake: `initialize`, the `initialized` notification, then
//! `thread/start` (or `thread/resume`), and what a refusal does
//! ([`open`]). Every user message is a `turn/start` on that thread;
//! messages sent before the thread is ready wait in a queue. Progress
//! comes as notifications (`turn/*`, `item/*`,
//! `account/rateLimits/updated`), permission requests as server requests
//! (`item/commandExecution/requestApproval`,
//! `item/fileChange/requestApproval`, and `mcpServer/elicitation/request`
//! for MCP tools) that wait for our response.
//!
//! A file change gives each file's diff: an update as unified hunks, a new
//! or deleted file as its whole text (Codex 0.164, recorded); the window
//! gets them as [`FileDiff`]s. The plan comes whole with every change
//! (`turn/plan/updated`) and becomes [`Event::Plan`].
//!
//! Permission modes map to Codex's policies ([`super::modes`]) and change
//! with the next turn; subagents are its collab items ([`super::collab`]).
//! Codex keeps no checkpoints of files (`thread/revert` cuts the history
//! only): the session takes them in git ([`crate::rewind`]).
//!
//! The whole protocol: `codex app-server generate-json-schema --out DIR`.

mod open;
mod renew;
mod skills;
mod streams;
mod through;
mod usage;

use super::{
    collab::Collab,
    modes,
    steer::{Answered, Steers},
};
use crate::{
    diff::{ChangeKind, FileDiff, DIFF_LIMIT},
    event::{Approval, Decision, Event, Limits, PlanItem, PlanStatus, Tool},
    providers::opening::Again,
    elicit, tool_catalog::Asked, Autonomy, Config, Control, Protocol, Step,
};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// How long Codex lets one MCP tool call run (its own default is 60 s).
/// NovaOS's tools wait for slow, live work: a Стенд starting (up to 3 min),
/// a test browser (up to 4), a deferred compositor answer or a test report
/// (up to 5), `wait_settled` (up to 2), or the user pointing at something.
/// 15 min covers all of them with room, the same as `scripts/install-mcp`
/// gives the user's own Codex; a tool hung past it fails as a tool error.
const MCP_TOOL_WAIT: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// Codex 0.164's MCP approval mode of a tool that runs without asking
/// (`mcp_servers.NAME.tools.TOOL.approval_mode`): tried live 2026-10-27, a
/// dispatcher on Codex starts its tasks with it and is refused without it.
const RUN_WITHOUT_ASKING: &str = "approve";

pub struct CodexProtocol {
    cwd: String,
    instructions: Option<String>,
    /// MCP tools used without asking: (server, tool).
    allowed: Vec<(String, String)>,
    model: Option<String>,
    /// Sent with every turn (`turn/start`'s `effort`).
    effort: Option<String>,
    /// The thread to go on with; forgotten when Codex no longer has it.
    resume: Option<String>,
    /// What changed in the instructions since the resumed thread heard them, to tell it once ([`renew`]).
    renew: Option<String>,
    /// The `thread/inject_items` request of [`CodexProtocol::renew`], not answered yet: messages wait for it.
    renew_req: Option<u64>,
    autonomy: Autonomy,
    read_only: bool,
    /// Runs in NovaOS's cage: Codex's own sandbox cannot start ([`modes::policy`]).
    caged: bool,
    next_id: u64,
    init_id: u64,
    thread_req: Option<u64>,
    /// The handshake or the thread was refused: the next message asks
    /// again from there ([`crate::providers::opening`]).
    again: Option<Again>,
    /// The `turn/start` requests not answered yet: one refused is a turn
    /// that never starts, and the session hears it end.
    starting: HashSet<u64>,
    /// «Стоп» came before these asked turns began ([`open`]).
    stopping: open::Stopping,
    thread: Option<String>,
    turn: Option<String>,
    /// Messages (with their pictures) said before the thread was ready.
    queue: Vec<(String, Vec<String>)>,
    /// Our approval id → the server request's JSON-RPC id, and whether it
    /// is an MCP tool's (answered as an elicitation).
    pending: HashMap<String, (Value, bool)>,
    /// Calls through NovaOS's catalog, asked as the tool they run.
    through: through::Through,
    /// MCP servers' yes-or-no questions waiting for the user: our approval
    /// id → the request's JSON-RPC id and what «Разрешить» sends ([`elicit`]).
    asked: HashMap<String, (Value, elicit::Waiting)>,
    /// Tool calls seen starting, for approvals that only name the item.
    tools: HashMap<String, Tool>,
    /// Agent messages that came in deltas (their completed item is not
    /// shown again), and the ones Codex gave up ([`streams`]).
    streamed: streams::Streams,
    /// How full its context is ([`usage`]).
    fill: usage::Fill,
    /// A mode chosen while the agent runs: sent with the next turn.
    switch: Option<Autonomy>,
    collab: Collab,
    /// The limits that stop this turn ([`Event::Limited`]).
    blocked: crate::limited::Blocked,
    /// Messages into the running turn ([`super::steer`]).
    steers: Steers,
    /// Roots of skills given to Codex before the thread starts ([`skills`]).
    skill_roots: Vec<String>,
    skills_req: Option<u64>,
    skills_list_req: Option<u64>,
}

impl CodexProtocol {
    pub fn new(config: &Config) -> Self {
        Self {
            cwd: config.cwd.to_string_lossy().into_owned(),
            instructions: config.instructions.clone(),
            allowed: config.allowed.clone(),
            model: config.model().map(String::from),
            effort: config.effort.clone().filter(|_| config.endpoint.is_none()),
            resume: config.resume.clone(),
            renew: crate::renew::of(config),
            renew_req: None,
            autonomy: config.autonomy,
            read_only: config.read_only,
            caged: !config.wrap.is_empty(),
            next_id: 0,
            init_id: 0,
            thread_req: None,
            again: None,
            starting: HashSet::new(),
            stopping: open::Stopping::default(),
            thread: None,
            turn: None,
            queue: Vec::new(),
            pending: HashMap::new(),
            through: through::Through::default(),
            asked: HashMap::new(),
            tools: HashMap::new(),
            streamed: streams::Streams::default(),
            fill: usage::Fill::default(),
            switch: None,
            collab: Collab::default(),
            blocked: Default::default(),
            steers: Steers::default(),
            skill_roots: skills::roots(&config.skills),
            skills_req: None,
            skills_list_req: None,
        }
    }

    pub fn args(config: &Config) -> Vec<String> {
        let mut args = vec!["app-server".to_string()];
        // The user's own server: a model provider of its own, its key in
        // the environment ([`super::env`]), never here.
        if let Some(endpoint) = config.endpoint_for(super::ID) {
            args.extend(super::server::args(endpoint));
        }
        // The window it works in, if less than its model's ([`super::window`]).
        if let Some(told) = &config.context {
            args.extend(super::window::args(told));
        }
        // Its subagents' model and effort (a project's subtasks): Codex
        // 0.164's `[agents]` defaults for the agents it spawns.
        for (key, value) in [("default_subagent_model", &config.subagent_model), ("default_subagent_reasoning_effort", &config.subagent_effort)] {
            if let Some(value) = value.as_deref().filter(|v| !v.is_empty()) {
                args.extend(["-c".into(), format!("agents.{key}={}", json!(value))]);
            }
        }
        // MCP servers are configuration: `-c mcp_servers.NAME.command="…"`.
        // Codex starts them with a bare environment, so what NovaOS gives
        // the agent is given to them too.
        for (name, program) in &config.mcp {
            args.extend(["-c".into(), format!("mcp_servers.{name}.command={}", json!(program.to_string_lossy()))]);
            args.extend(["-c".into(), format!("mcp_servers.{name}.tool_timeout_sec={}", MCP_TOOL_WAIT.as_secs())]);
            for (key, value) in config.mcp_env_of(name) {
                args.extend(["-c".into(), format!("mcp_servers.{name}.env.{key}={}", json!(value))]);
            }
            // The tools it may use without asking run so in Codex's own
            // policy too: with no approvals at all (an agent that only
            // looks, the dispatcher) Codex refuses any other MCP call.
            for (_, tool) in config.allowed.iter().filter(|(server, _)| server == name) {
                args.extend(["-c".into(), format!("mcp_servers.{name}.tools.{tool}.approval_mode={}", json!(RUN_WITHOUT_ASKING))]);
            }
        }
        args
    }

    fn request(&mut self, method: &str, params: Value) -> (u64, String) {
        self.next_id += 1;
        (self.next_id, json!({ "jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params }).to_string())
    }

    /// A turn with `text` and the pictures at `paths`.
    fn turn_start(&mut self, text: &str, paths: &[String]) -> String {
        let thread = self.thread.clone().unwrap_or_default();
        let mut params = json!({ "threadId": thread, "input": input(text, paths) });
        if let Some(effort) = &self.effort {
            params["effort"] = json!(effort);
        }
        if let Some(mode) = self.switch.take() {
            for (key, value) in modes::turn_overrides(mode, self.read_only, self.caged).as_object().into_iter().flatten() {
                params[key] = value.clone();
            }
        }
        let (id, line) = self.request("turn/start", params);
        self.starting.insert(id);
        line
    }

    fn response(&mut self, msg: &Value, step: &mut Step) {
        let id = msg["id"].as_u64();
        match self.steers.answered(id.unwrap_or(0), msg.get("error").is_some(), self.turn.is_some()) {
            Answered::Other => {}
            Answered::Taken => return,
            Answered::Again((text, paths)) => return step.replies.push(self.turn_start(&text, &paths)),
        }
        if self.skills_answered(id, msg, step) || self.opening(id, msg, step) || self.renew_answered(id, msg, step) {
            return;
        }
        let starting = id.is_some_and(|id| self.starting.remove(&id));
        if let Some(id) = id.filter(|_| starting) {
            step.replies.extend(self.stop_answered(id, msg));
        }
        if let Some(err) = msg.get("error") {
            let why = str_of(&err["message"]).to_string();
            // No turn in the thread: what was said goes nowhere, and no
            // `turn/completed` will come. The session hears the turn end
            // with the reason, as a turn that failed does.
            step.events.push(match starting {
                true => Event::TurnFinished { ok: false, error: Some(why) },
                false => Event::Error(why),
            });
        }
    }

    fn server_request(&mut self, msg: &Value, step: &mut Step) {
        let p = &msg["params"];
        if str_of(&msg["method"]) == "mcpServer/elicitation/request" {
            return self.mcp_approval(msg, step);
        }
        let tool = match str_of(&msg["method"]) {
            "item/commandExecution/requestApproval" => {
                Some(Tool::Command { command: command_of(p), cwd: p["cwd"].as_str().map(String::from) })
            }
            "item/fileChange/requestApproval" => Some(
                self.tools
                    .get(str_of(&p["itemId"]))
                    .cloned()
                    .unwrap_or_else(|| Tool::Edit { path: p["grantRoot"].as_str().unwrap_or("").into(), diff: None, files: Vec::new() }),
            ),
            _ => None,
        };
        // A mode that asks nothing, asked anyway: Codex 0.169 asks before a script it finds risky (`set -e`, `mktemp`,
        // `trap … rm`) under the policy that rejects what it would ask ([`modes::approval`]). A dispatcher on autopilot
        // stood five hours on such a card of its own that only the person could press (2026-11-20): it is answered as
        // the mode says — run with full access, refused when the agent only looks — and no card is shown.
        if let Some(run) = tool.as_ref().and(modes::unasked(self.autonomy, self.read_only, self.caged)) {
            let decision = if run { "accept" } else { "decline" };
            step.replies.push(json!({ "jsonrpc": "2.0", "id": msg["id"], "result": { "decision": decision } }).to_string());
            return;
        }
        match tool {
            Some(tool) => {
                let id = format!("codex-{}", msg["id"]);
                self.pending.insert(id.clone(), (msg["id"].clone(), false));
                step.events.push(Event::Approval(Approval { id, tool, reason: p["reason"].as_str().map(String::from) }));
            }
            None => step.replies.push(
                json!({ "jsonrpc": "2.0", "id": msg["id"], "error": { "code": -32601, "message": "not supported by NovaOS" } }).to_string(),
            ),
        }
    }

    /// Codex asks before an MCP tool runs, as an elicitation. Allowed tools
    /// go ahead; others become an approval. A server's own yes-or-no
    /// question is a card of its own ([`elicit`]); other forms are declined:
    /// there is nothing to fill them in yet.
    fn mcp_approval(&mut self, msg: &Value, step: &mut Step) {
        let p = &msg["params"];
        let reply = |result: Value| json!({ "jsonrpc": "2.0", "id": msg["id"], "result": result }).to_string();
        if str_of(&p["_meta"]["codex_approval_kind"]) != "mcp_tool_call" {
            match elicit::confirmation(str_of(&p["serverName"]), str_of(&p["message"]), str_of(&p["mode"]), &p["requestedSchema"]) {
                Some((tool, waiting)) => {
                    let id = format!("codex-{}", msg["id"]);
                    self.asked.insert(id.clone(), (msg["id"].clone(), waiting));
                    step.events.push(Event::Approval(Approval { id, tool, reason: None }));
                }
                None => step.replies.push(reply(elicit::declined())),
            }
            return;
        }
        let server = str_of(&p["serverName"]).to_string();
        // "Allow the nova MCP server to run tool \"projects\"?"
        let tool = str_of(&p["message"]).split('"').nth(1).unwrap_or("").to_string();
        let (tool, input, asked) = through::Through::of(&server, tool, &p["_meta"]["tool_params"]);
        // The door naming no tool is never allowed without asking.
        let unasked = asked != Asked::Unnamed && (self.allowed.iter().any(|(s, t)| *s == server && *t == tool) || self.through.kept(&server, &tool));
        if unasked {
            step.replies.push(reply(json!({ "action": "accept" })));
            return;
        }
        // A mode that asks nothing: as Codex's `never` did ([`modes::approval`]).
        if let Some(run) = modes::unasked(self.autonomy, self.read_only, self.caged) {
            step.replies.push(reply(json!({ "action": if run { "accept" } else { "decline" } })));
            return;
        }
        let id = format!("codex-{}", msg["id"]);
        self.pending.insert(id.clone(), (msg["id"].clone(), true));
        if asked.door() {
            self.through.asking(&id, &server, &asked);
        }
        let tool = Tool::Other { name: crate::event::mcp_name(&server, &tool), input };
        step.events.push(Event::Approval(Approval { id, tool, reason: None }));
    }

    /// A notification about a subagent's thread, not the agent's own:
    /// its turns are its own, its items [`Event::Sub`]s of its spawn call;
    /// one of a thread not known yet is left out. False for the agent's own.
    fn foreign(&mut self, msg: &Value, events: &mut Vec<Event>) -> bool {
        let Some(thread) = msg["params"]["threadId"].as_str() else { return false };
        if self.thread.as_deref().is_none_or(|own| own == thread) {
            return false;
        }
        let p = &msg["params"];
        match str_of(&msg["method"]) {
            "turn/started" => self.collab.turn(thread, p["turn"]["id"].as_str().map(String::from)),
            "turn/completed" => self.collab.turn(thread, None),
            _ => {
                let Some(parent) = self.collab.parent_of(thread).map(String::from) else { return true };
                let mut inner = Vec::new();
                self.notification(msg, &mut inner, true);
                events.extend(inner.into_iter().map(|event| Event::Sub { parent: parent.clone(), event: Box::new(event) }));
            }
        }
        true
    }

    fn notification(&mut self, msg: &Value, events: &mut Vec<Event>, inner: bool) {
        if !inner && self.foreign(msg, events) {
            return;
        }
        let p = &msg["params"];
        match str_of(&msg["method"]) {
            "turn/started" => {
                self.turn = p["turn"]["id"].as_str().map(String::from);
                events.push(Event::TurnStarted);
            }
            "turn/completed" => {
                self.turn = None;
                let status = str_of(&p["turn"]["status"]);
                let ok = status == "completed";
                dropped(self.streamed.turn_over(thread_of(p, inner), ok), events);
                // Stopped by the user: no error to tell (#841).
                let error = (!ok && status != "interrupted").then(|| p["turn"]["error"]["message"].as_str().unwrap_or(status).to_string());
                // Only a turn that failed was stopped by a limit: one the user
                // interrupted was not, whatever its errors said before.
                self.blocked.codex_error(&p["turn"]["error"]);
                events.extend(self.blocked.end(status == "failed", error.as_deref().unwrap_or("")));
                events.extend(self.fill.told().filter(|_| !inner));
                events.push(Event::TurnFinished { ok, error });
            }
            "item/agentMessage/delta" => {
                let id = str_of(&p["itemId"]).to_string();
                self.streamed.delta(thread_of(p, inner), &id);
                events.push(Event::Text { id, delta: str_of(&p["delta"]).into() });
            }
            "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" => {
                events.push(Event::Thinking { id: str_of(&p["itemId"]).into(), delta: str_of(&p["delta"]).into() })
            }
            "item/commandExecution/outputDelta" => {
                events.push(Event::ToolOutput { id: str_of(&p["itemId"]).into(), delta: str_of(&p["delta"]).into() })
            }
            "item/started" => {
                dropped(self.streamed.started(thread_of(p, inner), str_of(&p["item"]["id"])), events);
                self.item_started(&p["item"], events)
            }
            "turn/plan/updated" => {
                let items = p["plan"].as_array().into_iter().flatten().map(|s| PlanItem { text: str_of(&s["step"]).into(), status: plan_status(&s["status"]) }).collect();
                events.push(Event::Plan { items });
            }
            "item/completed" if !inner && str_of(&p["item"]["type"]) == "contextCompaction" => events.push(self.fill.compacted()),
            "item/completed" => self.item_completed(&p["item"], thread_of(p, inner), events),
            "thread/tokenUsage/updated" if !inner => self.fill.updated(p),
            "account/rateLimits/updated" => {
                let limits = &p["rateLimits"];
                self.blocked.codex_limits(limits);
                let window = [&limits["primary"], &limits["secondary"]]
                    .into_iter()
                    .filter(|w| w["usedPercent"].is_number())
                    .max_by_key(|w| w["usedPercent"].as_i64().unwrap_or(0));
                if let Some(w) = window {
                    events.push(Event::Limits(Limits {
                        used_percent: w["usedPercent"].as_f64().unwrap_or(0.0) as f32,
                        resets_at: w["resetsAt"].as_i64(),
                        window: w["windowDurationMins"].as_i64().map(|m| format!("{m}m")).unwrap_or_default(),
                    }));
                }
            }
            "error" if !p["willRetry"].as_bool().unwrap_or(false) => {
                // A subagent's limit is its own turn's, not the agent's.
                if !inner {
                    self.blocked.codex_error(&p["error"]);
                }
                events.push(Event::Error(str_of(&p["error"]["message"]).into()));
            }
            _ => {}
        }
    }

    fn item_started(&mut self, item: &Value, events: &mut Vec<Event>) {
        let id = str_of(&item["id"]).to_string();
        let tool = match str_of(&item["type"]) {
            "commandExecution" => Tool::Command { command: command_of(item), cwd: item["cwd"].as_str().map(String::from) },
            "fileChange" => file_change(item),
            "mcpToolCall" => Tool::Other { name: crate::event::mcp_name(str_of(&item["server"]), str_of(&item["tool"])), input: item["arguments"].clone() },
            "dynamicToolCall" => Tool::Other { name: str_of(&item["tool"]).into(), input: item["arguments"].clone() },
            "collabAgentToolCall" => Collab::tool(item),
            "webSearch" => Tool::Web { query: str_of(&item["query"]).into() },
            "imageView" => Tool::Read { path: str_of(&item["path"]).into() },
            "reasoning" => {
                events.push(Event::Thinking { id, delta: String::new() });
                return;
            }
            _ => return,
        };
        self.tools.insert(id.clone(), tool.clone());
        events.push(Event::ToolStarted { id, tool });
    }

    fn item_completed(&mut self, item: &Value, thread: &str, events: &mut Vec<Event>) {
        let id = str_of(&item["id"]).to_string();
        let status = str_of(&item["status"]);
        let (ok, output) = match str_of(&item["type"]) {
            "agentMessage" => {
                if !self.streamed.completed(thread, &id) {
                    events.push(Event::Text { id, delta: str_of(&item["text"]).into() });
                }
                return;
            }
            "commandExecution" => command_ended(item, status),
            "fileChange" => (status == "completed", String::new()),
            "mcpToolCall" => (item["error"].is_null() && status != "failed", mcp_output(item)),
            "dynamicToolCall" => (item["error"].is_null() && status != "failed" && item["success"].as_bool() != Some(false), dynamic_output(item)),
            "webSearch" | "imageView" => (true, String::new()),
            "collabAgentToolCall" => {
                let jobs = self.collab.ended(item);
                self.tools.remove(&id);
                events.push(Event::ToolFinished { id, ok: status == "completed", output: String::new() });
                events.extend(jobs);
                return;
            }
            _ => return,
        };
        self.tools.remove(&id);
        let shots = crate::shot::event(&id, &item["result"]["content"]);
        events.push(Event::ToolFinished { id, ok, output });
        events.extend(shots);
    }
}

/// Whether a command went well, and its output; a failed one's in the
/// shared shape (`tool_failure`): its exit code first.
fn command_ended(item: &Value, status: &str) -> (bool, String) {
    let output = str_of(&item["aggregatedOutput"]);
    match item["exitCode"].as_i64() {
        Some(0) if status == "completed" => (true, output.to_string()),
        Some(code) if code != 0 => (false, crate::tool_failure::with_exit_code(code, output)),
        _ => (false, output.to_string()),
    }
}

/// What an MCP tool answered: the text parts of its `result.content`
/// (else its structured content), or the `error.message` it failed with.
fn mcp_output(item: &Value) -> String {
    if let Some(message) = item["error"]["message"].as_str() {
        return message.into();
    }
    let result = &item["result"];
    let text = texts(&result["content"], "text");
    match &result["structuredContent"] {
        Value::Null if text.is_empty() => String::new(),
        structured if text.is_empty() => structured.to_string(),
        _ => text,
    }
}

/// What a dynamic tool answered: the text parts of its `contentItems`.
fn dynamic_output(item: &Value) -> String {
    item["error"]["message"].as_str().map(String::from).unwrap_or_else(|| texts(&item["contentItems"], "inputText"))
}

/// The `text` of the blocks of `kind` in a list, one per line.
fn texts(blocks: &Value, kind: &str) -> String {
    let parts = blocks.as_array().into_iter().flatten().filter(|b| str_of(&b["type"]) == kind);
    parts.filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n")
}

impl Protocol for CodexProtocol {
    fn hello(&mut self) -> Vec<String> {
        let (id, line) = self.request("initialize", json!({
            "clientInfo": { "name": "nova-agent", "title": "NovaOS", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": modes::capabilities(),
        }));
        self.init_id = id;
        vec![line]
    }

    fn read(&mut self, text: &str) -> Step {
        let mut step = Step::default();
        let Ok(msg) = serde_json::from_str::<Value>(text) else {
            tracing::debug!(line = text, "codex: not JSON");
            return step;
        };
        match (msg.get("method").is_some(), msg.get("id").is_some()) {
            (true, true) => self.server_request(&msg, &mut step),
            (true, false) => self.notification(&msg, &mut step.events, false),
            (false, true) => self.response(&msg, &mut step),
            _ => {}
        }
        // A turn stopped before it began, now that it has.
        if let Some(line) = self.stop_begun() {
            step.replies.push(line);
        }
        // Steers refused during the turn that has just completed.
        if self.turn.is_none() && self.thread.is_some() {
            if let Some((text, paths)) = self.steers.take_after() {
                step.replies.push(self.turn_start(&text, &paths));
            }
        }
        step
    }

    fn say(&mut self, text: &str) -> Vec<String> {
        self.say_with(text, &[])
    }

    /// Pictures go as paths: Codex reads them itself.
    fn say_with(&mut self, text: &str, pictures: &[crate::Picture]) -> Vec<String> {
        let paths: Vec<String> = pictures.iter().map(|p| p.path.to_string_lossy().into_owned()).collect();
        if self.thread.is_none() || self.renewing() {
            return self.wait_for_thread(text, paths);
        }
        vec![self.turn_start(text, &paths)]
    }

    fn answer(&mut self, id: &str, decision: Decision) -> Vec<String> {
        if let Some((rpc_id, waiting)) = self.asked.remove(id) {
            return vec![json!({ "jsonrpc": "2.0", "id": rpc_id, "result": elicit::answer(&waiting, decision) }).to_string()];
        }
        let Some((rpc_id, mcp)) = self.pending.remove(id) else { return Vec::new() };
        if mcp {
            let result = self.through.answer(id, decision).unwrap_or_else(|| match decision {
                Decision::Allow => json!({ "action": "accept" }),
                Decision::AllowSession => json!({ "action": "accept", "_meta": { "persist": "session" } }),
                Decision::Deny => json!({ "action": "decline" }),
            });
            return vec![json!({ "jsonrpc": "2.0", "id": rpc_id, "result": result }).to_string()];
        }
        let decision = match decision {
            Decision::Allow => "accept",
            Decision::AllowSession => "acceptForSession",
            Decision::Deny => "decline",
        };
        vec![json!({ "jsonrpc": "2.0", "id": rpc_id, "result": { "decision": decision } }).to_string()]
    }

    /// `turn/steer` on the turn that runs; none runs: the message waits.
    fn steer(&mut self, text: &str, pictures: &[crate::Picture]) -> Option<Vec<String>> {
        let (thread, turn) = (self.thread.clone()?, self.turn.clone()?);
        let paths: Vec<String> = pictures.iter().map(|p| p.path.to_string_lossy().into_owned()).collect();
        let (id, line) = self.request("turn/steer", json!({ "threadId": thread, "expectedTurnId": turn, "input": input(text, &paths) }));
        self.steers.asked(id, (text.into(), paths));
        Some(vec![line])
    }

    /// `turn/steer` too, but a refusal drops it ([`Steers::noted`]): the
    /// note is of this turn alone.
    fn note(&mut self, text: &str) -> Option<Vec<String>> {
        let (thread, turn) = (self.thread.clone()?, self.turn.clone()?);
        let (id, line) = self.request("turn/steer", json!({ "threadId": thread, "expectedTurnId": turn, "input": input(text, &[]) }));
        self.steers.noted(id);
        Some(vec![line])
    }

    /// `turn/interrupt` of the running turn; none runs: what waits ends ([`open`]).
    fn interrupt(&mut self) -> Step {
        let (Some(thread), Some(turn)) = (self.thread.clone(), self.turn.clone()) else { return self.stop_waiting() };
        Step { events: Vec::new(), replies: vec![self.request("turn/interrupt", json!({ "threadId": thread, "turnId": turn })).1] }
    }

    /// A mode goes with the next turn; a job is a subagent's thread, whose
    /// running turn is interrupted. No rewinds: Codex keeps no checkpoints.
    fn control(&mut self, control: &Control) -> Option<Vec<String>> {
        match control {
            Control::Mode(mode) => {
                self.autonomy = *mode;
                self.switch = Some(*mode);
                Some(Vec::new())
            }
            Control::StopJob(job) => {
                let (thread, turn) = self.collab.running(job).map(|(t, u)| (t.to_string(), u.to_string()))?;
                Some(vec![self.request("turn/interrupt", json!({ "threadId": thread, "turnId": turn })).1])
            }
            Control::Rewind { .. } | Control::Mcp { .. } => None,
        }
    }
}

/// A `fileChange` item: its files, each with its diff, all within
/// [`DIFF_LIMIT`].
fn file_change(item: &Value) -> Tool {
    let changes = item["changes"].as_array().map(Vec::as_slice).unwrap_or_default();
    let path = changes.iter().map(|c| str_of(&c["path"])).collect::<Vec<_>>().join(", ");
    let mut budget = DIFF_LIMIT;
    let files = changes
        .iter()
        .map(|c| {
            let (path, text) = (str_of(&c["path"]), str_of(&c["diff"]));
            let file = match str_of(&c["kind"]["type"]) {
                // A new or deleted file comes as its text; a diff, if a
                // later Codex sends one, has hunks.
                kind @ ("add" | "delete") if !text.lines().any(|l| l.starts_with("@@")) => {
                    FileDiff::whole(path, if kind == "add" { ChangeKind::Add } else { ChangeKind::Delete }, text, budget)
                }
                "add" => FileDiff::unified(path, ChangeKind::Add, text, budget),
                "delete" => FileDiff::unified(path, ChangeKind::Delete, text, budget),
                _ => FileDiff::unified(path, ChangeKind::Update, text, budget),
            };
            budget -= file.hunks.len().min(budget);
            file
        })
        .collect();
    Tool::Edit { path, diff: None, files }
}

/// A plan step's status as Codex writes it.
fn plan_status(v: &Value) -> PlanStatus {
    match str_of(v) {
        "inProgress" => PlanStatus::InProgress,
        "completed" => PlanStatus::Done,
        _ => PlanStatus::Pending,
    }
}

/// The command as the user would type it: Codex wraps it in
/// `/bin/bash -lc "…"` and gives the plain one in `commandActions`.
fn command_of(v: &Value) -> String {
    let actions: Vec<&str> = v["commandActions"].as_array().into_iter().flatten().filter_map(|a| a["command"].as_str()).collect();
    if actions.is_empty() {
        str_of(&v["command"]).into()
    } else {
        actions.join(" && ")
    }
}

/// A message's input: its text (none for pictures alone) and its pictures by path.
fn input(text: &str, paths: &[String]) -> Vec<Value> {
    let mut input = Vec::new();
    if !text.is_empty() || paths.is_empty() {
        input.push(json!({ "type": "text", "text": text }));
    }
    input.extend(paths.iter().map(|p| json!({ "type": "localImage", "path": p })));
    input
}

/// The thread a notification is of, as [`streams::Streams`] keys it: the
/// agent's own (`""`) unless `inner` (a subagent's).
fn thread_of(p: &Value, inner: bool) -> &str {
    if inner {
        str_of(&p["threadId"])
    } else {
        ""
    }
}

/// The messages Codex gave up, told as [`Event::Dropped`].
fn dropped(ids: Vec<String>, events: &mut Vec<Event>) {
    for id in ids {
        tracing::info!(%id, "codex: a message it streamed was given up and not completed");
        events.push(Event::Dropped { id });
    }
}

fn str_of(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> CodexProtocol {
        let mut p = CodexProtocol::new(&Config::new(super::super::ID, "/home/dev/demo"));
        p.hello();
        p.read(r#"{"id":1,"result":{}}"#);
        p.read(r#"{"id":2,"result":{"thread":{"id":"th1"},"model":"m","cwd":"/home/dev/demo"}}"#);
        p
    }

    #[test]
    fn a_turn_the_usage_limit_stops_says_when_it_starts_over() {
        let mut p = ready();
        p.read(r#"{"method":"turn/started","params":{"threadId":"th1","turn":{"id":"t1"}}}"#);
        p.read(r#"{"method":"account/rateLimits/updated","params":{"rateLimits":{"primary":{"usedPercent":100,"windowDurationMins":300,"resetsAt":1800000000},"secondary":{"usedPercent":61,"windowDurationMins":10080,"resetsAt":1800400000}}}}"#);
        p.read(r#"{"method":"error","params":{"threadId":"th1","turnId":"t1","willRetry":false,"error":{"message":"You've hit your usage limit.","codexErrorInfo":"usageLimitExceeded"}}}"#);
        let end = p.read(r#"{"method":"turn/completed","params":{"threadId":"th1","turn":{"id":"t1","status":"failed","error":{"message":"You've hit your usage limit."}}}}"#).events;
        assert_eq!(end, [Event::Limited { resets_at: Some(1_800_000_000) }, Event::TurnFinished { ok: false, error: Some("You've hit your usage limit.".into()) }]);
    }

    #[test]
    fn a_turn_tells_how_full_its_thread_is_and_a_compaction_of_it() {
        let mut p = ready();
        p.read(r#"{"method":"turn/started","params":{"threadId":"th1","turn":{"id":"t1"}}}"#);
        let usage = r#"{"method":"thread/tokenUsage/updated","params":{"threadId":"th1","turnId":"t1","tokenUsage":{"last":{"inputTokens":242155,"cachedInputTokens":0,"outputTokens":10,"reasoningOutputTokens":0,"totalTokens":242165},"total":{"inputTokens":1,"cachedInputTokens":0,"outputTokens":1,"reasoningOutputTokens":0,"totalTokens":2},"modelContextWindow":475000}}}"#;
        assert!(p.read(usage).events.is_empty(), "told once, at the turn's end");
        let squeeze = r#"{"method":"item/completed","params":{"threadId":"th1","item":{"type":"contextCompaction","id":"cc1"}}}"#;
        assert_eq!(p.read(squeeze).events, [Event::Compacted]);
        p.read(usage);
        let end = p.read(r#"{"method":"turn/completed","params":{"threadId":"th1","turn":{"id":"t1","status":"completed"}}}"#).events;
        assert_eq!(end, [Event::Context(crate::event::Context { used: 242_155, window: 475_000, ..Default::default() }), Event::TurnFinished { ok: true, error: None }]);
    }

    #[test]
    fn a_subagents_limit_or_an_interrupted_turn_is_not_the_agent_stopped_by_it() {
        let mut p = ready();
        p.read(r#"{"method":"turn/started","params":{"threadId":"th1","turn":{"id":"t1"}}}"#);
        let spawn = r#"{"method":"item/completed","params":{"threadId":"th1","item":{"type":"collabAgentToolCall","id":"c1","tool":"spawnAgent","prompt":"Count lines","status":"completed","receiverThreadIds":["th2"],"agentsStates":{"th2":{"status":"running"}}}}}"#;
        p.read(spawn);
        p.read(r#"{"method":"turn/started","params":{"threadId":"th2","turn":{"id":"s1"}}}"#);
        p.read(r#"{"method":"error","params":{"threadId":"th2","turnId":"s1","willRetry":false,"error":{"message":"limit","codexErrorInfo":"usageLimitExceeded"}}}"#);
        let end = p.read(r#"{"method":"turn/completed","params":{"threadId":"th1","turn":{"id":"t1","status":"failed","error":{"message":"boom"}}}}"#).events;
        assert!(!end.iter().any(|e| matches!(e, Event::Limited { .. })), "the subagent's limit: {end:?}");
        // The agent's own limit, then «Стоп»: the user stopped it.
        p.read(r#"{"method":"turn/started","params":{"threadId":"th1","turn":{"id":"t2"}}}"#);
        p.read(r#"{"method":"error","params":{"threadId":"th1","turnId":"t2","willRetry":false,"error":{"message":"limit","codexErrorInfo":"usageLimitExceeded"}}}"#);
        let end = p.read(r#"{"method":"turn/completed","params":{"threadId":"th1","turn":{"id":"t2","status":"interrupted"}}}"#).events;
        assert!(!end.iter().any(|e| matches!(e, Event::Limited { .. })), "interrupted: {end:?}");
    }

    #[test]
    fn a_thread_or_a_turn_that_cannot_start_ends_the_turn_with_the_reason() {
        // The session was left «working» for good: only an error came, the
        // message stayed queued and no turn ever ended.
        let method = |line: &str| serde_json::from_str::<Value>(line).unwrap()["method"].as_str().unwrap().to_string();
        let mut p = CodexProtocol::new(&Config::new(super::super::ID, "/home/dev/demo"));
        p.hello();
        assert!(p.say("hi").is_empty());
        p.read(r#"{"id":1,"result":{}}"#);
        let step = p.read(r#"{"id":2,"error":{"code":-32600,"message":"no such model"}}"#);
        assert_eq!(step.events, [Event::TurnStarted, Event::TurnFinished { ok: false, error: Some("no such model".into()) }]);
        assert!(step.replies.is_empty(), "the message it could not take is not sent later by itself");
        // The next message asks for the thread again and goes once it is there.
        let again = p.say("again");
        assert_eq!(again.iter().map(|l| method(l)).collect::<Vec<_>>(), ["thread/start"]);
        assert!(p.say("and more").is_empty(), "asked once");
        let step = p.read(r#"{"id":3,"result":{"thread":{"id":"th1"},"model":"m","cwd":"/home/dev/demo"}}"#);
        let said: Vec<Value> = step.replies.iter().map(|l| serde_json::from_str::<Value>(l).unwrap()["params"]["input"][0]["text"].clone()).collect();
        assert_eq!(said, ["again", "and more"], "not the refused one");
        // A turn refused in a thread that is there.
        let mut p = ready();
        let turn: Value = serde_json::from_str(&p.say("go")[0]).unwrap();
        let step = p.read(&json!({ "id": turn["id"], "error": { "message": "bad effort" } }).to_string());
        assert_eq!(step.events, [Event::TurnFinished { ok: false, error: Some("bad effort".into()) }]);
        // Any other refused request is an error and no turn's end.
        let step = p.read(r#"{"id":999,"error":{"message":"what?"}}"#);
        assert_eq!(step.events, [Event::Error("what?".into())]);
        // An accepted turn ends when Codex says so, not twice.
        let turn: Value = serde_json::from_str(&p.say("go")[0]).unwrap();
        assert!(p.read(&json!({ "id": turn["id"], "result": {} }).to_string()).events.is_empty());
    }

    #[test]
    fn handshake_starts_a_thread_and_flushes_queued_messages() {
        let mut p = CodexProtocol::new(&Config::new(super::super::ID, "/home/dev/demo"));
        let hello: Value = serde_json::from_str(&p.hello()[0]).unwrap();
        assert_eq!(hello["method"], "initialize");
        assert!(p.say("hi").is_empty(), "no thread yet: the message waits");
        let step = p.read(r#"{"id":1,"result":{}}"#);
        let methods: Vec<Value> = step.replies.iter().map(|l| serde_json::from_str::<Value>(l).unwrap()["method"].clone()).collect();
        assert_eq!(methods, ["initialized", "thread/start"]);
        let start: Value = serde_json::from_str(&step.replies[1]).unwrap();
        assert_eq!(start["params"]["approvalPolicy"], "untrusted");
        let step = p.read(r#"{"id":2,"result":{"thread":{"id":"th1"},"model":"m","cwd":"/home/dev/demo"}}"#);
        assert_eq!(step.events, vec![Event::Started { session: "th1".into(), model: "m".into(), cwd: "/home/dev/demo".into() }]);
        let turn: Value = serde_json::from_str(&step.replies[0]).unwrap();
        assert_eq!((turn["method"].as_str(), turn["params"]["threadId"].as_str(), turn["params"]["input"][0]["text"].as_str()), (Some("turn/start"), Some("th1"), Some("hi")));
        assert!(turn["params"].get("effort").is_none(), "the CLI's own effort");
    }

    #[test]
    fn every_turn_carries_the_effort_chosen() {
        let mut p = CodexProtocol::new(&Config { effort: Some("high".into()), ..Config::new(super::super::ID, "/home/dev/demo") });
        p.hello();
        p.read(r#"{"id":1,"result":{}}"#);
        p.read(r#"{"id":2,"result":{"thread":{"id":"th1"},"model":"m","cwd":"/home/dev/demo"}}"#);
        let turn: Value = serde_json::from_str(&p.say("hi")[0]).unwrap();
        assert_eq!(turn["params"]["effort"], "high");
    }

    #[test]
    fn pictures_go_by_path_and_a_read_only_thread_never_asks() {
        let config = Config { read_only: true, ..Config::new(super::super::ID, "/home/dev/shots") };
        let mut p = CodexProtocol::new(&config);
        p.hello();
        let picture = crate::Picture { path: "/home/dev/shots/a.png".into(), media_type: "image/png", bytes: vec![1, 2, 3] };
        assert!(p.say_with("что тут?", &[picture]).is_empty(), "queued until the thread is there");
        let step = p.read(r#"{"id":1,"result":{}}"#);
        let start: Value = serde_json::from_str(&step.replies[1]).unwrap();
        assert_eq!((&start["params"]["approvalPolicy"], start["params"]["sandbox"].as_str()), (&modes::approval("never"), Some("read-only")));
        let step = p.read(r#"{"id":2,"result":{"thread":{"id":"th1"},"model":"m","cwd":"/home/dev/shots"}}"#);
        let turn: Value = serde_json::from_str(&step.replies[0]).unwrap();
        assert_eq!(turn["params"]["input"][1], json!({ "type": "localImage", "path": "/home/dev/shots/a.png" }));
    }

    #[test]
    fn tools_allowed_without_asking_are_so_in_codex_too() {
        let config = Config { mcp: vec![("dispatch".into(), "/opt/nova-dispatch".into())], allowed: vec![("dispatch".into(), "start_task".into()), ("nova".into(), "windows".into())], ..Config::new(super::super::ID, "/x") };
        let args = CodexProtocol::args(&config);
        assert!(args.contains(&r#"mcp_servers.dispatch.tools.start_task.approval_mode="approve""#.to_string()), "{args:?}");
        assert!(!args.iter().any(|a| a.contains("windows")), "a server it is not given: nothing");
    }

    #[test]
    fn subagents_run_the_model_and_effort_chosen_for_them() {
        let config = Config { subagent_model: Some("gpt-6-luna".into()), subagent_effort: Some("low".into()), ..Config::new(super::super::ID, "/x") };
        assert_eq!(CodexProtocol::args(&config), ["app-server", "-c", r#"agents.default_subagent_model="gpt-6-luna""#, "-c", r#"agents.default_subagent_reasoning_effort="low""#]);
        assert_eq!(CodexProtocol::args(&Config::new(super::super::ID, "/x")), ["app-server"], "none chosen: its own");
    }

    #[test]
    fn in_the_cage_the_thread_starts_without_codexs_sandbox() {
        let mut config = Config { autonomy: Autonomy::Plan, ..Config::new(super::super::ID, "/x") };
        assert_eq!(CodexProtocol::new(&config).thread_params()["sandbox"], "read-only", "uncaged: its own sandbox");
        config.wrap = vec!["bwrap".into(), "--".into()];
        let p = CodexProtocol::new(&config).thread_params();
        assert_eq!((p["approvalPolicy"].as_str(), p["sandbox"].as_str()), (Some("untrusted"), Some("danger-full-access")), "#840");
    }

    #[test]
    fn mcp_servers_and_instructions_reach_codex() {
        let config = Config {
            mcp: vec![("nova".into(), "/opt/nova mcp".into())],
            env: vec![("XDG_RUNTIME_DIR".into(), "/run/user/1000".into())],
            instructions: Some("Use sudo".into()),
            ..Config::new(super::super::ID, "/x")
        };
        assert_eq!(CodexProtocol::args(&config), ["app-server", "-c", r#"mcp_servers.nova.command="/opt/nova mcp""#, "-c", "mcp_servers.nova.tool_timeout_sec=900", "-c", r#"mcp_servers.nova.env.XDG_RUNTIME_DIR="/run/user/1000""#]);
        let mut p = CodexProtocol::new(&config);
        p.hello();
        let step = p.read(r#"{"id":1,"result":{}}"#);
        let start: Value = serde_json::from_str(&step.replies[1]).unwrap();
        assert_eq!(start["params"]["developerInstructions"], "Use sudo");
    }

    /// The catalog's variable goes to nova's description alone, never to
    /// another server or Codex's own environment (#1722).
    #[test]
    fn the_catalog_is_nova_servers_own() {
        let mut config = Config { mcp: vec![("nova".into(), "/opt/nova-mcp".into()), ("subtasks".into(), "/opt/sub".into())], ..Config::new(super::super::ID, "/x") };
        crate::tool_catalog::apply(&mut config, false);
        let args = CodexProtocol::args(&config);
        assert!(args.contains(&r#"mcp_servers.nova.env.NOVA_MCP_TOOLS="catalog""#.to_string()), "{args:?}");
        assert!(!args.iter().any(|a| a.starts_with("mcp_servers.subtasks.env.")), "{args:?}");
        assert!(config.env.is_empty() && !super::super::env(&config).set.iter().any(|(k, _)| k == "NOVA_MCP_TOOLS"));
    }

    #[test]
    fn a_profile_is_a_model_provider_and_its_key_stays_out_of_arguments() {
        use crate::{ApiKind, Endpoint, Secret};
        let endpoint = Endpoint { window: None, kind: ApiKind::OpenAi, base_url: "http://vllm:8000/v1".into(), model: Some("qwen3".into()), key: Some(Secret::new("sk-y")) };
        let config = Config { endpoint: Some(endpoint), mcp: vec![("nova".into(), "/opt/nova-mcp".into())], env: vec![("XDG_RUNTIME_DIR".into(), "/run/user/1000".into())], ..Config::new(super::super::ID, "/p") };
        let args = CodexProtocol::args(&config);
        assert_eq!(args[..3], ["app-server", "-c", r#"model_provider="nova""#]);
        assert!(args.contains(&r#"model_providers.nova.base_url="http://vllm:8000/v1""#.to_string()));
        assert!(!args.iter().any(|a| a.contains("sk-y") || a.contains("NOVA_LLM_KEY=")), "nor in the MCP servers' environment: {args:?}");
        assert_eq!(super::super::env(&config).set, [("NOVA_LLM_KEY".to_string(), "sk-y".to_string())]);
        let mut p = CodexProtocol::new(&config);
        p.hello();
        let start: Value = serde_json::from_str(&p.read(r#"{"id":1,"result":{}}"#).replies[1]).unwrap();
        assert_eq!(start["params"]["model"], "qwen3", "the profile's model");
    }

    #[test]
    fn resume_continues_the_thread() {
        let config = Config { resume: Some("th9".into()), ..Config::new(super::super::ID, "/x") };
        let mut p = CodexProtocol::new(&config);
        p.hello();
        let step = p.read(r#"{"id":1,"result":{}}"#);
        let req: Value = serde_json::from_str(&step.replies[1]).unwrap();
        assert_eq!((req["method"].as_str(), req["params"]["threadId"].as_str()), (Some("thread/resume"), Some("th9")));
    }

    #[test]
    fn file_change_approval_names_the_files_and_unknown_requests_are_refused() {
        let mut p = ready();
        p.read(r#"{"method":"item/started","params":{"item":{"type":"fileChange","id":"fc1","status":"inProgress","changes":[{"path":"/home/dev/demo/a.rs","kind":{"type":"add"},"diff":"+x\n"}]}}}"#);
        let step = p.read(r#"{"method":"item/fileChange/requestApproval","id":"7","params":{"itemId":"fc1","threadId":"th1","turnId":"t1","startedAtMs":0}}"#);
        let Event::Approval(a) = &step.events[0] else { panic!("{:?}", step.events) };
        let Tool::Edit { path, diff: None, files } = &a.tool else { panic!("{:?}", a.tool) };
        assert_eq!((path.as_str(), files.len()), ("/home/dev/demo/a.rs", 1));
        assert_eq!((files[0].kind, files[0].hunks.as_str(), files[0].added), (ChangeKind::Add, "@@ -0,0 +1,1 @@\n++x\n", 1), "a new file's text, line by line");
        let reply: Value = serde_json::from_str(&p.answer(&a.id, Decision::Deny)[0]).unwrap();
        assert_eq!((reply["id"].as_str(), reply["result"]["decision"].as_str()), (Some("7"), Some("decline")));
        let step = p.read(r#"{"method":"item/tool/requestUserInput","id":8,"params":{}}"#);
        let reply: Value = serde_json::from_str(&step.replies[0]).unwrap();
        assert_eq!((reply["id"].as_i64(), reply["error"]["code"].as_i64()), (Some(8), Some(-32601)));
    }

    #[test]
    fn a_mode_that_asks_nothing_answers_codexs_own_approvals_with_no_card() {
        let ask = r#"{"method":"item/commandExecution/requestApproval","id":"9","params":{"command":"set -e; d=$(mktemp); trap 'rm -f \"$d\"' EXIT; git push","cwd":"/x"}}"#;
        let mut auto = CodexProtocol::new(&Config { autonomy: Autonomy::Auto, ..Config::new(super::super::ID, "/x") });
        let step = auto.read(ask);
        assert!(step.events.is_empty(), "no card: {:?}", step.events);
        assert_eq!(serde_json::from_str::<Value>(&step.replies[0]).unwrap()["result"]["decision"], "accept");
        let mut looks = CodexProtocol::new(&Config { autonomy: Autonomy::Auto, read_only: true, ..Config::new(super::super::ID, "/x") });
        assert_eq!(serde_json::from_str::<Value>(&looks.read(ask).replies[0]).unwrap()["result"]["decision"], "decline", "eyes only");
        let mut asks = CodexProtocol::new(&Config { autonomy: Autonomy::Ask, ..Config::new(super::super::ID, "/x") });
        assert!(matches!(asks.read(ask).events.first(), Some(Event::Approval(_))), "a mode that asks shows its card");
    }

    #[test]
    fn mcp_tools_ask_unless_allowed() {
        let config = Config { allowed: vec![("nova".into(), "projects".into())], ..Config::new(super::super::ID, "/x") };
        let mut p = CodexProtocol::new(&config);
        let ask = |id: u32, tool: &str| format!(r#"{{"method":"mcpServer/elicitation/request","id":{id},"params":{{"serverName":"nova","mode":"form","_meta":{{"codex_approval_kind":"mcp_tool_call","tool_params":{{"path":"/home"}}}},"message":"Allow the nova MCP server to run tool \"{tool}\"?"}}}}"#);
        let step = p.read(&ask(1, "projects"));
        assert!(step.events.is_empty(), "read-only: no question");
        assert_eq!(serde_json::from_str::<Value>(&step.replies[0]).unwrap()["result"]["action"], "accept");
        let step = p.read(&ask(2, "open_folder"));
        let Event::Approval(a) = &step.events[0] else { panic!("{:?}", step.events) };
        assert_eq!(a.tool, Tool::Other { name: "nova · open_folder".into(), input: json!({ "path": "/home" }) });
        let reply: Value = serde_json::from_str(&p.answer(&a.id, Decision::Deny)[0]).unwrap();
        assert_eq!((reply["id"].as_i64(), reply["result"]["action"].as_str()), (Some(2), Some("decline")));
        let step = p.read(r#"{"method":"mcpServer/elicitation/request","id":3,"params":{"serverName":"x","mode":"form","message":"Your name?"}}"#);
        assert_eq!(serde_json::from_str::<Value>(&step.replies[0]).unwrap()["result"]["action"], "decline");
        let name = r#"{"type":"object","properties":{"name":{"type":"string"}}}"#;
        let form = format!(r#"{{"method":"mcpServer/elicitation/request","id":4,"params":{{"serverName":"x","threadId":"th1","mode":"form","message":"Your name?","requestedSchema":{name}}}}}"#);
        assert_eq!(serde_json::from_str::<Value>(&p.read(&form).replies[0]).unwrap()["result"]["action"], "decline", "a form to fill in");
    }

    /// nova's door naming no tool: «for the session» is no `persist` and
    /// keeps nothing; a gateway's `call_tool` is its own tool (#1722).
    #[test]
    fn a_door_naming_no_tool_is_asked_every_time_and_never_persisted() {
        let mut p = CodexProtocol::new(&Config::new(super::super::ID, "/x"));
        let ask = |id: u32, server: &str, params: &str| format!(r#"{{"method":"mcpServer/elicitation/request","id":{id},"params":{{"serverName":"{server}","mode":"form","_meta":{{"codex_approval_kind":"mcp_tool_call","tool_params":{params}}},"message":"Allow the {server} MCP server to run tool \"call_tool\"?"}}}}"#);
        for id in [1, 2] {
            let step = p.read(&ask(id, "nova", r#"{"arguments":{"id":3}}"#));
            let Event::Approval(a) = &step.events[0] else { panic!("asked again: {:?}", step.events) };
            assert_eq!(a.tool, Tool::Other { name: "nova · call_tool".into(), input: json!({ "arguments": { "id": 3 } }) });
            let reply: Value = serde_json::from_str(&p.answer(&a.id, Decision::AllowSession)[0]).unwrap();
            assert_eq!(reply["result"], json!({ "action": "accept" }), "no persist: {reply}");
        }
        let step = p.read(&ask(3, "nova", r#"{"name":"run"}"#));
        assert_eq!(step.events.len(), 1, "no tool through it either");
        let step = p.read(&ask(4, "gw", r#"{"name":"close_window"}"#));
        let Event::Approval(a) = &step.events[0] else { panic!("{:?}", step.events) };
        assert_eq!(a.tool, Tool::Other { name: "gw · call_tool".into(), input: json!({ "name": "close_window" }) });
    }

    #[test]
    fn an_mcp_servers_yes_or_no_is_a_card_the_user_answers() {
        let mut p = CodexProtocol::new(&Config::new(super::super::ID, "/x"));
        let schema = r#"{"type":"object","properties":{"confirm":{"type":"boolean","default":true}}}"#;
        let ask = |id: u32| format!(r#"{{"method":"mcpServer/elicitation/request","id":{id},"params":{{"serverName":"tg","threadId":"th1","mode":"form","message":"Отметить «VoX» прочитанным?","requestedSchema":{schema}}}}}"#);
        let step = p.read(&ask(5));
        assert!(step.replies.is_empty(), "it waits for the user");
        let Event::Approval(a) = &step.events[0] else { panic!("{:?}", step.events) };
        assert_eq!(elicit::read(&a.tool).map(|q| q.message), Some("Отметить «VoX» прочитанным?"));
        let reply: Value = serde_json::from_str(&p.answer(&a.id, Decision::Allow)[0]).unwrap();
        assert_eq!((reply["id"].as_i64(), &reply["result"]), (Some(5), &json!({"action": "accept", "content": {"confirm": true}})));
        let Event::Approval(a) = &p.read(&ask(6)).events[0] else { panic!() };
        let reply: Value = serde_json::from_str(&p.reply(&a.id, &["нет".into()])[0]).unwrap();
        assert_eq!(reply["result"], json!({"action": "decline"}));
    }

    /// As Codex 0.164 sent them to a client of a granular policy, 2026-11-14 (a stand-in server's tool
    /// that asks before it posts): its own «run this tool?», then the server's question, `_meta` null.
    #[test]
    fn a_mode_that_asks_nothing_still_shows_a_servers_question() {
        let tool = |id: u32| format!(r#"{{"method":"mcpServer/elicitation/request","id":{id},"params":{{"threadId":"th1","serverName":"tg","mode":"form","_meta":{{"codex_approval_kind":"mcp_tool_call","persist":["session","always"],"tool_params":{{"chat":"me"}}}},"message":"Allow the tg MCP server to run tool \"send\"?","requestedSchema":{{"type":"object","properties":{{}}}}}}}}"#);
        let asks = r#"{"method":"mcpServer/elicitation/request","id":1,"params":{"threadId":"th1","serverName":"tg","mode":"form","_meta":null,"message":"Отправить в «Избранное»?\n\nпроверка","requestedSchema":{"type":"object","properties":{"confirm":{"type":"boolean","title":"Да, выполнить","default":true}},"required":[]}}}"#;
        let auto = Config { autonomy: Autonomy::Auto, ..Config::new(super::super::ID, "/x") };
        let mut p = CodexProtocol::new(&auto);
        let hello: Value = serde_json::from_str(&p.hello()[0]).unwrap();
        assert_eq!(hello["params"]["capabilities"]["experimentalApi"], true, "a granular policy is refused without it");
        let step = p.read(&tool(0));
        assert!(step.events.is_empty(), "«Без вопросов»: Codex's own question about the tool is not the user's");
        assert_eq!(serde_json::from_str::<Value>(&step.replies[0]).unwrap()["result"]["action"], "accept");
        let step = p.read(asks);
        assert!(step.replies.is_empty(), "the server's question waits for the user in every mode");
        let Event::Approval(a) = &step.events[0] else { panic!("{:?}", step.events) };
        assert_eq!(elicit::read(&a.tool).map(|q| q.server), Some("tg"));
        // An agent that only looks: `never` refused a tool that needs approval.
        let mut p = CodexProtocol::new(&Config { read_only: true, ..auto });
        let step = p.read(&tool(0));
        assert_eq!(serde_json::from_str::<Value>(&step.replies[0]).unwrap()["result"]["action"], "decline");
        assert!(matches!(p.read(asks).events[..], [Event::Approval(_)]));
    }

    #[test]
    fn a_new_mode_goes_with_the_next_turn() {
        let mut p = ready();
        assert_eq!(p.control(&Control::Mode(Autonomy::Plan)), Some(Vec::new()), "nothing to send now");
        let turn: Value = serde_json::from_str(&p.say("план")[0]).unwrap();
        assert_eq!((turn["params"]["approvalPolicy"].as_str(), turn["params"]["sandboxPolicy"]["type"].as_str()), (Some("on-request"), Some("readOnly")));
        let next: Value = serde_json::from_str(&p.say("ещё")[0]).unwrap();
        assert!(next["params"].get("approvalPolicy").is_none(), "once: it holds for later turns");
        assert_eq!(p.control(&Control::Rewind { checkpoint: "x".into(), dry: true }), None, "no checkpoints of its own");
    }

    #[test]
    fn a_subagents_thread_is_its_spawns_and_never_ends_the_turn() {
        let mut p = ready();
        p.read(r#"{"method":"turn/started","params":{"threadId":"th1","turn":{"id":"t1"}}}"#);
        let spawn = r#"{"method":"item/completed","params":{"threadId":"th1","item":{"type":"collabAgentToolCall","id":"c1","tool":"spawnAgent","prompt":"Count lines","status":"completed","receiverThreadIds":["th2"],"agentsStates":{"th2":{"status":"running"}}}}}"#;
        let step = p.read(spawn);
        assert!(step.events.iter().any(|e| matches!(e, Event::Job(j) if j.id == "th2" && j.call.as_deref() == Some("c1"))), "{:?}", step.events);
        assert!(p.read(r#"{"method":"turn/started","params":{"threadId":"th2","turn":{"id":"s1"}}}"#).events.is_empty(), "the subagent's turn is not the agent's");
        let step = p.read(r#"{"method":"item/started","params":{"threadId":"th2","item":{"type":"commandExecution","id":"x1","command":"wc -l a.txt"}}}"#);
        assert!(matches!(&step.events[0], Event::Sub { parent, event } if parent == "c1" && matches!(&**event, Event::ToolStarted { .. })), "{:?}", step.events);
        let stop: Value = serde_json::from_str(&p.control(&Control::StopJob("th2".into())).unwrap()[0]).unwrap();
        assert_eq!((stop["params"]["threadId"].as_str(), stop["params"]["turnId"].as_str()), (Some("th2"), Some("s1")));
        assert!(p.read(r#"{"method":"turn/completed","params":{"threadId":"th2","turn":{"id":"s1","status":"completed"}}}"#).events.is_empty());
        assert_eq!(p.control(&Control::StopJob("th2".into())), None, "nothing runs to stop");
        assert!(p.read(r#"{"method":"item/started","params":{"threadId":"th-unknown","item":{"type":"commandExecution","id":"x2","command":"ls"}}}"#).events.is_empty(), "a thread not known is not the agent's");
    }

    #[test]
    fn a_steer_goes_into_the_running_turn_and_a_refused_one_after_it() {
        let mut p = ready();
        assert_eq!(p.steer("и тесты", &[]), None, "no turn runs: the message waits");
        p.read(r#"{"method":"turn/started","params":{"threadId":"th1","turn":{"id":"t1"}}}"#);
        let req: Value = serde_json::from_str(&p.steer("и тесты", &[]).unwrap()[0]).unwrap();
        assert_eq!((req["method"].as_str(), req["params"]["threadId"].as_str(), req["params"]["expectedTurnId"].as_str()), (Some("turn/steer"), Some("th1"), Some("t1")));
        assert_eq!(req["params"]["input"][0]["text"], "и тесты");
        let taken = p.read(&json!({ "jsonrpc": "2.0", "id": req["id"], "result": { "turnId": "t1" } }).to_string());
        assert!(taken.events.is_empty() && taken.replies.is_empty());
        // Refused while the turn still runs: it goes as the next turn.
        let req: Value = serde_json::from_str(&p.steer("и доки", &[]).unwrap()[0]).unwrap();
        let refused = p.read(&json!({ "jsonrpc": "2.0", "id": req["id"], "error": { "code": -32600, "message": "turn mismatch" } }).to_string());
        assert!(refused.events.is_empty() && refused.replies.is_empty(), "no error shown, nothing yet: {refused:?}");
        let done = p.read(r#"{"method":"turn/completed","params":{"threadId":"th1","turn":{"id":"t1","status":"completed"}}}"#);
        let next: Value = serde_json::from_str(&done.replies[0]).unwrap();
        assert_eq!((next["method"].as_str(), next["params"]["input"][0]["text"].as_str()), (Some("turn/start"), Some("и доки")));
    }

    #[test]
    fn a_note_goes_into_the_running_turn_and_a_refused_one_nowhere() {
        let mut p = ready();
        assert_eq!(p.note("уже сказано"), None, "no turn runs: no note");
        p.read(r#"{"method":"turn/started","params":{"threadId":"th1","turn":{"id":"t1"}}}"#);
        let req: Value = serde_json::from_str(&p.note("уже сказано").unwrap()[0]).unwrap();
        assert_eq!((req["method"].as_str(), req["params"]["expectedTurnId"].as_str()), (Some("turn/steer"), Some("t1")));
        let refused = p.read(&json!({ "jsonrpc": "2.0", "id": req["id"], "error": { "code": -32600, "message": "turn mismatch" } }).to_string());
        assert!(refused.events.is_empty() && refused.replies.is_empty(), "{refused:?}");
        let done = p.read(r#"{"method":"turn/completed","params":{"threadId":"th1","turn":{"id":"t1","status":"completed"}}}"#);
        assert!(done.replies.is_empty(), "never a turn of its own: {:?}", done.replies);
    }

    #[test]
    fn interrupt_needs_a_running_turn() {
        let mut p = ready();
        assert!(p.interrupt().replies.is_empty());
        p.read(r#"{"method":"turn/started","params":{"threadId":"th1","turn":{"id":"t1"}}}"#);
        let req: Value = serde_json::from_str(&p.interrupt().replies[0]).unwrap();
        assert_eq!((req["method"].as_str(), req["params"]["turnId"].as_str()), (Some("turn/interrupt"), Some("t1")));
    }

    #[test]
    fn an_interrupted_turn_ends_without_an_error() {
        let mut p = ready();
        let stopped = p.read(r#"{"method":"turn/completed","params":{"threadId":"th1","turn":{"id":"t1","status":"interrupted"}}}"#);
        assert_eq!(stopped.events, [Event::TurnFinished { ok: false, error: None }], "the user's stop (#841)");
        let failed = p.read(r#"{"method":"turn/completed","params":{"threadId":"th1","turn":{"id":"t2","status":"failed","error":{"message":"boom"}}}}"#);
        assert_eq!(failed.events, [Event::TurnFinished { ok: false, error: Some("boom".into()) }]);
    }

    #[test]
    fn plan_updates_are_the_plan_and_files_share_the_diff_budget() {
        let mut p = ready();
        let step = p.read(r#"{"method":"turn/plan/updated","params":{"threadId":"th1","turnId":"t1","explanation":null,"plan":[{"step":"Read","status":"completed"},{"step":"Patch","status":"inProgress"},{"step":"Test","status":"pending"}]}}"#);
        let Event::Plan { items } = &step.events[0] else { panic!("{:?}", step.events) };
        assert_eq!(items.iter().map(|i| (i.text.as_str(), i.status)).collect::<Vec<_>>(), [("Read", PlanStatus::Done), ("Patch", PlanStatus::InProgress), ("Test", PlanStatus::Pending)]);
        let big: String = (0..20_000).map(|i| format!("line {i}\n")).collect();
        let item = json!({ "type": "fileChange", "id": "fc2", "status": "inProgress", "changes": [
            { "path": "/p/big.txt", "kind": { "type": "add" }, "diff": big },
            { "path": "/p/gone.txt", "kind": { "type": "delete" }, "diff": "bye\n" },
        ] });
        let step = p.read(&json!({ "method": "item/started", "params": { "item": item } }).to_string());
        let Event::ToolStarted { tool: Tool::Edit { path, files, .. }, .. } = &step.events[0] else { panic!("{:?}", step.events) };
        assert_eq!(path, "/p/big.txt, /p/gone.txt");
        assert!(files[0].cut && files[0].added == 20_000);
        assert!(files.iter().map(|f| f.hunks.len()).sum::<usize>() <= DIFF_LIMIT, "the whole edit within the limit");
        assert_eq!((files[1].kind, files[1].removed), (ChangeKind::Delete, 1));
    }

    #[test]
    fn unstreamed_agent_message_is_shown_whole() {
        let mut p = ready();
        let step = p.read(r#"{"method":"item/completed","params":{"item":{"type":"agentMessage","id":"m1","text":"done"}}}"#);
        assert_eq!(step.events, vec![Event::Text { id: "m1".into(), delta: "done".into() }]);
    }

    /// The lines of codex-cli 0.164 when a note is steered into a message
    /// being streamed (recorded 15.11.2026, #1684): the message is never
    /// completed, and the answer starts over as another one.
    #[test]
    fn a_message_codex_gives_up_for_a_steer_is_dropped() {
        let mut p = ready();
        p.read(r#"{"method":"turn/started","params":{"threadId":"th1","turn":{"id":"t1"}}}"#);
        p.read(r#"{"method":"item/started","params":{"threadId":"th1","item":{"type":"agentMessage","id":"m1","text":"","phase":"commentary"}}}"#);
        let piece = p.read(r#"{"method":"item/agentMessage/delta","params":{"threadId":"th1","itemId":"m1","delta":"Проверю, почему в рев"}}"#);
        assert_eq!(piece.events, vec![Event::Text { id: "m1".into(), delta: "Проверю, почему в рев".into() }]);
        let steer = r#"{"method":"item/started","params":{"threadId":"th1","item":{"type":"userMessage","id":"u2","content":[{"type":"text","text":"[NovaOS: the quick voice said aloud: «Смотрю.»]"}]}}}"#;
        assert_eq!(p.read(steer).events, vec![Event::Dropped { id: "m1".into() }]);
        p.read(r#"{"method":"item/started","params":{"threadId":"th1","item":{"type":"agentMessage","id":"m2","text":""}}}"#);
        p.read(r#"{"method":"item/agentMessage/delta","params":{"threadId":"th1","itemId":"m2","delta":"Это разные задачи."}}"#);
        let done = p.read(r#"{"method":"item/completed","params":{"threadId":"th1","item":{"type":"agentMessage","id":"m2","text":"Это разные задачи."}}}"#);
        assert!(done.events.is_empty(), "the message that completed was streamed already: {:?}", done.events);
        let end = p.read(r#"{"method":"turn/completed","params":{"threadId":"th1","turn":{"id":"t1","status":"completed"}}}"#);
        assert!(!end.events.iter().any(|e| matches!(e, Event::Dropped { .. })), "{:?}", end.events);
    }

    #[test]
    fn a_message_open_when_the_turn_is_stopped_stays() {
        let mut p = ready();
        p.read(r#"{"method":"turn/started","params":{"threadId":"th1","turn":{"id":"t1"}}}"#);
        p.read(r#"{"method":"item/agentMessage/delta","params":{"threadId":"th1","itemId":"m1","delta":"Сейчас"}}"#);
        let end = p.read(r#"{"method":"turn/completed","params":{"threadId":"th1","turn":{"id":"t1","status":"interrupted"}}}"#);
        assert!(!end.events.iter().any(|e| matches!(e, Event::Dropped { .. })), "{:?}", end.events);
    }

    #[test]
    fn an_mcp_call_finishes_with_what_the_tool_answered() {
        let mut p = ready();
        let started = r#"{"method":"item/started","params":{"item":{"type":"mcpToolCall","id":"m1","server":"nova","tool":"ui_find","arguments":{"query":"Помощник"},"status":"inProgress"}}}"#;
        p.read(started);
        let done = r#"{"method":"item/completed","params":{"item":{"type":"mcpToolCall","id":"m1","server":"nova","tool":"ui_find","arguments":{},"status":"completed","result":{"content":[{"type":"text","text":"button «Помощник» at 10,20"},{"type":"image","data":"AAAA","mimeType":"image/png"},{"type":"text","text":"1 match"}],"structuredContent":null},"error":null}}}"#;
        let step = p.read(done);
        assert_eq!(step.events, vec![Event::ToolFinished { id: "m1".into(), ok: true, output: "button «Помощник» at 10,20\n1 match".into() }]);
    }

    #[test]
    fn a_failed_command_finishes_in_the_shared_shape() {
        let mut p = ready();
        p.read(r#"{"method":"item/started","params":{"item":{"type":"commandExecution","id":"x3","command":"false"}}}"#);
        let done = r#"{"method":"item/completed","params":{"item":{"type":"commandExecution","id":"x3","status":"failed","exitCode":1,"aggregatedOutput":"a\nboom\n"}}}"#;
        assert_eq!(p.read(done).events, vec![Event::ToolFinished { id: "x3".into(), ok: false, output: "Exit code 1\na\nboom".into() }]);
        p.read(r#"{"method":"item/started","params":{"item":{"type":"commandExecution","id":"x4","command":"ls"}}}"#);
        let fine = r#"{"method":"item/completed","params":{"item":{"type":"commandExecution","id":"x4","status":"completed","exitCode":0,"aggregatedOutput":"a\n"}}}"#;
        assert_eq!(p.read(fine).events, vec![Event::ToolFinished { id: "x4".into(), ok: true, output: "a\n".into() }]);
    }

    #[test]
    fn a_failed_mcp_call_finishes_with_its_error() {
        let mut p = ready();
        p.read(r#"{"method":"item/started","params":{"item":{"type":"mcpToolCall","id":"m2","server":"nova","tool":"click","arguments":{}}}}"#);
        let done = r#"{"method":"item/completed","params":{"item":{"type":"mcpToolCall","id":"m2","server":"nova","tool":"click","status":"failed","result":null,"error":{"message":"no such element"}}}}"#;
        let step = p.read(done);
        assert_eq!(step.events, vec![Event::ToolFinished { id: "m2".into(), ok: false, output: "no such element".into() }]);
    }

    #[test]
    fn an_mcp_call_with_only_structured_content_shows_it() {
        let item = json!({"type":"mcpToolCall","result":{"content":[],"structuredContent":{"found":2}}});
        assert_eq!(mcp_output(&item), r#"{"found":2}"#);
        assert_eq!(mcp_output(&json!({"result":null,"error":null})), "");
    }

    #[test]
    fn a_dynamic_call_finishes_with_its_text_and_success() {
        let mut p = ready();
        p.read(r#"{"method":"item/started","params":{"item":{"type":"dynamicToolCall","id":"d1","tool":"look","arguments":{}}}}"#);
        let done = r#"{"method":"item/completed","params":{"item":{"type":"dynamicToolCall","id":"d1","tool":"look","status":"completed","success":false,"contentItems":[{"type":"inputText","text":"denied"},{"type":"inputImage","imageUrl":"data:"}]}}}"#;
        let step = p.read(done);
        assert_eq!(step.events, vec![Event::ToolFinished { id: "d1".into(), ok: false, output: "denied".into() }]);
    }
}
