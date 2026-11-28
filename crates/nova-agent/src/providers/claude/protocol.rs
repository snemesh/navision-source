// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Claude Code in `--print` mode with JSON lines both ways.
//!
//! The CLI writes `system`, `stream_event`, `assistant`, `user`,
//! `rate_limit_event` and `result` messages, and asks for permission with a
//! `control_request` of subtype `can_use_tool`, which waits for our
//! `control_response`. That request only reaches us with
//! `--permission-prompt-tool stdio`; without it the CLI denies on its own.
//!
//! Text comes from the partial `stream_event`s, tool calls from the whole
//! `assistant` messages (their input is complete there). Messages of
//! subagents (`parent_tool_use_id` set) become [`Event::Sub`]s of the call
//! that started them ([`super::subagents`]); background jobs, [`Event::Job`]s
//! ([`super::jobs`]). Edits carry their change as hunks, made from the
//! tool's input (`old_string` → `new_string`, a written file's lines).
//!
//! The CLI echoes each user message (`--replay-user-messages`) with its
//! id, which is the checkpoint of the files it keeps before that message
//! (`CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING`): [`Event::Checkpoint`].
//! Modes, stopping jobs and rewinds are control requests ([`super::control`]).
//!
//! The agent's plan is not a tool call for the window but [`Event::Plan`]:
//! `TodoWrite` gives the whole list, the newer task tools build it a step
//! at a time (`TaskCreate` makes one, its result names its id; `TaskUpdate`
//! changes its status). Their cards and results are left out.

use crate::words::agents as w;
use super::{
    context::Fill,
    control::{self, Controls},
    grants::Grants,
    jobs::Jobs,
    said::Said,
};
use crate::{
    diff::{ChangeKind, FileDiff, DIFF_LIMIT},
    event::{Approval, Decision, Event, Limits, PlanItem, PlanStatus, Tool, PLAN_TOOL},
    elicit, question, tool_catalog::Asked, Autonomy, Config, Control, Protocol, Step,
};
use serde_json::{json, Value};
use std::collections::HashMap;

pub struct ClaudeProtocol {
    /// Permission requests waiting for an answer: tool input, the CLI's
    /// suggested rules (sent back for "allow for the session"), the tool
    /// by its CLI name when "for the session" is ours to keep ([`Grants`])
    /// and whether it is a plan handed over ([`PLAN_TOOL`]).
    pending: HashMap<String, (Value, Value, Option<String>, bool)>,
    /// MCP tools allowed for the session that the CLI would ask about again.
    grants: Grants,
    /// MCP tools allowed without asking (`mcp__SERVER__TOOL`): the CLI
    /// knows them too, but not inside the catalog's `call_tool`.
    allowed: Vec<String>,
    /// MCP servers' yes-or-no questions waiting for the user ([`elicit`]).
    asked: HashMap<String, elicit::Waiting>,
    started: bool,
    in_turn: bool,
    /// Messages said that no `result` answered yet ([`Said`]): a stop stops
    /// the next one even before the CLI says it began (it starts its MCP
    /// servers first, for seconds).
    said: Said,
    interrupts: u64,
    /// The user stopped the running turn: the CLI ends it with
    /// `error_during_execution`, which is a stop, not a failure (#780).
    stopping: bool,
    /// The agent's tasks so far (task tools): their ids and steps.
    tasks: Vec<(String, PlanItem)>,
    /// Calls of the plan's tools, left out of the transcript; a
    /// `TaskCreate`'s step waits here for the id its result gives.
    planning: HashMap<String, Option<String>>,
    jobs: Jobs,
    /// How full the context is, told at each turn's end.
    fill: Fill,
    controls: Controls,
    /// The mode it works in as last told, and the one it planned from (an
    /// accepted plan goes back to it).
    mode: Autonomy,
    before_plan: Autonomy,
    /// A mode to tell the window with the next line read (an accepted plan).
    announce: Option<Autonomy>,
    /// The CLI keeps checkpoints: user messages it echoes are them.
    checkpoints: bool,
    /// It works on the user's own server (an LLM profile): a refused key
    /// is not the user's login and will not mend by retrying.
    on_server: bool,
    /// This turn was ended because the server refused the key: the CLI's
    /// own end of it, after its retries, is not told again.
    refused: bool,
    mcp: super::mcp::Mcp,
    /// What it offers after `/` ([`super::commands`]).
    commands: super::commands::Commands,
    /// The limits that stop this turn ([`Event::Limited`]).
    blocked: crate::limited::Blocked,
    /// The session in Claude's own apps too ([`super::bridge`]).
    bridge: super::bridge::Bridge,
}

/// Claude's tools that write, run or reach out: none of them for an agent
/// that only looks ([`Config::read_only`]). Nor a question card: such an
/// agent (the dispatcher, a one-shot look) asks in words, and its card
/// came as «Разрешить агенту?» with the question never shown (seen live
/// 2026-10-29).
/// The id of our `initialize`: its answer lists the commands ([`super::commands`]).
const HELLO: &str = "nova-init";
const READ_ONLY_DENIED: [&str; 8] = ["Bash", "Edit", "Write", "MultiEdit", "NotebookEdit", "WebFetch", "WebSearch", crate::event::QUESTION_TOOL];

/// Whether a retry is for a refused key: HTTP 401 or 403, or Claude
/// Code's own word for it.
fn key_refused(retry: &Value) -> bool {
    matches!(retry["error_status"].as_u64(), Some(401 | 403)) || str_of(&retry["error"]) == "authentication_failed"
}

impl ClaudeProtocol {
    pub fn new() -> Self {
        Self {
            pending: HashMap::new(),
            grants: Grants::default(),
            allowed: Vec::new(),
            asked: HashMap::new(),
            started: false,
            in_turn: false,
            said: Said::default(),
            interrupts: 0,
            stopping: false,
            tasks: Vec::new(),
            planning: HashMap::new(),
            jobs: Jobs::default(),
            fill: Fill::default(),
            controls: Controls::default(),
            mode: Autonomy::Ask,
            before_plan: Autonomy::Ask,
            announce: None,
            checkpoints: true,
            on_server: false,
            refused: false,
            mcp: Default::default(),
            commands: Default::default(),
            blocked: Default::default(),
            bridge: Default::default(),
        }
    }

    /// The protocol of a session of `config`: its mode, and checkpoints
    /// unless it only looks.
    pub fn of(config: &Config) -> Self {
        let mode = config.autonomy;
        let on_server = config.endpoint_for(super::ID).is_some();
        // Published only where claude.ai's login runs it, with tools: not on
        // the user's own server, not a side question, not a look.
        let publish = config.publish.clone().filter(|_| !on_server && !config.aside && !config.read_only);
        let before_plan = if mode == Autonomy::Plan { Autonomy::Ask } else { mode };
        let allowed = config.allowed.iter().map(|(server, tool)| format!("mcp__{server}__{tool}")).collect();
        Self { mode, before_plan, checkpoints: !config.read_only, on_server, allowed, bridge: super::bridge::Bridge::new(publish), ..Self::new() }
    }

    /// Mode `mode` is in force now: the window hears of a change.
    fn moved_to(&mut self, mode: Autonomy, events: &mut Vec<Event>) {
        if mode != self.mode {
            if mode == Autonomy::Plan {
                self.before_plan = self.mode;
            }
            self.mode = mode;
            events.push(Event::Mode { mode });
        }
    }

    /// Command line arguments for `config`.
    pub fn args(config: &Config) -> Vec<String> {
        // «Без вопросов» runs with no checks of the CLI's own; «Авто» is its
        // auto mode, which asks a classifier on the server about every
        // command and refuses the command when that classifier does not
        // answer — the user's choice, not the default. The cage
        // (`nova_cage`) and the root broker are what bound the agent.
        let mode = control::arg_name(config.autonomy);
        // Every user message is echoed with its id: the checkpoint of the
        // files before it. «Без вопросов» may be chosen while it runs: the
        // CLI refuses to switch to it unless allowed at start (2.1.311,
        // `bypass_not_launched`); allowed is not on.
        let mut args: Vec<String> = [
            "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
            "--include-partial-messages", "--replay-user-messages", "--permission-prompt-tool", "stdio", "--permission-mode", mode,
        ]
        .map(String::from)
        .into();
        if !config.read_only {
            args.push("--allow-dangerously-skip-permissions".into());
        }
        let endpoint = config.endpoint_for(super::ID);
        if let Some(endpoint) = endpoint {
            args.extend(super::server::args(endpoint));
        }
        if let Some(model) = config.model() {
            args.extend(["--model".into(), model.to_string()]);
        }
        if let Some(effort) = config.effort.as_deref().filter(|_| endpoint.is_none()) {
            args.extend(["--effort".into(), effort.to_string()]);
        }
        if let Some(session) = &config.resume {
            args.extend(["--resume".into(), session.clone()]);
        }
        if config.aside {
            // A copy of the conversation that keeps nothing and does nothing.
            args.extend(["--fork-session", "--no-session-persistence", "--tools", "", "--strict-mcp-config"].map(String::from));
            return args;
        }
        // Its project's skills and NovaOS's pack ([`crate::skills`]).
        args.extend(super::skills::args(&config.skills, &config.cwd));
        if !config.mcp.is_empty() {
            args.extend(["--mcp-config".into(), super::mcp::servers(config).to_string()]);
        }
        if !config.allowed.is_empty() {
            let tools: Vec<String> = config.allowed.iter().map(|(server, tool)| format!("mcp__{server}__{tool}")).collect();
            args.extend(["--allowedTools".into(), tools.join(",")]);
        }
        if let Some(text) = &config.instructions {
            args.extend(["--append-system-prompt".into(), text.clone()]);
        }
        if config.read_only {
            args.extend(["--disallowedTools".into(), READ_ONLY_DENIED.join(",")]);
        }
        args
    }

    fn turn(&mut self, events: &mut Vec<Event>) {
        if !self.in_turn {
            self.in_turn = true;
            self.refused = false;
            events.push(Event::TurnStarted);
        }
    }

    fn stream(&mut self, msg: &Value, events: &mut Vec<Event>) {
        let ev = &msg["event"];
        let id = format!("{}:{}", str_of(&msg["api_message_id"]), ev["index"].as_u64().unwrap_or(0));
        match (str_of(&ev["type"]), str_of(&ev["content_block"]["type"]), str_of(&ev["delta"]["type"])) {
            ("content_block_start", "thinking", _) => events.push(Event::Thinking { id, delta: String::new() }),
            ("content_block_delta", _, "text_delta") => events.push(Event::Text { id, delta: str_of(&ev["delta"]["text"]).into() }),
            ("content_block_delta", _, "thinking_delta") => {
                let delta = str_of(&ev["delta"]["thinking"]);
                if !delta.is_empty() {
                    events.push(Event::Thinking { id, delta: delta.into() });
                }
            }
            _ => {}
        }
    }

    fn permission(&mut self, msg: &Value, step: &mut Step) {
        let id = str_of(&msg["request_id"]).to_string();
        let req = &msg["request"];
        if str_of(&req["subtype"]) == "elicitation" {
            return self.elicitation(id, req, step);
        }
        if str_of(&req["subtype"]) != "can_use_tool" {
            // Hooks, SDK MCP servers and the like: we register none.
            step.replies.push(line(&json!({
                "type": "control_response",
                "response": { "subtype": "error", "request_id": id, "error": "not supported by NovaOS" },
            })));
            return;
        }
        let input = req["input"].clone();
        // Through nova's catalog: asked and allowed as the tool it runs, kept
        // here by that name, never as a rule for the door to every tool; the
        // door naming no tool is asked as itself and never kept.
        let asked = crate::tool_catalog::asked_named(str_of(&req["tool_name"]), &input);
        let (name, shown) = match &asked {
            Asked::Runs { tool, args } => (tool.as_str(), args),
            _ => (str_of(&req["tool_name"]), &input),
        };
        // Allowed for the session on an earlier card ([`Grants`]), or
        // without asking inside the catalog: no card.
        let unasked = match &asked {
            Asked::Runs { .. } => self.grants.allowed(name) || self.allowed.iter().any(|a| a == name),
            Asked::Unnamed => false,
            Asked::Tool => self.grants.allowed(name),
        };
        // «Без вопросов» asked anyway — an `ask` rule or a hook of the person's linked settings ([`Grants`]):
        // nothing is asked in this mode, as Codex's (2026-11-20: a dispatcher stood five hours on a card of its
        // own). A question to the person and a plan handed over stay cards: they are not permissions.
        let questions = name == crate::event::QUESTION_TOOL || name == PLAN_TOOL;
        if unasked || (self.mode == Autonomy::Auto && !questions) {
            step.replies.extend(respond(&id, json!({ "behavior": "allow", "updatedInput": input })));
            return;
        }
        let tool = tool(name, shown);
        let reason = req["decision_reason"].as_str().map(String::from);
        let keep = match &asked {
            Asked::Runs { .. } => Some(name.to_string()),
            Asked::Unnamed => None,
            Asked::Tool => Grants::ours(req).then(|| name.to_string()),
        };
        let suggestions = if asked.door() { Value::Null } else { req["permission_suggestions"].clone() };
        let plan = name == PLAN_TOOL;
        self.pending.insert(id.clone(), (input, suggestions, keep, plan));
        step.events.push(Event::Approval(Approval { id, tool, reason }));
    }

    /// An MCP server asks the user (2.1.319: `mcp_server_name`, `message`,
    /// `mode`, `requested_schema`): a yes or no is a card, the rest declined.
    fn elicitation(&mut self, id: String, req: &Value, step: &mut Step) {
        let schema = &req["requested_schema"];
        match elicit::confirmation(str_of(&req["mcp_server_name"]), str_of(&req["message"]), str_of(&req["mode"]), schema) {
            Some((tool, waiting)) => {
                self.asked.insert(id.clone(), waiting);
                step.events.push(Event::Approval(Approval { id, tool, reason: None }));
            }
            None => step.replies.extend(respond(&id, elicit::declined())),
        }
    }

    /// A call of the plan's tools: the plan as it is now, instead of a
    /// tool card. False for any other tool.
    fn plan_call(&mut self, id: &str, name: &str, input: &Value, events: &mut Vec<Event>) -> bool {
        match name {
            "TodoWrite" => {
                let items = input["todos"].as_array().into_iter().flatten().map(|t| PlanItem { text: str_of(&t["content"]).into(), status: status(&t["status"]) }).collect();
                events.push(Event::Plan { items });
                self.planning.insert(id.into(), None);
            }
            "TaskCreate" => {
                self.planning.insert(id.into(), Some(str_of(&input["subject"]).into()));
            }
            "TaskUpdate" => {
                let task = str_of(&input["taskId"]);
                if str_of(&input["status"]) == "deleted" {
                    self.tasks.retain(|(t, _)| t != task);
                } else if let Some((_, item)) = self.tasks.iter_mut().find(|(t, _)| t == task) {
                    if input["status"].is_string() {
                        item.status = status(&input["status"]);
                    }
                    if let Some(subject) = input["subject"].as_str() {
                        item.text = subject.into();
                    }
                }
                events.push(self.task_plan());
                self.planning.insert(id.into(), None);
            }
            "TaskList" | "TaskGet" => {
                self.planning.insert(id.into(), None);
            }
            _ => return false,
        }
        true
    }

    /// The result of a plan tool's call: a made task takes its id (from
    /// the structured result, else "Task #3 created…").
    fn task_made(&mut self, step: Option<String>, result: &Value, text: &str, events: &mut Vec<Event>) {
        let Some(step) = step else { return };
        let id = result["task"]["id"].as_str().map(String::from).or_else(|| {
            let number: String = text.split_once('#')?.1.chars().take_while(char::is_ascii_digit).collect();
            (!number.is_empty()).then_some(number)
        });
        if let Some(id) = id {
            self.tasks.push((id, PlanItem { text: step, status: PlanStatus::Pending }));
            events.push(self.task_plan());
        }
    }

    fn task_plan(&self) -> Event {
        Event::Plan { items: self.tasks.iter().map(|(_, item)| item.clone()).collect() }
    }
}

/// A step's status as Claude's plan tools write it.
fn status(v: &Value) -> PlanStatus {
    match str_of(v) {
        "in_progress" => PlanStatus::InProgress,
        "completed" => PlanStatus::Done,
        _ => PlanStatus::Pending,
    }
}

impl Default for ClaudeProtocol {
    fn default() -> Self {
        Self::new()
    }
}

impl Protocol for ClaudeProtocol {
    fn hello(&mut self) -> Vec<String> {
        let hello = line(&json!({ "type": "control_request", "request_id": HELLO, "request": { "subtype": "initialize" } }));
        std::iter::once(hello).chain(self.bridge.hello()).collect()
    }

    fn read(&mut self, text: &str) -> Step {
        let mut step = Step::default();
        let Ok(msg) = serde_json::from_str::<Value>(text) else {
            tracing::debug!(line = text, "claude: not JSON");
            return step;
        };
        if let Some(mode) = self.announce.take() {
            self.moved_to(mode, &mut step.events);
        }
        if let Some(parent) = msg["parent_tool_use_id"].as_str() {
            step.events.extend(super::subagents::read(&msg, parent));
            return step;
        }
        let events = &mut step.events;
        match str_of(&msg["type"]) {
            "system" => match str_of(&msg["subtype"]) {
                "init" => {
                    if let Some(mode) = control::mode_of(str_of(&msg["permissionMode"])) {
                        self.moved_to(mode, events);
                    }
                    if !self.started {
                        self.started = true;
                        events.push(Event::Started {
                            session: str_of(&msg["session_id"]).into(),
                            model: str_of(&msg["model"]).into(),
                            cwd: str_of(&msg["cwd"]).into(),
                        });
                    }
                    events.extend(self.mcp.heard(&msg));
                    events.extend(self.commands.init(&msg));
                    // A turn of ours. With none waiting the CLI may only be up
                    // (kept for Claude's apps, `remote_keep`): a turn of its own
                    // opens with `status` or the model's output (#1806).
                    if self.said.waiting() > 0 {
                        self.turn(events);
                    }
                }
                "status" => self.turn(events),
                // Claude Code retries a refused key for minutes (ten times,
                // seen 2026-10-31): on the user's own server the turn ends
                // at the first refusal, so the chat says so at once.
                "api_retry" if self.on_server && self.in_turn && key_refused(&msg) => {
                    self.in_turn = false;
                    self.refused = true;
                    let status = msg["error_status"].as_u64().map_or(String::new(), |s| format!(" {s}"));
                    events.push(Event::TurnFinished { ok: false, error: Some(format!("Failed to authenticate. API Error:{status} {}", w::key_refused())) });
                }
                "compact_boundary" => {
                    self.fill.compacted();
                    events.push(Event::Compacted);
                }
                // Remote Control dropped the published session ([`crate::publish::Down`]).
                "bridge_state" => events.extend(crate::publish::Down::of(&msg).map(Event::RemoteDown)),
                subtype => events.extend(self.jobs.read(subtype, &msg)),
            },
            "stream_event" => {
                self.turn(events);
                self.stream(&msg, events);
            }
            "assistant" => {
                self.turn(events);
                self.fill.step(&msg);
                self.blocked.claude_answer(&msg);
                for block in msg["message"]["content"].as_array().into_iter().flatten() {
                    if str_of(&block["type"]) == "tool_use" {
                        let (id, name) = (str_of(&block["id"]), str_of(&block["name"]));
                        self.mcp.called(id, name);
                        if !self.plan_call(id, name, &block["input"], events) {
                            events.push(Event::ToolStarted { id: id.into(), tool: tool(name, &block["input"]) });
                        }
                    }
                }
            }
            // Our message echoed: the checkpoint before it. The CLI's own
            // (a job's news to the agent) have an `origin`. One written in
            // Claude's app is told as said there, and is a turn to answer.
            "user" if msg["isReplay"].as_bool() == Some(true) => {
                let theirs = self.bridge.echoed(&msg);
                // Ours, taken into the turn that runs: its `result` answers it ([`Said`]).
                if theirs.is_none() && msg.get("origin").is_none() {
                    self.said.taken();
                }
                events.extend(theirs);
                if let Some(id) = msg["uuid"].as_str().filter(|_| self.checkpoints && msg.get("origin").is_none()) {
                    events.push(Event::Checkpoint { id: id.into() });
                }
            }
            "user" => {
                for block in msg["message"]["content"].as_array().into_iter().flatten() {
                    if str_of(&block["type"]) == "tool_result" {
                        if let Some(step) = self.planning.remove(str_of(&block["tool_use_id"])) {
                            self.task_made(step, &msg["tool_use_result"], &text_of(&block["content"]), events);
                            continue;
                        }
                        let (ok, output) = super::tool_result::ended(block);
                        step.replies.extend(self.mcp.ended(str_of(&block["tool_use_id"]), ok));
                        events.push(Event::ToolFinished { id: str_of(&block["tool_use_id"]).into(), ok, output });
                        events.extend(crate::shot::event(str_of(&block["tool_use_id"]), &block["content"]));
                    }
                }
            }
            "rate_limit_event" => {
                self.blocked.claude(&msg["rate_limit_info"]);
                events.extend(limits_of(&msg["rate_limit_info"]).map(Event::Limits));
            }
            // The app's turn with ours waiting behind it: one turn to the service, ended by ours.
            "result" if self.bridge.merges_end(self.said.waiting()) => {}
            "result" if self.refused => {
                self.in_turn = false;
                self.said.answered();
                self.blocked.end(false, "");
            }
            "result" => {
                let in_turn = std::mem::replace(&mut self.in_turn, false);
                // It answers no message: the one sent still waits, and its
                // turn goes on (#1147). With none waiting nothing follows: a
                // turn it seemed to begin ends here, or the chat stays
                // «working» (#1806).
                if self.jobs.only_told(&msg) {
                    if self.said.waiting() > 0 {
                        self.in_turn = in_turn;
                    } else if in_turn {
                        events.push(Event::TurnFinished { ok: true, error: None });
                    }
                    return step;
                }
                self.said.answered();
                // No conversation to resume: the service goes on in a new one.
                if let Some(session) = super::failed::lost(&msg) {
                    events.push(Event::Lost { session });
                    return step;
                }
                let ok = str_of(&msg["subtype"]) == "success" && !msg["is_error"].as_bool().unwrap_or(false);
                let stopped = std::mem::take(&mut self.stopping) && str_of(&msg["subtype"]) == "error_during_execution";
                let error = (!ok && !stopped).then(|| msg["result"].as_str().unwrap_or(str_of(&msg["subtype"])).to_string());
                events.extend(self.fill.told(&msg));
                events.extend(self.blocked.end(!ok, error.as_deref().unwrap_or("")));
                events.push(Event::TurnFinished { ok, error });
            }
            "control_request" => self.permission(&msg, &mut step),
            "command_lifecycle" => self.bridge.lifecycle(&msg),
            // Answered in Claude's app: the card waits no more.
            "control_cancel_request" => {
                let id = str_of(&msg["request_id"]);
                if self.pending.remove(id).is_some() || self.asked.remove(id).is_some() {
                    events.push(Event::Withdrawn { approval: id.into() });
                }
            }
            "control_response" if super::bridge::Bridge::ours(str_of(&msg["response"]["request_id"])) => {
                events.extend(self.bridge.answered(&msg["response"]));
            }
            // The answer to our `initialize`: its commands; a refusal is told as any other.
            "control_response" if str_of(&msg["response"]["request_id"]) == HELLO && str_of(&msg["response"]["subtype"]) != "error" => {
                self.commands.hello(&msg["response"])
            }
            "control_response" if super::mcp::Mcp::ours(str_of(&msg["response"]["request_id"])) => {
                let (told, asks) = self.mcp.answered(&msg["response"]);
                step.events.extend(told);
                step.replies.extend(asks);
            }
            "control_response" if Controls::ours(str_of(&msg["response"]["request_id"])) => {
                for event in self.controls.answered(&msg["response"]) {
                    match event {
                        // Told whether or not it changed: the session follows the CLI.
                        Event::Mode { mode } => {
                            self.moved_to(mode, events);
                            if !events.contains(&Event::Mode { mode }) {
                                events.push(Event::Mode { mode });
                            }
                        }
                        other => events.push(other),
                    }
                }
            }
            "control_response" => {
                let resp = &msg["response"];
                if str_of(&resp["subtype"]) == "error" {
                    events.push(Event::Error(str_of(&resp["error"]).into()));
                }
            }
            _ => {}
        }
        step
    }

    fn say(&mut self, text: &str) -> Vec<String> {
        self.said.said();
        vec![line(&json!({
            "type": "user",
            "message": { "role": "user", "content": text },
            "parent_tool_use_id": null,
            "session_id": "",
        }))]
    }

    /// Pictures go inside the message ([`user_message`]).
    fn say_with(&mut self, text: &str, pictures: &[crate::Picture]) -> Vec<String> {
        self.said.said();
        vec![line(&user_message(text, pictures))]
    }

    /// The same message with `priority: "next"`: the CLI takes it at its
    /// next step, after the tool that runs (its result goes to the model
    /// with the message), not after the turn. Tried on 2.1.318: one turn,
    /// one result. A turn in its last answer takes it as the next turn, at
    /// once. `"now"` would end the turn (`aborted_tools`) and start
    /// another: the service would see the turn over.
    fn steer(&mut self, text: &str, pictures: &[crate::Picture]) -> Option<Vec<String>> {
        let mut message = user_message(text, pictures);
        message["priority"] = json!("next");
        // Taken into the turn or the next one after it: a message to answer either way.
        self.said.said();
        Some(vec![line(&message)])
    }

    fn answer(&mut self, id: &str, decision: Decision) -> Vec<String> {
        if let Some(waiting) = self.asked.remove(id) {
            return respond(id, elicit::answer(&waiting, decision));
        }
        let Some((input, suggestions, keep, plan)) = self.pending.remove(id) else { return Vec::new() };
        if let (Decision::AllowSession, Some(tool), false) = (decision, &keep, plan) {
            self.grants.allow(tool);
        }
        let response = match decision {
            _ if plan => {
                let (response, after) = control::plan_answer(&input, decision, self.before_plan);
                self.announce = after;
                response
            }
            Decision::Allow => json!({ "behavior": "allow", "updatedInput": input }),
            Decision::AllowSession if suggestions.as_array().is_some_and(|s| !s.is_empty()) => {
                json!({ "behavior": "allow", "updatedInput": input, "updatedPermissions": suggestions })
            }
            Decision::AllowSession => json!({ "behavior": "allow", "updatedInput": input }),
            Decision::Deny => json!({ "behavior": "deny", "message": "The user declined this action." }),
        };
        respond(id, response)
    }

    /// A question's answers go back in its input, as the CLI's own dialog
    /// gives them; to anything else asked the answer is a refusal that
    /// says it, so the agent still hears what the user said.
    fn reply(&mut self, id: &str, answers: &[String]) -> Vec<String> {
        if self.asked.remove(id).is_some() {
            return respond(id, elicit::declined());
        }
        let Some((input, _, _, plan)) = self.pending.remove(id) else { return Vec::new() };
        let response = match !plan && !question::read(&input).is_empty() {
            true => json!({ "behavior": "allow", "updatedInput": question::answered(&input, answers) }),
            false => json!({ "behavior": "deny", "message": format!("The user answered: {}", question::said(&input, answers)) }),
        };
        respond(id, response)
    }

    fn control(&mut self, control: &Control) -> Option<Vec<String>> {
        if let Control::Mcp { server, action } = control {
            return Some(self.mcp.request(server, *action));
        }
        // «Спрашивать» chosen: asked again about what was allowed for the session.
        if matches!(control, Control::Mode(Autonomy::Ask)) {
            self.grants.revoke();
        }
        Some(self.controls.request(control, self.mode))
    }

    fn checkpoints(&self) -> bool {
        self.checkpoints
    }

    fn noise(&self, line: &str) -> bool {
        super::failed::noise(line)
    }

    /// The CLI's own `interrupt`: it ends the turn, also one of a message
    /// it has not begun, with a `result` ([`Said`]).
    fn interrupt(&mut self) -> Step {
        self.interrupts += 1;
        self.stopping = self.in_turn || self.said.waiting() > 0;
        let stop = line(&json!({
            "type": "control_request",
            "request_id": format!("nova-interrupt-{}", self.interrupts),
            "request": { "subtype": "interrupt" },
        }));
        Step { events: Vec::new(), replies: vec![stop] }
    }
}

/// A user message with pictures inside, as the API takes them, each with
/// its own media type. A message of pictures alone has no text block (the
/// API refuses an empty one).
fn user_message(text: &str, pictures: &[crate::Picture]) -> Value {
    use base64::Engine;
    let mut content: Vec<Value> = pictures
        .iter()
        .map(|p| json!({ "type": "image", "source": { "type": "base64", "media_type": p.media_type, "data": base64::engine::general_purpose::STANDARD.encode(&p.bytes) } }))
        .collect();
    if !text.is_empty() || content.is_empty() {
        content.push(json!({ "type": "text", "text": text }));
    }
    json!({
        "type": "user",
        "message": { "role": "user", "content": content },
        "parent_tool_use_id": null,
        "session_id": "",
    })
}

/// Claude Code's tool names and inputs as a [`Tool`].
pub(super) fn tool(name: &str, input: &Value) -> Tool {
    let s = |key: &str| str_of(&input[key]).to_string();
    match name {
        "Bash" => Tool::Command { command: s("command"), cwd: None },
        "Write" | "Edit" | "MultiEdit" => {
            let path = s("file_path");
            let change = match name {
                "Write" => FileDiff::whole(&path, ChangeKind::Write, str_of(&input["content"]), DIFF_LIMIT),
                "Edit" => FileDiff::edits(&path, &[(str_of(&input["old_string"]), str_of(&input["new_string"]))], DIFF_LIMIT),
                _ => {
                    let edits: Vec<(&str, &str)> = input["edits"].as_array().into_iter().flatten().map(|e| (str_of(&e["old_string"]), str_of(&e["new_string"]))).collect();
                    FileDiff::edits(&path, &edits, DIFF_LIMIT)
                }
            };
            Tool::Edit { path, diff: None, files: vec![change] }
        }
        "NotebookEdit" => Tool::Edit { path: s("notebook_path"), diff: None, files: Vec::new() },
        "Read" => Tool::Read { path: s("file_path") },
        "Grep" | "Glob" => Tool::Search { query: s("pattern") },
        "WebSearch" => Tool::Web { query: s("query") },
        "WebFetch" => Tool::Web { query: s("url") },
        _ => match name.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")) {
            Some((server, tool)) => Tool::Other { name: crate::event::mcp_name(server, tool), input: input.clone() },
            None => Tool::Other { name: name.into(), input: input.clone() },
        },
    }
}

/// A tool result's content: a string or a list of text blocks.
pub(super) fn text_of(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

fn str_of(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

fn line(v: &Value) -> String {
    v.to_string()
}

/// The limits a `rate_limit_event` tells. Near a limit its info has the
/// window's `utilization` at the top; far from one only `unifiedWindows`
/// have it, one per window (the week, and once five hours): the fullest is
/// the one that binds.
fn limits_of(info: &Value) -> Option<Limits> {
    if let Some(used) = info["utilization"].as_f64() {
        return Some(Limits { used_percent: (used * 100.0) as f32, resets_at: info["resetsAt"].as_i64(), window: str_of(&info["rateLimitType"]).into() });
    }
    let windows = info["unifiedWindows"].as_object()?;
    windows
        .iter()
        .filter_map(|(name, w)| Some((w["utilization"].as_f64()?, name, w)))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(used, name, w)| Limits { used_percent: (used * 100.0) as f32, resets_at: w["resetsAt"].as_i64(), window: name.clone() })
}

/// The CLI's permission request `id` answered with `response`.
fn respond(id: &str, response: Value) -> Vec<String> {
    vec![line(&json!({
        "type": "control_response",
        "response": { "subtype": "success", "request_id": id, "response": response },
    }))]
}

#[cfg(test)]
mod tests {
    #[test]
    fn limits_are_read_near_a_limit_and_far_from_one() {
        let far: serde_json::Value = serde_json::from_str(r#"{"status":"allowed","resetsAt":1792999200,"rateLimitType":"five_hour","unifiedWindows":{"five_hour":{"utilization":0,"resetsAt":1792999200,"status":"allowed"},"seven_day":{"utilization":0.05,"resetsAt":1793559600,"status":"allowed"}}}"#).unwrap();
        let l = super::limits_of(&far).expect("the windows tell it");
        assert_eq!((l.used_percent.round(), l.resets_at, l.window.as_str()), (5.0, Some(1793559600), "seven_day"), "the fullest window");
        let near: serde_json::Value = serde_json::from_str(r#"{"status":"allowed_warning","utilization":0.98,"resetsAt":1792954800,"rateLimitType":"seven_day"}"#).unwrap();
        assert_eq!(super::limits_of(&near).map(|l| (l.used_percent.round(), l.window)), Some((98.0, "seven_day".to_string())));
        assert_eq!(super::limits_of(&serde_json::json!({"status": "allowed"})), None);
    }

    use super::*;
    use base64::Engine as _;

    #[test]
    fn pictures_go_inside_the_message_and_read_only_denies_writing_tools() {
        let mut p = ClaudeProtocol::new();
        let picture = crate::Picture { path: "/x/a.png".into(), media_type: "image/png", bytes: vec![0x89, b'P', b'N', b'G'] };
        let photo = crate::Picture { path: "/x/b.jpg".into(), media_type: "image/jpeg", bytes: vec![0xFF, 0xD8, 0xFF] };
        let msg: Value = serde_json::from_str(&p.say_with("что тут?", &[picture.clone(), photo])[0]).unwrap();
        let content = &msg["message"]["content"];
        assert_eq!(content[0]["type"], "image");
        assert_eq!(content[0]["source"]["data"], "iVBORw==");
        assert_eq!((content[0]["source"]["media_type"].as_str(), content[1]["source"]["media_type"].as_str()), (Some("image/png"), Some("image/jpeg")), "each picture its own type");
        assert_eq!(content[2], json!({ "type": "text", "text": "что тут?" }));
        let alone: Value = serde_json::from_str(&p.say_with("", &[picture])[0]).unwrap();
        assert_eq!(alone["message"]["content"].as_array().map(Vec::len), Some(1), "a picture alone: no empty text block");
        let args = ClaudeProtocol::args(&Config { read_only: true, ..Config::new(super::super::ID, "/x") });
        let denied = args.iter().position(|a| a == "--disallowedTools").map(|i| args[i + 1].clone()).unwrap();
        assert!(denied.contains("Bash") && denied.contains("Write") && denied.contains("AskUserQuestion"), "{denied}");
    }

    #[test]
    fn a_steer_is_the_same_message_taken_at_the_next_step() {
        let mut p = ClaudeProtocol::new();
        let picture = crate::Picture { path: "/x/a.png".into(), media_type: "image/png", bytes: vec![1] };
        let said: Value = serde_json::from_str(&p.say_with("и тесты", std::slice::from_ref(&picture))[0]).unwrap();
        assert!(said.get("priority").is_none(), "a message said at rest has none");
        let steer = p.steer("и тесты", &[picture]).expect("Claude steers");
        let mut steer: Value = serde_json::from_str(&steer[0]).unwrap();
        assert_eq!(steer["priority"], "next");
        steer.as_object_mut().unwrap().remove("priority");
        assert_eq!(steer, said);
    }

    fn tool_use(name: &str, input: Value) -> String {
        json!({ "type": "assistant", "parent_tool_use_id": null, "message": { "content": [{ "type": "tool_use", "id": format!("t-{name}"), "name": name, "input": input }] } }).to_string()
    }

    #[test]
    fn edits_carry_their_hunks_and_writes_their_lines() {
        let mut p = ClaudeProtocol::new();
        let step = p.read(&tool_use("Edit", json!({ "file_path": "/p/a.rs", "old_string": "let a = 1;\nlet b = 2;", "new_string": "let a = 1;\nlet b = 3;" })));
        let Event::ToolStarted { tool: Tool::Edit { path, files, .. }, .. } = &step.events[1] else { panic!("{:?}", step.events) };
        assert_eq!((path.as_str(), files[0].hunks.as_str()), ("/p/a.rs", "@@ -1,2 +1,2 @@\n let a = 1;\n-let b = 2;\n+let b = 3;\n"));
        let step = p.read(&tool_use("MultiEdit", json!({ "file_path": "/p/a.rs", "edits": [{ "old_string": "x", "new_string": "y" }, { "old_string": "q", "new_string": "q\nr" }] })));
        let Event::ToolStarted { tool: Tool::Edit { files, .. }, .. } = &step.events[0] else { panic!("{:?}", step.events) };
        assert_eq!((files[0].added, files[0].removed, files[0].hunks.matches("@@ -").count()), (2, 1, 2), "each edit its hunk");
        let step = p.read(&tool_use("Write", json!({ "file_path": "/p/new.txt", "content": "hi\nthere\n" })));
        let Event::ToolStarted { tool: Tool::Edit { files, .. }, .. } = &step.events[0] else { panic!("{:?}", step.events) };
        assert_eq!((files[0].kind, files[0].added, files[0].hunks.as_str()), (ChangeKind::Write, 2, "@@ -0,0 +1,2 @@\n+hi\n+there\n"));
        // The approval of an edit shows the same change.
        let step = p.read(r#"{"type":"control_request","request_id":"r9","request":{"subtype":"can_use_tool","tool_name":"Edit","input":{"file_path":"/p/a.rs","old_string":"a","new_string":"b"}}}"#);
        let Event::Approval(Approval { tool: Tool::Edit { files, .. }, .. }) = &step.events[0] else { panic!("{:?}", step.events) };
        assert_eq!((files[0].added, files[0].removed), (1, 1));
    }

    #[test]
    fn todo_write_is_the_plan_not_a_tool() {
        let mut p = ClaudeProtocol::new();
        let todos = json!({ "todos": [
            { "content": "Read the code", "status": "completed", "activeForm": "Reading" },
            { "content": "Fix the bug", "status": "in_progress", "activeForm": "Fixing" },
            { "content": "Run tests", "status": "pending", "activeForm": "Running" },
        ] });
        let step = p.read(&tool_use("TodoWrite", todos));
        let plan = step.events.iter().find_map(|e| if let Event::Plan { items } = e { Some(items.clone()) } else { None }).expect("a plan");
        assert_eq!(plan.iter().map(|i| (i.text.as_str(), i.status)).collect::<Vec<_>>(), [("Read the code", PlanStatus::Done), ("Fix the bug", PlanStatus::InProgress), ("Run tests", PlanStatus::Pending)]);
        assert!(!step.events.iter().any(|e| matches!(e, Event::ToolStarted { .. })), "no tool card");
        let done = p.read(r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t-TodoWrite","content":"Todos have been modified"}]}}"#);
        assert!(done.events.is_empty(), "nor its result");
    }

    /// «connected» is the link, not the sign-in: the call a server refuses
    /// is when the CLI learns it, so its states are asked there and then.
    #[test]
    fn a_servers_refused_call_asks_the_cli_for_the_servers_states() {
        let mut p = ClaudeProtocol::new();
        let result = |id: &str, failed: bool| {
            let said = "MCP server \"claude.ai Gmail\" needs to be connected in claude.ai (run /mcp to connect it)";
            json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": id, "is_error": failed, "content": said}]}}).to_string()
        };
        p.read(&tool_use("Bash", json!({ "command": "false" })));
        assert!(p.read(&result("t-Bash", true)).replies.is_empty(), "a tool of the CLI's own says nothing of the servers");
        p.read(&tool_use("mcp__claude_ai_Gmail__search_threads", json!({})));
        let step = p.read(&result("t-mcp__claude_ai_Gmail__search_threads", true));
        assert!(matches!(&step.events[0], Event::ToolFinished { ok: false, .. }));
        let asked: Value = serde_json::from_str(&step.replies[0]).unwrap();
        assert_eq!((asked["type"].as_str(), asked["request"]["subtype"].as_str()), (Some("control_request"), Some("mcp_status")));
        let answer = json!({"type": "control_response", "response": {"subtype": "success", "request_id": asked["request_id"], "response": {
            "mcpServers": [{"name": "claude.ai Gmail", "status": "needs-auth"}],
        }}});
        let step = p.read(&answer.to_string());
        assert!(matches!(&step.events[..], [Event::Mcp { servers }] if servers[0].state == crate::McpState::NeedsAuth), "{:?}", step.events);
        assert!(step.replies.is_empty());
    }

    #[test]
    fn a_tools_pictures_follow_its_end_as_shots() {
        let mut p = ClaudeProtocol::new();
        let png = base64::engine::general_purpose::STANDARD.encode([0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0]);
        let line = json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "s1", "content": [
            {"type": "text", "text": "Window 4"},
            {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": png}},
        ]}]}});
        let step = p.read(&line.to_string());
        assert!(matches!(&step.events[0], Event::ToolFinished { id, ok: true, output } if id == "s1" && output == "Window 4"));
        let Event::Shots { id, shots } = &step.events[1] else { panic!("{:?}", step.events) };
        assert_eq!((id.as_str(), shots.len(), shots[0].media_type.as_str(), shots[0].path.as_str()), ("s1", 1, "image/png", ""));
    }

    #[test]
    fn approval_round_trip_sends_the_input_back() {
        let mut p = ClaudeProtocol::new();
        let step = p.read(r#"{"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"},"permission_suggestions":[{"type":"setMode","mode":"acceptEdits","destination":"session"}]}}"#);
        assert_eq!(step.events, vec![Event::Approval(Approval { id: "r1".into(), tool: Tool::Command { command: "ls".into(), cwd: None }, reason: None })]);
        let reply: Value = serde_json::from_str(&p.answer("r1", Decision::AllowSession)[0]).unwrap();
        assert_eq!(reply["response"]["request_id"], "r1");
        assert_eq!(reply["response"]["response"]["updatedInput"]["command"], "ls");
        assert_eq!(reply["response"]["response"]["updatedPermissions"][0]["mode"], "acceptEdits");
        assert!(p.answer("r1", Decision::Allow).is_empty(), "a request is answered once");
    }

    /// Answered in Claude's app, the CLI withdraws its request (2.1.319,
    /// `sendCancelRequest` after a remote answer): the card goes, and a
    /// late click here sends nothing.
    #[test]
    fn a_card_answered_in_claudes_app_is_withdrawn() {
        let mut p = ClaudeProtocol::new();
        p.read(r#"{"type":"control_request","request_id":"r7","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"}}}"#);
        let step = p.read(r#"{"type":"control_cancel_request","request_id":"r7"}"#);
        assert_eq!(step.events, vec![Event::Withdrawn { approval: "r7".into() }]);
        assert!(p.answer("r7", Decision::Allow).is_empty());
        assert!(p.read(r#"{"type":"control_cancel_request","request_id":"r9"}"#).events.is_empty(), "not ours to withdraw");
    }

    /// Woken by a message of ours, the CLI first runs one written in the
    /// app while it slept (as 2.1.319 did, 2026-11-14): the service sees
    /// one turn, which ends when ours is answered, not two.
    #[test]
    fn the_apps_turn_before_ours_is_not_taken_for_its_answer() {
        let mut p = ClaudeProtocol::new();
        p.say("наше");
        let mut events = Vec::new();
        for line in [
            r#"{"type":"command_lifecycle","command_uuid":"a1","state":"queued"}"#,
            r#"{"type":"system","subtype":"status","status":"requesting"}"#,
            r#"{"type":"user","uuid":"a1","isReplay":true,"message":{"role":"user","content":"из Desktop"}}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"result":"ок","num_turns":1}"#,
            r#"{"type":"user","uuid":"o1","isReplay":true,"message":{"role":"user","content":"наше"}}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"result":"ок","num_turns":1}"#,
        ] {
            events.extend(p.read(line).events);
        }
        let turns: Vec<&Event> = events.iter().filter(|e| matches!(e, Event::TurnStarted | Event::TurnFinished { .. })).collect();
        assert_eq!(turns, [&Event::TurnStarted, &Event::TurnFinished { ok: true, error: None }], "{events:?}");
        assert!(events.contains(&Event::Bridged { text: "из Desktop".into(), peer: false }));
        // With nothing of ours waiting, the app's turn ends as a turn of its own.
        let mut p = ClaudeProtocol::new();
        let mut events = Vec::new();
        for line in [
            r#"{"type":"command_lifecycle","command_uuid":"a2","state":"queued"}"#,
            r#"{"type":"system","subtype":"status","status":"requesting"}"#,
            r#"{"type":"user","uuid":"a2","isReplay":true,"message":{"role":"user","content":"ещё"}}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"result":"ок","num_turns":1}"#,
        ] {
            events.extend(p.read(line).events);
        }
        assert!(events.contains(&Event::TurnFinished { ok: true, error: None }));
    }

    #[test]
    fn only_a_session_of_claudes_login_with_tools_is_published() {
        let publish = Some(crate::publish::Publish::at("Задача", None));
        let mut config = Config::new(super::super::ID, "/tmp");
        config.publish = publish.clone();
        assert_eq!(ClaudeProtocol::of(&config).hello().len(), 2, "initialize and publish");
        for no in [Config { aside: true, ..config.clone() }, Config { read_only: true, ..config.clone() }] {
            assert_eq!(ClaudeProtocol::of(&no).hello().len(), 1);
        }
        assert_eq!(ClaudeProtocol::new().hello().len(), 1, "not asked for");
    }

    /// NovaOS's catalog runs its tools through `call_tool`: asked, allowed
    /// and kept as the tool it runs, never as a rule for the door to all.
    #[test]
    fn a_call_through_the_catalog_is_asked_and_allowed_as_the_tool_it_runs() {
        let config = Config { allowed: vec![("nova".into(), "windows".into())], ..Config::new(super::super::ID, "/x") };
        let mut p = ClaudeProtocol::of(&config);
        let call = |p: &mut ClaudeProtocol, id: &str, tool: &str| {
            let input = json!({ "name": tool, "arguments": { "id": 3 } });
            let suggest = json!([{ "type": "addRules", "rules": [{ "toolName": "mcp__nova__call_tool" }], "destination": "session" }]);
            let request = json!({ "subtype": "can_use_tool", "tool_name": "mcp__nova__call_tool", "input": input, "permission_suggestions": suggest });
            p.read(&json!({ "type": "control_request", "request_id": id, "request": request }).to_string())
        };
        let step = call(&mut p, "c1", "windows");
        assert!(step.events.is_empty(), "allowed without asking: {:?}", step.events);
        let step = call(&mut p, "c2", "close_window");
        match &step.events[..] {
            [Event::Approval(a)] => assert!(matches!(&a.tool, Tool::Other { name, input } if name.contains("close_window") && input["id"] == 3), "{:?}", a.tool),
            other => panic!("a card for close_window: {other:?}"),
        }
        let reply: Value = serde_json::from_str(&p.answer("c2", Decision::AllowSession)[0]).unwrap();
        assert!(reply["response"]["response"].get("updatedPermissions").is_none(), "no rule for call_tool: {reply}");
        assert!(call(&mut p, "c3", "close_window").events.is_empty(), "kept for the session");
        assert_eq!(call(&mut p, "c4", "run").events.len(), 1, "another tool is still asked");
    }

    /// The door naming no tool is never a tool to keep, and another
    /// server's `call_tool` is that tool itself (#1722): before, both were
    /// kept as `mcp__SERVER__` and every later call of the door went unasked.
    #[test]
    fn a_door_naming_no_tool_and_a_gateways_call_tool_are_never_kept_as_a_door() {
        let mut p = ClaudeProtocol::of(&Config::new(super::super::ID, "/x"));
        let call = |p: &mut ClaudeProtocol, id: &str, tool: &str, input: Value| {
            let request = json!({ "subtype": "can_use_tool", "tool_name": tool, "input": input, "decision_reason_type": "rule" });
            p.read(&json!({ "type": "control_request", "request_id": id, "request": request }).to_string())
        };
        let step = call(&mut p, "u1", "mcp__nova__call_tool", json!({ "arguments": { "id": 3 } }));
        let [Event::Approval(a)] = &step.events[..] else { panic!("{:?}", step.events) };
        assert!(matches!(&a.tool, Tool::Other { name, .. } if name.contains("call_tool")), "asked as itself: {:?}", a.tool);
        p.answer("u1", Decision::AllowSession);
        assert_eq!(call(&mut p, "u2", "mcp__nova__call_tool", json!({ "name": "" })).events.len(), 1, "never kept");
        assert_eq!(call(&mut p, "u3", "mcp__nova__call_tool", json!({ "name": "run" })).events.len(), 1, "nor any tool through it");
        let step = call(&mut p, "g1", "mcp__gw__call_tool", json!({ "tool": "deploy" }));
        let [Event::Approval(a)] = &step.events[..] else { panic!("{:?}", step.events) };
        assert!(matches!(&a.tool, Tool::Other { name, input } if name.contains("gw") && name.contains("call_tool") && input["tool"] == "deploy"), "{:?}", a.tool);
        let step = call(&mut p, "g2", "mcp__gw__call_tool", json!({ "name": "close_window" }));
        let [Event::Approval(a)] = &step.events[..] else { panic!("{:?}", step.events) };
        assert!(matches!(&a.tool, Tool::Other { name, .. } if !name.contains("close_window")), "not nova's tool: {:?}", a.tool);
    }

    /// A tool under an `ask` rule comes with no suggestions at every call
    /// (2.1.319): «for the session» is kept here, for that tool alone.
    #[test]
    fn an_mcp_tool_allowed_for_the_session_is_not_asked_about_again_until_revoked() {
        let ask = |p: &mut ClaudeProtocol, id: &str, tool: &str| {
            let request = json!({ "subtype": "can_use_tool", "tool_name": tool, "input": { "title": id }, "decision_reason_type": "rule" });
            p.read(&json!({ "type": "control_request", "request_id": id, "request": request }).to_string())
        };
        let (add, delete, other) = ("mcp__claude_ai_demo-knowledge__add_text", "mcp__claude_ai_demo-knowledge__delete_document", "mcp__claude_ai_other-knowledge__add_text");
        let mut p = ClaudeProtocol::new();
        assert_eq!(ask(&mut p, "r1", add).events.len(), 1, "a card");
        p.answer("r1", Decision::Allow);
        assert_eq!(ask(&mut p, "r2", add).events.len(), 1, "allowed once is asked again");
        let reply: Value = serde_json::from_str(&p.answer("r2", Decision::AllowSession)[0]).unwrap();
        assert_eq!(reply["response"]["response"], json!({ "behavior": "allow", "updatedInput": { "title": "r2" } }));
        let step = ask(&mut p, "r3", add);
        assert!(step.events.is_empty(), "no card: {:?}", step.events);
        let reply: Value = serde_json::from_str(&step.replies[0]).unwrap();
        assert_eq!(reply["response"]["request_id"], "r3");
        assert_eq!(reply["response"]["response"], json!({ "behavior": "allow", "updatedInput": { "title": "r3" } }));
        for tool in [delete, other, "Bash"] {
            let step = ask(&mut p, "r4", tool);
            assert!(step.replies.is_empty() && step.events.len() == 1, "still asked: {tool}");
            p.answer("r4", Decision::Deny);
        }
        // Claude's own tool is never kept by name, even allowed for the session.
        ask(&mut p, "r5", "Bash");
        p.answer("r5", Decision::AllowSession);
        assert_eq!(ask(&mut p, "r6", "Bash").events.len(), 1);
        p.control(&Control::Mode(Autonomy::Auto));
        assert!(ask(&mut p, "r7", add).events.is_empty(), "another mode keeps it");
        p.control(&Control::Mode(Autonomy::Ask));
        assert_eq!(ask(&mut p, "r8", add).events.len(), 1, "«Спрашивать» asks again");
    }

    #[test]
    fn without_questions_a_permission_asked_anyway_is_allowed_and_a_question_stays_a_card() {
        let mut p = ClaudeProtocol::of(&Config { autonomy: Autonomy::Auto, ..Config::new(super::super::ID, "/p") });
        let step = p.read(r#"{"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"git push"},"decision_reason_type":"rule"}}"#);
        assert!(step.events.is_empty(), "no card: {:?}", step.events);
        let reply: Value = serde_json::from_str(&step.replies[0]).unwrap();
        assert_eq!(reply["response"]["response"]["behavior"], "allow");
        let step = p.read(r#"{"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":{"questions":[{"question":"Какой формат?","options":[{"label":"PDF"}],"multiSelect":false}]}}}"#);
        assert!(matches!(step.events.first(), Some(Event::Approval(_))), "a question is still asked");
        let mut asks = ClaudeProtocol::of(&Config { autonomy: Autonomy::Ask, ..Config::new(super::super::ID, "/p") });
        let step = asks.read(r#"{"type":"control_request","request_id":"r2","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"git push"}}}"#);
        assert!(matches!(step.events.first(), Some(Event::Approval(_))), "a mode that asks asks");
    }

    #[test]
    fn a_question_is_answered_with_the_chosen_option() {
        let mut p = ClaudeProtocol::new();
        p.read(r#"{"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":{"questions":[{"question":"Какой формат?","options":[{"label":"PDF"},{"label":"PNG"}],"multiSelect":false}]}}}"#);
        let reply: Value = serde_json::from_str(&p.reply("q1", &["PNG".into()])[0]).unwrap();
        let response = &reply["response"]["response"];
        assert_eq!(response["behavior"], "allow");
        assert_eq!(response["updatedInput"]["answers"], json!({ "Какой формат?": "PNG" }));
        assert_eq!(response["updatedInput"]["questions"][0]["options"][1]["label"], "PNG", "with the questions");
        assert!(p.reply("q1", &["PDF".into()]).is_empty(), "answered once");
        // Anything else asked hears the answer as a refusal.
        p.read(r#"{"type":"control_request","request_id":"r3","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"}}}"#);
        let reply: Value = serde_json::from_str(&p.reply("r3", &["не сейчас".into()])[0]).unwrap();
        assert_eq!(reply["response"]["response"]["behavior"], "deny");
        assert_eq!(reply["response"]["response"]["message"], "The user answered: не сейчас");
    }

    #[test]
    fn an_mcp_servers_yes_or_no_is_a_card_the_user_answers() {
        // As Claude Code 2.1.319 passes on `tg`'s confirmation (MCP elicitation).
        let ask = |id: &str, schema: &str| format!(r#"{{"type":"control_request","request_id":"{id}","request":{{"subtype":"elicitation","mcp_server_name":"tg","message":"Отправить в «Избранное» от вашего имени?\n\nпроверка","mode":"form","requested_schema":{schema}}}}}"#);
        let yes_or_no = r#"{"type":"object","properties":{"confirm":{"type":"boolean","default":true}}}"#;
        let mut p = ClaudeProtocol::new();
        let step = p.read(&ask("e1", yes_or_no));
        assert!(step.replies.is_empty(), "it waits for the user");
        let Event::Approval(a) = &step.events[0] else { panic!("{:?}", step.events) };
        assert_eq!(elicit::read(&a.tool).map(|q| q.server), Some("tg"));
        let reply: Value = serde_json::from_str(&p.answer("e1", Decision::Allow)[0]).unwrap();
        assert_eq!(reply["response"]["request_id"], "e1");
        assert_eq!(reply["response"]["response"], json!({"action": "accept", "content": {"confirm": true}}));
        assert!(p.answer("e1", Decision::Allow).is_empty(), "answered once");
        p.read(&ask("e2", yes_or_no));
        let reply: Value = serde_json::from_str(&p.answer("e2", Decision::Deny)[0]).unwrap();
        assert_eq!(reply["response"]["response"], json!({"action": "decline"}));
        p.read(&ask("e3", yes_or_no));
        let reply: Value = serde_json::from_str(&p.reply("e3", &["потом".into()])[0]).unwrap();
        assert_eq!(reply["response"]["response"], json!({"action": "decline"}), "words in the composer are no yes");
        // A form to fill in gets no card: declined at once.
        let step = p.read(&ask("e4", r#"{"type":"object","properties":{"name":{"type":"string"}}}"#));
        assert!(step.events.is_empty());
        let reply: Value = serde_json::from_str(&step.replies[0]).unwrap();
        assert_eq!((reply["response"]["subtype"].as_str(), &reply["response"]["response"]), (Some("success"), &json!({"action": "decline"})));
    }

    #[test]
    fn deny_and_unknown_control_requests_get_replies() {
        let mut p = ClaudeProtocol::new();
        p.read(r#"{"type":"control_request","request_id":"r2","request":{"subtype":"can_use_tool","tool_name":"Write","input":{"file_path":"/a"}}}"#);
        let reply: Value = serde_json::from_str(&p.answer("r2", Decision::Deny)[0]).unwrap();
        assert_eq!(reply["response"]["response"]["behavior"], "deny");
        let step = p.read(r#"{"type":"control_request","request_id":"h1","request":{"subtype":"hook_callback"}}"#);
        assert!(step.events.is_empty());
        let reply: Value = serde_json::from_str(&step.replies[0]).unwrap();
        assert_eq!(reply["response"]["subtype"], "error");
        assert_eq!(reply["response"]["request_id"], "h1");
    }

    #[test]
    fn subagent_messages_belong_to_their_call() {
        let mut p = ClaudeProtocol::new();
        let step = p.read(r#"{"type":"assistant","parent_tool_use_id":"toolu_1","message":{"id":"m1","content":[{"type":"tool_use","id":"t2","name":"Read","input":{"file_path":"/x"}},{"type":"text","text":"2"}]}}"#);
        let Event::Sub { parent, event } = &step.events[0] else { panic!("{:?}", step.events) };
        assert_eq!((parent.as_str(), &**event), ("toolu_1", &Event::ToolStarted { id: "t2".into(), tool: Tool::Read { path: "/x".into() } }));
        assert!(matches!(&step.events[1], Event::Sub { event, .. } if matches!(&**event, Event::Text { delta, .. } if delta == "2")));
        let prompt = p.read(r#"{"type":"user","parent_tool_use_id":"toolu_1","message":{"content":[{"type":"text","text":"Read /x"}]}}"#);
        assert!(prompt.events.is_empty(), "the prompt is the call's own");
        assert!(!p.read(r#"{"type":"stream_event","parent_tool_use_id":"toolu_1","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"x"}}}"#).events.iter().any(|e| matches!(e, Event::Text { .. })), "no partial text of a subagent as the agent's");
    }

    #[test]
    fn echoed_messages_are_checkpoints_and_init_tells_the_mode() {
        let mut p = ClaudeProtocol::of(&Config::new(super::super::ID, "/p"));
        let step = p.read(r#"{"type":"user","message":{"role":"user","content":"hi"},"uuid":"u1","isReplay":true}"#);
        assert_eq!(step.events, vec![Event::Checkpoint { id: "u1".into() }]);
        assert!(p.read(r#"{"type":"user","message":{"role":"user","content":"<task-notification>"},"uuid":"u2","isReplay":true,"origin":"task"}"#).events.is_empty(), "the CLI's own message is no checkpoint");
        let step = p.read(r#"{"type":"system","subtype":"init","session_id":"s","model":"m","cwd":"/p","permissionMode":"acceptEdits"}"#);
        assert!(step.events.contains(&Event::Mode { mode: Autonomy::AcceptEdits }), "{:?}", step.events);
        let looks = ClaudeProtocol::of(&Config { read_only: true, ..Config::new(super::super::ID, "/p") });
        assert!(!looks.checkpoints());
    }

    #[test]
    fn a_compacted_conversation_is_told_and_its_old_fill_forgotten() {
        // As Claude Code 2.1.317 writes `/compact` in stream-json (seen 2026-11-03).
        let mut p = ClaudeProtocol::of(&Config::new(super::super::ID, "/p"));
        p.read(r#"{"type":"system","subtype":"status","session_id":"s"}"#);
        p.read(r#"{"type":"assistant","parent_tool_use_id":null,"message":{"id":"m","content":[],"usage":{"input_tokens":2,"cache_read_input_tokens":45000}}}"#);
        let boundary = r#"{"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"manual","pre_tokens":45328,"post_tokens":6176}}"#;
        assert!(p.read(boundary).events.contains(&Event::Compacted));
        let done = p.read(r#"{"type":"result","subtype":"success","is_error":false,"result":"","modelUsage":{"m":{"contextWindow":1000000}}}"#);
        assert!(!done.events.iter().any(|e| matches!(e, Event::Context(_))), "the old fill is not told again: {:?}", done.events);
    }

    #[test]
    fn an_earlier_jobs_end_told_on_resume_ends_no_turn() {
        // As Claude Code 2.1 resumes a conversation whose background command
        // outlived its session (#1147): that end, an empty result, then the turn.
        let mut p = ClaudeProtocol::new();
        p.say("итог");
        p.read(r#"{"type":"system","subtype":"task_notification","task_id":"b1","status":"stopped","output_file":"","summary":"Background shell command didn't finish before the previous session ended","session_id":"s"}"#);
        p.read(r#"{"type":"system","subtype":"init","session_id":"s","model":"claude-haiku","cwd":"/p"}"#);
        let empty = p.read(r#"{"type":"result","subtype":"success","is_error":false,"num_turns":0,"result":"","stop_reason":null,"session_id":"s"}"#);
        assert!(!empty.events.iter().any(|e| matches!(e, Event::TurnFinished { .. })), "not the turn: {:?}", empty.events);
        p.read(r#"{"type":"system","subtype":"init","session_id":"s","model":"claude-haiku","cwd":"/p"}"#);
        p.read(r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Итог"}]}}"#);
        let end = p.read(r#"{"type":"result","subtype":"success","is_error":false,"num_turns":1,"result":"Итог","session_id":"s"}"#);
        assert!(end.events.contains(&Event::TurnFinished { ok: true, error: None }), "{:?}", end.events);
        // «Стоп» between that result and the turn: the message still waits, so it is a stop.
        p.say("ещё");
        p.read(r#"{"type":"system","subtype":"task_notification","task_id":"b2","status":"stopped","output_file":"","session_id":"s"}"#);
        p.read(r#"{"type":"result","subtype":"success","is_error":false,"num_turns":0,"result":"","session_id":"s"}"#);
        p.interrupt();
        let stopped = p.read(r#"{"type":"result","subtype":"error_during_execution","is_error":true,"num_turns":0,"session_id":"s"}"#);
        assert!(stopped.events.contains(&Event::TurnFinished { ok: false, error: None }), "a stop, not a failure: {:?}", stopped.events);
        // With no job's end told, an empty result still ends its turn.
        p.read(r#"{"type":"system","subtype":"init","session_id":"s","model":"claude-haiku","cwd":"/p"}"#);
        let bare = p.read(r#"{"type":"result","subtype":"success","is_error":false,"num_turns":0,"result":"","session_id":"s"}"#);
        assert!(bare.events.contains(&Event::TurnFinished { ok: true, error: None }), "{:?}", bare.events);
    }

    #[test]
    fn a_turn_begun_with_no_message_waiting_ends_at_an_earlier_jobs_told_end() {
        // A turn the CLI began itself, then only an earlier job's end and an
        // empty result: nothing follows it, so it ends here (#1806).
        let mut p = ClaudeProtocol::new();
        assert_eq!(p.read(r#"{"type":"system","subtype":"status","session_id":"s"}"#).events, [Event::TurnStarted]);
        p.read(r#"{"type":"system","subtype":"task_notification","task_id":"b1","status":"stopped","output_file":"","session_id":"s"}"#);
        p.read(r#"{"type":"system","subtype":"init","session_id":"s","model":"claude-haiku","cwd":"/p"}"#);
        let end = p.read(r#"{"type":"result","subtype":"success","is_error":false,"num_turns":0,"result":"","origin":{"kind":"task-notification"},"session_id":"s"}"#);
        assert_eq!(end.events, [Event::TurnFinished { ok: true, error: None }]);
        // A message said after it is answered as usual.
        p.say("ещё");
        p.read(r#"{"type":"system","subtype":"init","session_id":"s","model":"claude-haiku","cwd":"/p"}"#);
        let end = p.read(r#"{"type":"result","subtype":"success","is_error":false,"num_turns":1,"result":"ок","session_id":"s"}"#);
        assert!(end.events.contains(&Event::TurnFinished { ok: true, error: None }), "{:?}", end.events);
    }

    #[test]
    fn a_resume_without_its_conversation_is_lost_not_a_failed_turn() {
        // As Claude Code 2.1 answers `--resume` of a session whose transcript is gone.
        let mut p = ClaudeProtocol::new();
        let step = p.read(r#"{"type":"result","subtype":"error_during_execution","is_error":true,"num_turns":0,"session_id":"a487","errors":["No conversation found with session ID: a487"]}"#);
        assert_eq!(step.events, vec![Event::Lost { session: "a487".into() }]);
        assert!(p.noise("⚠ Sandbox disabled: sandbox is enabled but dependencies are missing: socat not installed"));
        assert!(!p.noise("No conversation found with session ID: a487"));
    }

    #[test]
    fn a_turn_the_subscriptions_limit_stops_says_when_it_starts_over() {
        // As Claude Code 2.1 writes a turn its five-hour window refuses.
        let mut p = ClaudeProtocol::new();
        p.read(r#"{"type":"system","subtype":"status","session_id":"s"}"#);
        p.read(r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":1800000000,"rateLimitType":"seven_day","utilization":1.0}}"#);
        p.read(r#"{"type":"assistant","error":"rate_limit","message":{"content":[{"type":"text","text":"You've hit your limit · resets 3pm"}]}}"#);
        let end = p.read(r#"{"type":"result","subtype":"success","is_error":true,"result":"You've hit your limit · resets 3pm"}"#).events;
        let at = end.iter().position(|e| *e == Event::Limited { resets_at: Some(1_800_000_000) }).expect("told");
        assert!(matches!(end[at + 1], Event::TurnFinished { ok: false, .. }), "just before the turn's end: {end:?}");
        // The next turn, under the limit again, is not.
        p.read(r#"{"type":"system","subtype":"status","session_id":"s"}"#);
        let end = p.read(r#"{"type":"result","subtype":"success","is_error":true,"result":"API Error: 500"}"#).events;
        assert!(!end.iter().any(|e| matches!(e, Event::Limited { .. })), "{end:?}");
    }

    #[test]
    fn a_refused_key_on_the_users_server_ends_the_turn_at_the_first_retry() {
        // Lines as Claude Code 2.1 writes them against a server answering 401.
        let retry = r#"{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10,"retry_delay_ms":506,"error_status":401,"error":"authentication_failed","session_id":"s"}"#;
        let result = r#"{"type":"result","subtype":"success","is_error":true,"result":"Failed to authenticate. API Error: 401 missing or wrong API key","api_error_status":401}"#;
        use crate::{ApiKind, Endpoint, Secret};
        let endpoint = Endpoint { window: None, kind: ApiKind::Anthropic, base_url: "http://gw:4000".into(), model: None, key: Some(Secret::new("bad")) };
        let mut p = ClaudeProtocol::of(&Config { endpoint: Some(endpoint), ..Config::new(super::super::ID, "/p") });
        p.read(r#"{"type":"system","subtype":"status","session_id":"s"}"#);
        let step = p.read(retry);
        assert!(matches!(&step.events[..], [Event::TurnFinished { ok: false, error: Some(e) }] if e.contains("401")), "{:?}", step.events);
        assert!(p.read(retry).events.is_empty() && p.read(result).events.is_empty(), "told once");
        // The next turn is told as usual.
        assert_eq!(p.read(r#"{"type":"system","subtype":"status","session_id":"s"}"#).events, [Event::TurnStarted]);

        // On the subscription the CLI's own retries go on: its login may mend.
        let mut p = ClaudeProtocol::of(&Config::new(super::super::ID, "/p"));
        p.read(r#"{"type":"system","subtype":"status","session_id":"s"}"#);
        assert!(!p.read(retry).events.iter().any(|e| matches!(e, Event::TurnFinished { .. })));
        assert!(p.read(result).events.iter().any(|e| matches!(e, Event::TurnFinished { ok: false, .. })));
    }

    #[test]
    fn a_turn_the_user_stopped_ends_without_an_error() {
        // As Claude Code 2.1 ends a turn its `interrupt` stopped (#780).
        let stopped = r#"{"type":"result","subtype":"error_during_execution","is_error":true,"session_id":"s"}"#;
        let mut p = ClaudeProtocol::new();
        p.read(r#"{"type":"system","subtype":"status","session_id":"s"}"#);
        assert_eq!(p.interrupt().replies.len(), 1);
        assert_eq!(p.read(stopped).events.last(), Some(&Event::TurnFinished { ok: false, error: None }));
        // Not stopped by the user, the same end is an error to tell.
        p.read(r#"{"type":"system","subtype":"status","session_id":"s"}"#);
        assert_eq!(p.read(stopped).events.last(), Some(&Event::TurnFinished { ok: false, error: Some("error_during_execution".into()) }));
        // Stopped before the CLI began the turn (it starts its MCP servers
        // first): a stop too, not an error.
        p.say("hi");
        p.interrupt();
        assert_eq!(p.read(stopped).events.last(), Some(&Event::TurnFinished { ok: false, error: None }));
        // A stop asked between turns is not kept for the next one.
        p.interrupt();
        p.read(r#"{"type":"system","subtype":"status","session_id":"s"}"#);
        assert!(matches!(p.read(stopped).events.last(), Some(Event::TurnFinished { error: Some(_), .. })));
    }

    #[test]
    fn a_side_question_copies_the_conversation_and_keeps_nothing() {
        let config = Config {
            resume: Some("abc".into()),
            aside: true,
            read_only: true,
            mcp: vec![("nova".into(), "/opt/nova-mcp".into())],
            instructions: Some("Use sudo".into()),
            ..Config::new(super::super::ID, "/tmp")
        };
        let args = ClaudeProtocol::args(&config).join(" ");
        assert!(args.ends_with("--resume abc --fork-session --no-session-persistence --tools  --strict-mcp-config"), "{args}");
        assert!(!args.contains("--mcp-config") && !args.contains("Use sudo"), "no tools of NovaOS either: {args}");
    }

    #[test]
    fn a_plan_handed_over_is_accepted_into_the_mode_it_was_planned_from() {
        let mut p = ClaudeProtocol::of(&Config { autonomy: Autonomy::Plan, ..Config::new(super::super::ID, "/p") });
        let step = p.read(r#"{"type":"control_request","request_id":"r5","request":{"subtype":"can_use_tool","tool_name":"ExitPlanMode","input":{"plan":"1. a\n2. b"}}}"#);
        let Event::Approval(a) = &step.events[0] else { panic!() };
        assert_eq!(a.tool.plan(), Some("1. a\n2. b"));
        let reply: Value = serde_json::from_str(&p.answer("r5", Decision::Allow)[0]).unwrap();
        assert_eq!(reply["response"]["response"]["updatedPermissions"][0]["mode"], "default");
        let next = p.read(r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t9","content":"User has approved your plan."}]}}"#);
        assert_eq!(next.events[0], Event::Mode { mode: Autonomy::Ask }, "told with the next line");
    }

    #[test]
    fn args_follow_the_config() {
        let config = Config { autonomy: Autonomy::Auto, model: Some("sonnet".into()), resume: Some("abc".into()), ..Config::new(super::super::ID, "/tmp") };
        let args = ClaudeProtocol::args(&config).join(" ");
        assert!(args.contains("--permission-prompt-tool stdio"));
        assert!(args.contains("--permission-mode bypassPermissions"));
        assert!(args.ends_with("--model sonnet --resume abc"));
        let config = Config { effort: Some("xhigh".into()), ..Config::new(super::super::ID, "/tmp") };
        assert!(ClaudeProtocol::args(&config).join(" ").ends_with("--effort xhigh"));
        let config = Config {
            mcp: vec![("nova".into(), "/opt/nova-mcp".into())],
            allowed: vec![("nova".into(), "windows".into()), ("nova".into(), "projects".into())],
            instructions: Some("Use sudo".into()),
            ..Config::new(super::super::ID, "/tmp")
        };
        let args = ClaudeProtocol::args(&config);
        let at = |flag: &str| args.iter().position(|a| a == flag).map(|i| args[i + 1].clone()).unwrap();
        let mcp: Value = serde_json::from_str(&at("--mcp-config")).unwrap();
        assert_eq!(mcp["mcpServers"]["nova"]["command"], "/opt/nova-mcp");
        assert!(mcp["mcpServers"]["nova"].get("env").is_none(), "on the subscription nothing is hidden");
        assert!(!args.iter().any(|a| a == "--setting-sources"), "nor are the user's settings left out");
        assert_eq!(at("--allowedTools"), "mcp__nova__windows,mcp__nova__projects");
        assert_eq!(at("--append-system-prompt"), "Use sudo");
    }

    #[test]
    fn on_a_profile_mcp_servers_lose_the_key_and_user_settings_are_not_read() {
        use crate::{ApiKind, Endpoint, Secret};
        let endpoint = Endpoint { window: None, kind: ApiKind::Anthropic, base_url: "http://gw:4000".into(), model: None, key: Some(Secret::new("sk-x")) };
        let mut config = Config { endpoint: Some(endpoint), mcp: vec![("nova".into(), "/opt/nova-mcp".into()), ("subtasks".into(), "/opt/nova-subtasks".into())], ..Config::new(super::super::ID, "/tmp") };
        crate::tool_catalog::apply(&mut config, false);
        let args = ClaudeProtocol::args(&config);
        let at = |flag: &str| args.iter().position(|a| a == flag).map(|i| args[i + 1].clone()).unwrap();
        let mcp: Value = serde_json::from_str(&at("--mcp-config")).unwrap();
        let hidden = json!({ "ANTHROPIC_AUTH_TOKEN": "", "ANTHROPIC_API_KEY": "", "ANTHROPIC_BASE_URL": "" });
        assert_eq!(mcp["mcpServers"]["subtasks"]["env"], hidden);
        let mut nova = hidden.clone();
        nova["NOVA_MCP_TOOLS"] = json!("catalog");
        assert_eq!(mcp["mcpServers"]["nova"]["env"], nova, "the catalog in nova's own description (#1722)");
        assert!(config.env.is_empty() && !super::super::env(&config).set.iter().any(|(k, _)| k == "NOVA_MCP_TOOLS"), "never the CLI's");
        assert_eq!(at("--setting-sources"), "project,local");
        assert!(!args.iter().any(|a| a.contains("sk-x")));
    }

    #[test]
    fn a_profile_is_environment_and_its_model_an_argument() {
        use crate::{ApiKind, Endpoint, Secret};
        let endpoint = Endpoint { window: None, kind: ApiKind::Anthropic, base_url: "http://gw:4000".into(), model: Some("glm-4.6".into()), key: Some(Secret::new("sk-x")) };
        let config = Config { endpoint: Some(endpoint), ..Config::new(super::super::ID, "/tmp") };
        let args = ClaudeProtocol::args(&config);
        assert!(args.join(" ").ends_with("--model glm-4.6"), "the profile's model: {args:?}");
        assert!(!args.iter().any(|a| a.contains("sk-x")), "the key is no argument");
        let env = super::super::env(&config);
        assert!(env.set.contains(&("ANTHROPIC_BASE_URL".into(), "http://gw:4000".into())));
        assert!(env.set.contains(&("ANTHROPIC_AUTH_TOKEN".into(), "sk-x".into())));
        let own = Config { model: Some("other".into()), ..config.clone() };
        assert!(ClaudeProtocol::args(&own).join(" ").ends_with("--model glm-4.6"), "the server owns the model");
        let codex_profile = Config { endpoint: config.endpoint.clone().map(|e| Endpoint { window: None, kind: ApiKind::OpenAi, ..e }), ..config };
        let env = super::super::env(&codex_profile);
        let own: Vec<_> = env.set.iter().filter(|(k, _)| !super::super::BASH_LIMITS.iter().any(|(v, _)| v == k)).cloned().collect();
        assert!(env.remove.is_empty() && own == [(super::super::PLAN_VAR.to_string(), "1".to_string()), (super::super::CHECKPOINTS_VAR.to_string(), "true".to_string())], "another CLI's profile is not Claude's: {env:?}");
    }
}
