// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Agent Client Protocol (v1, <https://agentclientprotocol.com>):
//! JSON-RPC 2.0, one message per line, NovaOS the client.
//!
//! Handshake: `initialize` (no file system or terminal of ours: the agent
//! reads, writes and runs itself), `authenticate` when the agent's entry
//! names a method, then `session/new`, or for a session to go on
//! `session/resume` (no replay) or `session/load` (its history replayed as
//! `session/update`s, left out here: the journal has it). A session that
//! wants a sign-in (`-32000`) is authenticated once with the agent's own
//! method and asked again. A session to go on that the agent no longer has
//! is [`Event::Lost`]; any other refusal of the handshake or the session
//! ends the messages waiting for it, and the next message tries again
//! (the opening contract, [`crate::providers::opening`]). Then the
//! session's model, effort and mode are
//! set (config options of category `model`, `thought_level`, `mode`, or
//! the older `session/set_model`, `session/set_mode`), and only then the
//! first message goes.
//!
//! Every message is a `session/prompt`; ACP takes one at a time, so later
//! ones wait here for the running one's answer, whose `stopReason` ends the
//! turn. `session/update`s stream the answer, thoughts, tool calls
//! ([`super::tools`]), the plan and the mode. `session/request_permission`
//! is answered at once where the mode says ([`super::modes::answer`]),
//! else becomes an [`Event::Approval`]. Interrupting is `session/cancel`,
//! and every request still waiting is answered `cancelled`.
//!
//! ACP has no system prompt: NovaOS's instructions open the first message
//! of a new session. It keeps no checkpoints: the session takes them in git.
//!
//! Here: the state, our requests and their answers, the queue of messages.
//! How a session opens and is set up — [`open`]; what `session/update`s show
//! — [`updates`]; the agent's requests (permissions) — [`ask`].

mod ask;
mod grant;
mod open;
mod updates;

use crate::words::agents as w;
use super::{tools::Calls, wire::{selected, text_of_error}, Rules};
use crate::{
    event::{Decision, Event},
    providers::opening::{self, Again},
    Autonomy, Config, Control, Protocol, Step,
};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};

/// ACP's error code for «sign in first».
const AUTH_REQUIRED: i64 = -32000;
/// ACP's «Resource not found», which the spec has agents answer a session
/// they do not have with (goose); OpenCode says -32602 «session not found».
const NOT_FOUND: i64 = -32002;

/// Whether a refused `session/load` or `session/resume` says the agent has
/// no such session, rather than failing this time (an internal error, or
/// something else not found: «Model … not found» is a refusal).
fn no_session(err: &Value) -> bool {
    let text = text_of_error(err).to_lowercase();
    err["code"].as_i64() == Some(NOT_FOUND) || (text.contains("not found") && text.contains("session"))
}
/// The protocol version spoken.
const VERSION: u64 = 1;

/// What one of our requests was.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Req {
    Init,
    Auth,
    Open(Open),
    /// A model, effort or mode being set before messages go.
    Setting(Setting),
    Prompt,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Setting {
    Model,
    Effort,
    /// Refused by some agents (goose on Claude Code keeps the mode it
    /// started in): the mode is held by NovaOS's answers to its requests
    /// anyway ([`super::modes::answer`]), so a refusal is only logged.
    Mode,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Open {
    New,
    Load,
    Resume,
}

pub struct AcpProtocol {
    cwd: String,
    instructions: Option<String>,
    /// MCP tools used without asking: (server, tool).
    allowed: Vec<(String, String)>,
    mcp: Vec<Value>,
    model: Option<String>,
    effort: Option<String>,
    resume: Option<String>,
    autonomy: Autonomy,
    read_only: bool,
    rules: Rules,
    next_id: u64,
    requests: HashMap<u64, Req>,
    /// `loadSession`, `sessionCapabilities.resume`, prompt images.
    can_load: bool,
    can_resume: bool,
    images: bool,
    /// The agent's own sign-in method, tried once on «sign in first».
    auth_method: Option<String>,
    auth_tried: bool,
    session: Option<String>,
    /// The handshake or the session was refused: the next message tries
    /// again from there.
    again: Option<Again>,
    /// Its history is being replayed (`session/load`): not shown again.
    replaying: bool,
    /// Its mode ids, and the config option that sets the mode (none: `session/set_mode`).
    modes: Vec<String>,
    mode_option: Option<String>,
    mode_now: Option<String>,
    /// The mode before the one asked for, put back if the agent refuses:
    /// otherwise its next word about its real mode would read as a switch.
    mode_before: Option<String>,
    options: Vec<Value>,
    /// The unstable `models` of older agents.
    models: Value,
    /// Settings sent and not answered yet: messages wait for them.
    setting: usize,
    /// Messages waiting their turn, as prompt blocks.
    queue: VecDeque<Vec<Value>>,
    /// Instructions not yet given: the first message of a new session
    /// opens with them.
    brief: bool,
    /// What changed in the instructions since the session went on heard them ([`crate::renew`]): told in its first
    /// message after it opens again, as the instructions of a new one are. A new session hears them whole instead.
    renew: Option<String>,
    /// The prompt that runs carries the instructions: whole (`None`) or what changed, told again with the next if
    /// refused. The session has them once the agent answers it ([`Event::Instructed`]).
    instructing: Option<Option<String>>,
    turn: Option<u64>,
    announced: bool,
    /// Our approval id → the request's JSON-RPC id, its options and what it asks to run.
    approvals: HashMap<String, (Value, Vec<Value>, crate::tool_catalog::Asked)>,
    /// What the user allowed for the session through nova's catalog.
    kept: grant::Kept,
    calls: Calls,
    /// The message text and thoughts stream into, when the agent names none.
    stream: Option<(bool, String)>,
    seq: u64,
}

impl AcpProtocol {
    pub fn new(config: &Config, rules: Rules) -> Self {
        let env = |name: &str| config.mcp_env_of(name).map(|(k, v)| json!({ "name": k, "value": v })).collect::<Vec<_>>();
        let server = |(name, program): &(String, std::path::PathBuf)| {
            json!({ "name": name, "command": program.to_string_lossy(), "args": [], "env": env(name) })
        };
        let mcp = config.mcp.iter().map(server).collect();
        Self {
            cwd: config.cwd.to_string_lossy().into_owned(),
            instructions: config.instructions.clone().filter(|i| !i.trim().is_empty()),
            allowed: config.allowed.clone(),
            mcp,
            model: config.model().map(String::from),
            effort: config.effort.clone(),
            resume: config.resume.clone(),
            autonomy: config.autonomy,
            read_only: config.read_only,
            rules,
            next_id: 0,
            requests: HashMap::new(),
            can_load: false,
            can_resume: false,
            images: false,
            auth_method: None,
            auth_tried: false,
            session: None,
            again: None,
            replaying: false,
            modes: Vec::new(),
            mode_option: None,
            mode_now: None,
            mode_before: None,
            options: Vec::new(),
            models: Value::Null,
            setting: 0,
            queue: VecDeque::new(),
            brief: false,
            renew: crate::renew::of(config),
            instructing: None,
            turn: None,
            announced: false,
            approvals: HashMap::new(),
            kept: grant::Kept::default(),
            calls: Calls::default(),
            stream: None,
            seq: 0,
        }
    }

    fn request(&mut self, req: Req, method: &str, params: Value) -> String {
        self.next_id += 1;
        self.requests.insert(self.next_id, req);
        json!({ "jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params }).to_string()
    }

    fn response(&mut self, id: u64, msg: &Value, step: &mut Step) {
        let Some(req) = self.requests.remove(&id) else { return };
        let error = msg.get("error").filter(|e| !e.is_null());
        let r = &msg["result"];
        match req {
            Req::Init => {
                if let Some(err) = error {
                    self.again = Some(Again::Handshake);
                    let waiting = self.queue.drain(..).count();
                    step.events.extend(opening::refused(waiting, &w::not_started(&text_of_error(err))));
                    return;
                }
                let caps = &r["agentCapabilities"];
                self.can_load = caps["loadSession"].as_bool().unwrap_or(false);
                self.can_resume = caps["sessionCapabilities"]["resume"].is_object();
                self.images = caps["promptCapabilities"]["image"].as_bool().unwrap_or(false);
                self.auth_method = r["authMethods"].as_array().into_iter().flatten().find(|m| m["type"].is_null() || m["type"] == "agent").and_then(|m| m["id"].as_str()).map(String::from);
                let line = match self.rules.auth.clone() {
                    Some(method) => {
                        self.auth_tried = true;
                        self.request(Req::Auth, "authenticate", json!({ "methodId": method }))
                    }
                    None => self.first_open(),
                };
                step.replies.push(line);
            }
            Req::Auth => {
                if let Some(err) = error {
                    step.events.push(Event::Error(w::login_failed(&text_of_error(err))));
                }
                let line = self.first_open();
                step.replies.push(line);
            }
            Req::Open(how) => match error {
                Some(err) if err["code"].as_i64() == Some(AUTH_REQUIRED) && !self.auth_tried && self.auth_method.is_some() => {
                    self.auth_tried = true;
                    let method = self.auth_method.clone().unwrap_or_default();
                    let line = self.request(Req::Auth, "authenticate", json!({ "methodId": method }));
                    step.replies.push(line);
                }
                Some(err) if err["code"].as_i64() == Some(AUTH_REQUIRED) => {
                    let hint = self.rules.login.as_deref().map(|h| format!(": {h}")).unwrap_or_default();
                    self.unopened(w::wants_login(&hint), step);
                }
                // Not there to go on with: the service goes on in a new
                // session with the chat's journal and says again what waits.
                Some(err) if how != Open::New && no_session(err) => {
                    tracing::info!(err = text_of_error(err), "an ACP agent does not have the session to go on with");
                    self.again = Some(Again::Open);
                    self.queue.clear();
                    step.events.extend(self.resume.take().map(|session| Event::Lost { session }));
                }
                Some(err) => self.unopened(w::not_opened(&text_of_error(err)), step),
                None => self.opened(how, r, step),
            },
            Req::Setting(what) => {
                self.setting = self.setting.saturating_sub(1);
                if let Some(err) = error.filter(|_| what == Setting::Mode) {
                    self.mode_now = self.mode_before.take();
                    tracing::info!(err = text_of_error(err), "an ACP agent keeps its mode: NovaOS answers its requests by the chosen one");
                } else if let Some(err) = error {
                    step.events.push(Event::Error(w::setting_refused(&text_of_error(err))));
                } else if let Some(options) = r["configOptions"].as_array() {
                    self.options = options.clone();
                }
                self.next_prompt(step);
            }
            Req::Prompt => {
                self.turn = None;
                self.stream = None;
                self.calls.clear();
                // Requests of the turn are over with it: an answer now
                // would go to an id the agent no longer waits on.
                self.approvals.clear();
                self.announce(&mut step.events);
                // Cancelled is the user's stop: no error to tell (#841).
                let (ok, error) = match (error, r["stopReason"].as_str()) {
                    (Some(err), _) if err["code"].as_i64() == Some(AUTH_REQUIRED) => (false, Some(w::wants_login(""))),
                    (Some(err), _) => (false, Some(text_of_error(err))),
                    (None, Some("cancelled")) => (false, None),
                    (None, Some("max_tokens")) => (false, Some(w::max_tokens().into())),
                    (None, Some("max_turn_requests")) => (false, Some(w::max_requests().into())),
                    (None, Some("refusal")) => (false, Some(w::refused().into())),
                    (None, _) => (true, None),
                };
                match (self.instructing.take(), error.is_some()) {
                    (Some(change @ Some(_)), true) => self.renew = change,
                    (Some(_), false) => {
                        let session = self.session.clone().unwrap_or_default();
                        step.events.extend(crate::renew::held(self.instructions.as_deref(), &session).map(Event::Instructed));
                    }
                    _ => {}
                }
                step.events.push(Event::TurnFinished { ok, error });
                self.next_prompt(step);
            }
        }
    }

    /// The next message, if the session is ready and none runs.
    fn next_prompt(&mut self, step: &mut Step) {
        if self.session.is_none() || self.turn.is_some() || self.setting > 0 {
            return;
        }
        let Some(mut blocks) = self.queue.pop_front() else { return };
        let told = match std::mem::take(&mut self.brief) {
            true => self.instructions.clone().inspect(|_| self.instructing = Some(None)),
            false => self.renew.take().inspect(|change| self.instructing = Some(Some(change.clone()))),
        };
        if let Some(i) = told {
            blocks.insert(0, json!({ "type": "text", "text": format!("<instructions>\n{i}\n</instructions>") }));
        }
        let session = self.session.clone().unwrap_or_default();
        let line = self.request(Req::Prompt, "session/prompt", json!({ "sessionId": session, "prompt": blocks }));
        self.turn = Some(self.next_id);
        self.announced = false;
        step.replies.push(line);
    }

    /// [`Event::TurnStarted`], once a turn: ACP says nothing when it starts.
    fn announce(&mut self, events: &mut Vec<Event>) {
        if !self.announced {
            self.announced = true;
            events.push(Event::TurnStarted);
        }
    }

}

impl Protocol for AcpProtocol {
    fn hello(&mut self) -> Vec<String> {
        let params = json!({
            "protocolVersion": VERSION,
            "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
            "clientInfo": { "name": "nova-agent", "title": "NovaOS", "version": env!("CARGO_PKG_VERSION") },
        });
        vec![self.request(Req::Init, "initialize", params)]
    }

    fn read(&mut self, line: &str) -> Step {
        let mut step = Step::default();
        let Ok(msg) = serde_json::from_str::<Value>(line) else {
            tracing::debug!(line, "acp: not JSON");
            return step;
        };
        match (msg.get("method").is_some(), msg.get("id").filter(|i| !i.is_null())) {
            (true, Some(_)) => self.server_request(&msg, &mut step),
            (true, None) => self.notification(&msg, &mut step.events),
            (false, Some(id)) => {
                if let Some(id) = id.as_u64() {
                    self.response(id, &msg, &mut step);
                }
            }
            _ => {}
        }
        step
    }

    fn say(&mut self, text: &str) -> Vec<String> {
        self.say_with(text, &[])
    }

    /// Pictures go inside the message where the agent takes them
    /// (`promptCapabilities.image`); otherwise the text alone.
    fn say_with(&mut self, text: &str, pictures: &[crate::Picture]) -> Vec<String> {
        use base64::Engine;
        let mut blocks = Vec::new();
        if self.images {
            blocks.extend(pictures.iter().map(|p| json!({ "type": "image", "mimeType": p.media_type, "data": base64::engine::general_purpose::STANDARD.encode(&p.bytes) })));
        }
        if !text.is_empty() || blocks.is_empty() {
            blocks.push(json!({ "type": "text", "text": text }));
        }
        self.queue.push_back(blocks);
        let mut step = Step::default();
        // Refused before: tried again with this message.
        match self.again.take() {
            Some(Again::Handshake) => step.replies.extend(self.hello()),
            Some(Again::Open) => step.replies.push(self.first_open()),
            None => {}
        }
        self.next_prompt(&mut step);
        step.replies
    }

    fn answer(&mut self, id: &str, decision: Decision) -> Vec<String> {
        let Some((rpc, options, asked)) = self.approvals.remove(id) else { return Vec::new() };
        self.kept.answered(decision, &asked);
        vec![selected(&rpc, &options, grant::kinds(decision, &asked, &options))]
    }

    /// `session/cancel`, and every request still waiting answered
    /// `cancelled`, as ACP wants. No turn runs: the messages waiting for
    /// the session (or its settings) end as stopped turns, never sent.
    fn interrupt(&mut self) -> Step {
        let Some(session) = self.session.clone().filter(|_| self.turn.is_some()) else {
            return Step { events: opening::stopped(self.queue.drain(..).count()), replies: Vec::new() };
        };
        let mut lines: Vec<String> = self.approvals.drain().map(|(_, (rpc, ..))| selected(&rpc, &[], &[])).collect();
        lines.push(json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": session } }).to_string());
        Step { events: Vec::new(), replies: lines }
    }

    /// A new mode at once: the agent's own where it has one that fits, and
    /// NovaOS's answers to its requests from now on.
    fn control(&mut self, control: &Control) -> Option<Vec<String>> {
        match control {
            Control::Mode(mode) => {
                self.autonomy = *mode;
                if self.session.is_none() {
                    return Some(Vec::new());
                }
                Some(self.set_mode().into_iter().inspect(|_| self.setting += 1).collect())
            }
            Control::StopJob(_) | Control::Rewind { .. } | Control::Mcp { .. } => None,
        }
    }
}
