// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Both pairing automata against each other — the authority here, the device from `nova-phone` — and every way the
//! authority must refuse within one process. Registry races, restarts and broken ports: `recovery_tests`.
//! The approval is a plain call: the polkit window is P7's.
use crate::testing::*;
use crate::*;
use nova_phone::trust::*;
use std::collections::BTreeSet;

#[test]
fn an_honest_pairing_of_both_automata_ends_registered_and_serving() {
    let mut a = authority();
    let (offer, pending, mut attempt, code) = asked(&mut a, true);
    assert_eq!(pending.code, code, "the window and the phone show one code");
    assert_eq!((pending.name.as_str(), pending.replaces, pending.grants.revision), ("iPhone Тест", false, 1));
    assert!(pending.grants.decide && pending.decision.is_some());
    let receipt = a.decide(&offer, &pending.digest(), true, NOW + 20).unwrap();
    let paired = attempt.receipt(&receipt).unwrap().clone();
    assert!(pending.covers(&paired.receipt), "signed is what was shown");
    assert_eq!(a.registry().book().records.len(), 1);
    assert!(a.registry().book().serving.is_empty(), "nothing serves before the keys confirm");
    let signed = confirmations(&paired);
    assert_eq!(a.confirm(&signed[0], NOW + 21), Ok(Activation::Waiting));
    assert_eq!(a.confirm(&signed[1], NOW + 21), Ok(Activation::Active));
    assert_eq!(a.confirm(&signed[2], NOW + 22), Ok(Activation::Decides));
    assert_eq!(a.registry().book().serving, [(paired.receipt_digest, false), (paired.receipt_digest, true)]);
    assert!(a.registry().book().abandoned.is_empty());
}

#[test]
fn an_offer_takes_one_commitment_and_a_commitment_one_nonce() {
    let mut a = authority();
    let offer = a.offer(wanted(), NOW).unwrap();
    let digest = offer.digest().unwrap();
    assert_eq!(a.reveal(&digest, &[1], NOW), Err("a reveal before the commitment"));
    let mut attempt = phone(&offer, &mut Marks::default(), true);
    let nonce = a.commit(attempt.commit(), NOW).unwrap();
    // The commitment again (the nonce was lost on the way): the same nonce, never a fresh one.
    assert_eq!(a.commit(attempt.commit(), NOW + 1).unwrap(), nonce);
    // Another commitment for the same offer: refused, and the first keeps its nonce.
    let other = Commit { offer: digest, commitment: id(99) };
    assert_eq!(a.commit(&other, NOW), Err("a second commitment"));
    assert_eq!(a.commit(attempt.commit(), NOW).unwrap(), nonce);
    // Only the committed bytes open it; a wrong reveal changes nothing, the right one still works after it.
    let signed_intent = attempt.nonce(&nonce, NOW).unwrap().signed_intent.to_vec();
    let mut wrong = signed_intent.clone();
    *wrong.last_mut().unwrap() ^= 1;
    assert!(a.reveal(&digest, &wrong, NOW).is_err());
    let pending = a.reveal(&digest, &signed_intent, NOW).unwrap();
    // The reveal again gives the same object; the nonce stays the same while it is asked about and after.
    assert_eq!(a.reveal(&digest, &signed_intent, NOW + 2).unwrap(), pending);
    assert_eq!(a.commit(attempt.commit(), NOW).unwrap(), nonce);
    assert_eq!(a.commit(&other, NOW), Err("a second commitment"));
    a.decide(&digest, &pending.digest(), true, NOW).unwrap();
    assert_eq!(a.commit(attempt.commit(), NOW).unwrap(), nonce);
    assert_eq!(a.reveal(&digest, &signed_intent, NOW), Err("already answered"));
}

#[test]
fn a_relay_in_the_middle_gets_one_blind_guess() {
    // Review 570, second pass, whole sequence. The relay takes the authority's one commitment slot with its own
    // keys and hands the phone a nonce of its choosing.
    let mut a = authority();
    let offer = a.offer(wanted(), NOW).unwrap();
    let digest = offer.digest().unwrap();
    let relay_intent = {
        let mut i = intent(&offer, true);
        i.name = "iPhone Тест".into();
        i.nonce = id(201);
        encode(&sign(Body::PairIntent(i))).unwrap()
    };
    let relay_commit = Commit { offer: digest, commitment: commitment(&relay_intent) };
    a.commit(&relay_commit, NOW).unwrap();
    let relay_pending = a.reveal(&digest, &relay_intent, NOW).unwrap();
    // The phone's own commitment cannot reach the authority any more …
    let mut marks = Marks::default();
    let mut attempt = phone(&offer, &mut marks, true);
    assert_eq!(a.commit(attempt.commit(), NOW), Err("a second commitment"));
    // … and the phone shows one code for this offer, whatever the relay sends next.
    let commitment = attempt.commit().commitment;
    let first = attempt.nonce(&Nonce { commitment, nonce: id(210) }, NOW).unwrap();
    let (shown, phone_intent) = (first.code, first.signed_intent.to_vec());
    assert_eq!(attempt.nonce(&Nonce { commitment, nonce: id(210) }, NOW).unwrap().code, shown, "a resend repeats the code");
    assert_eq!(attempt.nonce(&Nonce { commitment, nonce: id(211) }, NOW), Err(PairError::Nonce));
    for n in 212..230 { assert_eq!(attempt.nonce(&Nonce { commitment, nonce: id(n) }, NOW), Err(PairError::Ended)); }
    let keys = Keys { link: device_key(Role::Link).public, request: device_key(Role::Device).public, decision: None };
    assert_eq!(Draft::new(offer.clone(), keys, "iPhone Тест".into(), id(202), NOW, &mut marks).unwrap_err(), PairError::Used);
    // The two sides hold different transcripts: the window's code is the relay's run, not the phone's.
    let phones = transcript(&offer, &Nonce { commitment, nonce: id(210) }, &phone_intent).unwrap();
    assert_ne!(relay_pending.transcript, phones);
    // The person sees two different codes and answers «no»: the offer is spent for the relay too.
    assert_eq!(a.decide(&digest, &relay_pending.digest(), false, NOW), Err("refused by the person"));
    assert_eq!(a.decide(&digest, &relay_pending.digest(), true, NOW), Err("unknown offer"));
    assert_eq!(a.commit(&relay_commit, NOW), Err("unknown offer"));
    assert!(a.registry().book().records.is_empty());
}

#[test]
fn only_a_yes_about_the_object_shown_signs_and_only_once() {
    // Review 569, blocker 1: «shown A — signed B».
    type Spoil = fn(&mut Authority, &mut Pending, &mut u64, &mut bool);
    let cases: [(&str, Spoil, &str); 8] = [
        ("no", |_, _, _, yes| *yes = false, "refused by the person"),
        ("other grants than shown", |_, p, _, _| p.grants.projects.push("gamma".into()), "the answer is about another object"),
        ("other code than shown", |_, p, _, _| p.code = (p.code + 1) % 1_000_000, "the answer is about another object"),
        ("other device name than shown", |_, p, _, _| p.name = "Чужой".into(), "the answer is about another object"),
        ("answered after the end", |_, p, now, _| *now = p.expires, "offer expired"),
        ("the registry changed while the window was open", |a, _, _, _| a.registry().book().state += 1, "the registry changed"),
        ("the declaration changed while the window was open", |a, _, _, _| {
            let mut book = a.registry().book();
            book.declaration += 1;
            book.state += 1;
        }, "the registry changed"),
        ("the store failed", |a, _, _, _| a.registry().book().full = true, "store"),
    ];
    for (name, spoil, reason) in cases {
        let mut a = authority();
        let (offer, pending, _attempt, _) = asked(&mut a, true);
        let (mut shown, mut now, mut yes) = (pending.clone(), NOW + 5, true);
        spoil(&mut a, &mut shown, &mut now, &mut yes);
        assert_eq!(a.decide(&offer, &shown.digest(), yes, now), Err(reason), "{name}");
        // The offer is spent: the right answer afterwards signs nothing.
        a.registry().book().full = false;
        assert_eq!(a.decide(&offer, &pending.digest(), true, NOW + 6), Err("unknown offer"), "{name}");
        assert!(a.registry().book().records.is_empty() && a.registry().book().serving.is_empty(), "{name}");
    }
    // An answer about another pairing's object: each offer answers only its own.
    let mut a = authority();
    let (first, first_pending, _, _, first_reveal) = asked_with_reveal(&mut a, true);
    let (second, second_pending, _, _, second_reveal) = asked_with_reveal(&mut a, false);
    assert_eq!(a.decide(&first, &second_pending.digest(), true, NOW), Err("the answer is about another object"));
    // A «yes» signs once: the second answer finds nothing asked and does not disturb the registration.
    let receipt = a.decide(&second, &second_pending.digest(), true, NOW).unwrap();
    assert_eq!(a.decide(&second, &second_pending.digest(), true, NOW), Err("nothing was asked"));
    assert_eq!(a.again(&second, &second_reveal, NOW).unwrap(), receipt, "the stored bytes for the same reveal");
    assert_eq!(a.registry().book().records.len(), 1);
    // Review 587 item 3: other bytes, or a reveal of another offer, get nothing.
    let mut other = second_reveal.clone();
    *other.last_mut().unwrap() ^= 1;
    assert_eq!(a.again(&second, &other, NOW), Err("no receipt for this reveal"));
    assert_eq!(a.again(&second, &first_reveal, NOW), Err("no receipt for this reveal"));
    assert_eq!(a.again(&first, &first_reveal, NOW), Err("no receipt for this reveal"), "not registered");
    let _ = first_pending;
}

#[test]
fn nothing_is_signed_without_a_question() {
    let mut a = authority();
    let offer = a.offer(wanted(), NOW).unwrap();
    let digest = offer.digest().unwrap();
    assert_eq!(a.decide(&digest, &id(1), true, NOW), Err("nothing was asked"));
    let attempt = phone(&offer, &mut Marks::default(), true);
    a.commit(attempt.commit(), NOW).unwrap();
    assert_eq!(a.decide(&digest, &id(1), true, NOW), Err("nothing was asked"));
    assert_eq!(a.decide(&id(7), &id(1), true, NOW), Err("unknown offer"));
    assert!(a.registry().book().records.is_empty());
}

#[test]
fn the_key_port_cannot_sign_another_receipt_than_the_one_shown() {
    let mut a = over(Shared::default(), Key { other_document: true, before: None }, NOW);
    let (offer, pending, ..) = asked(&mut a, true);
    assert_eq!(a.decide(&offer, &pending.digest(), true, NOW), Err("the key signed another document"));
    assert!(a.registry().book().records.is_empty());
}

#[test]
fn a_pairing_in_progress_says_when_it_ends_by_itself() {
    let mut a = authority();
    assert_eq!(a.open_until(NOW), None, "nothing offered");
    let offer = a.offer(wanted(), NOW).unwrap();
    assert_eq!(a.open_until(NOW + 1), Some(offer.expires));
    assert_eq!(a.open_until(offer.expires), None, "the offer ended");
}

/// #1887: every press of «Подключить телефон» held a slot for five minutes, so the fifth was refused «too many
/// offers» with four QRs nobody had scanned. The newest QR is the one on the screen: it takes the earlier ones' place.
#[test]
fn a_new_offer_takes_the_place_of_the_ones_no_device_answered() {
    let mut a = authority();
    let limits = Limits::default();
    let offers: Vec<Offer> = (0..3 * limits.offers as u64).map(|press| a.offer(wanted(), NOW + press).expect("a press always gets its QR")).collect();
    assert_eq!(offers.iter().map(|o| o.offer).collect::<BTreeSet<_>>().len(), offers.len(), "each offer has its own id");
    assert_eq!(a.frees_at(), None, "nothing is under way");
    // Only the last one is taken: a QR that left the screen pairs nobody.
    let (last, earlier) = offers.split_last().unwrap();
    for offer in earlier {
        assert_eq!(a.commit(phone(offer, &mut Marks::default(), true).commit(), NOW + 20), Err("unknown offer"));
    }
    a.commit(phone(last, &mut Marks::default(), true).commit(), NOW + 20).expect("the QR on the screen is good");
}

/// The budget stands for what cannot be taken back: an offer a device answered holds its place to its end whatever
/// is pressed, and a full house refuses a new one — saying when the first of them ends.
#[test]
fn pairings_under_way_are_few_are_never_replaced_and_end() {
    let mut a = authority();
    let limits = Limits::default();
    let mut held = Vec::new();
    for n in 0..limits.offers as u64 {
        let offer = a.offer(wanted(), NOW + n).unwrap();
        let attempt = phone(&offer, &mut Marks::default(), true);
        let nonce = a.commit(attempt.commit(), NOW + n).unwrap();
        held.push((attempt, nonce));
    }
    assert_eq!(a.offer(wanted(), NOW + 10), Err("too many offers"));
    assert_eq!(a.frees_at(), Some(NOW + limits.offer_ttl), "the first of them ends first");
    // The refusal took nothing away: each device still gets its own nonce.
    for (attempt, nonce) in &held { assert_eq!(a.commit(attempt.commit(), NOW + 11).as_ref(), Ok(nonce)); }
    // An expired one frees its place and answers nothing.
    a.offer(wanted(), NOW + limits.offer_ttl).unwrap();
    assert_eq!(a.commit(held[0].0.commit(), NOW + limits.offer_ttl), Err("unknown offer"));
    assert_eq!(a.frees_at(), Some(NOW + 1 + limits.offer_ttl));
    // A refused offer leaves the QR on the screen as good as it was.
    let shown = a.offer(wanted(), NOW + limits.offer_ttl).unwrap();
    let mut unsorted = wanted();
    unsorted.projects.reverse();
    assert_eq!(a.offer(unsorted, NOW + limits.offer_ttl), Err("projects not valid"));
    a.commit(phone(&shown, &mut Marks::default(), true).commit(), NOW + limits.offer_ttl).expect("still taken");
    assert_eq!(a.offer(wanted(), NOW + limits.offer_ttl), Err("too many offers"), "and the house is full again");
}

#[test]
fn a_registration_that_is_not_confirmed_in_time_is_dropped() {
    let mut a = authority();
    let (offer, pending, mut attempt, _) = asked(&mut a, true);
    let receipt = a.decide(&offer, &pending.digest(), true, NOW).unwrap();
    let paired = attempt.receipt(&receipt).unwrap().clone();
    let signed = confirmations(&paired);
    assert_eq!(a.confirm(&signed[0], NOW + 1), Ok(Activation::Waiting));
    // A confirmation of another receipt, and a document that is not a confirmation.
    let foreign = encode(&sign(Body::RequestKey { receipt: id(77) })).unwrap();
    assert_eq!(a.confirm(&foreign, NOW + 1), Err("no such registration"));
    assert_eq!(a.confirm(&receipt, NOW + 1), Err("not a confirmation"));
    let late = NOW + Limits::default().confirm_ttl;
    assert_eq!(a.confirm(&signed[1], late), Err("no such registration"));
    assert_eq!(a.registry().book().abandoned, [paired.receipt_digest]);
    assert!(a.registry().book().serving.is_empty());
    assert_eq!(a.again(&offer, &[], late), Err("no receipt for this reveal"));
}

#[test]
fn a_device_without_a_decision_key_is_never_granted_decisions() {
    let mut a = authority();
    let (offer, pending, mut attempt, _) = asked(&mut a, false);
    assert!(pending.decision.is_none() && !pending.grants.decide, "the window shows what will be signed, not what was wished");
    let receipt = a.decide(&offer, &pending.digest(), true, NOW).unwrap();
    let paired = attempt.receipt(&receipt).unwrap().clone();
    assert!(!paired.receipt.grants.decide);
    let signed = confirmations(&paired);
    assert_eq!(signed.len(), 2);
    a.confirm(&signed[0], NOW).unwrap();
    assert_eq!(a.confirm(&signed[1], NOW), Ok(Activation::Active));
    assert_eq!(a.registry().book().serving, [(paired.receipt_digest, false)]);
    // Served and complete: the end of the confirmation window abandons nothing.
    assert!(a.again(&offer, &[], NOW + Limits::default().confirm_ttl).is_err());
    assert!(a.registry().book().abandoned.is_empty());
}

#[test]
fn a_known_device_keeps_its_identity_and_never_loses_its_decision_key() {
    // First registration, with a decision key.
    let mut a = authority();
    let (offer, pending, ..) = asked(&mut a, true);
    a.decide(&offer, &pending.digest(), true, NOW).unwrap();
    let first = a.registry().book().records[0].registration.clone();
    a.registry().book().known = Some(Known { device: first.receipt.device, revision: first.receipt.grants.revision, keys: first.keys.clone() });
    // The same device again: the window says it replaces, the device id stays, the grant revision grows.
    let (offer, pending, ..) = asked(&mut a, true);
    assert!(pending.replaces);
    assert_eq!((pending.device, pending.grants.revision), (first.receipt.device, 2));
    a.decide(&offer, &pending.digest(), true, NOW).unwrap();
    // Without its decision key: refused before any question, and the offer is spent.
    let offer = a.offer(wanted(), NOW).unwrap();
    let digest = offer.digest().unwrap();
    let mut attempt = phone(&offer, &mut Marks::default(), false);
    let nonce = a.commit(attempt.commit(), NOW).unwrap();
    let signed_intent = attempt.nonce(&nonce, NOW).unwrap().signed_intent.to_vec();
    assert_eq!(a.reveal(&digest, &signed_intent, NOW), Err("rebind drops the decision key"));
    assert_eq!(a.reveal(&digest, &signed_intent, NOW), Err("unknown offer"));
    assert_eq!(a.registry().book().records.len(), 2);
}

#[test]
fn decisions_not_asked_for_are_never_granted_even_with_a_decision_key() {
    let mut a = authority();
    let offer = a.offer(Wanted { decide: false, ..wanted() }, NOW).unwrap();
    let digest = offer.digest().unwrap();
    let mut attempt = phone(&offer, &mut Marks::default(), true);
    let nonce = a.commit(attempt.commit(), NOW).unwrap();
    let reveal = attempt.nonce(&nonce, NOW).unwrap();
    let pending = a.reveal(&digest, reveal.signed_intent, NOW).unwrap();
    assert!(pending.decision.is_some() && !pending.grants.decide, "the key alone grants nothing: the person did not choose it");
    let receipt = a.decide(&digest, &pending.digest(), true, NOW).unwrap();
    assert!(!attempt.receipt(&receipt).unwrap().receipt.grants.decide);
}

#[test]
fn chosen_decisions_wait_for_the_persons_yes() {
    let mut a = authority();
    let (offer, pending, _, _) = asked(&mut a, true);
    assert!(pending.grants.decide, "chosen, with the key: the window asks about it");
    assert_eq!(a.decide(&offer, &pending.digest(), false, NOW), Err("refused by the person"));
    assert!(a.registry().book().records.is_empty(), "a refusal registers nothing");
}
