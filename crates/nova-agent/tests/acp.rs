// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Real ACP sessions recorded 2026-10-27 from OpenCode 1.19.4 (on its free
//! `opencode/big-pickle`) and goose 1.56.0 (on Claude Code, haiku), paths
//! scrubbed to `/w`, the long lists of slash commands emptied. Each line is
//! one message, `< ` from the agent, `> ` what the recording client sent:
//! the replay feeds the agent's lines to [`AcpProtocol`] and checks it sends
//! what the client sent, in order (a message, an interrupt, an answer to a
//! permission request where the client sent one).
//!
//! - `acp-opencode-chat`: a plan in OpenCode's to-do tool, a file written,
//!   a command run, the answer;
//! - `acp-opencode-permission`: OpenCode asking before a command
//!   (`OPENCODE_PERMISSION` asks), allowed once;
//! - `acp-opencode-cancel`: a long command interrupted (`session/cancel`);
//! - `acp-opencode-load`: the permission session continued with
//!   `session/load`, its history replayed first;
//! - `acp-goose-chat`: goose's modes and config options, streamed text with
//!   message ids, usage and session info updates.

use nova_agent::{providers::acp::Rules, AcpProtocol, Autonomy, Config, Decision, Event, PlanStatus, Protocol, Provider, Tool};
use serde_json::Value;

/// What a recording shows the window, and the methods the protocol sent.
struct Replay {
    events: Vec<Event>,
    sent: Vec<String>,
}

fn method(line: &str) -> String {
    let v: Value = serde_json::from_str(line).unwrap();
    match v["method"].as_str() {
        Some(m) => m.to_string(),
        None => format!("answer {}", v["result"]["outcome"]["outcome"].as_str().or(v["error"]["message"].as_str()).unwrap_or("?")),
    }
}

fn replay(config: &Config, recording: &str) -> Replay {
    let mut p = AcpProtocol::new(config, Rules::default());
    let mut sent: Vec<String> = p.hello().iter().map(|l| method(l)).collect();
    let mut expected = Vec::new();
    let mut events: Vec<Event> = Vec::new();
    for line in recording.lines() {
        let (dir, body) = line.split_at(2);
        if dir == "< " {
            let step = p.read(body);
            sent.extend(step.replies.iter().map(|l| method(l)));
            events.extend(step.events);
            continue;
        }
        let m = method(body);
        expected.push(m.clone());
        let v: Value = serde_json::from_str(body).unwrap();
        let lines = match m.as_str() {
            "session/prompt" => p.say(v["params"]["prompt"][0]["text"].as_str().unwrap()),
            "session/cancel" => p.interrupt().replies,
            m if m.starts_with("answer") => {
                let id = events.iter().rev().find_map(|e| if let Event::Approval(a) = e { Some(a.id.clone()) } else { None }).expect("an approval to answer");
                let decision = if v["result"]["outcome"]["optionId"] == "reject" { Decision::Deny } else { Decision::Allow };
                p.answer(&id, decision)
            }
            _ => Vec::new(),
        };
        sent.extend(lines.iter().map(|l| method(l)));
    }
    assert_eq!(sent, expected, "the protocol sends what the recording client sent");
    Replay { events, sent }
}

fn config() -> Config {
    Config::new(Provider::new("opencode"), "/w")
}

/// The answer's text, joined.
fn text(events: &[Event]) -> String {
    events.iter().filter_map(|e| if let Event::Text { delta, .. } = e { Some(delta.as_str()) } else { None }).collect()
}

#[test]
fn opencode_plans_writes_runs_and_answers() {
    let r = replay(&config(), include_str!("fixtures/acp-opencode-chat.jsonl"));
    let e = &r.events;
    assert!(matches!(&e[0], Event::Started { session, model, cwd } if session.starts_with("ses_") && model == "opencode/big-pickle" && cwd == "/w"));
    assert_eq!(e[1], Event::TurnStarted);
    let plans: Vec<_> = e.iter().filter_map(|e| if let Event::Plan { items } = e { Some(items) } else { None }).collect();
    assert_eq!(plans.len(), 3, "the to-do tool is the plan, every change");
    assert_eq!(plans[2].iter().filter(|i| i.status == PlanStatus::Done).count(), 2);
    let tools: Vec<_> = e.iter().filter_map(|e| if let Event::ToolStarted { tool, .. } = e { Some(tool.summary()) } else { None }).collect();
    assert_eq!(tools, ["Edit /w/hello.txt", "$ ls -la"], "no card for the to-do tool");
    assert!(e.iter().any(|e| matches!(e, Event::ToolOutput { delta, .. } if delta.contains("hello.txt"))));
    assert_eq!(e.iter().filter(|e| matches!(e, Event::ToolFinished { ok: true, .. })).count(), 2);
    assert_eq!(text(e), "I saw hello.txt (2 bytes) along with . and .. and .git in the directory.");
    assert_eq!(e.last(), Some(&Event::TurnFinished { ok: true, error: None }));
}

#[test]
fn opencode_asks_and_the_user_allows() {
    let r = replay(&config(), include_str!("fixtures/acp-opencode-permission.jsonl"));
    let approval = r.events.iter().find_map(|e| if let Event::Approval(a) = e { Some(a) } else { None }).unwrap();
    assert_eq!(approval.tool, Tool::Command { command: "date".into(), cwd: Some("/w".into()) }, "the call as known so far");
    assert!(r.sent.contains(&"answer selected".to_string()));
    // The same request in «Без вопросов» is allowed with no card.
    let mut auto = config();
    auto.autonomy = Autonomy::Auto;
    let mut p = AcpProtocol::new(&auto, Rules::default());
    p.hello();
    let mut replies = Vec::new();
    for line in include_str!("fixtures/acp-opencode-permission.jsonl").lines().filter_map(|l| l.strip_prefix("< ")) {
        let step = p.read(line);
        assert!(!step.events.iter().any(|e| matches!(e, Event::Approval(_))));
        replies.extend(step.replies);
    }
    assert!(replies.iter().any(|l| l.contains(r#""optionId":"once""#)), "{replies:?}");
}

#[test]
fn opencode_is_interrupted() {
    let r = replay(&config(), include_str!("fixtures/acp-opencode-cancel.jsonl"));
    assert!(r.events.iter().any(|e| matches!(e, Event::ToolFinished { output, .. } if output.contains("aborted"))));
    assert_eq!(r.events.last(), Some(&Event::TurnFinished { ok: false, error: None }), "a stop is no error");
}

#[test]
fn a_loaded_session_does_not_show_its_history_again() {
    let mut config = config();
    config.resume = Some("ses_demo0003".into());
    // OpenCode 1.19 can `session/resume` too, which is chosen first (no
    // replay); the recording loaded, as an agent without it does.
    let recording = include_str!("fixtures/acp-opencode-load.jsonl").replace(r#","resume":{}"#, "");
    let r = replay(&config, &recording);
    assert!(r.sent.contains(&"session/load".to_string()));
    assert!(matches!(&r.events[0], Event::Started { session, .. } if session == "ses_demo0003"));
    assert!(!r.events.iter().any(|e| matches!(e, Event::ToolStarted { .. })), "the replayed `date` is the journal's");
    assert_eq!(r.events.last(), Some(&Event::TurnFinished { ok: true, error: None }));
}

#[test]
fn goose_streams_its_answer_by_message_id() {
    // Recorded in goose's `auto` mode, which «Без вопросов» keeps (in
    // «Спрашивать» NovaOS would switch it to `approve` first).
    let mut config = Config::new(Provider::new("goose"), "/w");
    config.autonomy = Autonomy::Auto;
    let r = replay(&config, include_str!("fixtures/acp-goose-chat.jsonl"));
    let e = &r.events;
    assert!(matches!(&e[0], Event::Started { model, .. } if model == "haiku"));
    let ids: std::collections::HashSet<_> = e.iter().filter_map(|e| if let Event::Text { id, .. } = e { Some(id.as_str()) } else { None }).collect();
    assert_eq!(ids.len(), 1, "one message");
    assert!(text(e).starts_with("The directory is effectively empty"));
    assert_eq!(e.last(), Some(&Event::TurnFinished { ok: true, error: None }));
}

/// A protocol driven by hand: what it sends, parsed.
struct Driven {
    p: AcpProtocol,
    out: Vec<Value>,
    events: Vec<Event>,
}

impl Driven {
    fn new(config: &Config, rules: Rules) -> Driven {
        let mut p = AcpProtocol::new(config, rules);
        let out = p.hello().iter().map(|l| serde_json::from_str(l).unwrap()).collect();
        Driven { p, out, events: Vec::new() }
    }

    fn agent(&mut self, msg: Value) {
        let step = self.p.read(&msg.to_string());
        self.out.extend(step.replies.iter().map(|l| serde_json::from_str::<Value>(l).unwrap()));
        self.events.extend(step.events);
    }

    fn sent(&mut self, lines: Vec<String>) {
        self.out.extend(lines.iter().map(|l| serde_json::from_str::<Value>(l).unwrap()));
    }

    /// The last thing sent of `method`.
    fn last(&self, method: &str) -> &Value {
        self.out.iter().rev().find(|m| m["method"] == method).unwrap_or_else(|| panic!("no {method} in {:?}", self.out))
    }

    fn methods(&self) -> Vec<&str> {
        self.out.iter().map(|m| m["method"].as_str().unwrap_or("answer")).collect()
    }
}

fn reply(id: &Value, result: Value) -> Value {
    serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

#[test]
fn a_session_wanting_a_sign_in_is_authenticated_once_and_asked_again() {
    let mut d = Driven::new(&config(), Rules { login: Some("gemini".into()), ..Rules::default() });
    let init = d.last("initialize")["id"].clone();
    d.agent(reply(&init, serde_json::json!({ "protocolVersion": 1, "authMethods": [{ "id": "oauth-personal", "name": "Google" }] })));
    let new = d.last("session/new")["id"].clone();
    d.agent(serde_json::json!({ "jsonrpc": "2.0", "id": new, "error": { "code": -32000, "message": "Authentication required" } }));
    assert_eq!(d.last("authenticate")["params"]["methodId"], "oauth-personal");
    let auth = d.last("authenticate")["id"].clone();
    d.agent(reply(&auth, serde_json::json!({})));
    let again = d.last("session/new")["id"].clone();
    d.agent(serde_json::json!({ "jsonrpc": "2.0", "id": again, "error": { "code": -32000, "message": "Authentication required" } }));
    assert_eq!(d.methods().iter().filter(|m| **m == "authenticate").count(), 1, "once");
    assert_eq!(d.events, [Event::Error("Агент просит войти: gemini".into())]);
    // A message said meanwhile ends as a failed turn, not «working» for good.
    let mut d = Driven::new(&config(), Rules::default());
    d.p.say("hi");
    let init = d.last("initialize")["id"].clone();
    d.agent(reply(&init, serde_json::json!({ "protocolVersion": 1 })));
    let new = d.last("session/new")["id"].clone();
    d.agent(serde_json::json!({ "jsonrpc": "2.0", "id": new, "error": { "code": -32000, "message": "Authentication required" } }));
    assert_eq!(d.events.last(), Some(&Event::TurnFinished { ok: false, error: Some("Агент просит войти".into()) }));
}

#[test]
fn settings_go_before_the_first_message_and_messages_wait_their_turn() {
    let mut c = config();
    c.model = Some("opencode/beam-free".into());
    c.effort = Some("high".into());
    c.autonomy = Autonomy::Plan;
    c.instructions = Some("Be brief.".into());
    let mut d = Driven::new(&c, Rules::default());
    let said = d.p.say("first");
    assert!(said.is_empty(), "no session yet: it waits");
    let init = d.last("initialize")["id"].clone();
    d.agent(reply(&init, serde_json::json!({ "protocolVersion": 1 })));
    let new = d.last("session/new")["id"].clone();
    let select = |id: &str, cat: &str, now: &str, values: &[&str]| serde_json::json!({ "id": id, "category": cat, "type": "select", "currentValue": now, "options": values.iter().map(|v| serde_json::json!({ "value": v, "name": v })).collect::<Vec<_>>() });
    d.agent(reply(&new, serde_json::json!({ "sessionId": "s1", "configOptions": [
        select("model", "model", "opencode/big-pickle", &["opencode/big-pickle", "opencode/beam-free"]),
        select("effort", "thought_level", "low", &["low", "high"]),
        select("mode", "mode", "build", &["build", "plan"]),
    ] })));
    let sets: Vec<_> = d.out.iter().filter(|m| m["method"] == "session/set_config_option").map(|m| (m["params"]["configId"].as_str().unwrap().to_string(), m["params"]["value"].as_str().unwrap().to_string(), m["id"].clone())).collect();
    assert_eq!(sets.iter().map(|(c, v, _)| (c.as_str(), v.as_str())).collect::<Vec<_>>(), [("model", "opencode/beam-free"), ("effort", "high"), ("mode", "plan")]);
    assert!(!d.methods().contains(&"session/prompt"), "not before the settings are answered");
    for (_, _, id) in &sets {
        d.agent(reply(id, serde_json::json!({ "configOptions": [] })));
    }
    let prompt = d.last("session/prompt").clone();
    assert_eq!(prompt["params"]["prompt"][0]["text"], "<instructions>\nBe brief.\n</instructions>");
    assert_eq!(prompt["params"]["prompt"][1]["text"], "first");
    let second = d.p.say("second");
    assert!(second.is_empty(), "one prompt at a time");
    d.agent(serde_json::json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s1", "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "ok" } } } }));
    d.agent(reply(&prompt["id"], serde_json::json!({ "stopReason": "end_turn" })));
    let next = d.last("session/prompt");
    assert_eq!((next["params"]["prompt"].as_array().unwrap().len(), next["params"]["prompt"][0]["text"].as_str()), (1, Some("second")), "instructions only once");
    let instructed = Event::Instructed(nova_agent::renew::Held { thread: "s1".into(), text: "Be brief.".into() });
    assert_eq!(&d.events[1..], [Event::TurnStarted, Event::Text { id: "acp-1".into(), delta: "ok".into() }, instructed, Event::TurnFinished { ok: true, error: None }],
        "the new session has its instructions once it answered the first prompt");
}

#[test]
fn a_session_that_goes_on_hears_what_changed_in_its_instructions_once() {
    let mut c = config();
    c.resume = Some("old".into());
    c.instructions = Some("Be brief.".into());
    c.held = Some(nova_agent::renew::Held { thread: "old".into(), text: "Be slow.".into() });
    let mut d = Driven::new(&c, Rules::default());
    let init = d.last("initialize")["id"].clone();
    d.agent(reply(&init, serde_json::json!({ "protocolVersion": 1, "agentCapabilities": { "sessionCapabilities": { "resume": {} } } })));
    let resume = d.last("session/resume")["id"].clone();
    d.agent(reply(&resume, serde_json::json!({})));
    let said = d.p.say("first");
    d.sent(said);
    let prompt = d.last("session/prompt").clone();
    let told = prompt["params"]["prompt"][0]["text"].as_str().unwrap();
    assert!(told.starts_with("<instructions>\n[NovaOS:") && told.ends_with("Be brief.\n</instructions>"), "{told}");
    assert_eq!(prompt["params"]["prompt"][1]["text"], "first");
    let instructed = Event::Instructed(nova_agent::renew::Held { thread: "old".into(), text: "Be brief.".into() });
    assert!(!d.events.contains(&instructed), "not before the agent took the prompt");
    d.agent(reply(&prompt["id"], serde_json::json!({ "stopReason": "end_turn" })));
    assert!(d.events.contains(&instructed), "{:?}", d.events);
    let said = d.p.say("second");
    d.sent(said);
    assert_eq!(d.last("session/prompt")["params"]["prompt"].as_array().unwrap().len(), 1, "once");
}

#[test]
fn a_session_goes_on_by_resume_or_is_lost() {
    let mut c = config();
    c.resume = Some("old".into());
    let mut d = Driven::new(&c, Rules::default());
    let init = d.last("initialize")["id"].clone();
    d.agent(reply(&init, serde_json::json!({ "protocolVersion": 1, "agentCapabilities": { "loadSession": true, "sessionCapabilities": { "resume": {} } } })));
    assert_eq!(d.last("session/resume")["params"]["sessionId"], "old", "resume first: nothing replayed");
    let resume = d.last("session/resume")["id"].clone();
    // OpenCode says -32602 «session not found», the spec -32002: either way
    // the service goes on in a new session that hears the chat's journal,
    // not in a new one of the agent's that knows nothing of it.
    d.agent(serde_json::json!({ "jsonrpc": "2.0", "id": resume, "error": { "code": -32602, "message": "session not found: old" } }));
    assert_eq!(d.events, [Event::Lost { session: "old".into() }]);
    assert!(!d.methods().contains(&"session/new"), "{:?}", d.methods());
    // A failure this time is no loss: the turn fails, the next message
    // asks for the same session again.
    let mut d = Driven::new(&c, Rules::default());
    let init = d.last("initialize")["id"].clone();
    d.agent(reply(&init, serde_json::json!({ "protocolVersion": 1, "agentCapabilities": { "loadSession": true } })));
    let said = d.p.say("hi");
    d.sent(said);
    let load = d.last("session/load")["id"].clone();
    d.agent(serde_json::json!({ "jsonrpc": "2.0", "id": load, "error": { "code": -32603, "message": "Internal error" } }));
    assert!(matches!(d.events.last(), Some(Event::TurnFinished { ok: false, error: Some(e) }) if e.contains("Internal error")), "{:?}", d.events);
    let said = d.p.say("again");
    d.sent(said);
    assert_eq!(d.methods().iter().filter(|m| **m == "session/load").count(), 2, "{:?}", d.methods());
    assert_eq!(d.last("session/load")["params"]["sessionId"], "old");
}

#[test]
fn a_load_refused_for_a_missing_model_is_no_lost_session() {
    // «not found» about something else than the session is a refusal: the
    // turn fails, the session is kept and asked for again.
    let mut c = config();
    c.resume = Some("old".into());
    let mut d = Driven::new(&c, Rules::default());
    let init = d.last("initialize")["id"].clone();
    d.agent(reply(&init, serde_json::json!({ "protocolVersion": 1, "agentCapabilities": { "loadSession": true } })));
    let said = d.p.say("hi");
    d.sent(said);
    let load = d.last("session/load")["id"].clone();
    d.agent(serde_json::json!({ "jsonrpc": "2.0", "id": load, "error": { "code": -32603, "message": "Model anthropic/claude-x not found" } }));
    assert!(!d.events.iter().any(|e| matches!(e, Event::Lost { .. })), "{:?}", d.events);
    assert!(matches!(d.events.last(), Some(Event::TurnFinished { ok: false, error: Some(e) }) if e.contains("claude-x")), "{:?}", d.events);
    let said = d.p.say("again");
    d.sent(said);
    assert_eq!(d.last("session/load")["params"]["sessionId"], "old");
}

#[test]
fn an_interrupt_answers_what_waits_and_a_mode_switch_goes_at_once() {
    let mut c = config();
    c.allowed = vec![("nova".into(), "windows".into())];
    let mut d = Driven::new(&c, Rules::default());
    let init = d.last("initialize")["id"].clone();
    d.agent(reply(&init, serde_json::json!({ "protocolVersion": 1 })));
    let new = d.last("session/new")["id"].clone();
    d.agent(reply(&new, serde_json::json!({ "sessionId": "s", "modes": { "currentModeId": "default", "availableModes": [{ "id": "default", "name": "Default" }, { "id": "yolo", "name": "YOLO" }] } })));
    let said = d.p.say("go");
    d.sent(said);
    let options = serde_json::json!([{ "optionId": "y", "kind": "allow_once", "name": "Yes" }, { "optionId": "n", "kind": "reject_once", "name": "No" }]);
    let ask = |id: u64, name: &str, kind: &str| serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": "session/request_permission", "params": { "sessionId": "s", "toolCall": { "toolCallId": format!("t{id}"), "title": name, "kind": kind }, "options": options } });
    d.agent(ask(0, "nova__windows", "other"));
    assert_eq!(d.out.last().unwrap()["result"]["outcome"]["optionId"], "y", "an allowed MCP tool goes ahead");
    d.agent(ask(1, "rm -rf build", "execute"));
    assert!(matches!(d.events.last(), Some(Event::Approval(a)) if a.id == "acp-1"));
    d.agent(serde_json::json!({ "jsonrpc": "2.0", "id": 9, "method": "fs/read_text_file", "params": {} }));
    assert_eq!(d.out.last().unwrap()["error"]["code"], -32601, "no file system of ours");
    let stop = d.p.interrupt();
    d.sent(stop.replies);
    let n = d.out.len();
    assert_eq!(d.out[n - 2]["result"]["outcome"]["outcome"], "cancelled");
    assert_eq!(d.out[n - 1]["method"], "session/cancel");
    let mode = d.p.control(&nova_agent::Control::Mode(Autonomy::Auto)).unwrap();
    d.sent(mode);
    assert_eq!(d.last("session/set_mode")["params"]["modeId"], "yolo");
    // goose on Claude Code refuses to switch: logged, not shown; NovaOS's
    // answers keep the mode.
    let set = d.last("session/set_mode")["id"].clone();
    let before = d.events.len();
    d.agent(serde_json::json!({ "jsonrpc": "2.0", "id": set, "error": { "code": -32603, "message": "Mode change not supported" } }));
    assert_eq!(d.events.len(), before);
    // Its real mode said again is no switch of its own.
    d.agent(serde_json::json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s", "update": { "sessionUpdate": "current_mode_update", "currentModeId": "default" } } }));
    assert_eq!(d.events.len(), before, "the user's «Без вопросов» stays");
    let again = d.p.control(&nova_agent::Control::Mode(Autonomy::Auto)).unwrap();
    d.sent(again);
    d.agent(ask(2, "make", "execute"));
    assert_eq!(d.out.last().unwrap()["result"]["outcome"]["optionId"], "y", "«Без вопросов» answers itself");
    d.agent(serde_json::json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s", "update": { "sessionUpdate": "current_mode_update", "currentModeId": "default" } } }));
    assert_eq!(d.events.last(), Some(&Event::Mode { mode: Autonomy::Ask }), "the agent's own switch is told");
}
