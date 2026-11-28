// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A phone of contract 052103264 (TestFlight 47, 48) end to end: it proves a mode switch and an archive by the
//! decision key over the intent itself (`ActionProof`), and the production owner still takes that proof — with the
//! same stale-`from` conflict, the same AtWork answer and resend, and the same ledger (docs/phone/b2-manage.md §3).
use super::{harness::{Stand, GRANTED}, End};
use crate::phone::{d1_fixture::{keys, Keys, Rng}, owner::admission::Profile};
use nova_phone::app::{client::{self, Connection, Device, Fresh}, validate_answer, Context, Document, Intent, Mode, Outcome, Payload, ResultBody,
    Role, Target, WorkReason};

/// One exchange as that phone made it: the intent by the request key, then the decision key's `ActionProof` over the
/// intent. The owner's answer, verified as the old adapter verified it.
fn older(s: &Stand, device: &Device, intent: &Intent) -> Payload {
    let mut conn = s.open().unwrap();
    let context = Context { binding: device.binding().clone(), declaration: device.declaration(), grant: device.grant(), attempt: Rng.fresh(),
        channel: conn.exporter(), boot: [0; 32], client_nonce: Rng.fresh(), server_nonce: [0; 32], challenge: [0; 32], deadline: 0 };
    conn.send(&keys::sign(Document { context, payload: Payload::Intent(intent.clone()) })).unwrap();
    let challenge = conn.receive().unwrap();
    nova_phone::app::verify(&challenge, device.owner()).unwrap();
    let payload = Payload::ActionProof { challenge: challenge.digest().unwrap(), action: intent.action().unwrap() };
    let proof = keys::sign(Document { context: challenge.document.context.clone(), payload });
    assert_eq!(proof.document.payload.role(), Role::Decision, "the decision key signs it");
    conn.send(&proof).unwrap();
    let answer = conn.receive().unwrap();
    validate_answer(&answer, device.owner(), &challenge.document.context, proof.digest().unwrap(), intent, 0).unwrap();
    conn.end().unwrap();
    answer.document.payload
}
fn outcome(payload: Payload) -> Outcome {
    let Payload::Receipt { outcome, .. } = payload else { panic!("a receipt: {payload:?}") };
    outcome
}
fn closed(s: &Stand, session: u64) -> bool {
    let meta: crate::journal::Meta = serde_json::from_slice(&std::fs::read(s.r.dir.join(format!("{session}.json"))).unwrap()).unwrap();
    meta.closed
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn an_older_phones_mode_switch_is_still_taken_once_and_a_stale_one_is_a_conflict() {
    let Some(s) = Stand::quiet(Profile::DECISIONS) else { return };
    let device = s.device();
    let d = s.r.dispatcher(GRANTED[0]).expect("project A's dispatcher");
    let target = s.target_of(d, GRANTED[0]);
    let read = |s: &Stand| client::mode(&s.device(), &Keys, &mut Rng, &mut s.open().unwrap(), &target).unwrap().unwrap().mode();
    assert_eq!(read(&s), Mode::Auto);
    s.ended();
    let switch = |from, to, message| Intent::SetMode { target: target.clone(), from, to, message };
    assert_eq!(outcome(older(&s, &device, &switch(Mode::Auto, Mode::Ask, [0x91; 16]))), Outcome::Accepted);
    assert_eq!(s.ended(), End::Answered("set-mode"));
    assert_eq!(read(&s), Mode::Ask);
    s.ended();
    assert_eq!(outcome(older(&s, &device, &switch(Mode::Auto, Mode::Plan, [0x92; 16]))), Outcome::Conflict, "a stale `from`");
    s.ended();
    // Back at the computer, then the same message again: answered from the ledger, never switched twice.
    let project = GRANTED[0].to_string();
    s.r.gateway.on_hub(move |hub| hub.phone_mode(&project, d, nova_agent::Autonomy::Ask, nova_agent::Autonomy::Auto).map_err(|e| format!("{e:?}")))
        .unwrap();
    assert_eq!(outcome(older(&s, &device, &switch(Mode::Auto, Mode::Ask, [0x91; 16]))), Outcome::Accepted);
    s.ended();
    assert_eq!(read(&s), Mode::Auto, "the repeat did not switch it again");
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn an_older_phones_archive_of_work_is_still_asked_first_and_taken_once_with_the_work() {
    let Some(s) = Stand::quiet(Profile::DECISIONS) else { return };
    let device = s.device();
    // Session 2 waits for the Runtime's question.
    let t: Target = s.target(2);
    let archive = |with_work| Intent::Archive { target: t.clone(), message: [0x93; 16], with_work };
    let Payload::Result { body: ResultBody::AtWork { going, working, .. }, .. } = older(&s, &device, &archive(false)) else {
        panic!("asked first")
    };
    assert_eq!((going, working.iter().map(|w| (w.session, w.why)).collect::<Vec<_>>()), (1, vec![(t.session, WorkReason::Waits)]));
    assert_eq!(s.ended(), End::Answered("task"));
    assert!(!closed(&s, t.session), "nothing was archived");
    assert_eq!(outcome(older(&s, &device, &archive(true))), Outcome::Accepted);
    assert_eq!(s.ended(), End::Answered("task"));
    assert!(closed(&s, t.session));
    assert_eq!(outcome(older(&s, &device, &archive(true))), Outcome::Accepted, "a repeat answers from the ledger");
    s.ended();
}
