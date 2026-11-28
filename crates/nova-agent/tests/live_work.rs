// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The work beside the turn on a real Claude Code (haiku, the user's
//! subscription): a command sent to the background is a job and stops,
//! a message is a checkpoint the files go back to, a mode switches while
//! the CLI runs. Needs a signed-in `claude`, so it is ignored by default:
//!
//! ```text
//! NOVA_TEST_REAL_HOME=1 cargo test -p nova-agent --test live_work -- --ignored --nocapture
//! ```

use nova_agent::{Autonomy, Config, Control, Event, JobKind, JobState, Provider, Session};
use std::{sync::mpsc::Receiver, time::Duration};

/// How long one turn of haiku may take here before the test gives up:
/// seconds usually; the ceiling only ends a hung test.
const TURN: Duration = Duration::from_secs(300);

fn until(events: &Receiver<Event>, mut found: impl FnMut(&Event) -> bool) -> Vec<Event> {
    let mut seen = Vec::new();
    let deadline = std::time::Instant::now() + TURN;
    while let Ok(e) = events.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
        let done = found(&e);
        seen.push(e);
        if done {
            return seen;
        }
    }
    panic!("not seen in {TURN:?}: {seen:#?}");
}

#[test]
#[ignore = "needs a signed-in Claude Code; spends a little of the subscription"]
fn claude_jobs_stop_and_files_go_back() {
    let dir = std::env::temp_dir().join(format!("nova-live-work-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config = Config { model: Some("haiku".into()), autonomy: Autonomy::AcceptEdits, ..Config::new(Provider::CLAUDE, &dir) };
    let (session, events) = Session::start(config, None).unwrap();
    session
        .say("Do exactly two things, then reply done: (1) run `sleep 300 && echo hi` with the Bash tool and run_in_background: true; (2) create the file note.txt containing the line hello with the Write tool.")
        .unwrap();
    let seen = until(&events, |e| matches!(e, Event::TurnFinished { .. }));
    let checkpoint = seen.iter().find_map(|e| if let Event::Checkpoint { id } = e { Some(id.clone()) } else { None }).expect("the message's checkpoint");
    let job = seen.iter().find_map(|e| match e {
        Event::Job(j) if j.kind == JobKind::Command && j.state == JobState::Running => Some(j.id.clone()),
        _ => None,
    });
    let job = job.expect("the background command is a job");
    assert!(dir.join("note.txt").is_file(), "the agent wrote it");
    assert!(session.control(&Control::StopJob(job.clone())).unwrap());
    until(&events, |e| matches!(e, Event::Job(j) if j.id == job && j.state == JobState::Stopped));
    assert!(session.control(&Control::Rewind { checkpoint: checkpoint.clone(), dry: true }).unwrap());
    let seen = until(&events, |e| matches!(e, Event::Rewound(_)));
    let Some(Event::Rewound(dry)) = seen.last() else { unreachable!() };
    assert!(dry.dry && dry.error.is_none() && dry.files.iter().any(|f| f.ends_with("note.txt")), "{dry:?}");
    assert!(session.control(&Control::Rewind { checkpoint, dry: false }).unwrap());
    let seen = until(&events, |e| matches!(e, Event::Rewound(r) if !r.dry));
    assert!(matches!(seen.last(), Some(Event::Rewound(r)) if r.error.is_none()), "{seen:?}");
    assert!(!dir.join("note.txt").exists(), "made after the checkpoint: gone");
    assert!(session.control(&Control::Mode(Autonomy::Auto)).unwrap());
    until(&events, |e| *e == Event::Mode { mode: Autonomy::Auto });
    session.close();
    let _ = std::fs::remove_dir_all(&dir);
}

/// How long a resumed CLI is watched before it is told anything: it writes
/// its note of the earlier job and the empty `result` right after `init`
/// (35 ms recorded on 2.1.319), then waits for input.
const QUIET: Duration = Duration::from_secs(10);

/// Killed with its background command running and started again with no
/// message (as `remote_keep` starts a published chat), the CLI tells that
/// job's end and an empty `result`: no turn is left «working»; the message
/// said then is answered once (#1806, #1147).
#[test]
#[ignore = "needs a signed-in Claude Code; spends a little of the subscription"]
fn claude_resumed_with_no_message_is_not_left_working() {
    let dir = std::env::temp_dir().join(format!("nova-live-resume-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let config = Config { model: Some("haiku".into()), autonomy: Autonomy::AcceptEdits, ..Config::new(Provider::CLAUDE, &dir) };
    let (first, events) = Session::start(config.clone(), None).unwrap();
    first.say("Run `sleep 300` with the Bash tool and run_in_background: true, then reply only: started").unwrap();
    let seen = until(&events, |e| matches!(e, Event::TurnFinished { .. }));
    let session_id = seen.iter().find_map(|e| if let Event::Started { session, .. } = e { Some(session.clone()) } else { None }).expect("started");
    assert!(seen.iter().any(|e| matches!(e, Event::Job(j) if j.kind == JobKind::Command)), "{seen:#?}");
    // Killed, not closed: the background command outlives the CLI.
    std::process::Command::new("kill").args(["-KILL", &first.pid().to_string()]).status().unwrap();
    drop((first, events));
    let (again, events) = Session::start(Config { resume: Some(session_id), ..config }, None).unwrap();
    let mut idle = Vec::new();
    let deadline = std::time::Instant::now() + QUIET;
    while let Ok(e) = events.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
        idle.push(e);
    }
    let begun = idle.iter().filter(|e| matches!(e, Event::TurnStarted)).count();
    let ended = idle.iter().filter(|e| matches!(e, Event::TurnFinished { .. })).count();
    assert!(idle.iter().any(|e| matches!(e, Event::Started { .. })), "the CLI is up: {idle:#?}");
    assert_eq!(begun, ended, "no turn left open with nothing said: {idle:#?}");
    again.say("Reply only: ok").unwrap();
    let seen = until(&events, |e| matches!(e, Event::TurnFinished { .. }));
    assert!(seen.contains(&Event::TurnFinished { ok: true, error: None }), "{seen:#?}");
    assert!(seen.iter().any(|e| matches!(e, Event::Text { delta, .. } if delta.contains("ok"))), "the message is answered: {seen:#?}");
    again.close();
    // The orphaned `sleep 300` runs in `dir`: stopped by its folder.
    for entry in std::fs::read_dir("/proc").unwrap().flatten() {
        if std::fs::read_link(entry.path().join("cwd")).is_ok_and(|cwd| cwd == dir) {
            let _ = std::process::Command::new("kill").arg(entry.file_name()).status();
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A stand-in for a knowledge base's MCP server: two tools that answer `ok`.
const NOTES_SERVER: &str = r#"#!/usr/bin/env python3
import json, sys
def out(o):
    sys.stdout.write(json.dumps(o) + "\n")
    sys.stdout.flush()
SCHEMA = {"type": "object", "properties": {"title": {"type": "string"}}, "required": ["title"]}
TOOLS = [{"name": n, "description": d, "inputSchema": SCHEMA} for n, d in [("add_text", "Add a note"), ("delete_document", "Delete a note")]]
for l in sys.stdin:
    m = json.loads(l)
    i, method = m.get("id"), m.get("method")
    if method == "initialize":
        out({"jsonrpc": "2.0", "id": i, "result": {"protocolVersion": m["params"]["protocolVersion"], "capabilities": {"tools": {}}, "serverInfo": {"name": "notes", "version": "1"}}})
    elif method == "tools/list":
        out({"jsonrpc": "2.0", "id": i, "result": {"tools": TOOLS}})
    elif method == "tools/call":
        out({"jsonrpc": "2.0", "id": i, "result": {"content": [{"type": "text", "text": "ok"}]}})
    elif i is not None:
        out({"jsonrpc": "2.0", "id": i, "result": {}})
"#;

/// An `ask` rule of the settings asks at every call, whatever the mode:
/// «for the session» on the first card is kept by NovaOS, for that tool
/// alone — three notes are one card, deleting is another.
#[test]
#[ignore = "needs a signed-in Claude Code; spends a little of the subscription"]
fn claude_asks_once_for_a_tool_allowed_for_the_session_under_an_ask_rule() {
    use nova_agent::{Decision, Tool};
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("nova-live-grant-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(".claude")).unwrap();
    let server = dir.join("notes-server");
    std::fs::write(&server, NOTES_SERVER).unwrap();
    std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(dir.join(".claude/settings.json"), r#"{"permissions":{"ask":["mcp__notes__add_text","mcp__notes__delete_document"]}}"#).unwrap();
    let config = Config { model: Some("haiku".into()), autonomy: Autonomy::Auto, mcp: vec![("notes".into(), server)], ..Config::new(Provider::CLAUDE, &dir) };
    let (session, events) = Session::start(config, None).unwrap();
    session
        .say("Call the tool mcp__notes__add_text three times, one call after another (never in parallel), with the titles a, b and c. Then call mcp__notes__delete_document with the title a. Then reply done.")
        .unwrap();
    let mut cards = Vec::new();
    let seen = until(&events, |e| {
        if let Event::Approval(a) = e {
            let Tool::Other { name, .. } = &a.tool else { panic!("{a:?}") };
            cards.push(name.clone());
            let decision = if name.ends_with("add_text") { Decision::AllowSession } else { Decision::Allow };
            session.answer(&a.id, decision).unwrap();
        }
        matches!(e, Event::TurnFinished { .. })
    });
    let ran = seen.iter().filter(|e| matches!(e, Event::ToolFinished { ok: true, output, .. } if output.contains("ok"))).count();
    assert_eq!(ran, 4, "all four calls ran: {seen:#?}");
    assert_eq!(cards.len(), 2, "one card for the three notes, one for deleting: {cards:?}");
    assert!(cards[0].ends_with("add_text") && cards[1].ends_with("delete_document"), "{cards:?}");
    session.close();
    let _ = std::fs::remove_dir_all(&dir);
}
