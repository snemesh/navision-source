// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A real chat through a running nova-agentd and the user's Claude Code:
//! what the window does when someone types a task and allows a command.
//! Uses the subscription, so it only runs on request:
//!
//!   NOVA_AGENT_SOCKET=/run/user/1000/nova/agent.sock cargo test -p nova-brain --test live -- --ignored

use nova_brain::{Autonomy, BrainApp, Decision, Event, Item, NewChat, Provider};
use std::time::{Duration, Instant};

#[test]
#[ignore = "needs nova-agentd and a signed-in Claude Code"]
fn a_task_runs_with_an_allowed_command() {
    let socket = std::env::var("NOVA_AGENT_SOCKET").expect("NOVA_AGENT_SOCKET");
    let dir = std::env::temp_dir().join(format!("nova-brain-live-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let chat = NewChat { provider: Provider::CLAUDE, model: Some("haiku".into()), autonomy: Autonomy::Ask, cwd: dir.to_string_lossy().into_owned(), profile: None };
    let mut app = BrainApp::new(socket.into(), chat, std::sync::Arc::new(|| {}));
    app.say("Create notes.txt containing the word brain using a shell command, then answer in one short sentence.");
    let deadline = Instant::now() + Duration::from_secs(180);
    let mut answered = 0;
    loop {
        assert!(Instant::now() < deadline, "no answer in time; transcript: {:#?}", app.transcript);
        app.pump();
        assert!(app.status.is_none(), "{:?}", app.status);
        for approval in app.pending.clone() {
            app.answer(&approval, Decision::Allow);
            answered += 1;
        }
        let finished = app.transcript.iter().any(|e| matches!(e.item, Item::Agent { event: Event::TurnFinished { .. } }));
        if finished && !app.working() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let id = app.current.expect("the chat became a session");
    assert!(app.sessions.iter().any(|s| s.id == id), "the list shows it");
    assert!(answered >= 1, "the command was asked for and allowed");
    assert_eq!(std::fs::read_to_string(dir.join("notes.txt")).unwrap().trim(), "brain");
    let text: String = app.transcript.iter().filter_map(|e| match &e.item {
        Item::Agent { event: Event::Text { delta, .. } } => Some(delta.as_str()),
        _ => None,
    }).collect();
    assert!(!text.trim().is_empty(), "the agent answered");
    app.close(id);
    let _ = std::fs::remove_dir_all(dir);
}
