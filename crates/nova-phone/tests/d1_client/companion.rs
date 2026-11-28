// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! companion(): a task's voice is the owner's answer to exactly this task — a session of the same project, not the task
//! itself — or the owner's typed refusal; anything else is no answer.
use super::*;

fn voice() -> Target { Target { project: target().project, session: 9, incarnation: id(12) } }
fn answering(body: ResultBody) -> Owner { Owner::new(Box::new(move |_, c, p| vec![owner_doc(c, Payload::Result { proof: p, body: body.clone() })])) }

#[test]
fn the_voice_of_the_task_asked_is_its_answer() {
    let mut o = answering(ResultBody::Companion { of: target(), companion: voice() });
    assert_eq!(client::companion(&device(), &Keys, &mut Counter(0), &mut o, &target()).unwrap(), Ok(voice()));
    assert!(o.ended && o.proofs == 1 && o.decisions == 0, "proven by the request key, as Talk");
    for code in [nova_phone::ErrorCode::InvalidRequest, nova_phone::ErrorCode::Forbidden, nova_phone::ErrorCode::Unsupported] {
        let mut o = answering(ResultBody::Error(code));
        assert_eq!(client::companion(&device(), &Keys, &mut Counter(0), &mut o, &target()).unwrap(), Err(code));
    }
}

#[test]
fn a_voice_of_another_task_another_project_or_the_task_itself_is_no_answer() {
    let other = Target { session: 8, ..target() };
    for body in [ResultBody::Companion { of: other, companion: voice() }, ResultBody::Mode { target: target(), mode: Mode::Ask, offered: vec![Mode::Ask] }] {
        let mut o = answering(body.clone());
        assert!(matches!(client::companion(&device(), &Keys, &mut Counter(0), &mut o, &target()), Err(Error::Rejected(_))), "{body:?}");
    }
    // A voice of another project, or the task named as its own voice, is no document at all: nobody signs or verifies it.
    let elsewhere = Target { project: "other-project".into(), ..voice() };
    for companion in [elsewhere, target()] {
        let payload = Payload::Result { proof: id(15), body: ResultBody::Companion { of: target(), companion } };
        assert_eq!(preimage(&Document { context: full(), payload }, Algorithm::Ed25519, public(true).id()).err(), Some("typed semantics"));
    }
}
