// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Dispatcher's mode end to end through the relay and TLS into the production owner and the real Hub: read as the
//! window offers it, switched once by the request key and stored, as one click on the desktop; a stale `from` is a
//! `Conflict`; a task session, another project's Dispatcher and a device without the right to write are refused.
use super::{harness::{registration, Stand, GRANTED}, End};
use crate::phone::{d1_fixture::{keys, Keys, Rng}, owner::{admission::{Profile, Refusal}, feed::Change, ports::Registration}};
use nova_phone::app::{client::{self, Decided, Signer}, Document, Intent, Mode, Outcome, Payload, Signed, Target};

/// A device that signs a switch of `to` while its adapter believes it switches what it read: the owner judges the
/// intent it gets, not what the phone meant.
struct Swap { to: Target }
impl Swap {
    fn swapped(&self, intent: &Intent) -> Intent {
        let Intent::SetMode { from, to, message, .. } = intent.clone() else { return intent.clone() };
        Intent::SetMode { target: self.to.clone(), from, to, message }
    }
}
impl Signer for Swap {
    fn sign(&self, mut d: Document) -> nova_phone::app::Result<Signed> {
        if let Payload::Intent(i) = &d.payload { d.payload = Payload::Intent(self.swapped(i)); }
        Ok(keys::sign(d))
    }
    fn decide(&self, d: Document, _: &nova_phone::app::Card, _: &nova_phone::app::Answer) -> nova_phone::app::Result<Signed> { Ok(keys::sign(d)) }
}

fn stored(s: &Stand, session: u64) -> nova_agent::Autonomy {
    let meta: crate::journal::Meta = serde_json::from_slice(&std::fs::read(s.r.dir.join(format!("{session}.json"))).unwrap()).unwrap();
    meta.info.autonomy
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn the_dispatchers_mode_is_switched_from_the_phone_once_by_one_click_and_stored() {
    let Some(s) = Stand::quiet(Profile::DECISIONS) else { return };
    let device = s.device();
    let d = s.r.dispatcher(GRANTED[0]).expect("project A's dispatcher");
    let target = s.target_of(d, GRANTED[0]);
    let read = |s: &Stand| client::mode(&s.device(), &Keys, &mut Rng, &mut s.open().unwrap(), &target).unwrap().unwrap();
    let before = read(&s);
    assert_eq!(s.ended(), End::Answered("mode"));
    assert_eq!((before.mode(), before.offered()), (Mode::Auto, &[Mode::Reviewed, Mode::Ask, Mode::AcceptEdits, Mode::Plan, Mode::Auto][..]),
        "a project's dispatcher acts on its own; Claude offers the window's five, in its order");
    let switch = |current, to, message| client::set_mode(&device, &Keys, &mut Rng, &mut s.open().unwrap(), current, to, message).unwrap();
    assert_eq!(switch(&before, Mode::Ask, [0x41; 16]), Decided::Receipt(Outcome::Accepted));
    assert_eq!(s.ended(), End::Answered("set-mode"));
    assert_eq!(stored(&s, d), nova_agent::Autonomy::Ask, "accepted once the store holds it");
    assert_eq!(read(&s).mode(), Mode::Ask);
    // The mode read before is stale now: nothing is switched.
    assert_eq!(switch(&before, Mode::Plan, [0x42; 16]), Decided::Receipt(Outcome::Conflict));
    assert_eq!(read(&s).mode(), Mode::Ask);
    // Back at the computer, then the same message again: answered from the ledger, never switched twice.
    let project = GRANTED[0].to_string();
    s.r.gateway.on_hub(move |hub| hub.phone_mode(&project, d, nova_agent::Autonomy::Ask, nova_agent::Autonomy::Auto).map_err(|e| format!("{e:?}")))
        .unwrap();
    assert_eq!(switch(&before, Mode::Ask, [0x41; 16]), Decided::Receipt(Outcome::Accepted));
    assert_eq!(read(&s).mode(), Mode::Auto, "the repeat did not switch it again");
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn a_task_session_another_projects_dispatcher_and_a_device_without_the_right_to_write_are_refused() {
    let Some(s) = Stand::quiet(Profile::DECISIONS) else { return };
    let d = s.r.dispatcher(GRANTED[0]).expect("project A's dispatcher");
    let target = s.target_of(d, GRANTED[0]);
    // A task has no dispatcher's mode: a signed refusal of the read, and of a switch the device sends for it anyway.
    let task = client::mode(&s.device(), &Keys, &mut Rng, &mut s.open().unwrap(), &s.target(0)).unwrap();
    assert_eq!(task, Err(nova_phone::ErrorCode::Forbidden));
    assert_eq!(s.ended(), End::Answered("mode"));
    let current = client::mode(&s.device(), &Keys, &mut Rng, &mut s.open().unwrap(), &target).unwrap().unwrap();
    s.ended();
    let swap = Swap { to: s.target(0) };
    let sent = client::set_mode(&s.device(), &swap, &mut Rng, &mut s.open().unwrap(), &current, Mode::Ask, [0x51; 16]).unwrap();
    assert_eq!(sent, Decided::Owner(nova_phone::ErrorCode::Forbidden), "a task session is no dispatcher");
    s.ended();
    // Project B's dispatcher named as project A's: the release guard refuses after the proof.
    let b = s.r.dispatcher(GRANTED[1]).expect("project B's dispatcher");
    let wrong = Swap { to: s.target_of(b, GRANTED[0]) };
    let sent = client::set_mode(&s.device(), &wrong, &mut Rng, &mut s.open().unwrap(), &current, Mode::Ask, [0x52; 16]);
    assert!(matches!(sent, Err(client::Error::Transport { after_proof: true, .. })), "{sent:?}");
    assert_eq!(s.ended(), End::Refused(Refusal::Forbidden));
    // A dispatcher of a project the device is not granted: refused before any challenge.
    let x = s.r.dispatcher("signed-project-X").expect("project X's dispatcher");
    let foreign = Swap { to: s.target_of(x, "signed-project-X") };
    let sent = client::set_mode(&s.device(), &foreign, &mut Rng, &mut s.open().unwrap(), &current, Mode::Ask, [0x53; 16]);
    assert!(matches!(sent, Err(client::Error::Transport { after_proof: false, .. })), "{sent:?}");
    assert_eq!(s.ended(), End::Refused(Refusal::Forbidden));
    // A device that may only read reads the mode and never switches it.
    s.update(Change::Live(Registration { grant: 2, say: false, decide: false, decision: None, ..registration(2) }));
    let reader = keys::pinned(2);
    let current = client::mode(&reader, &Keys, &mut Rng, &mut s.open().unwrap(), &target).unwrap().unwrap();
    assert_eq!(s.ended(), End::Answered("mode"));
    let sent = client::set_mode(&reader, &Keys, &mut Rng, &mut s.open().unwrap(), &current, Mode::Ask, [0x54; 16]);
    assert!(matches!(sent, Err(client::Error::Transport { after_proof: false, .. })), "{sent:?}");
    assert_eq!(s.ended(), End::Refused(Refusal::Forbidden));
    // Nothing of it switched project A's dispatcher.
    assert_eq!(client::mode(&reader, &Keys, &mut Rng, &mut s.open().unwrap(), &target).unwrap().unwrap().mode(), Mode::Auto);
    s.ended();
    // Control: a device that may write and has no right or key of decisions switches it, as one click on the desktop.
    s.update(Change::Live(Registration { grant: 3, decide: false, decision: None, ..registration(3) }));
    let writer = keys::pinned(3);
    let current = client::mode(&writer, &Keys, &mut Rng, &mut s.open().unwrap(), &target).unwrap().unwrap();
    s.ended();
    let sent = client::set_mode(&writer, &Keys, &mut Rng, &mut s.open().unwrap(), &current, Mode::Ask, [0x55; 16]);
    assert_eq!(sent.unwrap(), Decided::Receipt(Outcome::Accepted));
    assert_eq!(s.ended(), End::Answered("set-mode"));
    assert_eq!(stored(&s, d), nova_agent::Autonomy::Ask);
}
