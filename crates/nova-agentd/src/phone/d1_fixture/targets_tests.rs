// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Revision 2 over actual TLS into the actual Hub: the signed Targets read, the dispatcher as a target, and the
//! control lever that revokes during a live Watch.
use super::*;
use super::client_port::{Keys, Rng, device};
use super::client_tests::connect;
use super::tests::Runtime;
use super::watch_tests::join_project;
use nova_phone::app::client::{self, Ended, Timeline};
use std::{io::{BufRead, BufReader, Write}, net::{TcpListener, TcpStream}, sync::mpsc, thread, time::Duration};

/// Bounds a test that would otherwise hang on a regression; synthetic local sockets only.
const WATCHDOG: Duration = Duration::from_secs(10);

fn call(r: &Runtime, intent: &Intent) -> client::Done<Signed> {
    client::call(&device(r.gateway.grant()), &Keys, &mut Rng, &mut connect(r).unwrap(), intent)
}
fn targets(r: &Runtime, project: &str) -> Vec<Addressed> {
    let answer = call(r, &Intent::Targets { project: project.into() }).unwrap();
    let Payload::Result { body: ResultBody::Targets { project: p, targets }, .. } = answer.document.payload else { panic!("not Targets") };
    assert_eq!(p, project); targets
}
fn dispatcher(r: &Runtime, project: &str) -> Target {
    let all = targets(r, project); let mut found = all.into_iter().filter(|a| a.dispatcher);
    let one = found.next().expect("a dispatcher target"); assert!(found.next().is_none(), "one dispatcher per project"); one.target
}
fn say(r: &Runtime, target: &Target, id: u8, text: &str) -> client::Done<Signed> {
    call(r, &Intent::Say { target: target.clone(), message: [id; 16], text: text.into() })
}
fn shown(e: &nova_phone::Entry) -> String {
    match &e.content { nova_phone::Content::User { text } | nova_phone::Content::Text { text } => text.clone(), _ => String::new() }
}

#[test]
fn signed_targets_names_the_dispatcher_and_tasks_of_a_granted_project_only() {
    let r = Runtime::new(); let a = targets(&r, &r.project);
    let lead = r.dispatcher(&r.project).expect("the Hub keeps a dispatcher for the project");
    let mut expected = vec![lead, r.sessions[0], r.sessions[2], r.sessions[3]]; expected.sort();
    assert_eq!(a.iter().map(|t| t.target.session).collect::<Vec<_>>(), expected, "ordered, own project only");
    for t in &a {
        assert_eq!(t.target, r.gateway.target(t.target.session, &r.project), "the incarnation the proof guard verifies");
        assert_eq!(t.dispatcher, t.target.session == lead);
    }
    let b = targets(&r, "signed-project-B");
    assert_eq!(b.len(), 2); assert!(b.iter().any(|t| t.target.session == r.sessions[1] && !t.dispatcher));
    assert_eq!(b.iter().filter(|t| t.dispatcher).count(), 1);
    for foreign in ["signed-project-X", "no-such-project"] {
        assert!(matches!(call(&r, &Intent::Targets { project: foreign.into() }), Err(client::Error::Transport { .. })), "{foreign}");
    }
    // The read is the Hub's membership at proof time: a moved task leaves one answer and enters the other.
    join_project(&r, 0, "signed-project-B");
    assert!(!targets(&r, &r.project).iter().any(|t| t.target.session == r.sessions[0]));
    assert!(targets(&r, "signed-project-B").iter().any(|t| t.target.session == r.sessions[0]));
    // A new grant revision refuses the old one, as for every other operation.
    r.gateway.advance_grant().unwrap();
    assert!(client::call(&device(1), &Keys, &mut Rng, &mut connect(&r).unwrap(), &Intent::Targets { project: r.project.clone() }).is_err());
    assert_eq!(targets(&r, &r.project).len(), 3);
}

#[test]
fn the_dispatcher_from_the_signed_read_takes_say_and_streams_its_reply() {
    let r = Runtime::echoing(); let target = dispatcher(&r, &r.project);
    let receipt = say(&r, &target, 41, "to the dispatcher").unwrap();
    assert!(matches!(receipt.document.payload, Payload::Receipt { outcome: Outcome::Accepted, .. }), "{:?}", receipt.document.payload);
    let again = say(&r, &target, 41, "to the dispatcher").unwrap();
    assert!(matches!(again.document.payload, Payload::Receipt { outcome: Outcome::Accepted, .. }), "deduplicated");
    let (seen, rx) = mpsc::channel(); let mut conn = connect(&r).unwrap(); let (watched, grant) = (target.clone(), r.gateway.grant());
    let watcher = thread::spawn(move || Timeline::new(watched).watch(&device(grant), &Keys, &mut Rng, &mut conn, 512 * 1024,
        &mut |e| { let _ = seen.send(shown(e)); }));
    let mut texts = vec![];
    while !texts.iter().any(|t: &String| t == "echo: to the dispatcher") { texts.push(rx.recv_timeout(WATCHDOG).expect("the dispatcher's reply")); }
    assert_eq!(texts.iter().filter(|t| *t == "to the dispatcher").count(), 1, "one admission of the message");
    // A dispatcher target with a wrong incarnation is refused like any other stale target.
    let mut stale = target.clone(); stale.incarnation = keys::id(90);
    assert!(say(&r, &stale, 42, "stale").is_err());
    // The other project's dispatcher is its own target; this one is not addressable through project B.
    let mut crossed = target; crossed.project = "signed-project-B".into();
    assert!(say(&r, &crossed, 43, "crossed").is_err());
    r.gateway.revoke().unwrap(); let _ = watcher.join();
}

#[test]
fn control_revoke_cuts_a_live_watch_without_a_signed_terminal_and_refuses_later_proofs() {
    let r = Runtime::echoing(); let target = dispatcher(&r, &r.project);
    say(&r, &target, 44, "before the cut").unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap(); let port = listener.local_addr().unwrap().port();
    control::listen(r.gateway.clone(), listener).unwrap();
    let ask = |line: &str| -> serde_json::Value {
        let mut tcp = TcpStream::connect(("127.0.0.1", port)).unwrap(); tcp.set_read_timeout(Some(WATCHDOG)).unwrap();
        writeln!(tcp, "{line}").unwrap(); let mut answer = String::new(); BufReader::new(tcp).read_line(&mut answer).unwrap();
        serde_json::from_str(&answer).unwrap()
    };
    assert_eq!(ask("status"), serde_json::json!({"ok": true, "live": true, "grant": 1}));
    assert_eq!(ask("grant 9")["ok"], false, "only the listed commands exist");
    let (seen, rx) = mpsc::channel(); let (ended, end) = mpsc::channel(); let mut conn = connect(&r).unwrap(); let watched = target.clone();
    thread::spawn(move || { let _ = ended.send(Timeline::new(watched).watch(&device(1), &Keys, &mut Rng, &mut conn, 512 * 1024,
        &mut |e| { let _ = seen.send(shown(e)); })); });
    while rx.recv_timeout(WATCHDOG).expect("the watch is live") != "before the cut" {}
    assert!(end.try_recv().is_err(), "an idle watch stays open");
    // The decision is the owner's; the stream ends with no signed terminal frame and nothing after the ACK.
    assert_eq!(ask("revoke"), serde_json::json!({"ok": true, "live": false, "grant": 1}));
    let id = target.session;
    r.gateway.on_hub(move |hub| if hub.phone_test_record(id, "after the cut") { Ok(()) } else { Err("no session".into()) }).unwrap();
    assert!(matches!(end.recv_timeout(WATCHDOG).expect("the watch ends at the cut"), Ok(Ended::Interrupted(_))));
    assert!(rx.try_iter().all(|t| t != "after the cut"), "nothing journaled after the ACK is released");
    for intent in [Intent::Overview { page: Page { limit: 8, cursor: None } }, Intent::Targets { project: r.project.clone() }] {
        assert!(matches!(call(&r, &intent), Err(client::Error::Transport { .. })), "revoked: no challenge for {intent:?}");
    }
    let again = Timeline::new(target).watch(&device(1), &Keys, &mut Rng, &mut connect(&r).unwrap(), 4096, &mut |_| {});
    assert!(matches!(again, Err(client::Error::Transport { .. })), "revoked: a new Watch is not proven, {again:?}");
    assert_eq!(ask("revoke"), serde_json::json!({"ok": true, "live": false, "grant": 1}), "idempotent and terminal");
}
