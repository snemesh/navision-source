// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The authority in a directory of its own through the production adapters (root key on disk, registry on disk,
//! kernel randomness): a pairing from the offer to the decision key's confirmation with restarts between the steps,
//! the D-C feed carrying only active registrations, and a failed write that poisons until a restart. The person's
//! «yes» is a plain call about the digest shown: the polkit window is the service's (docs/phone/b2-authd-adapters.md).
use super::*;
use crate::{testing::*, Activation, Kernel, Limits, Pairings, RootKey};
use nova_phone::trust::{encode, key_id, Body, Declaration};
use nova_phone_feed::Change;
use nova_private_dir::{Step, PENDING};

type Disk = Pairings<FileKey, DiskRegistry<At>, Kernel>;

fn declaration(key: &FileKey, generation: u64) -> Vec<u8> {
    let computer = key_id(Role::Root, &key.public());
    let body = Body::Declaration(Declaration { computer, generation, application: 1, transport: [2; 32], response: [3; 32] });
    encode(&key.sign(body).unwrap()).unwrap()
}

/// A new state with its first declaration, or the stored one: a process of the authority started at the clock's time.
fn start(path: &Path, clock: &At, fresh: bool) -> Disk {
    let (key, registry) = if fresh {
        let (key, mut registry) = init(path, clock.clone()).unwrap();
        registry.declare(&declaration(&key, 1)).unwrap();
        (key, registry)
    } else {
        open(path, clock.clone()).unwrap()
    };
    Pairings::new(key, registry, Kernel, Limits::default(), clock.now())
}

/// Up to the signed receipt: the person answers «yes» about exactly the object shown.
fn registered(a: &mut Disk, decision: bool) -> (Id, Vec<u8>, Vec<Vec<u8>>) {
    let (offer, pending, mut attempt, _, reveal) = asked_with_reveal(a, decision);
    let receipt = a.decide(&offer, &pending.digest(), true, NOW).unwrap();
    let paired = attempt.receipt(&receipt).unwrap().clone();
    (offer, reveal, confirmations(&paired))
}

#[test]
fn a_pairing_through_the_production_adapters_survives_restarts_and_feeds_only_active_registrations() {
    let scratch = Scratch::new();
    let path = scratch.path("phone");
    let clock = At::default();
    clock.0.set(NOW);
    let mut a = start(&path, &clock, true);
    assert!(init(&scratch.path("phone"), clock.clone()).is_err(), "an existing state is never initialized again");
    assert!(open(&path, clock.clone()).is_err(), "one process holds the state");
    // An offer lives in memory only: after a restart its commitment is refused.
    let offer = a.offer(wanted(), NOW).unwrap();
    let attempt = phone(&offer, &mut Marks::default(), true);
    drop(a);
    let mut a = start(&path, &clock, false);
    assert_eq!(a.commit(attempt.commit(), NOW), Err("unknown offer"));
    // Registered but not confirmed: not in the feed, the same receipt only for the same reveal.
    let (offer, reveal, signed) = registered(&mut a, true);
    let generation = a.registry().snapshot().generation;
    assert!(a.registry().snapshot().registrations.is_empty(), "registered, not confirmed: not in the feed");
    assert!(a.again(&offer, &reveal, NOW).is_ok());
    // Link and request: active, decision awaited; the feed says so.
    assert_eq!(a.confirm(&signed[0], NOW), Ok(Activation::Waiting));
    assert_eq!(a.confirm(&signed[1], NOW), Ok(Activation::Active));
    let snapshot = a.registry().snapshot();
    let live = &snapshot.registrations[0];
    assert!(live.awaiting_decision && !live.decide && live.decision.is_none());
    assert_eq!(a.again(&offer, &reveal, NOW), Err("no receipt for this reveal"), "active: no receipt again");
    // The decision key: decision-confirmed, one more update.
    assert_eq!(a.confirm(&signed[2], NOW), Ok(Activation::Decides));
    let updates = a.registry().since(generation).unwrap().unwrap();
    assert_eq!(updates.len(), 2);
    assert!(matches!(&updates[1].change, Change::Live(l) if l.decide && l.decision.is_some() && !l.awaiting_decision));
    let first = a.registry().snapshot();
    // A restart keeps the registry and its feed exactly.
    drop(a);
    let mut a = start(&path, &clock, false);
    assert_eq!(a.registry().snapshot(), first);
    // The same phone pairs again: the registry knows it, the old binding becomes a tombstone when the new one is active.
    let (_, _, signed) = registered(&mut a, true);
    assert_eq!(a.registry().snapshot().registrations, first.registrations, "the old one serves until the new one is active");
    a.confirm(&signed[0], NOW).unwrap();
    a.confirm(&signed[1], NOW).unwrap();
    let snapshot = a.registry().snapshot();
    assert_eq!(snapshot.tombstones, [first.registrations[0].binding]);
    assert_eq!((snapshot.registrations.len(), snapshot.registrations[0].grant), (1, 2));
    assert_eq!(snapshot.registrations[0].binding.device, first.registrations[0].binding.device);
    snapshot.check().unwrap();
    // A revoke needs no question and leaves a tombstone.
    let device = snapshot.registrations[0].binding.device;
    let before = snapshot.generation;
    a.registry_mut().revoke(&device).unwrap();
    let snapshot = a.registry().snapshot();
    assert!(snapshot.registrations.is_empty() && snapshot.tombstones.len() == 2);
    assert!(matches!(a.registry().since(before).unwrap().unwrap()[..], [Update { change: Change::Tombstone(_), .. }]));
    assert!(a.registry().since(snapshot.generation + 1).is_err(), "a generation from the future");
}

#[test]
fn a_registration_left_unconfirmed_by_a_restart_dies_at_its_end() {
    let scratch = Scratch::new();
    let path = scratch.path("phone");
    let clock = At::default();
    clock.0.set(NOW);
    let mut a = start(&path, &clock, true);
    let (_, _, signed) = registered(&mut a, false);
    drop(a);
    let mut a = start(&path, &clock, false);
    assert_eq!(a.confirm(&signed[0], NOW), Err("no such registration"), "the confirmations died with the process");
    assert_eq!(a.registry().waiting(), 1);
    drop(a);
    clock.0.set(NOW + Limits::default().confirm_ttl);
    let a = start(&path, &clock, false);
    assert_eq!(a.registry().waiting(), 0, "dropped at start past its end");
    assert!(a.registry().snapshot().registrations.is_empty());
}

#[test]
fn a_failed_write_poisons_the_registry_until_a_restart() {
    for (step, refused) in [(Step::Rename, true), (Step::AfterAll, false)] {
        let scratch = Scratch::new();
        let path = scratch.path("phone");
        let clock = At::default();
        clock.0.set(NOW);
        let mut a = start(&path, &clock, true);
        let state = a.registry().view(None).state;
        let (offer, pending, ..) = asked(&mut a, false);
        a.registry_mut().dir_mut().fail_at(Some(step));
        assert_eq!(a.decide(&offer, &pending.digest(), true, NOW), Err("registry write failed; outcome unknown"), "{step:?}");
        a.registry_mut().dir_mut().fail_at(None);
        assert!(a.registry().broken(), "{step:?}");
        assert!(a.registry_mut().revoke(&[9; 32]).is_err(), "poisoned: {step:?}");
        assert!(a.registry_mut().acknowledge(0).is_err(), "poisoned: {step:?}");
        drop(a);
        if refused {
            assert!(open(&path, clock.clone()).is_err(), "an unfinished write is a person's decision");
            std::fs::remove_file(path.join(PENDING)).unwrap();
            let a = start(&path, &clock, false);
            assert_eq!(a.registry().view(None).state, state, "the old file stands");
        } else {
            // Durable but reported failed: the next process sees it waiting, out of the feed, and it dies at its end.
            let a = start(&path, &clock, false);
            assert_eq!((a.registry().view(None).state, a.registry().waiting()), (state + 1, 1));
            assert!(a.registry().snapshot().registrations.is_empty());
        }
    }
}

#[test]
fn declarations_only_go_up_and_only_under_this_root() {
    let scratch = Scratch::new();
    let clock = At::default();
    let (key, mut registry) = init(&scratch.path("phone"), clock.clone()).unwrap();
    assert_eq!(registry.view(None).declaration, [0; 32], "no declaration, so no offer can name one");
    registry.declare(&declaration(&key, 2)).unwrap();
    assert!(registry.declare(&declaration(&key, 2)).is_err());
    assert!(registry.declare(&declaration(&key, 1)).is_err());
    let (other, _) = init(&scratch.path("other"), clock.clone()).unwrap();
    assert!(registry.declare(&declaration(&other, 3)).is_err(), "another computer's root");
    registry.declare(&declaration(&key, 3)).unwrap();
    assert_eq!(registry.snapshot().generation, 2);
    assert_eq!(registry.since(0).unwrap().unwrap().len(), 2);
}

#[test]
fn a_decision_key_confirms_after_a_restart_until_its_end_and_then_the_feed_closes_it() {
    // Review 587 item 4 / defect (b): the window for the decision key is on disk, not in the process.
    for late in [false, true] {
        let scratch = Scratch::new();
        let path = scratch.path("phone");
        let clock = At::default();
        clock.0.set(NOW);
        let mut a = start(&path, &clock, true);
        let (_, _, signed) = registered(&mut a, true);
        a.confirm(&signed[0], NOW).unwrap();
        assert_eq!(a.confirm(&signed[1], NOW), Ok(Activation::Active));
        drop(a);
        let end = NOW + Limits::default().confirm_ttl;
        let now = if late { end } else { end - 1 };
        clock.0.set(now);
        let mut a = start(&path, &clock, false);
        if late {
            // Past `until`: active without decisions for good, and the feed says so.
            assert_eq!(a.confirm(&signed[2], now), Err("decision key past its end"));
            let live = &a.registry().snapshot().registrations[0];
            assert!(!live.awaiting_decision && !live.decide && live.decision.is_none() && live.decision_until == 0);
            assert!(matches!(&a.registry().since(1).unwrap().unwrap().last().unwrap().change, Change::Live(l) if !l.awaiting_decision));
        } else {
            assert_eq!(a.registry().snapshot().registrations[0].decision_until, end);
            assert_eq!(a.confirm(&signed[2], now), Ok(Activation::Decides));
            assert_eq!(a.confirm(&signed[2], now), Err("already decides"));
            assert_eq!(a.confirm(&signed[1], now), Err("already decides"));
            assert!(a.registry().snapshot().registrations[0].decide);
        }
    }
}

#[test]
fn an_acknowledgement_is_durable() {
    let scratch = Scratch::new();
    let path = scratch.path("phone");
    let clock = At::default();
    let mut a = start(&path, &clock, true);
    assert_eq!(a.registry_mut().acknowledge(1), Ok(true));
    assert_eq!(a.registry_mut().acknowledge(1), Ok(false));
    assert!(a.registry_mut().acknowledge(2).is_err(), "a generation never issued");
    drop(a);
    let a = start(&path, &clock, false);
    assert_eq!(a.registry().acknowledged(), 1, "an idle stop does not forget it");
}

/// `View::state` grows only with keys, grants, activations or the declaration. An owner's acknowledgement of the
/// feed is none of those: a pairing whose question is open while the owner acknowledges an earlier update still
/// takes the person's «yes» instead of failing with «the registry changed» and spending the offer.
#[test]
fn an_acknowledgement_during_the_question_does_not_spend_the_pairing() {
    let scratch = Scratch::new();
    let path = scratch.path("phone");
    let clock = At::default();
    clock.0.set(NOW);
    let mut a = start(&path, &clock, true);
    let (offer, pending, _attempt, _, _reveal) = asked_with_reveal(&mut a, false);
    let state = a.registry().view(None).state;
    // The owner applies generation 1 (the declaration) while the person is looking at the window.
    assert_eq!(a.registry_mut().acknowledge(1), Ok(true));
    assert_eq!(a.registry().view(None).state, state, "an acknowledgement changed no key, grant or declaration");
    assert!(a.decide(&offer, &pending.digest(), true, NOW).is_ok());
    assert_eq!(a.registry().acknowledged(), 1, "and it is kept");
}
