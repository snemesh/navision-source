// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The stand end to end, positive: the real client adapter (`nova_phone::app::client`: walk, call, Timeline::watch)
//! through the real relay and TLS into the production owner parts and the real Hub actor. Needs the relay binary:
//! `NOVA_PHONED=<binary>` and `--ignored` (`scripts/check-phone-stand`).
use super::{harness::{Stand, GRANTED, HANG}, End};
use crate::phone::{d1_fixture::{Keys, Rng}, owner::admission::Profile};
use nova_phone::app::{client::{self, Ended, Items, Timeline, Walk}, Intent, Outcome, Page, Payload, ResultBody, Target};
use std::{sync::mpsc, thread};

pub(super) fn page(limit: u16) -> Page { Page { limit, cursor: None } }

pub(super) fn walk(s: &Stand, device: &client::Device, intent: Intent) -> client::Done<Walk> {
    let mut open = || s.open().map(|t| Box::new(t) as Box<dyn client::Connection>);
    client::walk(device, &Keys, &mut Rng, &mut open, intent)
}
pub(super) fn call(s: &Stand, device: &client::Device, intent: &Intent) -> client::Done<nova_phone::app::Signed> {
    client::call(device, &Keys, &mut Rng, &mut s.open().map_err(|error| client::Error::Transport { after_proof: false, error })?, intent)
}
fn complete(w: client::Done<Walk>) -> Items { match w { Ok(Walk::Complete(items)) => items, other => panic!("{other:?}") } }

/// A Timeline watch of `target` on its own thread: entries and its end come back on the two receivers.
pub(super) fn watch(s: &Stand, target: Target) -> (mpsc::Receiver<nova_phone::Entry>, mpsc::Receiver<client::Done<Ended>>) {
    let (seen, entries) = mpsc::channel();
    let (end, ended) = mpsc::channel();
    let (mut conn, device) = (s.open().unwrap(), s.device());
    thread::spawn(move || {
        let _ = end.send(Timeline::new(target).watch(&device, &Keys, &mut Rng, &mut conn, 512 * 1024, &mut |e| { let _ = seen.send(e.clone()); }));
    });
    (entries, ended)
}
pub(super) fn text(e: &nova_phone::Entry) -> String { format!("{:?}", e.content) }
pub(super) fn until(entries: &mpsc::Receiver<nova_phone::Entry>, needle: &str) -> nova_phone::Entry {
    loop {
        let e = entries.recv_timeout(HANG).expect("the entry on the signed Timeline");
        if text(&e).contains(needle) { return e; }
    }
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn the_client_reads_overview_tasks_questions_entries_and_targets_through_the_production_owner() {
    let Some(s) = Stand::quiet(Profile::ONE) else { return };
    let device = s.device();
    // Page 1 forces continuations: each is a fresh connection, a fresh proof and a signed cursor of the same capture.
    let Items::Projects(projects) = complete(walk(&s, &device, Intent::Overview { page: page(1) })) else { panic!() };
    assert_eq!(projects.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), GRANTED, "only granted projects");
    for _ in 0..2 { assert_eq!(s.ended(), End::Answered("read")); }
    let Items::Tasks(tasks) = complete(walk(&s, &device, Intent::Tasks { project: GRANTED[0].into(), page: page(1) })) else { panic!() };
    assert_eq!(tasks.len(), 3);
    let Items::Questions(q) = complete(walk(&s, &device, Intent::Questions { project: GRANTED[0].into(), page: page(8) })) else { panic!() };
    assert!(q.len() == 1 && q[0].prompt.contains("Continue D1?"), "{q:?}");
    // Targets names the sessions with the incarnations the release guard checks; Entries of one of them is served.
    let answer = call(&s, &device, &Intent::Targets { project: GRANTED[0].into() }).unwrap();
    let Payload::Result { body: ResultBody::Targets { targets, .. }, .. } = answer.document.payload else { panic!("Targets") };
    assert_eq!(targets.len(), 4, "the dispatcher and three tasks");
    assert_eq!(targets.iter().filter(|a| a.dispatcher).count(), 1);
    assert!([0, 2, 3].iter().all(|n| targets.iter().any(|a| a.target == s.target(*n))));
    for n in 0..5 { s.record(0, &format!("e{n}")); }
    let Items::Entries { entries, last_seq } = complete(walk(&s, &device, Intent::Entries { target: s.target(0), after: 0, page: page(2) }))
        else { panic!() };
    assert!(entries.len() >= 5 && entries.windows(2).all(|w| w[0].seq < w[1].seq) && entries.last().unwrap().seq == last_seq);
    assert!(walk(&s, &device, Intent::Tasks { project: "signed-project-X".into(), page: page(8) }).is_err(), "a foreign project");
    assert!(walk(&s, &device, Intent::Entries { target: s.target(4), after: 0, page: page(8) }).is_err(), "a foreign session");
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn say_goes_through_the_ledger_once_and_its_echo_arrives_on_a_watch() {
    let Some(s) = Stand::start(Profile::ONE) else { return };
    let (entries, ended) = watch(&s, s.target(0));
    let say = Intent::Say { target: s.target(0), message: [0x51; 16], text: "stand hello".into() };
    for retry in [false, true] {
        let receipt = call(&s, &s.device(), &say).unwrap();
        assert!(matches!(receipt.document.payload, Payload::Receipt { outcome: Outcome::Accepted, .. }), "retry={retry}");
    }
    until(&entries, "echo: stand hello");
    assert_eq!(s.r.fakes.lock().unwrap().said.iter().filter(|t| *t == "stand hello").count(), 1, "the consumer ran once");
    // Same id, other text: the ledger's row answers Conflict and the Hub is not asked.
    let changed = Intent::Say { target: s.target(0), message: [0x51; 16], text: "stand other".into() };
    let receipt = call(&s, &s.device(), &changed).unwrap();
    assert!(matches!(receipt.document.payload, Payload::Receipt { outcome: Outcome::Conflict, .. }));
    assert!(!s.r.fakes.lock().unwrap().said.iter().any(|t| t == "stand other"));
    assert!(ended.try_recv().is_err(), "the watch is still live");
}
