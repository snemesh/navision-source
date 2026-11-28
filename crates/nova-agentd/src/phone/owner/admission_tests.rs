// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Admission with fake ports and the public test keys: one use, fresh rights at both steps, roles of proofs.
use super::*;
use crate::phone::d1_fixture::keys;
use nova_phone::app::{preimage, Answer, Card, CardKind, Page, Role};
use std::{cell::{Cell, RefCell}, rc::Rc};

const CHANNEL: Id = [6; 32];

#[derive(Clone)]
struct World { registration: Rc<RefCell<Option<Registration>>>, declaration: Rc<Cell<Option<Id>>>, now: Rc<Cell<u64>> }

impl Registry for World {
    fn entry(&self, binding: &nova_phone::app::Binding) -> Option<super::super::ports::Entry> {
        let registration = self.registration.borrow().clone().filter(|r| r.binding == *binding)?;
        Some(super::super::ports::Entry { registration, declaration: self.declaration.get()?, revision: 0 })
    }
}
impl Clock for World { fn now(&self) -> u64 { self.now.get() } }
struct Owner;
impl Respond for Owner { fn sign(&self, d: Document) -> Result<Signed, &'static str> { Ok(keys::sign(d)) } }
struct Counter(u8);
impl Fresh for Counter { fn fresh(&mut self) -> Id { self.0 += 1; [self.0; 32] } }

type Door = Admission<World, Owner, World, Counter>;

fn registration() -> Registration {
    Registration { binding: keys::binding(), request: keys::public(false), decision: Some(keys::decision()), grant: 1,
        projects: vec![keys::target().project], say: true, decide: true }
}
fn fresh_world(profile: Profile) -> (World, Door) {
    let world = World { registration: Rc::new(RefCell::new(Some(registration()))), declaration: Rc::new(Cell::new(Some(keys::declaration()))),
        now: Rc::new(Cell::new(100)) };
    (world.clone(), Admission::new(world.clone(), Owner, world, Counter(100), profile, Limits::default()))
}
fn request(intent: Intent) -> Signed { keys::sign(Document { context: keys::initial(CHANNEL), payload: Payload::Intent(intent) }) }
fn overview() -> Intent { Intent::Overview { page: Page { limit: 8, cursor: None } } }
fn say() -> Intent { Intent::Say { target: keys::target(), message: [3; 16], text: "привет".into() } }
fn proof(challenge: &Signed) -> Signed {
    keys::sign(Document { context: challenge.document.context.clone(), payload: Payload::Proof { challenge: challenge.digest().unwrap() } })
}
fn card() -> Card {
    Card { target: keys::target(), kind: CardKind::Approval, item: "item-1".into(), revision: 2, prompt: "Разрешить?".into(),
        tool: Some("Bash".into()), input: Some("ls".into()), options: vec![] }
}
fn decide(answer: Answer) -> Intent { Intent::Decide { target: keys::target(), card: card().digest().unwrap(), answer, message: [4; 16] } }
fn decision_proof(challenge: &Signed, answer: &Answer) -> Document {
    let digest = card().digest().unwrap();
    Document { context: challenge.document.context.clone(),
        payload: Payload::DecisionProof { challenge: challenge.digest().unwrap(), card: digest, answer: answer.digest(&digest).unwrap() } }
}
/// `document` signed by the REQUEST key under the key id of the role its purpose names.
fn by_request_key(document: Document) -> Signed {
    let role = document.payload.role();
    let key = keys::key_of(role).id();
    let bytes = preimage(&document, role.algorithm(), key).unwrap();
    Signed { algorithm: role.algorithm(), key, document, signature: keys::raw_sign_as(Role::Device, &bytes) }
}

#[test]
fn an_intent_is_admitted_once_by_the_proof_of_its_challenge() {
    let (_, mut door) = fresh_world(Profile::ONE);
    let asked = request(say());
    let challenge = door.challenge(&asked, CHANNEL).unwrap();
    assert_eq!(challenge.document.payload, Payload::Challenge { intent: asked.digest().unwrap() });
    assert_eq!(challenge.document.context.deadline, 160);
    let proven = proof(&challenge);
    let admitted = door.prove(&proven, CHANNEL).unwrap();
    assert_eq!((admitted.intent, admitted.proof, admitted.registration), (say(), proven.digest().unwrap(), registration()));
    assert_eq!(door.prove(&proven, CHANNEL), Err(Refusal::Challenge), "a challenge is answered once");
    assert_eq!(door.outstanding(), 0);
}

#[test]
fn rights_come_from_the_registry_not_from_the_frame() {
    type Change = fn(&mut Registration);
    let cases: [(&str, Change, Intent, Refusal); 5] = [
        ("another device", |r| r.binding.device = [9; 32], overview(), Refusal::Unregistered),
        ("a newer grant revision", |r| r.grant = 2, overview(), Refusal::Stale),
        ("a project outside the grant", |r| r.projects = vec!["other".into()], say(), Refusal::Forbidden),
        ("no right to say", |r| r.say = false, say(), Refusal::Forbidden),
        ("another request key", |r| r.request = keys::decision(), overview(), Refusal::Signature),
    ];
    for (name, change, intent, refusal) in cases {
        let (world, mut door) = fresh_world(Profile::ONE);
        change(world.registration.borrow_mut().as_mut().unwrap());
        assert_eq!(door.challenge(&request(intent), CHANNEL), Err(refusal), "{name}");
    }
    let (world, mut door) = fresh_world(Profile::ONE);
    assert_eq!(door.challenge(&request(overview()), [7; 32]), Err(Refusal::Stale), "the channel of another connection");
    world.declaration.set(Some([9; 32]));
    assert_eq!(door.challenge(&request(overview()), CHANNEL), Err(Refusal::Stale), "another declaration");
    world.declaration.set(None);
    assert_eq!(door.challenge(&request(overview()), CHANNEL), Err(Refusal::Unregistered), "no declaration in force: no entry at all");
    world.declaration.set(Some(keys::declaration()));
    *world.registration.borrow_mut() = None;
    assert_eq!(door.challenge(&request(overview()), CHANNEL), Err(Refusal::Unregistered), "a registry that is not fresh knows nobody");
    // Only an Intent opens an exchange.
    let (_, mut door) = world_with_challenge().1;
    assert_eq!(door.outstanding(), 1);
    let stray = keys::sign(Document { context: keys::full(), payload: Payload::Proof { challenge: [1; 32] } });
    assert_eq!(door.challenge(&stray, CHANNEL), Err(Refusal::Purpose));
}

fn world_with_challenge() -> (Signed, (World, Door)) {
    let (world, mut door) = fresh_world(Profile::ONE);
    let challenge = door.challenge(&request(say()), CHANNEL).unwrap();
    (challenge, (world, door))
}

#[test]
fn a_revoke_or_a_reduced_grant_between_challenge_and_proof_refuses_the_proof() {
    type Change = fn(&World);
    let changes: [(Change, Refusal); 4] = [
        (|w| *w.registration.borrow_mut() = None, Refusal::Unregistered),
        (|w| w.registration.borrow_mut().as_mut().unwrap().grant = 2, Refusal::Stale),
        (|w| w.registration.borrow_mut().as_mut().unwrap().say = false, Refusal::Forbidden),
        (|w| w.declaration.set(Some([9; 32])), Refusal::Stale),
    ];
    for (change, refusal) in changes {
        let (challenge, (world, mut door)) = world_with_challenge();
        change(&world);
        assert_eq!(door.prove(&proof(&challenge), CHANNEL), Err(refusal));
        assert_eq!(door.outstanding(), 0, "the challenge is spent");
    }
}

#[test]
fn a_proof_must_be_this_challenge_in_time_on_this_channel_by_the_request_key() {
    let (challenge, (world, mut door)) = world_with_challenge();
    world.now.set(160);
    assert_eq!(door.prove(&proof(&challenge), CHANNEL), Err(Refusal::Challenge), "expired at the deadline");
    let (challenge, (_, mut door)) = world_with_challenge();
    assert_eq!(door.prove(&proof(&challenge), [7; 32]), Err(Refusal::Challenge), "another channel");
    let (challenge, (_, mut door)) = world_with_challenge();
    let mut altered = challenge.document.context.clone();
    altered.grant = 2;
    let forged = keys::sign(Document { context: altered, payload: Payload::Proof { challenge: challenge.digest().unwrap() } });
    assert_eq!(door.prove(&forged, CHANNEL), Err(Refusal::Challenge), "a context that is not the challenge's");
    let (challenge, (_, mut door)) = world_with_challenge();
    let other = keys::sign(Document { context: challenge.document.context.clone(), payload: Payload::Proof { challenge: [1; 32] } });
    assert_eq!(door.prove(&other, CHANNEL), Err(Refusal::Challenge), "a proof of another challenge");
    let (challenge, (_, mut door)) = world_with_challenge();
    let mut bad = proof(&challenge);
    bad.signature[5] ^= 1;
    assert_eq!(door.prove(&bad, CHANNEL), Err(Refusal::Signature));
    let (_, mut door) = fresh_world(Profile::ONE);
    assert_eq!(door.prove(&proof(&keys::sign(Document { context: keys::full(), payload: Payload::Challenge { intent: [1; 32] } })), CHANNEL),
        Err(Refusal::Challenge), "a challenge this owner never issued");
}

#[test]
fn unanswered_challenges_are_bounded_and_expire() {
    let (world, mut door) = fresh_world(Profile::ONE);
    let ask = |door: &mut Door, n: u8| {
        let mut context = keys::initial(CHANNEL);
        context.attempt = [n; 32];
        door.challenge(&keys::sign(Document { context, payload: Payload::Intent(overview()) }), CHANNEL)
    };
    for n in 1..=4 { ask(&mut door, n).unwrap(); }
    assert_eq!(ask(&mut door, 5), Err(Refusal::Busy));
    world.now.set(160);
    ask(&mut door, 6).unwrap();
    assert_eq!(door.outstanding(), 1, "the expired four are gone");
}

#[test]
fn profile_one_admits_no_decision_whatever_the_registration_grants() {
    let (_, mut door) = fresh_world(Profile::ONE);
    assert_eq!(door.challenge(&request(decide(Answer::Allow)), CHANNEL), Err(Refusal::Forbidden));
    assert_eq!(door.challenge(&request(Intent::Decisions { project: keys::target().project, page: Page { limit: 8, cursor: None } }), CHANNEL),
        Err(Refusal::Forbidden));
    // A decision proof of an ordinary intent is no proof either.
    let challenge = door.challenge(&request(say()), CHANNEL).unwrap();
    let stray = keys::sign(decision_proof(&challenge, &Answer::Allow));
    assert_eq!(door.prove(&stray, CHANNEL), Err(Refusal::Purpose));
}

#[test]
fn a_decision_is_admitted_only_by_the_registered_decision_key_for_the_exact_answer() {
    let open = |change: fn(&mut Registration)| {
        let (world, mut door) = fresh_world(Profile::DECISIONS);
        change(world.registration.borrow_mut().as_mut().unwrap());
        let challenge = door.challenge(&request(decide(Answer::Allow)), CHANNEL);
        (door, challenge)
    };
    let (mut door, challenge) = open(|_| {});
    let challenge = challenge.unwrap();
    let admitted = door.prove(&keys::sign(decision_proof(&challenge, &Answer::Allow)), CHANNEL).unwrap();
    assert_eq!(admitted.intent, decide(Answer::Allow));
    // The request key: as an ordinary proof, and as a decision proof under the decision key's id.
    let (mut door, challenge) = open(|_| {});
    assert_eq!(door.prove(&proof(&challenge.unwrap()), CHANNEL), Err(Refusal::Purpose));
    let (mut door, challenge) = open(|_| {});
    assert_eq!(door.prove(&by_request_key(decision_proof(&challenge.unwrap(), &Answer::Allow)), CHANNEL), Err(Refusal::Signature));
    // The decision key over another answer than the intent's.
    let (mut door, challenge) = open(|_| {});
    assert_eq!(door.prove(&keys::sign(decision_proof(&challenge.unwrap(), &Answer::Deny)), CHANNEL), Err(Refusal::Challenge));
    // No confirmed decision key, or no right to decide: no challenge at all.
    assert_eq!(open(|r| r.decision = None).1, Err(Refusal::Forbidden));
    assert_eq!(open(|r| r.decide = false).1, Err(Refusal::Forbidden));
    // The decision key is not the request key: it opens nothing.
    let (_, mut door) = fresh_world(Profile::DECISIONS);
    let context = keys::initial(CHANNEL);
    let intent = Document { context, payload: Payload::Intent(overview()) };
    let key = keys::public(false).id();
    let bytes = preimage(&intent, Role::Device.algorithm(), key).unwrap();
    let forged = Signed { algorithm: Role::Device.algorithm(), key, document: intent, signature: keys::raw_sign_as(Role::Decision, &bytes) };
    assert_eq!(door.challenge(&forged, CHANNEL), Err(Refusal::Signature));
}

fn set_mode() -> Intent {
    Intent::SetMode { target: keys::target(), from: nova_phone::app::Mode::Auto, to: nova_phone::app::Mode::Ask, message: [5; 16] }
}
fn archive(with_work: bool) -> Intent { Intent::Archive { target: keys::target(), message: [5; 16], with_work } }
fn action_proof(challenge: &Signed, of: &Intent) -> Document {
    let payload = Payload::ActionProof { challenge: challenge.digest().unwrap(), action: of.action().unwrap() };
    Document { context: challenge.document.context.clone(), payload }
}

#[test]
fn a_mode_switch_and_an_archive_are_admitted_by_the_request_key_with_the_right_to_write_alone() {
    for intent in [set_mode(), archive(false), archive(true)] {
        // As on the desktop, one click: no right of decisions and no decision key are needed.
        let (world, mut door) = fresh_world(Profile::DECISIONS);
        if let Some(r) = world.registration.borrow_mut().as_mut() { (r.decide, r.decision) = (false, None); }
        let challenge = door.challenge(&request(intent.clone()), CHANNEL).unwrap();
        let proven = proof(&challenge);
        let admitted = door.prove(&proven, CHANNEL).unwrap();
        assert_eq!((&admitted.intent, admitted.proof), (&intent, proven.digest().unwrap()), "{intent:?}");
        // A device that may not write gets no challenge, whatever else it may.
        let (world, mut door) = fresh_world(Profile::DECISIONS);
        if let Some(r) = world.registration.borrow_mut().as_mut() { r.say = false; }
        assert_eq!(door.challenge(&request(intent.clone()), CHANNEL), Err(Refusal::Forbidden), "{intent:?} without the right to write");
        // The right is taken again at the proof: lost in between, the proof is refused.
        let (world, mut door) = fresh_world(Profile::DECISIONS);
        let challenge = door.challenge(&request(intent.clone()), CHANNEL).unwrap();
        if let Some(r) = world.registration.borrow_mut().as_mut() { r.say = false; }
        assert_eq!(door.prove(&proof(&challenge), CHANNEL), Err(Refusal::Forbidden));
        // A decision proof is still the proof of a `Decide` only.
        let (_, mut door) = fresh_world(Profile::DECISIONS);
        let challenge = door.challenge(&request(intent.clone()), CHANNEL).unwrap();
        assert_eq!(door.prove(&keys::sign(decision_proof(&challenge, &Answer::Allow)), CHANNEL), Err(Refusal::Purpose));
    }
}

#[test]
fn which_spans_are_file_links_is_a_read_and_opening_one_needs_the_right_to_write() {
    use nova_phone::app::media::MediaIntent;
    let links = Intent::Media(MediaIntent::Links { target: keys::target() });
    let open = Intent::Media(MediaIntent::Open { target: keys::target(), entry: 3147, text: "docs/SPEC-OLD.md".into() });
    for (intent, reading) in [(links, true), (open, false)] {
        let (world, mut door) = fresh_world(Profile::DECISIONS);
        if let Some(r) = world.registration.borrow_mut().as_mut() { r.say = false; }
        let challenge = door.challenge(&request(intent.clone()), CHANNEL);
        assert_eq!(challenge.err(), (!reading).then_some(Refusal::Forbidden), "{intent:?} by a reading device");
        let (_, mut door) = fresh_world(Profile::DECISIONS);
        assert!(door.challenge(&request(intent.clone()), CHANNEL).is_ok(), "{intent:?} by a device that may write");
    }
}

/// Phones of contract 052103264 (TestFlight 47, 48) prove these two by the decision key over the exact intent: still
/// taken, and nothing about it widened.
#[test]
fn an_older_phones_action_proof_of_a_mode_switch_or_an_archive_is_still_taken_for_the_exact_intent() {
    for intent in [set_mode(), archive(false), archive(true)] {
        let (_, mut door) = fresh_world(Profile::DECISIONS);
        let challenge = door.challenge(&request(intent.clone()), CHANNEL).unwrap();
        let admitted = door.prove(&keys::sign(action_proof(&challenge, &intent)), CHANNEL).unwrap();
        assert_eq!(admitted.intent, intent);
        let challenge = door.challenge(&request(intent.clone()), CHANNEL).unwrap();
        assert_eq!(door.prove(&by_request_key(action_proof(&challenge, &intent)), CHANNEL), Err(Refusal::Signature), "the request key");
        // An approval of another intent: «with the work» is another approval, another switch another one.
        let other = match &intent { Intent::Archive { with_work, .. } => archive(!with_work), _ => archive(false) };
        let challenge = door.challenge(&request(intent.clone()), CHANNEL).unwrap();
        assert_eq!(door.prove(&keys::sign(action_proof(&challenge, &other)), CHANNEL), Err(Refusal::Challenge));
        // Without a confirmed decision key there is nothing to verify it with; without the right to write, no challenge.
        let (world, mut door) = fresh_world(Profile::DECISIONS);
        let challenge = door.challenge(&request(intent.clone()), CHANNEL).unwrap();
        if let Some(r) = world.registration.borrow_mut().as_mut() { r.decision = None; }
        assert_eq!(door.prove(&keys::sign(action_proof(&challenge, &intent)), CHANNEL), Err(Refusal::Forbidden));
        let (world, mut door) = fresh_world(Profile::DECISIONS);
        if let Some(r) = world.registration.borrow_mut().as_mut() { r.say = false; }
        assert_eq!(door.challenge(&request(intent.clone()), CHANNEL), Err(Refusal::Forbidden));
    }
    // An action proof of an intent that is not approved is no proof either.
    let (_, mut door) = fresh_world(Profile::DECISIONS);
    let challenge = door.challenge(&request(say()), CHANNEL).unwrap();
    let forged = Document { context: challenge.document.context.clone(), payload: Payload::ActionProof { challenge: challenge.digest().unwrap(),
        action: [7; 32] } };
    assert_eq!(door.prove(&keys::sign(forged), CHANNEL), Err(Refusal::Purpose));
}

#[test]
fn the_mode_and_the_task_actions_take_their_rights_and_profile_one_serves_none() {
    let stop = Intent::Stop { target: keys::target(), message: [6; 16] };
    let rename = Intent::Rename { target: keys::target(), message: [6; 16], title: "t".into() };
    let read = Intent::Mode { target: keys::target() };
    let list = Intent::TaskList { project: keys::target().project, page: Page { limit: 8, cursor: None } };
    for intent in [&read, &list, &set_mode(), &archive(false), &stop, &rename] {
        let (_, mut door) = fresh_world(Profile::ONE);
        assert_eq!(door.challenge(&request(intent.clone()), CHANNEL).err(), Some(Refusal::Forbidden), "profile 1: {intent:?}");
    }
    type Change = fn(&mut Registration);
    let cases: [(&str, Change, &[Intent], &[Intent]); 3] = [
        ("no right to decide", |r| r.decide = false, &[], &[set_mode(), archive(true), stop.clone(), rename.clone(), read.clone()]),
        ("no decision key", |r| r.decision = None, &[], &[set_mode(), archive(true), stop.clone(), list.clone()]),
        ("no right to write", |r| r.say = false, &[set_mode(), archive(true), stop.clone(), rename.clone()], &[read.clone(), list.clone()]),
    ];
    for (what, change, refused, served) in cases {
        // One door an intent: a served challenge stays outstanding, and four of them are a registration's budget.
        for (intent, admitted) in refused.iter().map(|i| (i, false)).chain(served.iter().map(|i| (i, true))) {
            let (world, mut door) = fresh_world(Profile::DECISIONS);
            change(world.registration.borrow_mut().as_mut().unwrap());
            let challenge = door.challenge(&request(intent.clone()), CHANNEL);
            assert_eq!(challenge.err(), (!admitted).then_some(Refusal::Forbidden), "{what}: {intent:?}");
        }
    }
}

#[test]
fn activity_is_served_by_the_profile_of_decisions_and_its_dated_cards_by_the_right_to_decide() {
    let page = || Page { limit: 8, cursor: None };
    let activity = [Intent::Activity { target: keys::target(), after: 0, page: page() },
        Intent::WatchActivity { target: keys::target(), after: 0, budget: 512 * 1024 }];
    let dated = Intent::DecisionsAt { project: keys::target().project, page: page() };
    for intent in activity.iter().chain([&dated]) {
        let (_, mut door) = fresh_world(Profile::ONE);
        assert_eq!(door.challenge(&request(intent.clone()), CHANNEL), Err(Refusal::Forbidden), "profile 1 serves no {intent:?}");
        let (_, mut door) = fresh_world(Profile::DECISIONS);
        let challenge = door.challenge(&request(intent.clone()), CHANNEL).unwrap();
        assert_eq!(door.prove(&proof(&challenge), CHANNEL).unwrap().intent, *intent);
    }
    // Reading activity is a read; the cards with their time are the cards, for a device that may decide.
    for intent in activity {
        let (world, mut door) = fresh_world(Profile::DECISIONS);
        if let Some(r) = world.registration.borrow_mut().as_mut() { r.say = false; r.decide = false; }
        assert!(door.challenge(&request(intent), CHANNEL).is_ok());
    }
    let (world, mut door) = fresh_world(Profile::DECISIONS);
    if let Some(r) = world.registration.borrow_mut().as_mut() { r.decide = false; }
    assert_eq!(door.challenge(&request(dated), CHANNEL), Err(Refusal::Forbidden));
}

#[test]
fn a_tasks_voice_is_served_by_the_profile_of_decisions_to_a_device_that_may_talk() {
    let voice = Intent::Companion { target: keys::target() };
    let (_, mut door) = fresh_world(Profile::ONE);
    assert_eq!(door.challenge(&request(voice.clone()), CHANNEL), Err(Refusal::Forbidden), "profile 1 serves no voice");
    let (_, mut door) = fresh_world(Profile::DECISIONS);
    let challenge = door.challenge(&request(voice.clone()), CHANNEL).unwrap();
    assert_eq!(door.prove(&proof(&challenge), CHANNEL).unwrap().intent, voice, "proven by the request key, as Talk");
    // The right of Talk and Say: a device that may only read gets no voice, one without decisions does.
    let (world, mut door) = fresh_world(Profile::DECISIONS);
    if let Some(r) = world.registration.borrow_mut().as_mut() { r.say = false; }
    assert_eq!(door.challenge(&request(voice.clone()), CHANNEL), Err(Refusal::Forbidden));
    let (world, mut door) = fresh_world(Profile::DECISIONS);
    if let Some(r) = world.registration.borrow_mut().as_mut() { r.decide = false; r.decision = None; }
    assert!(door.challenge(&request(voice.clone()), CHANNEL).is_ok());
    // A task of a project outside the grant.
    let (_, mut door) = fresh_world(Profile::DECISIONS);
    let elsewhere = Intent::Companion { target: nova_phone::app::Target { project: "not-granted".into(), ..keys::target() } };
    assert_eq!(door.challenge(&request(elsewhere), CHANNEL), Err(Refusal::Forbidden));
    assert!(voice.message().is_none() && !voice.approved(), "made twice it is the same voice: no delivery, no approval");
}

#[test]
fn the_computers_voices_are_served_as_a_talk_is_to_a_device_that_may_talk() {
    for profile in [Profile::ONE, Profile::DECISIONS] {
        let (_, mut door) = fresh_world(profile);
        let challenge = door.challenge(&request(Intent::Voices), CHANNEL).unwrap();
        assert_eq!(door.prove(&proof(&challenge), CHANNEL).unwrap().intent, Intent::Voices, "proven by the request key, as any read");
    }
    // The voices are a talk's: a device that may only read gets none, one without decisions does.
    let (world, mut door) = fresh_world(Profile::DECISIONS);
    if let Some(r) = world.registration.borrow_mut().as_mut() { r.say = false; }
    assert_eq!(door.challenge(&request(Intent::Voices), CHANNEL), Err(Refusal::Forbidden));
    let (world, mut door) = fresh_world(Profile::DECISIONS);
    if let Some(r) = world.registration.borrow_mut().as_mut() { r.decide = false; r.decision = None; }
    assert!(door.challenge(&request(Intent::Voices), CHANNEL).is_ok());
    // Of the computer, not of a project: a device granted no project at all is told them too.
    let (world, mut door) = fresh_world(Profile::DECISIONS);
    if let Some(r) = world.registration.borrow_mut().as_mut() { r.projects.clear(); }
    assert!(door.challenge(&request(Intent::Voices), CHANNEL).is_ok());
}
