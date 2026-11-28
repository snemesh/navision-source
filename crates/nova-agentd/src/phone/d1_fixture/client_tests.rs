// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The nova-phone client adapter end to end over actual TLS into the actual Hub: every read walked, Timeline watched.
use super::*;
use super::client_port::{Keys, Rng, Tls, device};
use super::tests::Runtime;
use super::watch_tests::{record, join_project, subscribers};
use nova_phone::app::client::{self, Ended, Items, Timeline, Walk};
use std::{sync::mpsc, thread, time::Duration};
use tls::{adapter::{self, Channel}, sockets};

/// Bounds a test that would otherwise hang on a regression; synthetic local sockets only.
const WATCHDOG: Duration = Duration::from_secs(10);

/// A fresh relayed connection to a fresh owner thread, as the walk's `open` port.
pub(super) fn connect(r: &Runtime) -> io::Result<Tls> {
    let (config, server) = adapter::configs(); let (a, b, relay) = sockets::relayed(); let gateway = r.gateway.clone();
    thread::spawn(move || { let _ = gateway.serve_any(b, server, Fault::None); relay.finish(); });
    Tls::open(Channel::client(a, config).map_err(error)?)
}
fn opener(r: &Runtime) -> impl FnMut() -> io::Result<Box<dyn client::Connection>> + '_ {
    move || Ok(Box::new(connect(r)?))
}
fn walk(r: &Runtime, intent: Intent) -> client::Done<Walk> {
    client::walk(&device(r.gateway.grant()), &Keys, &mut Rng, &mut opener(r), intent)
}
fn page(limit: u16) -> Page { Page { limit, cursor: None } }
fn complete(w: client::Done<Walk>) -> Items { match w { Ok(Walk::Complete(items)) => items, other => panic!("{other:?}") } }

#[test]
fn client_walks_overview_tasks_questions_and_entries_only_inside_its_grant() {
    let r = Runtime::new();
    let Items::Projects(projects) = complete(walk(&r, Intent::Overview { page: page(1) })) else { panic!() };
    assert_eq!(projects.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["signed-project", "signed-project-B"], "no foreign project");
    let ids: Vec<_> = projects[0].sessions.iter().map(|s| s.id).collect();
    assert!([0, 2, 3].iter().all(|n| ids.contains(&r.sessions[*n])) && !ids.contains(&r.sessions[1]) && !ids.contains(&r.sessions[4]));
    let Items::Tasks(tasks) = complete(walk(&r, Intent::Tasks { project: r.project.clone(), page: page(1) })) else { panic!() };
    assert_eq!(tasks.len(), 3);
    let Items::Questions(q) = complete(walk(&r, Intent::Questions { project: r.project.clone(), page: page(1) })) else { panic!() };
    assert!(q.len() == 1 && q[0].task == r.sessions[2] && q[0].prompt.contains("Continue D1?") && q[0].options.is_none());
    let Items::Questions(q) = complete(walk(&r, Intent::Questions { project: "signed-project-B".into(), page: page(8) })) else { panic!() };
    assert!(q.is_empty());
    for intent in [Intent::Tasks { project: "signed-project-X".into(), page: page(8) },
        Intent::Questions { project: "signed-project-X".into(), page: page(8) },
        Intent::Entries { target: r.gateway.target(r.sessions[4], "signed-project-X"), after: 0, page: page(8) },
        Intent::Entries { target: r.gateway.target(r.sessions[4], &r.project), after: 0, page: page(8) }] {
        assert!(matches!(walk(&r, intent.clone()), Err(client::Error::Transport { .. })), "foreign scope refused: {intent:?}");
    }
    for n in 0..5 { record(&r, 0, &format!("e{n}")); }
    let target = r.gateway.target(r.sessions[0], &r.project);
    let Items::Entries { entries, last_seq } = complete(walk(&r, Intent::Entries { target: target.clone(), after: 0, page: page(2) }))
        else { panic!() };
    assert!(entries.len() >= 5 && entries.windows(2).all(|w| w[0].seq < w[1].seq) && entries.last().unwrap().seq == last_seq);
    let k = entries[entries.len() - 3].seq;
    let Items::Entries { entries: tail, .. } = complete(walk(&r, Intent::Entries { target, after: k, page: page(1) })) else { panic!() };
    assert_eq!(tail.len(), 2); assert!(tail.iter().all(|e| e.seq > k));
    assert_eq!(subscribers(&r, 0), 0, "Entries reads Detach their Hub subscription");
}

#[test]
fn entries_capture_bound_lowers_last_seq_and_the_client_continues_from_it() {
    let r = Runtime::new(); for n in 0..140 { record(&r, 0, &format!("b{n}")); }
    let target = r.gateway.target(r.sessions[0], &r.project);
    let Items::Entries { entries, last_seq } = complete(walk(&r, Intent::Entries { target: target.clone(), after: 0, page: page(128) }))
        else { panic!() };
    assert_eq!(entries.len(), 128); assert_eq!(last_seq, entries.last().unwrap().seq, "complete THROUGH the lowered last_seq");
    let Items::Entries { entries: rest, last_seq: end } = complete(walk(&r, Intent::Entries { target, after: last_seq, page: page(128) }))
        else { panic!() };
    assert!(!rest.is_empty() && rest.len() < 128 && rest[0].seq > last_seq && end >= rest.last().unwrap().seq);
    assert!(rest.iter().any(|e| matches!(&e.content, nova_phone::Content::User { text } if text == "b139")));
}

#[test]
fn entries_cursor_after_the_session_leaves_the_project_is_refused_at_proof_and_walk_never_returns_partial_pages() {
    let r = Runtime::new(); for n in 0..3 { record(&r, 0, &format!("m{n}")); }
    let target = r.gateway.target(r.sessions[0], &r.project);
    let first = client::call(&device(1), &Keys, &mut Rng, opener(&r)().unwrap().as_mut(),
        &Intent::Entries { target: target.clone(), after: 0, page: page(1) }).unwrap();
    let Payload::Result { body: ResultBody::Entries { page: info, .. }, .. } = first.document.payload else { panic!() };
    join_project(&r, 0, "signed-project-B");
    // The target's own membership is part of the proof guard: refused before any page, no signed body at all.
    let answer = client::call(&device(1), &Keys, &mut Rng, opener(&r)().unwrap().as_mut(),
        &Intent::Entries { target: target.clone(), after: 0, page: Page { limit: 1, cursor: info.next } });
    assert!(matches!(answer, Err(client::Error::Transport { after_proof: true, .. })), "{answer:?}");
    assert!(walk(&r, Intent::Entries { target, after: 0, page: page(1) }).is_err(), "a walk returns no partial pages");
}

#[test]
fn timeline_over_actual_tls_survives_cutoff_by_re_proving_its_boundary_and_gap_forces_full_replay() {
    let r = Runtime::new(); record(&r, 0, "t1");
    let target = r.gateway.target(r.sessions[0], &r.project);
    let run = |timeline: Timeline, grant: u64, budget: u32| {
        let (seen, rx) = mpsc::channel(); let mut conn = connect(&r).unwrap();
        let worker = thread::spawn(move || {
            let mut timeline = timeline;
            let ended = timeline.watch(&device(grant), &Keys, &mut Rng, &mut conn, budget, &mut |e| { let _ = seen.send(e.clone()); });
            (timeline, ended)
        });
        (worker, rx)
    };
    let wait = |rx: &mpsc::Receiver<nova_phone::Entry>, text: &str| loop {
        let e = rx.recv_timeout(WATCHDOG).expect("entry");
        if matches!(&e.content, nova_phone::Content::User { text: t } if t == text) { return e; }
    };
    let (worker, rx) = run(Timeline::new(target.clone()), 1, 512 * 1024);
    wait(&rx, "t1"); record(&r, 0, "t2"); let t2 = wait(&rx, "t2");
    r.gateway.advance_grant().unwrap();
    let (timeline, ended) = worker.join().unwrap();
    assert!(matches!(ended, Ok(Ended::Interrupted(_))), "{ended:?}"); assert_eq!(timeline.after(), t2.seq);
    record(&r, 0, "t3");
    let (worker, rx) = run(timeline, 2, 4096);
    let boundary = rx.recv_timeout(WATCHDOG).unwrap(); assert_eq!(boundary.seq, t2.seq, "the owner proved the cached boundary first");
    wait(&rx, "t3"); record(&r, 0, &"z".repeat(8 * 1024));
    let (timeline, ended) = worker.join().unwrap();
    assert!(matches!(ended, Ok(Ended::Gap)), "{ended:?}"); assert!(timeline.needs_replay() && timeline.after() == 0);
    let texts: Vec<_> = timeline.entries().filter_map(|e| match &e.content { nova_phone::Content::User { text } => Some(text.as_str()), _ => None })
        .collect();
    assert!(texts.contains(&"t1") && texts.contains(&"t2") && texts.contains(&"t3"));
}

#[test]
fn profile_one_takes_no_decisions_and_no_other_declaration() {
    let r = Runtime::new();
    let device = device(r.gateway.grant());
    let pending = |r: &Runtime| {
        let Items::Questions(q) = complete(walk(r, Intent::Questions { project: r.project.clone(), page: page(8) })) else { panic!() }; q.len() };
    assert_eq!(pending(&r), 1);
    // A Decide as a client would send it: the owner of profile 1 never offered a card and gives no challenge.
    let card = Card { target: Target { project: r.project.clone(), session: r.sessions[2], incarnation: [5; 32] }, kind: CardKind::Question,
        item: "q".into(), revision: 1, prompt: "Continue D1?".into(), tool: None, input: None, options: vec![] };
    let intent = Intent::Decide { target: card.target.clone(), card: card.digest().unwrap(), answer: Answer::Replies(vec!["да".into()]), message: [7; 16] };
    let mut conn = connect(&r).unwrap();
    let context = Context { binding: device.binding().clone(), declaration: device.declaration(), grant: device.grant(), attempt: fresh(),
        channel: client::Connection::exporter(&conn), boot: [0; 32], client_nonce: fresh(), server_nonce: [0; 32], challenge: [0; 32], deadline: 0 };
    client::Connection::send(&mut conn, &keys::sign(Document { context, payload: Payload::Intent(intent) })).unwrap();
    assert!(client::Connection::receive(&mut conn).is_err(), "no challenge for a decision");
    let listed = client::call(&device, &Keys, &mut Rng, &mut connect(&r).unwrap(), &Intent::Decisions { project: r.project.clone(), page: page(8) });
    assert!(matches!(listed, Err(client::Error::Transport { after_proof: false, .. })), "{listed:?}");
    assert_eq!(pending(&r), 1, "the question is still the person's to answer at the computer");
    // An exchange under a declaration the owner does not run under gets no challenge either.
    let (other, _) = client::Device::pinned(keys::binding(), r.gateway.grant(), &keys::authority_public(), &keys::signed_declaration(2), None).unwrap();
    let refused = client::call(&other, &Keys, &mut Rng, &mut connect(&r).unwrap(), &Intent::Overview { page: page(8) });
    assert!(matches!(refused, Err(client::Error::Transport { after_proof: false, .. })), "{refused:?}");
}
