// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The stand end to end, negative: each refusal is asserted by the reason the PRODUCTION owner part logged (the peer
//! sees only the end of its connection, D-G), and each comes with a control that differs from it in the one checked
//! fact and is served — so a negative cannot pass for another reason. `scripts/check-phone-stand` runs them.
use super::{harness::{registration, Stand, HANG}, tests::{call, page, until, watch, walk}, End};
use crate::phone::{d1_fixture::keys, owner::tls_client::Phone, owner::{admission::{Profile, Refusal}, feed::Change}};
use nova_phone::app::{client::{self, Connection, Ended}, Context, Document, Id, Intent, Outcome, Payload, Signed};

fn context(device: &client::Device, channel: Id) -> Context {
    Context { binding: device.binding().clone(), declaration: device.declaration(), grant: device.grant(), attempt: keys::id(0x31), channel,
        boot: [0; 32], client_nonce: keys::id(0x32), server_nonce: [0; 32], challenge: [0; 32], deadline: 0 }
}
/// A signed intent on `conn`, naming `channel` as its exporter (the client's own unless a test forges another).
fn intent(conn: &mut Phone, device: &client::Device, channel: Id, intent: Intent) -> std::io::Result<()> {
    conn.send(&keys::sign(Document { context: context(device, channel), payload: Payload::Intent(intent) }))
}
fn proof(challenge: &Signed) -> Signed {
    keys::sign(Document { context: challenge.document.context.clone(), payload: Payload::Proof { challenge: challenge.digest().unwrap() } })
}
fn overview() -> Intent { Intent::Overview { page: page(8) } }
fn refused_before_proof(answer: client::Done<Signed>) { assert!(matches!(answer, Err(client::Error::Transport { after_proof: false, .. })), "{answer:?}") }

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn unregistered_revoked_other_grant_and_other_declaration_get_no_challenge() {
    let Some(s) = Stand::start(Profile::ONE) else { return };
    refused_before_proof(call(&s, &s.stranger(), &overview()));
    assert_eq!(s.ended(), End::Refused(Refusal::Unregistered));
    refused_before_proof(call(&s, &keys::pinned(2), &overview()));
    assert_eq!(s.ended(), End::Refused(Refusal::Stale), "a grant revision the registry does not state");
    let (other, _) = client::Device::pinned(keys::binding(), 1, &keys::authority_public(), &keys::signed_declaration(2), None).unwrap();
    refused_before_proof(call(&s, &other, &overview()));
    assert_eq!(s.ended(), End::Refused(Refusal::Stale), "a declaration the owner does not run under");
    // Control: the registered device under the declaration in force is served.
    call(&s, &s.device(), &overview()).unwrap();
    assert_eq!(s.ended(), End::Answered("read"));
    // A changed grant: the old revision is refused, the new one served (any change cuts and re-admits, feed policy).
    s.update(Change::Live(registration(2)));
    refused_before_proof(call(&s, &s.device(), &overview()));
    assert_eq!(s.ended(), End::Refused(Refusal::Stale));
    call(&s, &keys::pinned(2), &overview()).unwrap();
    assert_eq!(s.ended(), End::Answered("read"));
    s.revoke();
    refused_before_proof(call(&s, &keys::pinned(2), &overview()));
    assert_eq!(s.ended(), End::Refused(Refusal::Unregistered), "a tombstone for good");
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn decisions_are_outside_profile_one_before_any_challenge() {
    let Some(s) = Stand::start(Profile::ONE) else { return };
    // The registration grants `decide` and has a decision key: only the profile refuses.
    refused_before_proof(call(&s, &s.device(), &Intent::Decisions { project: "signed-project".into(), page: page(8) }));
    assert_eq!(s.ended(), End::Refused(Refusal::Forbidden));
    assert_eq!(s.owner.admission.lock().unwrap().outstanding(), 0, "no challenge was issued");
    // Control: the same stand under profile «Decisions» serves the read — so the refusal above is the profile's.
    let Some(s) = Stand::start(Profile::DECISIONS) else { return };
    let _ = call(&s, &s.device(), &Intent::Decisions { project: "signed-project".into(), page: page(8) });
    assert_eq!(s.ended(), End::Answered("read"));
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn a_challenge_belongs_to_its_channel_and_is_answered_once() {
    let Some(s) = Stand::start(Profile::ONE) else { return };
    let device = s.device();
    // An intent naming another exporter than this connection's gets no challenge.
    let mut forged = s.open().unwrap();
    intent(&mut forged, &device, keys::id(0x66), overview()).unwrap();
    assert!(forged.receive().is_err());
    assert_eq!(s.ended(), End::Refused(Refusal::Stale));
    // Control: the same intent naming its own exporter gets one.
    let mut a = s.open().unwrap();
    let own = a.exporter();
    intent(&mut a, &device, own, overview()).unwrap();
    let challenge_a = a.receive().expect("a challenge on its own channel");
    // A's proof shown on B: refused, and A's challenge is spent by it — A's own proof afterwards is refused too.
    let mut b = s.open().unwrap();
    let own = b.exporter();
    intent(&mut b, &device, own, overview()).unwrap();
    let _challenge_b = b.receive().unwrap();
    b.send(&proof(&challenge_a)).unwrap();
    assert!(b.receive().is_err());
    assert_eq!(s.ended(), End::Refused(Refusal::Challenge), "a proof of another channel's challenge");
    a.send(&proof(&challenge_a)).unwrap();
    assert!(a.receive().is_err());
    assert_eq!(s.ended(), End::Refused(Refusal::Challenge), "a spent challenge");
    // A proof replayed after it was answered: refused.
    let mut c = s.open().unwrap();
    let own = c.exporter();
    intent(&mut c, &device, own, overview()).unwrap();
    let challenge_c = c.receive().unwrap();
    let answered = proof(&challenge_c);
    c.send(&answered).unwrap();
    assert!(matches!(c.receive().unwrap().document.payload, Payload::Result { .. }), "control: the first proof is answered");
    let _ = c.end();
    assert_eq!(s.ended(), End::Answered("read"));
    let mut d = s.open().unwrap();
    let own = d.exporter();
    intent(&mut d, &device, own, overview()).unwrap();
    let _ = d.receive().unwrap();
    d.send(&answered).unwrap();
    assert!(d.receive().is_err());
    assert_eq!(s.ended(), End::Refused(Refusal::Challenge), "a replayed proof");
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn a_revoke_between_challenge_and_proof_refuses_the_proof() {
    let Some(s) = Stand::start(Profile::ONE) else { return };
    let device = s.device();
    let mut conn = s.open().unwrap();
    let own = conn.exporter();
    intent(&mut conn, &device, own, overview()).unwrap();
    let challenge = conn.receive().unwrap();
    assert_eq!(s.owner.admission.lock().unwrap().outstanding(), 1);
    s.revoke();
    assert_eq!(s.owner.admission.lock().unwrap().outstanding(), 0, "the cut forgot the unanswered challenge");
    conn.send(&proof(&challenge)).unwrap();
    assert!(conn.receive().is_err());
    assert_eq!(s.ended(), End::Refused(Refusal::Challenge));
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn a_revoke_during_watch_ends_the_stream_and_is_acknowledged_after_the_shutdown() {
    let Some(s) = Stand::start(Profile::ONE) else { return };
    let (entries, ended) = watch(&s, s.target(0));
    s.record(0, "before the cut");
    until(&entries, "before the cut");
    assert_eq!(s.owner.sockets.count(), 1, "the watch's stream is registered under its release");
    let generation = s.revoke();
    // `Cutoff` acknowledged only after the production `Sockets` shut the stream: none was live at the acknowledgement.
    assert_eq!(s.acks().last(), Some(&(generation, 0)));
    s.record(0, "after the cut");
    let end = ended.recv_timeout(HANG).expect("the watch ended");
    assert!(matches!(end, Ok(Ended::Interrupted(_))), "transport end with no signed terminal: {end:?}");
    assert!(entries.try_iter().all(|e| !super::tests::text(&e).contains("after the cut")), "no byte after the cut");
    assert_eq!(s.ended(), End::Cut, "the watch's release no longer holds");
    refused_before_proof(call(&s, &s.device(), &overview()));
    assert_eq!(s.ended(), End::Refused(Refusal::Unregistered));
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn a_stale_incarnation_is_refused_at_release_and_spends_no_message_id() {
    let Some(s) = Stand::start(Profile::ONE) else { return };
    let mut stale = s.target(0);
    stale.incarnation = keys::id(0x90);
    let say = |target| Intent::Say { target, message: [0x52; 16], text: "after a stale try".into() };
    let answer = call(&s, &s.device(), &say(stale));
    assert!(matches!(answer, Err(client::Error::Transport { after_proof: true, .. })), "{answer:?}");
    assert_eq!(s.ended(), End::Refused(Refusal::Stale), "guard::release in the actor turn");
    let receipt = call(&s, &s.device(), &say(s.target(0))).unwrap();
    assert!(matches!(receipt.document.payload, Payload::Receipt { outcome: Outcome::Accepted, .. }), "the id was not reserved by the refusal");
    assert!(walk(&s, &s.device(), Intent::Tasks { project: "signed-project".into(), page: page(8) }).is_ok());
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn a_client_pinning_another_transport_key_never_reaches_admission() {
    let Some(s) = Stand::start(Profile::ONE) else { return };
    assert!(s.open_with(Stand::wrong_pin()).is_err(), "the handshake fails at the client's pin");
    assert!(matches!(s.ended(), End::Failed(_)), "the owner saw a broken handshake, not an intent");
    assert_eq!(s.owner.admission.lock().unwrap().outstanding(), 0);
    assert!(s.open().is_ok(), "control: the right pin");
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn a_session_that_does_not_talk_by_voice_answers_a_typed_unsupported_not_a_closed_connection() {
    let Some(s) = Stand::start(Profile::ONE) else { return };
    let mut conn = s.open().unwrap();
    // A task session: only a dispatcher or a companion talks by voice (the Hub's own rule).
    client::voice::claim(&s.device(), &crate::phone::d1_fixture::Keys, &mut crate::phone::d1_fixture::Rng, &mut conn, s.target(0)).unwrap();
    // The first frame after the proof: a signed answer (application magic), not a voice frame.
    let answer = client::Connection::receive(&mut conn).unwrap();
    assert!(matches!(answer.document.payload, Payload::Result { body: nova_phone::app::ResultBody::Error(nova_phone::ErrorCode::Unsupported), .. }),
        "{:?}", answer.document.payload);
    client::Connection::end(&mut conn).unwrap();
    assert_eq!(s.ended(), End::Answered("talk"));
    call(&s, &s.device(), &overview()).unwrap();
}
