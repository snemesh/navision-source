// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The authority against its ports going wrong (review 572): one registry shared by two processes, changes in the
//! middle of signing, restarts, writes of unknown outcome, failed activations, broken randomness, the clock going
//! back, oversized grants.
use crate::testing::*;
use crate::*;

#[test]
fn a_change_by_another_process_between_the_question_and_the_answer_signs_nothing() {
    let registry = Shared::default();
    let (mut first, mut second) = (over(registry.clone(), Key::default(), NOW), over(registry.clone(), Key::default(), NOW));
    let (offer, pending, ..) = asked(&mut first, true);
    // The other process registers a device meanwhile: the state moves under the open window.
    let (other, other_pending, ..) = asked(&mut second, false);
    second.decide(&other, &other_pending.digest(), true, NOW).unwrap();
    assert_eq!(first.decide(&offer, &pending.digest(), true, NOW), Err("the registry changed"));
    assert_eq!(first.decide(&offer, &pending.digest(), true, NOW), Err("unknown offer"), "the offer is spent");
    assert_eq!(registry.book().records.len(), 1);
}

#[test]
fn a_change_while_the_root_key_signs_loses_the_compare_and_set_and_releases_nothing() {
    // Review 572, medium 3: a revoke between the last check and the write. The signature exists in memory only.
    let registry = Shared::default();
    let racer = registry.clone();
    let key = Key { other_document: false, before: Some(Box::new(move || racer.book().state += 1)) };
    let mut a = over(registry.clone(), key, NOW);
    let (offer, pending, ..) = asked(&mut a, true);
    assert_eq!(a.decide(&offer, &pending.digest(), true, NOW), Err("the registry changed"));
    assert!(registry.book().records.is_empty());
    assert_eq!(a.again(&offer, &[], NOW), Err("no receipt for this reveal"), "no receipt is ever handed out");
}

#[test]
fn a_restart_forgets_every_offer_and_the_registry_drops_what_was_never_activated() {
    let registry = Shared::default();
    let mut a = over(registry.clone(), Key::default(), NOW);
    let (offer, pending, mut attempt, _) = asked(&mut a, true);
    let (asked_offer, asked_pending, asked_attempt, _) = asked(&mut a, true);
    let receipt = a.decide(&offer, &pending.digest(), true, NOW).unwrap();
    let paired = attempt.receipt(&receipt).unwrap().clone();
    drop(a);
    // A new process before the registration's end: no offer survives, the stored registration waits for nothing.
    let mut restarted = over(registry.clone(), Key::default(), NOW + 10);
    assert_eq!(restarted.commit(asked_attempt.commit(), NOW + 10), Err("unknown offer"));
    assert_eq!(restarted.decide(&asked_offer, &asked_pending.digest(), true, NOW + 10), Err("unknown offer"));
    let signed = confirmations(&paired);
    assert_eq!(restarted.confirm(&signed[0], NOW + 10), Err("no such registration"));
    assert_eq!(registry.book().records.len(), 1);
    assert!(registry.book().serving.is_empty());
    // Past its end the registry refuses a late activation on its own, and the next start drops the record.
    let end = NOW + Limits::default().confirm_ttl;
    registry.book().clock = end;
    let digest = paired.receipt_digest;
    assert_eq!(restarted.registry_mut().confirmed(&digest, false), Err("registration past its end"));
    drop(restarted);
    let _later = over(registry.clone(), Key::default(), end);
    assert!(registry.book().records.is_empty());
}

#[test]
fn a_write_of_unknown_outcome_is_abandoned_and_dies_at_its_end() {
    let registry = Shared::default();
    let mut a = over(registry.clone(), Key::default(), NOW);
    let (offer, pending, _, _, reveal) = asked_with_reveal(&mut a, true);
    registry.book().lost = true;
    assert_eq!(a.decide(&offer, &pending.digest(), true, NOW), Err("outcome unknown"));
    assert!(registry.book().records.is_empty(), "abandoned at once");
    assert_eq!(registry.book().abandoned.len(), 1);
    assert_eq!(a.again(&offer, &reveal, NOW), Err("no receipt for this reveal"));
}

#[test]
fn a_failed_activation_is_retried_by_the_same_confirmation_and_abandoned_at_the_end() {
    // Review 572, medium 5: possession alone is not an activation.
    let registry = Shared::default();
    let mut a = over(registry.clone(), Key::default(), NOW);
    let (offer, pending, mut attempt, _) = asked(&mut a, true);
    let paired = attempt.receipt(&a.decide(&offer, &pending.digest(), true, NOW).unwrap()).unwrap().clone();
    let signed = confirmations(&paired);
    a.confirm(&signed[0], NOW).unwrap();
    registry.book().refuse_confirm = true;
    assert_eq!(a.confirm(&signed[1], NOW), Err("store"));
    registry.book().refuse_confirm = false;
    assert_eq!(a.confirm(&signed[1], NOW + 1), Ok(Activation::Active), "the same confirmation again stores it");
    assert_eq!(registry.book().serving, [(paired.receipt_digest, false)]);
    // Review 587 item 4: once active, only the decision key's confirmation is taken; it may be repeated after a
    // failed store, and it makes the registration decide.
    assert_eq!(a.confirm(&signed[1], NOW + 2), Err("already active"));
    assert_eq!(a.confirm(&signed[0], NOW + 2), Err("already active"));
    assert_eq!(registry.book().serving.len(), 1);
    registry.book().refuse_confirm = true;
    assert_eq!(a.confirm(&signed[2], NOW + 2), Err("store"));
    registry.book().refuse_confirm = false;
    assert_eq!(a.confirm(&signed[2], NOW + 2), Ok(Activation::Decides));
    assert_eq!(registry.book().serving, [(paired.receipt_digest, false), (paired.receipt_digest, true)]);
    assert_eq!(a.confirm(&signed[2], NOW + 2), Err("already decides"), "complete: the slot is free, the registry ends it");
    // Another pairing whose activation never succeeds: abandoned when its time is up.
    let (offer, pending, mut attempt, _, reveal) = asked_with_reveal(&mut a, true);
    let paired = attempt.receipt(&a.decide(&offer, &pending.digest(), true, NOW).unwrap()).unwrap().clone();
    let signed = confirmations(&paired);
    a.confirm(&signed[0], NOW).unwrap();
    registry.book().refuse_confirm = true;
    assert!(a.confirm(&signed[1], NOW).is_err());
    // The automaton already saw NOW + 2: that is when this registration was signed.
    let end = NOW + 2 + Limits::default().confirm_ttl;
    assert!(a.again(&offer, &reveal, end - 1).is_ok());
    assert_eq!(a.again(&offer, &reveal, end), Err("no receipt for this reveal"));
    assert!(registry.book().abandoned.contains(&paired.receipt_digest));
    assert!(registry.book().records.iter().all(|r| r.registration.digest != paired.receipt_digest));
}

#[test]
fn a_finished_registration_frees_its_slot_at_once() {
    let registry = Shared::default();
    let mut a = over(registry.clone(), Key::default(), NOW);
    let (offer, pending, mut attempt, _, reveal) = asked_with_reveal(&mut a, false);
    let paired = attempt.receipt(&a.decide(&offer, &pending.digest(), true, NOW).unwrap()).unwrap().clone();
    for signed in confirmations(&paired) { a.confirm(&signed, NOW).unwrap(); }
    // No decision key: nothing more can change, so neither the receipt nor the slot is held for the rest of the time.
    assert_eq!(a.again(&offer, &reveal, NOW), Err("no receipt for this reveal"));
    for _ in 0..Limits::default().offers { a.offer(wanted(), NOW).unwrap(); }
}

#[test]
fn broken_randomness_starts_nothing_and_signs_nothing() {
    for zero in [true, false] {
        // From the first value: no offer.
        let mut a = Pairings::new(Key::default(), Shared::default(), Counter { n: 0, broken: Some((1, zero)) }, Limits::default(), NOW);
        assert!(a.offer(wanted(), NOW).is_err(), "zero: {zero}");
        // From the nonce: the commitment gets none, and the offer stays as it was.
        let mut a = Pairings::new(Key::default(), Shared::default(), Counter { n: 0, broken: Some((2, zero)) }, Limits::default(), NOW);
        let offer = a.offer(wanted(), NOW).unwrap();
        let attempt = phone(&offer, &mut Marks::default(), true);
        assert!(a.commit(attempt.commit(), NOW).is_err(), "zero: {zero}");
        // From the registration's epoch: the answer signs nothing and the offer is spent.
        let registry = Shared::default();
        let mut a = Pairings::new(Key::default(), registry.clone(), Counter { n: 0, broken: Some((4, zero)) }, Limits::default(), NOW);
        let (offer, pending, ..) = asked(&mut a, true);
        assert!(a.decide(&offer, &pending.digest(), true, NOW).is_err(), "zero: {zero}");
        assert!(registry.book().records.is_empty());
        assert_eq!(a.decide(&offer, &pending.digest(), true, NOW), Err("unknown offer"));
    }
}

#[test]
fn the_clock_going_back_revives_nothing() {
    let mut a = authority();
    let (offer, pending, ..) = asked(&mut a, true);
    // Another call already saw the end of the offer; an answer stamped earlier counts as that moment.
    let _ = a.offer(wanted(), NOW + Limits::default().offer_ttl);
    assert_eq!(a.decide(&offer, &pending.digest(), true, NOW), Err("unknown offer"));
    assert!(a.registry().book().records.is_empty());
}

#[test]
fn grants_are_bounded_before_an_offer_exists() {
    let mut a = authority();
    let many = Wanted { projects: (0..129).map(|n| format!("p{n:03}")).collect(), ..wanted() };
    let bad = [many, Wanted { projects: vec![String::new()], ..wanted() }, Wanted { projects: vec!["a\nb".into()], ..wanted() },
        Wanted { projects: vec!["x".repeat(97)], ..wanted() }, Wanted { projects: vec!["b".into(), "a".into()], ..wanted() },
        Wanted { projects: vec!["a".into(), "a".into()], ..wanted() }];
    for wanted in bad { assert_eq!(a.offer(wanted, NOW), Err("projects not valid")); }
    let limit = Wanted { projects: (0..128).map(|n| format!("{n:03}{}", "x".repeat(93))).collect(), ..wanted() };
    a.offer(limit, NOW).unwrap();
}
