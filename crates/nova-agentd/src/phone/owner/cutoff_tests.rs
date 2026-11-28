// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Cutoff: the view refuses first, challenges and streams end, and only then the authority hears the acknowledgement.
use super::*;
use crate::phone::d1_fixture::keys;
use crate::phone::owner::{admission::{Admission, Limits, Profile, Refusal}, budget::{self, Budget},
    feed::{tests::{registration, snapshot}, Change}, ports::{Clock, Fresh, Registration, Registry, Respond}};
use nova_phone::app::{Document, Id, Intent, Page, Payload, Signed};

const CHANNEL: Id = [6; 32];

struct Owner;
impl Respond for Owner { fn sign(&self, d: Document) -> Result<Signed, &'static str> { Ok(keys::sign(d)) } }
struct Now;
impl Clock for Now { fn now(&self) -> u64 { 100 } }
struct Counter(u8);
impl Fresh for Counter { fn fresh(&mut self) -> Id { self.0 += 1; [self.0; 32] } }

type Door = Admission<Arc<Mutex<View>>, Owner, Now, Counter>;

/// The registration the public test keys sign for.
fn own() -> Registration { Registration { binding: keys::binding(), ..registration(1) } }

fn setup() -> (Arc<Mutex<View>>, Door, Cutoff) {
    let view = Arc::new(Mutex::new(View::default()));
    let mut start = snapshot(1, &[2], &[]);
    if let Event::Snapshot { registrations, .. } = &mut start { registrations.push(own()); }
    view.lock().unwrap().apply(start);
    let door = Admission::new(view.clone(), Owner, Now, Counter(100), Profile::ONE, Limits::default());
    (view.clone(), door, Cutoff::new(view))
}

fn ask(door: &mut Door) -> Result<Signed, Refusal> {
    let intent = Intent::Overview { page: Page { limit: 8, cursor: None } };
    door.challenge(&keys::sign(Document { context: keys::initial(CHANNEL), payload: Payload::Intent(intent) }), CHANNEL)
}

fn proof(challenge: &Signed) -> Signed {
    keys::sign(Document { context: challenge.document.context.clone(), payload: Payload::Proof { challenge: challenge.digest().unwrap() } })
}

/// Live connections over the real budget; `fail` makes the next cuts fail as a blocked writer would.
#[derive(Default)]
struct Live { budget: Option<Budget>, closed: Vec<budget::Conn>, fail: bool, cuts: Vec<Cut> }
impl Streams for Live {
    fn cut(&mut self, cut: &Cut) -> Result<(), CutFailed> {
        if self.fail { return Err(CutFailed); }
        if let Some(budget) = &mut self.budget { self.closed.extend(budget.cut(cut)); }
        self.cuts.push(cut.clone());
        Ok(())
    }
}

#[derive(Default)]
struct Acks(Vec<u64>);
impl Acknowledge for Acks { fn done(&mut self, generation: u64) { self.0.push(generation); } }

#[test]
fn a_revoke_drops_challenges_ends_streams_and_is_acknowledged_after() {
    let (_, mut door, mut cutoff) = setup();
    let challenge = ask(&mut door).unwrap();
    let mut budget = Budget::new(budget::Limits::default(), 100);
    let (mine, other) = (budget.accept(100).unwrap(), budget.accept(100).unwrap());
    budget.claim(mine, &keys::binding(), 100).unwrap();
    budget.authenticate(mine, 100).unwrap();
    budget.watch(mine).unwrap();
    budget.claim(other, &registration(2).binding, 100).unwrap();
    budget.authenticate(other, 100).unwrap();
    let (mut live, mut acks) = (Live { budget: Some(budget), ..Live::default() }, Acks::default());
    cutoff.apply(Event::Update { generation: 2, change: Change::Tombstone(keys::binding()) }, &mut door, &mut live, &mut acks).unwrap();
    assert_eq!(live.closed, vec![mine], "only the revoked registration's stream ends");
    assert_eq!(door.outstanding(), 0);
    assert_eq!(acks.0, vec![2]);
    assert_eq!(door.prove(&proof(&challenge), CHANNEL).unwrap_err(), Refusal::Challenge, "its challenge is gone");
    assert_eq!(ask(&mut door).unwrap_err(), Refusal::Unregistered);
}

#[test]
fn a_failed_cut_is_owed_and_nothing_is_acknowledged_until_it_is_done() {
    let (view, mut door, mut cutoff) = setup();
    let (mut live, mut acks) = (Live { fail: true, ..Live::default() }, Acks::default());
    let revoke = Event::Update { generation: 2, change: Change::Tombstone(keys::binding()) };
    assert_eq!(cutoff.apply(revoke, &mut door, &mut live, &mut acks), Err(CutFailed));
    assert!(acks.0.is_empty());
    // The view refuses already: a failed cut never leaves the registration admissible.
    assert_eq!(view.entry(&keys::binding()), None);
    assert_eq!(ask(&mut door).unwrap_err(), Refusal::Unregistered);
    // A later event with nothing to cut still waits for the owed one.
    let new = Event::Update { generation: 3, change: Change::Live(registration(3)) };
    assert_eq!(cutoff.apply(new, &mut door, &mut live, &mut acks), Err(CutFailed));
    assert!(acks.0.is_empty());
    live.fail = false;
    cutoff.settle(&mut door, &mut live, &mut acks).unwrap();
    assert_eq!(acks.0, vec![3], "one acknowledgement covers every generation up to it");
    assert_eq!(live.cuts, vec![Cut::Some([keys::binding()].into())]);
    assert!(cutoff.owed().is_empty());
}

#[test]
fn a_resync_before_the_owed_cut_is_done_admits_no_one() {
    // Review 578, finding 2: a failed cut, then a lost feed and a fresh snapshot — admission must still refuse.
    let (view, mut door, mut cutoff) = setup();
    let (mut live, mut acks) = (Live { fail: true, ..Live::default() }, Acks::default());
    let reduced = Registration { grant: 2, ..own() };
    let event = Event::Update { generation: 2, change: Change::Live(reduced.clone()) };
    assert_eq!(cutoff.apply(event, &mut door, &mut live, &mut acks), Err(CutFailed));
    assert_eq!(cutoff.apply(Event::Lost, &mut door, &mut live, &mut acks), Err(CutFailed));
    let resync = Event::Snapshot { generation: 2, declaration: keys::declaration(), registrations: vec![reduced, registration(2)],
        tombstones: vec![] };
    assert_eq!(cutoff.apply(resync, &mut door, &mut live, &mut acks), Err(CutFailed));
    assert!(view.lock().unwrap().fresh(), "the view itself is fresh again");
    let mut regrant = keys::initial(CHANNEL);
    regrant.grant = 2;
    let intent = Intent::Overview { page: Page { limit: 8, cursor: None } };
    let request = keys::sign(Document { context: regrant, payload: Payload::Intent(intent) });
    assert_eq!(door.challenge(&request, CHANNEL).unwrap_err(), Refusal::Unregistered, "the owed cut still blocks admission");
    assert!(acks.0.is_empty());
    live.fail = false;
    cutoff.settle(&mut door, &mut live, &mut acks).unwrap();
    assert_eq!(acks.0, vec![2]);
    door.challenge(&request, CHANNEL).unwrap();
}

#[test]
fn a_stale_feed_cuts_everything_and_acknowledges_nothing() {
    for event in [Event::Lost, Event::Update { generation: 9, change: Change::Tombstone(registration(2).binding) }] {
        let (_, mut door, mut cutoff) = setup();
        ask(&mut door).unwrap();
        let (mut live, mut acks) = (Live::default(), Acks::default());
        cutoff.apply(event, &mut door, &mut live, &mut acks).unwrap();
        assert_eq!(live.cuts, vec![Cut::All]);
        assert_eq!(door.outstanding(), 0);
        assert!(acks.0.is_empty(), "a refused event is not acknowledged");
        assert_eq!(ask(&mut door).unwrap_err(), Refusal::Unregistered, "admission waits for a fresh snapshot");
    }
}

#[test]
fn a_restarted_owner_starts_stale_and_admits_after_the_snapshot() {
    let view = Arc::new(Mutex::new(View::default()));
    let mut door: Door = Admission::new(view.clone(), Owner, Now, Counter(1), Profile::ONE, Limits::default());
    assert_eq!(ask(&mut door).unwrap_err(), Refusal::Unregistered);
    let mut cutoff = Cutoff::new(view);
    let (mut live, mut acks) = (Live::default(), Acks::default());
    let mut start = snapshot(4, &[], &[]);
    if let Event::Snapshot { registrations, .. } = &mut start { registrations.push(own()); }
    cutoff.apply(start, &mut door, &mut live, &mut acks).unwrap();
    assert_eq!(acks.0, vec![4]);
    ask(&mut door).unwrap();
}

#[test]
fn a_reduced_grant_refuses_the_pending_proof_through_the_cut() {
    let (_, mut door, mut cutoff) = setup();
    let challenge = ask(&mut door).unwrap();
    let (mut live, mut acks) = (Live::default(), Acks::default());
    let reduced = Registration { grant: 2, ..own() };
    cutoff.apply(Event::Update { generation: 2, change: Change::Live(reduced) }, &mut door, &mut live, &mut acks).unwrap();
    assert_eq!(door.prove(&proof(&challenge), CHANNEL).unwrap_err(), Refusal::Challenge);
    assert_eq!(acks.0, vec![2]);
}
