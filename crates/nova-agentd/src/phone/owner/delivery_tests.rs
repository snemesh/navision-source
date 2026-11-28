// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The delivery ledger in memory and in a private directory: outcomes by message id, restarts, failures, rollback limit.
use super::*;
use crate::phone::d1_fixture::keys;
use nova_phone::app::{Answer, Target};

const NAMESPACE: Id = [21; 32];

fn say(message: u8, text: &str) -> Intent { Intent::Say { target: keys::target(), message: [message; 16], text: text.into() } }
fn binding() -> Binding { keys::binding() }

#[test]
fn a_message_id_is_delivered_once_and_answers_its_outcome_after() {
    let mut ledger = Ledger::open(Memory::default(), true, NAMESPACE).unwrap();
    assert_eq!(ledger.status(&say(1, "a"), &binding()).unwrap(), None);
    assert_eq!(ledger.reserve(&say(1, "a"), &binding()).unwrap(), Reservation::New);
    assert_eq!(ledger.reserve(&say(1, "a"), &binding()).unwrap(), Reservation::Known(Outcome::Uncertain), "reserved, not yet accepted");
    ledger.accept(&say(1, "a"), &binding()).unwrap();
    assert_eq!(ledger.reserve(&say(1, "a"), &binding()).unwrap(), Reservation::Known(Outcome::Accepted));
    assert_eq!(ledger.reserve(&say(1, "другое"), &binding()).unwrap(), Reservation::Known(Outcome::Conflict), "same id, other text");
    let moved = Intent::Say { target: Target { session: 8, ..keys::target() }, message: [1; 16], text: "a".into() };
    assert_eq!(ledger.reserve(&moved, &binding()).unwrap(), Reservation::Known(Outcome::Conflict), "same id, other target");
    let other = Binding { device: [9; 32], ..binding() };
    assert_eq!(ledger.reserve(&say(1, "a"), &other).unwrap(), Reservation::New, "ids are per registration");
    ledger.accept(&say(1, "a"), &binding()).unwrap();
    assert!(matches!(ledger.accept(&say(1, "b"), &binding()), Err(LedgerError::Mismatch)));
    assert!(matches!(ledger.accept(&say(2, "a"), &binding()), Err(LedgerError::Mismatch)), "accept without reserve");
    assert!(matches!(ledger.reserve(&keys::intents()[0], &binding()), Err(LedgerError::NotDelivery)));
}

#[test]
fn a_decide_is_a_delivery_of_its_own_message_id() {
    let mut ledger = Ledger::open(Memory::default(), true, NAMESPACE).unwrap();
    let decide = |answer| Intent::Decide { target: keys::target(), card: [5; 32], answer, message: [3; 16] };
    assert_eq!(ledger.reserve(&decide(Answer::Allow), &binding()).unwrap(), Reservation::New);
    assert_eq!(ledger.reserve(&decide(Answer::Deny), &binding()).unwrap(), Reservation::Known(Outcome::Conflict), "one answer per id");
}

#[test]
fn an_archive_answered_with_who_works_gives_its_id_back_and_nothing_else() {
    let mut ledger = Ledger::open(Memory::default(), true, NAMESPACE).unwrap();
    let archive = |with_work| Intent::Archive { target: keys::target(), message: [7; 16], with_work };
    assert_eq!(ledger.reserve(&archive(false), &binding()).unwrap(), Reservation::New);
    assert!(matches!(ledger.release(&archive(true), &binding()), Err(LedgerError::Mismatch)), "only the very intent reserved");
    ledger.release(&archive(false), &binding()).unwrap();
    assert_eq!(ledger.status(&archive(false), &binding()).unwrap(), None);
    // Asked again «with the work», under the same id: a new delivery, accepted once.
    assert_eq!(ledger.reserve(&archive(true), &binding()).unwrap(), Reservation::New);
    ledger.accept(&archive(true), &binding()).unwrap();
    assert!(matches!(ledger.release(&archive(true), &binding()), Err(LedgerError::Mismatch)), "an accepted row is never given back");
    assert_eq!(ledger.reserve(&archive(true), &binding()).unwrap(), Reservation::Known(Outcome::Accepted));
}

#[test]
fn after_a_restart_reserved_is_uncertain_and_accepted_stays_accepted() {
    let store = Memory::default();
    let mut ledger = Ledger::open(store.clone(), true, NAMESPACE).unwrap();
    ledger.reserve(&say(1, "a"), &binding()).unwrap();
    ledger.reserve(&say(2, "b"), &binding()).unwrap();
    ledger.accept(&say(2, "b"), &binding()).unwrap();
    drop(ledger);
    let mut ledger = Ledger::open(store.clone(), false, [0; 32]).unwrap();
    assert_eq!(ledger.namespace(), NAMESPACE, "the stored namespace wins over the one offered");
    assert_eq!(ledger.reserve(&say(1, "a"), &binding()).unwrap(), Reservation::Known(Outcome::Uncertain), "never replayed by itself");
    assert_eq!(ledger.reserve(&say(2, "b"), &binding()).unwrap(), Reservation::Known(Outcome::Accepted));
    assert!(matches!(Ledger::open(store, true, NAMESPACE), Err(LedgerError::Corrupt(_))), "init over an existing ledger");
    assert!(matches!(Ledger::open(Memory::default(), false, NAMESPACE), Err(LedgerError::Corrupt(_))), "missing ledger");
}

#[test]
fn a_failed_save_freezes_the_ledger_until_a_restart() {
    let store = Memory::default();
    let mut ledger = Ledger::open(store.clone(), true, NAMESPACE).unwrap();
    store.fail.set(true);
    assert!(matches!(ledger.reserve(&say(1, "a"), &binding()), Err(LedgerError::Store(_))));
    store.fail.set(false);
    assert!(matches!(ledger.reserve(&say(1, "a"), &binding()), Err(LedgerError::Frozen)));
    assert!(matches!(ledger.status(&say(1, "a"), &binding()), Err(LedgerError::Frozen)));
    drop(ledger);
    let mut ledger = Ledger::open(store, false, NAMESPACE).unwrap();
    assert_eq!(ledger.reserve(&say(1, "a"), &binding()).unwrap(), Reservation::New, "the failed reservation never became durable");
}

#[test]
fn a_full_ledger_refuses_new_deliveries_and_still_answers_known_ones() {
    let mut ledger = Ledger::open(Memory::default(), true, NAMESPACE).unwrap();
    for n in 0..QUOTA {
        let intent = Intent::Say { target: keys::target(), message: (n as u128 + 1).to_be_bytes(), text: "x".into() };
        assert_eq!(ledger.reserve(&intent, &binding()).unwrap(), Reservation::New);
    }
    assert!(matches!(ledger.reserve(&say(0xEE, "x"), &binding()), Err(LedgerError::Quota)));
    let first = Intent::Say { target: keys::target(), message: 1u128.to_be_bytes(), text: "x".into() };
    assert_eq!(ledger.reserve(&first, &binding()).unwrap(), Reservation::Known(Outcome::Uncertain), "no eviction");
}

#[test]
fn a_damaged_snapshot_is_refused_not_emptied() {
    let store = Memory::default();
    let mut ledger = Ledger::open(store.clone(), true, NAMESPACE).unwrap();
    ledger.reserve(&say(1, "a"), &binding()).unwrap();
    drop(ledger);
    let good = store.bytes.borrow().clone().unwrap();
    let envelope: Envelope = serde_json::from_slice(&good).unwrap();
    let duplicated = {
        let mut snapshot: Snapshot = serde_json::from_str(&envelope.payload).unwrap();
        snapshot.rows.push(snapshot.rows[0].clone());
        let payload = serde_json::to_string(&snapshot).unwrap();
        serde_json::to_vec(&Envelope { checksum: digest(payload.as_bytes()), payload }).unwrap()
    };
    let unchecked = serde_json::to_vec(&Envelope { checksum: [1; 32], payload: envelope.payload }).unwrap();
    for bytes in [b"partial".to_vec(), unchecked, duplicated, vec![b' '; MAX_BYTES + 1]] {
        *store.bytes.borrow_mut() = Some(bytes);
        assert!(matches!(Ledger::open(store.clone(), false, NAMESPACE), Err(LedgerError::Corrupt(_))));
    }
}

#[test]
fn a_restored_older_ledger_cannot_be_detected_without_an_anchor() {
    // The documented limit (plan D-F): an old copy makes a delivered id look unused again.
    let store = Memory::default();
    let mut ledger = Ledger::open(store.clone(), true, NAMESPACE).unwrap();
    let before = store.bytes.borrow().clone();
    ledger.reserve(&say(1, "a"), &binding()).unwrap();
    ledger.accept(&say(1, "a"), &binding()).unwrap();
    drop(ledger);
    *store.bytes.borrow_mut() = before;
    let mut ledger = Ledger::open(store, false, NAMESPACE).unwrap();
    assert_eq!(ledger.reserve(&say(1, "a"), &binding()).unwrap(), Reservation::New, "known undetectable rollback");
}
