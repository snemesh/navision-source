// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A task's voice from the phone end to end (docs/phone/b2-companion.md): the nova-phone client's `client::companion` →
//! relay → TLS → the production owner → the real Hub. Made once for a task of a granted project and named with its
//! incarnation, the same one asked again, in no `Targets`, addressable as any session — and with `nova-voxd` the phone's
//! `Talk` takes it. A Dispatcher, a voice, a task named under another project and a device that may only read are refused.
use super::{harness::{registration, Stand, GRANTED}, End};
use crate::phone::{d1_fixture::{keys, Keys, Rng}, owner::{admission::{Profile, Refusal}, feed::Change, ports::Registration}};
use nova_phone::{app::{client, voice::{Down, LostReason, Up}, Intent, Page, Payload, ResultBody, Target}, ErrorCode};
use std::io::{Read, Write};

fn voice(s: &Stand, device: &client::Device, task: &Target) -> Result<Result<Target, ErrorCode>, client::Error> {
    client::companion(device, &Keys, &mut Rng, &mut s.open().unwrap(), task)
}

fn targets(s: &Stand, project: &str) -> Vec<u64> {
    let intent = Intent::Targets { project: project.into() };
    let answer = client::call(&s.device(), &Keys, &mut Rng, &mut s.open().unwrap(), &intent).unwrap();
    assert_eq!(s.ended(), End::Answered("targets"));
    let Payload::Result { body: ResultBody::Targets { targets, .. }, .. } = answer.document.payload else { panic!("targets") };
    targets.into_iter().map(|t| t.target.session).collect()
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn a_tasks_voice_is_made_once_named_with_its_incarnation_and_listed_nowhere() {
    let Some(s) = Stand::quiet(Profile::DECISIONS) else { return };
    let task = s.target(0);
    let made = voice(&s, &s.device(), &task).unwrap().expect("a task's voice");
    assert_eq!(s.ended(), End::Answered("companion"));
    assert_eq!((made.project.as_str(), made.session != task.session), (GRANTED[0], true));
    assert_eq!(made, s.target_of(made.session, GRANTED[0]), "named with the incarnation the guard checks");
    assert_eq!(voice(&s, &s.device(), &task).unwrap(), Ok(made.clone()), "asked again: the same voice");
    s.ended();
    assert!(!targets(&s, GRANTED[0]).contains(&made.session), "the voice is in no list");
    // Addressable as any session of the project: its (empty) conversation reads.
    let entries = Intent::Entries { target: made.clone(), after: 0, page: Page { limit: 8, cursor: None } };
    client::call(&s.device(), &Keys, &mut Rng, &mut s.open().unwrap(), &entries).unwrap();
    assert_eq!(s.ended(), End::Answered("read"));
    // A Dispatcher is talked to itself, a voice is one already: signed refusals.
    let d = s.r.dispatcher(GRANTED[0]).expect("project A's dispatcher");
    assert_eq!(voice(&s, &s.device(), &s.target_of(d, GRANTED[0])).unwrap(), Err(ErrorCode::InvalidRequest));
    assert_eq!(s.ended(), End::Answered("companion"));
    assert_eq!(voice(&s, &s.device(), &made).unwrap(), Err(ErrorCode::InvalidRequest));
    assert_eq!(s.ended(), End::Answered("companion"));
    // Project B's task named as project A's: the release guard refuses after the proof, and makes nothing.
    let foreign = Target { project: GRANTED[0].into(), ..s.target(1) };
    let sent = voice(&s, &s.device(), &foreign);
    assert!(matches!(sent, Err(client::Error::Transport { after_proof: true, .. })), "{sent:?}");
    assert_eq!(s.ended(), End::Refused(Refusal::Forbidden));
    // A task of a project the device is not granted: refused before any challenge.
    let sent = voice(&s, &s.device(), &s.target(4));
    assert!(matches!(sent, Err(client::Error::Transport { after_proof: false, .. })), "{sent:?}");
    assert_eq!(s.ended(), End::Refused(Refusal::Forbidden));
    // A device that may only read is not given a voice: it could not talk to it.
    s.update(Change::Live(Registration { grant: 2, say: false, ..registration(2) }));
    let sent = voice(&s, &keys::pinned(2), &s.target(2));
    assert!(matches!(sent, Err(client::Error::Transport { after_proof: false, .. })), "{sent:?}");
    assert_eq!(s.ended(), End::Refused(Refusal::Forbidden));
}

fn frame(conn: &mut crate::phone::owner::tls_client::Phone) -> Down {
    let tls = conn.stream_for_tests();
    let mut n = [0; 4];
    tls.read_exact(&mut n).unwrap();
    let mut body = vec![0; u32::from_be_bytes(n) as usize];
    tls.read_exact(&mut body).unwrap();
    Down::decode(&body).unwrap()
}

#[test]
#[ignore = "needs the nova-phoned and nova-voxd binaries: scripts/check-phone-stand"]
fn the_phone_talks_with_the_voice_it_was_given() {
    if std::env::var_os("NOVA_VOXD").is_none() { return; }
    std::env::set_var("NOVA_VOXD_FAKE", "1");
    let Some(s) = Stand::quiet(Profile::DECISIONS) else { return };
    let made = voice(&s, &s.device(), &s.target(0)).unwrap().expect("a task's voice");
    assert_eq!(s.ended(), End::Answered("companion"));
    let mut conn = s.open().unwrap();
    client::voice::claim(&s.device(), &Keys, &mut Rng, &mut conn, made).unwrap();
    assert!(matches!(frame(&mut conn), Down::Lease { .. }), "the voice talks by voice");
    let body = Up::Release.encode().unwrap();
    let tls = conn.stream_for_tests();
    tls.write_all(&(body.len() as u32).to_be_bytes()).unwrap();
    tls.write_all(&body).unwrap();
    tls.flush().unwrap();
    while !matches!(frame(&mut conn), Down::LeaseLost { reason: LostReason::Released }) {}
    client::Connection::end(&mut conn).ok();
    assert_eq!(s.ended(), End::Answered("talk"));
}
