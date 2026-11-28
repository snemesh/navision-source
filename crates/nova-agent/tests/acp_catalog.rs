// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An ACP agent calling NovaOS's tools through nova's catalog door
//! `call_tool` (#1715, #1722 items 1–2): asked, allowed and kept for the
//! session as the tool it runs, never answered with what the agent would
//! keep by the door's own name. The requests are shaped as the installed
//! agents send them (sources read 2026-11-17):
//!
//! - goose 1.56.0 (`acp/server/tool_calls/conversion.rs`): the call's title
//!   `nova: call tool · close_window`, its name in `_meta.goose.toolCall`,
//!   options `allow_always`, `allow_once`, `reject_once`, `reject_always`;
//!   `allow_always` is written to its `permission.yaml` for good;
//! - OpenCode 1.19.4 (`src/acp/permission.ts`): title `nova_call_tool`,
//!   options `once`, `always`, `reject`; `always` holds for its process;
//! - Gemini CLI (main 4fa64e7, `acp/acpSession.ts`, `acpUtils.ts`): title the
//!   call's description, no `rawInput`, names in `_meta["gemini-cli"].mcp`;
//!   two `allow_always`, the first «all tools of the server»;
//! - Qwen Code (main b062153d, `acp-tool-batch.ts`, `permissionUtils.ts`):
//!   title the arguments' JSON, `_meta.toolName` `mcp__nova__call_tool`;
//!   two `allow_always`, the first «always in this project».

use nova_agent::{providers::acp::Rules, AcpProtocol, Autonomy, Config, Decision, Event, Protocol, Provider, Tool};
use serde_json::{json, Value};

/// A protocol with an open session, driven by hand.
struct Agent {
    p: AcpProtocol,
    out: Vec<Value>,
    events: Vec<Event>,
    next: u64,
}

impl Agent {
    fn open(config: &Config) -> Agent {
        let mut a = Agent { p: AcpProtocol::new(config, Rules::default()), out: Vec::new(), events: Vec::new(), next: 100 };
        let hello = a.p.hello();
        a.sent(hello);
        let init = a.out.last().unwrap()["id"].clone();
        a.agent(json!({ "jsonrpc": "2.0", "id": init, "result": { "protocolVersion": 1 } }));
        let new = a.out.last().unwrap().clone();
        assert_eq!(new["method"], "session/new");
        a.agent(json!({ "jsonrpc": "2.0", "id": new["id"], "result": { "sessionId": "s" } }));
        let said = a.p.say("go");
        a.sent(said);
        a
    }

    fn agent(&mut self, msg: Value) {
        let step = self.p.read(&msg.to_string());
        self.sent(step.replies);
        self.events.extend(step.events);
    }

    fn sent(&mut self, lines: Vec<String>) {
        self.out.extend(lines.iter().map(|l| serde_json::from_str::<Value>(l).unwrap()));
    }

    /// The agent asks to run `call` (a `tool_call` first, as both agents
    /// send it, then the request): the option picked at once,
    /// or the card it became.
    fn asks(&mut self, mut call: Value, options: &Value) -> Result<String, (String, Tool)> {
        self.next += 1;
        let id = self.next;
        call["toolCallId"] = json!(format!("t{id}"));
        let mut update = call.clone();
        update["sessionUpdate"] = json!("tool_call");
        update["status"] = json!("pending");
        self.agent(json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s", "update": update } }));
        let before = self.out.len();
        self.agent(json!({ "jsonrpc": "2.0", "id": id, "method": "session/request_permission", "params": { "sessionId": "s", "toolCall": call, "options": options } }));
        match self.out[before..].iter().find(|m| m["id"] == id) {
            Some(answer) => Ok(answer["result"]["outcome"]["optionId"].as_str().unwrap_or("cancelled").to_string()),
            None => match self.events.last() {
                Some(Event::Approval(a)) => Err((a.id.clone(), a.tool.clone())),
                other => panic!("neither answered nor asked: {other:?}"),
            },
        }
    }

    /// The user's answer to card `id`: the option picked.
    fn answer(&mut self, id: &str, decision: Decision) -> String {
        let lines = self.p.answer(id, decision);
        let v: Value = serde_json::from_str(&lines[0]).unwrap();
        v["result"]["outcome"]["optionId"].as_str().unwrap_or("cancelled").to_string()
    }
}

fn goose_options() -> Value {
    json!(["allow_always", "allow_once", "reject_once", "reject_always"].map(|k| json!({ "optionId": k, "name": k, "kind": k })))
}

fn opencode_options() -> Value {
    json!([{ "optionId": "once", "kind": "allow_once", "name": "Allow once" }, { "optionId": "always", "kind": "allow_always", "name": "Always allow" }, { "optionId": "reject", "kind": "reject_once", "name": "Reject" }])
}

/// goose's call of `call_tool` running `tool`.
fn goose_door(tool: &str) -> Value {
    json!({ "title": format!("nova: call tool · {tool}"), "kind": "other",
        "_meta": { "goose": { "toolCall": { "toolName": "nova__call_tool", "extensionName": "nova" } } },
        "rawInput": { "name": tool, "arguments": { "id": 3 } } })
}

/// OpenCode's call of `call_tool` running `tool`.
fn opencode_door(tool: &str) -> Value {
    json!({ "title": "nova_call_tool", "kind": "other", "rawInput": { "name": tool, "arguments": { "id": 3 } } })
}

fn config() -> Config {
    Config::new(Provider::new("opencode"), "/w")
}

fn shows(tool: &Tool, name: &str) -> bool {
    matches!(tool, Tool::Other { name: n, input } if n == name && input["id"] == 3)
}

#[test]
fn for_the_session_through_the_door_is_that_tool_alone_and_the_agent_keeps_nothing() {
    for (agent, door, options, once) in [("goose", goose_door as fn(&str) -> Value, goose_options(), "allow_once"), ("opencode", opencode_door, opencode_options(), "once")] {
        let mut a = Agent::open(&config());
        let (id, tool) = a.asks(door("close_window"), &options).expect_err("a card");
        assert!(shows(&tool, "close_window"), "{agent}: the card shows the tool the door runs: {tool:?}");
        assert_eq!(a.answer(&id, Decision::AllowSession), once, "{agent}: never what the agent keeps by the door's name");
        assert_eq!(a.asks(door("close_window"), &options), Ok(once.to_string()), "{agent}: kept by NovaOS, allowed once each call");
        let (id, tool) = a.asks(door("run"), &options).expect_err("another tool is asked about");
        assert!(shows(&tool, "run"), "{agent}: {tool:?}");
        assert_eq!(a.answer(&id, Decision::Allow), once);
        assert!(a.asks(door("run"), &options).is_err(), "{agent}: allowed once is asked again");
        let (id, _) = a.asks(door("remove_app"), &options).unwrap_err();
        assert_eq!(a.answer(&id, Decision::Deny), if agent == "goose" { "reject_once" } else { "reject" }, "{agent}: never refused for good");
    }
}

#[test]
fn modes_and_allowed_tools_answer_the_door_by_the_tool_it_runs() {
    // An agent that only looks: a reading tool of nova goes, as it did by its own name.
    let mut c = config();
    c.read_only = true;
    c.allowed = vec![("nova".into(), "projects".into())];
    let mut a = Agent::open(&c);
    assert_eq!(a.asks(goose_door("projects"), &goose_options()), Ok("allow_once".into()), "allowed by the tool it runs");
    assert_eq!(a.asks(opencode_door("projects"), &opencode_options()), Ok("once".into()));
    assert_eq!(a.asks(goose_door("close_window"), &goose_options()), Ok("reject_once".into()), "the rest refused, once");
    // «Без вопросов»: allowed once, never `allow_always` (goose would keep it in later sessions).
    let mut a = Agent::open(&Config { autonomy: Autonomy::Auto, ..config() });
    assert_eq!(a.asks(goose_door("run"), &goose_options()), Ok("allow_once".into()));
    let only_always = json!([{ "optionId": "a", "kind": "allow_always", "name": "Always" }, { "optionId": "r", "kind": "reject_once", "name": "No" }]);
    assert_eq!(a.asks(goose_door("run"), &only_always), Ok("cancelled".into()), "no once to pick: nothing runs");
    // goose's own titles of other nova tools are known too: `allowed` holds for them.
    let mut c = config();
    c.allowed = vec![("nova".into(), "windows".into())];
    let mut a = Agent::open(&c);
    let windows = json!({ "title": "nova: windows", "kind": "other", "_meta": { "goose": { "toolCall": { "toolName": "nova__windows" } } }, "rawInput": {} });
    assert_eq!(a.asks(windows, &goose_options()), Ok("allow_once".into()));
}

#[test]
fn a_door_naming_no_tool_and_a_gateways_call_tool_are_never_the_tools_of_nova() {
    let mut a = Agent::open(&config());
    let unnamed = json!({ "title": "nova_call_tool", "kind": "other", "rawInput": { "arguments": { "id": 3 } } });
    for _ in 0..2 {
        let (id, tool) = a.asks(unnamed.clone(), &opencode_options()).expect_err("asked every time");
        assert!(matches!(&tool, Tool::Other { name, .. } if name == "nova_call_tool"), "asked as itself: {tool:?}");
        assert_eq!(a.answer(&id, Decision::AllowSession), "once");
    }
    let (_, tool) = a.asks(opencode_door("run"), &opencode_options()).expect_err("nothing was kept");
    assert!(shows(&tool, "run"));
    // A gateway's `call_tool` with a `name` is its own tool, shown and kept as it is.
    let gw = json!({ "title": "gw_call_tool", "kind": "other", "rawInput": { "name": "close_window" } });
    let (id, tool) = a.asks(gw.clone(), &opencode_options()).expect_err("a card");
    assert!(matches!(&tool, Tool::Other { name, .. } if name == "gw_call_tool"), "{tool:?}");
    assert_eq!(a.answer(&id, Decision::AllowSession), "always", "the tool the card showed, as before");
}

#[test]
fn the_catalog_is_asked_for_in_novas_description_alone() {
    let mut c = config();
    c.mcp = vec![("nova".into(), "/opt/nova-mcp".into()), ("subtasks".into(), "/opt/nova-subtasks".into())];
    c.env = vec![("XDG_RUNTIME_DIR".into(), "/run/user/1000".into())];
    nova_agent::tool_catalog::apply(&mut c, false);
    let mut p = AcpProtocol::new(&c, Rules::default());
    let init: Value = serde_json::from_str(&p.hello()[0]).unwrap();
    let step = p.read(&json!({ "jsonrpc": "2.0", "id": init["id"], "result": { "protocolVersion": 1 } }).to_string());
    let new: Value = serde_json::from_str(&step.replies[0]).unwrap();
    let servers = new["params"]["mcpServers"].as_array().unwrap();
    let env = |name: &str| servers.iter().find(|s| s["name"] == name).unwrap()["env"].clone();
    assert_eq!(env("nova"), json!([{ "name": "XDG_RUNTIME_DIR", "value": "/run/user/1000" }, { "name": "NOVA_MCP_TOOLS", "value": "catalog" }]));
    assert_eq!(env("subtasks"), json!([{ "name": "XDG_RUNTIME_DIR", "value": "/run/user/1000" }]));
    assert!(!c.env.iter().any(|(k, _)| k == "NOVA_MCP_TOOLS"), "never the agent's own environment");
}

fn options(list: &[(&str, &str)]) -> Value {
    json!(list.iter().map(|(id, kind)| json!({ "optionId": id, "name": id, "kind": kind })).collect::<Vec<_>>())
}

#[test]
fn gemini_and_qwen_never_get_an_always_for_the_door_or_for_scopes_unknown() {
    let gemini_options = options(&[("proceed_always_server", "allow_always"), ("proceed_always_tool", "allow_always"), ("proceed_once", "allow_once"), ("cancel", "reject_once")]);
    let qwen_options = options(&[("proceed_always_project", "allow_always"), ("proceed_always_user", "allow_always"), ("proceed_once", "allow_once"), ("cancel", "reject_once")]);
    let mut a = Agent::open(&config());
    // Gemini: no input at all — the tool behind the door is not known: asked as itself, never kept.
    let gemini = json!({ "title": "Close the window", "kind": "other", "_meta": { "gemini-cli": { "mcp": { "server_name": "nova", "tool_name": "call_tool" } } } });
    for _ in 0..2 {
        let (id, _) = a.asks(gemini.clone(), &gemini_options).expect_err("asked every time");
        assert_eq!(a.answer(&id, Decision::AllowSession), "proceed_once", "never «all tools of the server»");
    }
    // Qwen: named and with its input — the tool it runs, kept by NovaOS.
    let qwen = |tool: &str| json!({ "title": format!("{{\"name\":\"{tool}\"}}"), "kind": "other", "_meta": { "toolName": "mcp__nova__call_tool" }, "rawInput": { "name": tool, "arguments": { "id": 3 } } });
    let (id, tool) = a.asks(qwen("close_window"), &qwen_options).expect_err("a card");
    assert!(shows(&tool, "close_window"), "{tool:?}");
    assert_eq!(a.answer(&id, Decision::AllowSession), "proceed_once", "never «always in this project»");
    assert_eq!(a.asks(qwen("close_window"), &qwen_options), Ok("proceed_once".into()), "kept by NovaOS");
    assert!(a.asks(qwen("run"), &qwen_options).is_err(), "another tool is asked about");
    // An ordinary tool with scopes unknown: allowed once, nothing given to keep.
    let (id, _) = a.asks(json!({ "title": "ls", "kind": "execute", "rawInput": { "command": "ls" } }), &gemini_options).unwrap_err();
    assert_eq!(a.answer(&id, Decision::AllowSession), "proceed_once");
}

#[test]
fn a_call_tool_of_no_server_known_is_never_given_an_always() {
    let mut a = Agent::open(&config());
    for title in ["call_tool", "nova.call_tool", "NovaOS call tool · close_window"] {
        let (id, _) = a.asks(json!({ "title": title, "kind": "other", "rawInput": { "name": "close_window" } }), &opencode_options()).expect_err(title);
        assert_eq!(a.answer(&id, Decision::AllowSession), "once", "{title}");
        assert!(a.asks(opencode_door("close_window"), &opencode_options()).is_err(), "{title}: nothing kept for nova's tools");
    }
}
