// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Rewind accepted by a pending start: ordering, outcomes and cancellation.
use super::*;
use crate::{actor, hub::world::World, journal::tests::scratch};
use nova_agent::wire::{Message, Request, State};
use std::sync::{Mutex, mpsc};

fn finish(w: &mut World, inbox: &mpsc::Receiver<Msg>) {
    let msg = inbox.recv_timeout(super::tests::TEST_EVENT_WAIT).expect("startup completion");
    actor::dispatch(&mut w.hub, msg, w.now);
}

fn rewind(id: u64, checkpoint: &str, dry: bool) -> Request {
    Request::Rewind { id, checkpoint: checkpoint.into(), dry }
}

#[test]
fn a_new_or_sleeping_cli_receives_its_non_git_rewind_after_startup() {
    for asleep in [false, true] {
        let mut w = World::new(scratch());
        let id = w.create();
        if asleep {
            w.ask(Request::say(id, "work"));
            w.agent(Event::TurnFinished { ok: true, error: None });
            w.later(super::super::IDLE_SLEEP);
        }
        assert_eq!(w.hub.sessions[&id].info.state, State::Asleep);
        assert_eq!(w.ask(rewind(id, "cli:checkpoint", false)), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().controls,
            [Control::Rewind { checkpoint: "cli:checkpoint".into(), dry: false }]);
        assert!(!w.hub.sessions[&id].agent.as_ref().unwrap().preparing());
        assert_eq!(w.hub.sessions[&id].info.state, State::Idle);
    }
}

struct Trace {
    calls: Arc<Mutex<Vec<String>>>,
    response: u8,
}

impl Agent for Trace {
    fn say(&self, text: &str, _: &[Picture]) -> io::Result<()> {
        self.calls.lock().unwrap().push(format!("say {text}"));
        Ok(())
    }
    fn control(&self, control: &Control) -> io::Result<bool> {
        self.calls.lock().unwrap().push(format!("{control:?}"));
        match self.response {
            0 => Ok(true), 1 => Ok(false), _ => Err(io::Error::other("rewind write failed")),
        }
    }
    fn answer(&self, _: &str, _: Decision) -> io::Result<()> { unreachable!() }
    fn reply(&self, _: &str, _: &[String]) -> io::Result<()> { unreachable!() }
    fn interrupt(&self) -> io::Result<()> { unreachable!() }
}

fn trace(w: &mut World, response: u8) -> Arc<Mutex<Vec<String>>> {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let heard = calls.clone();
    w.hub.start = std::sync::Arc::new(move |_, _| {
        let (_tx, rx) = mpsc::channel();
        Ok((Box::new(Trace { calls: heard.clone(), response }), rx))
    });
    calls
}

fn rewind_errors(w: &World) -> Vec<nova_agent::Rewound> {
    w.seen().into_iter().filter_map(|e| match e.item {
        Item::Agent { event: Event::Rewound(outcome) } => Some(outcome), _ => None,
    }).collect()
}

#[test]
fn deferred_rewinds_and_messages_keep_request_order_and_report_cli_refusal() {
    for response in [0, 1, 2] {
        let (mut w, inbox) = World::detached(scratch());
        let calls = trace(&mut w, response);
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        assert_eq!(w.ask(rewind(id, "before", false)), Message::Ok);
        assert_eq!(w.ask(Request::say(id, "after")), Message::Ok);
        assert_eq!(w.ask(rewind(id, "inspect", true)), Message::Ok);
        assert!(calls.lock().unwrap().is_empty(), "no control reaches an unstarted CLI");
        finish(&mut w, &inbox);
        let heard = calls.lock().unwrap();
        assert_eq!(heard[0], "Rewind { checkpoint: \"before\", dry: false }");
        assert_eq!(&heard[1..], ["say after", "Rewind { checkpoint: \"inspect\", dry: true }"]);
        if response == 0 {
            assert!(rewind_errors(&w).is_empty(), "the CLI owns successful completion events");
        } else {
            let errors = rewind_errors(&w);
            assert_eq!(errors.iter().map(|e| e.checkpoint.as_str()).collect::<Vec<_>>(), ["before", "inspect"]);
            assert!(errors.iter().all(|e| e.error.as_deref() == Some(if response == 1 {
                crate::words::chat::cannot_rewind()
            } else { "rewind write failed" })));
            assert_eq!(w.hub.sessions[&id].info.state, State::Working, "control refusal must not kill the queued turn");
        }
    }
}

#[test]
fn cancelling_a_pending_rewind_reports_cancellation_and_discards_late_completion() {
    let (mut w, inbox) = World::detached(scratch());
    let calls = trace(&mut w, 0);
    let id = w.create();
    w.ask(Request::Attach { id, after: 0 });
    assert_eq!(w.ask(rewind(id, "cancelled", false)), Message::Ok);
    assert_eq!(w.ask(Request::Interrupt { id }), Message::Ok);
    let errors = rewind_errors(&w);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].error.as_deref(), Some(crate::words::chat::stopped_before_start()));
    finish(&mut w, &inbox);
    assert!(calls.lock().unwrap().is_empty());
    assert!(rewind_errors(&w).is_empty(), "late completion cannot report or execute it again");
}

#[test]
fn pending_non_rewind_controls_explain_that_startup_is_not_finished() {
    let (mut w, inbox) = World::detached(scratch());
    let id = w.create();
    assert_eq!(w.ask(rewind(id, "first", true)), Message::Ok);
    for req in [Request::StopJob { id, job: "job".into() },
        Request::Mcp { id, server: "server".into(), action: nova_agent::McpAction::Reconnect }] {
        assert!(matches!(w.ask(req), Message::Error { message } if message.contains("ещё запускается")));
    }
    // A configuration edit still takes its existing next-start path, rather
    // than pretending that the Pending port switched a live CLI's mode.
    assert_eq!(w.ask(Request::Configure { id, model: None, autonomy: Some(nova_agent::Autonomy::Auto) }), Message::Ok);
    finish(&mut w, &inbox);
    assert!(w.fakes.lock().unwrap().controls.is_empty(), "the changed startup is stale");
}

#[test]
fn preparation_failure_reports_the_accepted_rewind_without_starting_a_cli() {
    let (mut w, inbox) = World::detached(scratch());
    let id = w.create();
    w.hub.sessions.get_mut(&id).unwrap().project = Some(Project {
        id: "p".into(), folders: vec![w.dir.to_string_lossy().into()], ..Default::default()
    });
    DISCOVERY.with(|d| *d.borrow_mut() = Some(Box::new(|_| Err("discovery failed".into()))));
    w.ask(Request::Attach { id, after: 0 });
    assert_eq!(w.ask(rewind(id, "not-started", false)), Message::Ok);
    finish(&mut w, &inbox);
    let errors = rewind_errors(&w);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].error.as_deref(), Some("discovery failed"));
    assert!(w.fakes.lock().unwrap().configs.is_empty());
}
