// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The release guard: the registry and the Hub now, not at admission. The Hub half also runs in the test owner's
//! actor-turn tests (`d1_fixture`), over the actual Hub.
use super::*;
use crate::phone::{d1_fixture::keys, owner::{feed::{tests::registration, Change, Event, View}, ports::Registration}};
use nova_phone::app::{Intent, Page};
use crate::phone::owner::gate::Gate;
use std::{cell::Cell, collections::BTreeMap, sync::{Arc, Mutex}};

#[derive(Default)]
struct Hub { sessions: BTreeMap<u64, (i64, String)> }
impl Sessions for Hub {
    fn created(&self, session: u64) -> Option<i64> { self.sessions.get(&session).map(|s| s.0) }
    fn member(&self, project: &str, session: u64) -> bool { self.sessions.get(&session).is_some_and(|s| s.1 == project) }
}
struct Names;
impl Incarnations for Names {
    fn incarnation(&self, session: u64, created: i64) -> Id { let mut id = [0; 32]; id[..8].copy_from_slice(&(session as i64 ^ created).to_be_bytes()); id }
}

fn own() -> Registration { Registration { binding: keys::binding(), ..registration(1) } }

fn view() -> Arc<Mutex<View>> {
    let view = Arc::new(Mutex::new(View::default()));
    view.lock().unwrap().apply(Event::Snapshot { generation: 1, declaration: keys::declaration(), registrations: vec![own()], tombstones: vec![] });
    view
}

fn hub() -> Hub {
    let target = keys::target();
    Hub { sessions: BTreeMap::from([(target.session, (1000, target.project))]) }
}

fn say() -> Intent {
    let mut target = keys::target();
    target.incarnation = Names.incarnation(target.session, 1000);
    Intent::Say { target, message: [1; 16], text: "привет".into() }
}

fn admitted(intent: Intent) -> Admitted {
    Admitted { intent, context: keys::initial([6; 32]), proof: [7; 32], registration: own() }
}

/// The feed applies `change`; the owed cut is NOT confirmed (admission refuses the binding until it is).
fn update(view: &Arc<Mutex<View>>, generation: u64, change: Change) {
    view.lock().unwrap().apply(Event::Update { generation, change });
}

/// As `update`, and the `Streams` port then confirmed the cut: what the guard sees of the new registration.
fn update_cut(view: &Arc<Mutex<View>>, generation: u64, change: Change) {
    let mut view = view.lock().unwrap();
    view.apply(Event::Update { generation, change });
    let owed = view.owed().clone();
    view.settled(&owed);
}

#[test]
fn an_admitted_intent_is_released_while_nothing_changed() {
    assert!(release(&view(), Profile::ONE, &hub(), &Names, &admitted(say())).is_ok());
    let overview = Intent::Overview { page: Page { limit: 8, cursor: None } };
    assert!(release(&view(), Profile::ONE, &Hub::default(), &Names, &admitted(overview)).is_ok(), "no target, no Hub half");
}

#[test]
fn a_registry_change_after_admission_refuses_the_release() {
    let cases: Vec<(Change, Refusal)> = vec![
        (Change::Tombstone(keys::binding()), Refusal::Unregistered),
        (Change::Live(Registration { grant: 2, ..own() }), Refusal::Stale),
        (Change::Live(Registration { say: false, ..own() }), Refusal::Forbidden),
        (Change::Live(Registration { projects: vec!["other".into()], ..own() }), Refusal::Forbidden),
        (Change::Live(Registration { request: keys::decision(), ..own() }), Refusal::Stale),
        (Change::Declaration([9; 32]), Refusal::Stale),
    ];
    for (change, refusal) in cases {
        let view = view();
        update(&view, 2, change.clone());
        assert_eq!(release(&view, Profile::ONE, &hub(), &Names, &admitted(say())), Err(Refusal::Unregistered), "owed {change:?}");
        let owed = view.lock().unwrap().owed().clone();
        view.lock().unwrap().settled(&owed);
        assert_eq!(release(&view, Profile::ONE, &hub(), &Names, &admitted(say())), Err(refusal), "{change:?}");
    }
    let view = view();
    view.lock().unwrap().apply(Event::Lost);
    assert_eq!(release(&view, Profile::ONE, &hub(), &Names, &admitted(say())), Err(Refusal::Unregistered), "a stale view releases nothing");
}

#[test]
fn a_moved_or_recreated_session_refuses_the_release() {
    let mut moved = hub();
    moved.sessions.get_mut(&keys::target().session).unwrap().1 = "other".into();
    assert_eq!(release(&view(), Profile::ONE, &moved, &Names, &admitted(say())), Err(Refusal::Forbidden));
    let mut recreated = hub();
    recreated.sessions.get_mut(&keys::target().session).unwrap().0 = 2000;
    assert_eq!(release(&view(), Profile::ONE, &recreated, &Names, &admitted(say())), Err(Refusal::Stale));
    assert_eq!(release(&view(), Profile::ONE, &Hub::default(), &Names, &admitted(say())), Err(Refusal::Forbidden), "gone");
}

#[test]
fn profile_one_releases_no_decision_whatever_the_registration_grants() {
    let view = view();
    let mut granted = own();
    granted.decide = true;
    granted.decision = Some(keys::decision());
    update_cut(&view, 2, Change::Live(granted.clone()));
    let decide = Intent::Decide { target: say().target().unwrap().clone(), card: [5; 32], answer: nova_phone::app::Answer::Allow, message: [2; 16] };
    let mut admitted = admitted(decide);
    admitted.registration = granted;
    admitted.context.grant = 1;
    assert_eq!(release(&view, Profile::ONE, &hub(), &Names, &admitted), Err(Refusal::Forbidden));
    assert!(release(&view, Profile::DECISIONS, &hub(), &Names, &admitted).is_ok());
}

/// The registry as the feed races it: right after each reading (inside the same call, after the lock is released),
/// the feed applies `event`. Counts the readings.
struct Racing { view: Arc<Mutex<View>>, event: Event, reads: Cell<u32> }
impl Registry for Racing {
    fn entry(&self, binding: &nova_phone::app::Binding) -> Option<super::super::ports::Entry> {
        let entry = self.view.entry(binding);
        self.reads.set(self.reads.get() + 1);
        if self.reads.get() == 1 { self.view.lock().unwrap().apply(self.event.clone()); }
        entry
    }
}

#[test]
fn a_revoke_right_after_the_registry_was_read_is_caught_at_the_send() {
    // Review 578, finding 2: the reading is one hold of the view (registration, declaration and revision together),
    // and whatever the feed applies after it refuses the effect at the gate.
    let changes = [Change::Tombstone(keys::binding()), Change::Live(Registration { grant: 2, ..own() }), Change::Declaration([9; 32])];
    for change in changes {
        let view = view();
        let racing = Racing { view: view.clone(), event: Event::Update { generation: 2, change: change.clone() }, reads: Cell::new(0) };
        let token = release(&racing, Profile::ONE, &hub(), &Names, &admitted(say())).expect("the reading was before the revoke");
        assert_eq!(racing.reads.get(), 1, "one reading per check");
        let consumed = Cell::new(0);
        assert_eq!(Gate::new(view).send(&token, || consumed.set(consumed.get() + 1)), Err(Refusal::Stale), "{change:?}");
        assert_eq!(consumed.get(), 0, "the consumer never ran");
    }
}

#[test]
fn a_revoke_between_the_guard_and_the_consumer_refuses_the_consumer() {
    let view = view();
    let gate = Gate::new(view.clone());
    let token = release(&view, Profile::ONE, &hub(), &Names, &admitted(say())).unwrap();
    assert_eq!(gate.send(&token, || "consumed"), Ok("consumed"));
    update(&view, 2, Change::Tombstone(keys::binding()));
    assert_eq!(gate.send(&token, || "consumed"), Err(Refusal::Stale));
}
