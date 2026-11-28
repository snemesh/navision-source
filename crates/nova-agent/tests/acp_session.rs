// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An ACP agent the whole way of a session, through a real process: the
//! fake agent `scripts/fake-acp-agent` (Python) as an entry of `agents.json`
//! would make it, registered here, run by [`Session`]: started, a message
//! answered, a command asked about and allowed, a long turn interrupted,
//! the mode switched, and the session resumed by a second process.

use nova_agent::{
    providers::{self, acp::{AcpAgent, AgentSpec}},
    Autonomy, Config, Control, Decision, Event, Provider, Session,
};
use std::{sync::mpsc::Receiver, time::Duration};

/// How long one step of the fake agent may take. Why: it answers at once
/// (Python starting is the slowest part, 30 ms here); on a machine building
/// many worktrees a hundred times that. What it cuts: this test, failed
/// with the events seen so far. Nothing else waits on it.
const STEP: Duration = Duration::from_secs(30);

fn agent() -> Option<Provider> {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/fake-acp-agent");
    let python = std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join("python3")).find(|p| p.is_file())?;
    let spec = AgentSpec { id: "fake-acp-session".into(), label: "Fake".into(), command: python.to_string_lossy().into(), args: vec![script.into()], ..AgentSpec::default() };
    Some(providers::register(Box::new(AcpAgent::new(spec))).unwrap_or(Provider::new("fake-acp-session")))
}

fn until(rx: &Receiver<Event>, seen: &mut Vec<Event>, done: impl Fn(&Event) -> bool) -> Event {
    loop {
        match rx.recv_timeout(STEP) {
            Ok(e) if done(&e) => return e,
            Ok(e) => seen.push(e),
            Err(err) => panic!("{err}: waited {STEP:?} after {seen:?}"),
        }
    }
}

fn text(seen: &[Event]) -> String {
    seen.iter().filter_map(|e| if let Event::Text { delta, .. } = e { Some(delta.as_str()) } else { None }).collect()
}

#[test]
fn an_acp_agent_runs_a_whole_session() {
    let Some(provider) = agent() else {
        eprintln!("no python3: skipped");
        return;
    };
    let dir = std::env::temp_dir().join(format!("nova-acp-session-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut config = Config::new(provider, &dir);
    config.model = Some("fake-smart".into());
    config.instructions = Some("Answer briefly.".into());
    let (session, rx) = Session::start(config.clone(), None).unwrap();
    let mut seen = Vec::new();
    session.say("hello").unwrap();
    let started = until(&rx, &mut seen, |e| matches!(e, Event::Started { .. }));
    let Event::Started { session: id, .. } = started else { unreachable!() };
    until(&rx, &mut seen, |e| matches!(e, Event::TurnFinished { .. }));
    assert_eq!(text(&seen), "echo: hello", "the instructions are not the message");
    assert!(seen.iter().any(|e| matches!(e, Event::Thinking { .. })));

    seen.clear();
    session.say("run make").unwrap();
    let Event::Approval(approval) = until(&rx, &mut seen, |e| matches!(e, Event::Approval(_))) else { unreachable!() };
    assert_eq!(approval.tool.summary(), "$ make");
    session.answer(&approval.id, Decision::Allow).unwrap();
    let end = until(&rx, &mut seen, |e| matches!(e, Event::TurnFinished { .. }));
    assert_eq!(end, Event::TurnFinished { ok: true, error: None });
    assert!(seen.iter().any(|e| matches!(e, Event::ToolFinished { ok: true, output, .. } if output == "make\n")), "{seen:?}");
    assert!(text(&seen).ends_with("ran: make"));

    seen.clear();
    session.say("sleep").unwrap();
    until(&rx, &mut seen, |e| matches!(e, Event::Text { .. }));
    session.interrupt().unwrap();
    assert_eq!(until(&rx, &mut seen, |e| matches!(e, Event::TurnFinished { .. })), Event::TurnFinished { ok: false, error: None });

    assert!(session.control(&Control::Mode(Autonomy::Auto)).unwrap(), "a mode switch goes at once");
    seen.clear();
    session.say("run ls").unwrap();
    until(&rx, &mut seen, |e| matches!(e, Event::TurnFinished { .. }));
    assert!(!seen.iter().any(|e| matches!(e, Event::Approval(_))), "«yolo» asks nothing: {seen:?}");
    session.close();
    drop(session);

    // A second process goes on with the same session, by `session/resume`.
    let mut again = Config::new(provider, &dir);
    again.resume = Some(id.clone());
    let (session, rx) = Session::start(again, None).unwrap();
    session.say("still there").unwrap();
    let mut seen = Vec::new();
    let resumed = until(&rx, &mut seen, |e| matches!(e, Event::Started { .. }));
    assert!(matches!(resumed, Event::Started { session, .. } if session == id));
    until(&rx, &mut seen, |e| matches!(e, Event::TurnFinished { .. }));
    assert_eq!(text(&seen), "echo: still there", "nothing replayed: {seen:?}");
    session.close();
    let _ = std::fs::remove_dir_all(&dir);
}

/// What one message's turn said, its card answered with `decision` if it asks.
fn turn(session: &Session, rx: &Receiver<Event>, words: &str, decision: Option<Decision>) -> (String, Option<nova_agent::Tool>) {
    let mut seen = Vec::new();
    session.say(words).unwrap();
    let mut asked = None;
    loop {
        match until(rx, &mut seen, |e| matches!(e, Event::Approval(_) | Event::TurnFinished { .. })) {
            Event::Approval(a) => {
                let d = decision.unwrap_or_else(|| panic!("«{words}» asked unexpectedly: {:?}", a.tool));
                session.answer(&a.id, d).unwrap();
                asked = Some(a.tool);
            }
            _ => return (text(&seen), asked),
        }
    }
}

/// #1715 and #1722 items 1–2 through a real process: the fake agent keeps
/// `always` by the door's name as goose does, so a door answered so would
/// run every tool unasked afterwards; and the catalog's variable is not in
/// the agent's own environment, which everything it starts inherits.
#[test]
fn an_acp_agent_gets_the_tool_it_asked_about_and_never_the_catalogs_door() {
    let Some(provider) = agent() else {
        eprintln!("no python3: skipped");
        return;
    };
    let dir = std::env::temp_dir().join(format!("nova-acp-door-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut config = Config::new(provider, &dir);
    config.mcp = vec![("nova".into(), "/nonexistent/nova-mcp".into())];
    let (session, rx) = Session::start(config, None).unwrap();
    let other = |t: &Option<nova_agent::Tool>| match t {
        Some(nova_agent::Tool::Other { name, .. }) => name.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(turn(&session, &rx, "env NOVA_MCP_TOOLS", None).0, "env: -", "the catalog is nova's server's alone");
    let (said, asked) = turn(&session, &rx, "door close_window", Some(Decision::AllowSession));
    assert_eq!((said.as_str(), other(&asked).as_str()), ("door close_window: once", "close_window"));
    assert_eq!(turn(&session, &rx, "door close_window", None).0, "door close_window: once", "kept by NovaOS for that tool");
    let (said, asked) = turn(&session, &rx, "door run", Some(Decision::Deny));
    assert_eq!((said.as_str(), other(&asked).as_str()), ("door run: reject", "run"), "another tool is asked about");
    session.close();
    let _ = std::fs::remove_dir_all(&dir);
}
