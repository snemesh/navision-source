// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Both production MCP binaries, with the IDs and socket environment their two agents actually receive.

use nova_agent::{
    project_summary::ProjectSummary,
    wire::{self, Message, Request},
};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    process::{Child, Command, Stdio},
};

fn rpc(child: &mut Child, method: &str, params: Value) -> Value {
    let out = child.stdin.as_mut().unwrap();
    writeln!(out, "{}", json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})).unwrap();
    out.flush().unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.as_mut().unwrap()).read_line(&mut line).unwrap();
    let reply: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(reply["id"], 1, "{reply}");
    assert!(reply.get("error").is_none(), "{reply}");
    reply["result"].clone()
}

fn call(child: &mut Child, name: &str, args: Value) -> Value {
    rpc(child, "tools/call", json!({"name":name, "arguments":args}))
}

fn answer(req: &Request) -> Message {
    match req {
        Request::ProjectSummary { since, .. } if since.as_deref() == Some("legacy") =>
            Message::Error { message: "bad request: unknown variant `project_summary`, expected one of `list`, `brief`".into() },
        Request::ProjectSummary { since, .. } if since.as_deref() == Some("refused") => Message::Error { message: "scope refusal".into() },
        Request::ProjectSummary { dispatcher, since } => Message::ProjectSummary {
            summary: Box::new(ProjectSummary { dispatcher: *dispatcher, version: "v1".into(), full: since.is_none(), ..Default::default() })
        },
        Request::ProjectEvidence { id: 17, seq: 238, .. } => Message::Said { text: "the command's archived output".into() },
        Request::ProjectEvidence { id: 17, seq: 239, .. } => Message::Error { message: "bad request: unknown variant `project_evidence`".into() },
        Request::Ledger => Message::Ledger { entries: vec![] },
        Request::List => Message::Sessions { sessions: vec![], limits: vec![] },
        _ => Message::Error { message: format!("unexpected request {req:?}") },
    }
}

#[test]
fn registered_summary_and_evidence_take_one_call_on_each_roles_own_door() {
    let dir = std::env::temp_dir().join(format!("nova-mcp-summary-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (secretary, program) in [(false, env!("CARGO_BIN_EXE_nova-dispatch")), (true, env!("CARGO_BIN_EXE_nova-subtasks"))] {
        let path = dir.join(if secretary { "tasks.sock" } else { "dispatch.sock" });
        let listener = UnixListener::bind(&path).unwrap();
        let door = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut line = String::new();
                if BufReader::new(&stream).read_line(&mut line).unwrap() == 0 { break; }
                let req: Request = serde_json::from_str(&line).unwrap();
                writeln!(stream, "{}", serde_json::to_string(&answer(&req)).unwrap()).unwrap();
                seen.push(req);
            }
            seen
        });
        let mut command = Command::new(program);
        command.env("XDG_CONFIG_HOME", &dir).env("XDG_RUNTIME_DIR", &dir).env_remove(wire::PROJECT_VAR)
            .env_remove(wire::COMPANION_VAR).env_remove(wire::SECRETARY_VAR).env_remove(wire::TASK_VAR);
        if secretary {
            command.env(wire::TASK_SOCKET_VAR, &path).env(wire::TASK_VAR, "93").env(wire::COMPANION_VAR, "12")
                .env(wire::SECRETARY_VAR, "1").env(wire::SOCKET_VAR, dir.join("absent.sock")).env_remove(wire::DISPATCHER_VAR);
        } else {
            command.env(wire::SOCKET_VAR, &path).env(wire::DISPATCHER_VAR, "12").env(wire::TASK_SOCKET_VAR, dir.join("absent.sock"));
        }
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let listed = rpc(&mut child, "tools/list", json!({}));
        let tool = |name: &str| listed["tools"].as_array().unwrap().iter().find(|t| t["name"] == name).unwrap();
        let schema = tool("project_summary");
        assert_eq!(schema["annotations"]["readOnlyHint"], true);
        assert_eq!(schema["_meta"]["anthropic/alwaysLoad"], true);
        assert_eq!(schema["inputSchema"]["properties"]["since"]["type"], "string");
        assert!(schema["inputSchema"]["required"].as_array().unwrap().is_empty());
        assert_eq!(tool("task_status")["inputSchema"]["properties"]["seq"]["type"], "integer");
        let first = call(&mut child, "project_summary", json!({"dispatcher": 888}));
        assert!(first["content"][0]["text"].as_str().unwrap().contains("v1"), "{first}");
        let delta = call(&mut child, "project_summary", json!({"since":"v1"}));
        assert!(delta["content"][0]["text"].as_str().unwrap().contains("v1"), "{delta}");
        let evidence = call(&mut child, "task_status", json!({"id":"#17", "seq":"238"}));
        assert_eq!(evidence["content"][0]["text"], "the command's archived output");
        let old_evidence = call(&mut child, "task_status", json!({"id":17, "seq":239}));
        assert!(old_evidence["isError"] == true && old_evidence["content"][0]["text"].as_str().unwrap().contains("latest brief"));
        let denied = call(&mut child, "project_summary", json!({"since":"refused"}));
        assert_eq!((denied["isError"].as_bool(), denied["content"][0]["text"].as_str()), (Some(true), Some("scope refusal")));
        let legacy = call(&mut child, "project_summary", json!({"since":"legacy"}));
        assert!(legacy.get("isError").is_none() && legacy["content"].as_array().unwrap().len() == 2, "{legacy}");
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
        drop(UnixStream::connect(&path).unwrap());
        let summary = |since: Option<&str>| Request::ProjectSummary { dispatcher: 12, since: since.map(str::to_string) };
        assert_eq!(door.join().unwrap(), [summary(None), summary(Some("v1")), Request::ProjectEvidence { dispatcher: 12, id: 17, seq: 238 },
            Request::ProjectEvidence { dispatcher: 12, id: 17, seq: 239 }, summary(Some("refused")), summary(Some("legacy")),
            if secretary { Request::List } else { Request::Ledger }]);
    }
    let _ = std::fs::remove_dir_all(dir);
}
