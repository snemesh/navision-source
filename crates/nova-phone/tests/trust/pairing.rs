// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pairing of both sides end to end, and every way it must refuse.
use super::support::*;
use nova_phone::trust::*;

fn confirm(role: Role, receipt: Id) -> Vec<u8> {
    encode(&sign(match role {
        Role::Link => Body::PairConfirm { receipt },
        Role::Device => Body::RequestKey { receipt },
        _ => Body::DecisionKey { receipt },
    })).unwrap()
}

#[test]
fn an_honest_pairing_ends_active_and_both_sides_show_one_code() {
    let p = pairing(true);
    // Device side: its own view of the transcript and the code.
    let device_transcript = transcript(&p.offer, &p.nonce, &p.signed_intent).unwrap();
    assert_eq!(code(&device_transcript), p.opened.code);
    let (receipt, digest) = check_receipt(&p.offer, &device_transcript, &p.opened.intent, &p.receipt).unwrap();
    assert!(receipt.grants.decide && digest == p.receipt_digest);
    // Authority side: nothing is active until the keys prove themselves.
    let mut possession = Possession::new(p.opened.clone(), digest);
    assert_eq!(possession.confirm(&confirm(Role::Link, digest)), Ok(Role::Link));
    assert!(!possession.active());
    assert_eq!(possession.confirm(&confirm(Role::Device, digest)), Ok(Role::Device));
    assert!(possession.active() && !possession.decides());
    assert_eq!(possession.confirm(&confirm(Role::Decision, digest)), Ok(Role::Decision));
    assert!(possession.decides());
}

#[test]
fn a_device_without_a_decision_key_pairs_and_never_decides() {
    let p = pairing(false);
    let (receipt, digest) = check_receipt(&p.offer, &p.opened.transcript, &p.opened.intent, &p.receipt).unwrap();
    assert!(receipt.decision.is_none() && !receipt.grants.decide);
    let mut possession = Possession::new(p.opened.clone(), digest);
    possession.confirm(&confirm(Role::Link, digest)).unwrap();
    possession.confirm(&confirm(Role::Device, digest)).unwrap();
    assert_eq!(possession.confirm(&confirm(Role::Decision, digest)), Err("no decision key registered"));
    assert!(possession.active() && !possession.decides());
    // The root cannot grant decisions to a registration without that key: the document itself is invalid.
    let mut granted = receipt_for(&p.offer, &p.opened, false);
    granted.grants.decide = true;
    assert_eq!(preimage(&Body::Receipt(granted), id(1)), Err("typed semantics"));
}

#[test]
fn the_authority_refuses_what_does_not_match_its_offer_commitment_or_nonce() {
    let p = pairing(true);
    let open = |offer: &Offer, commit: &Commit, nonce: &Nonce, intent: &[u8], now| open_intent(offer, commit, nonce, intent, now);
    assert!(open(&p.offer, &p.commit, &p.nonce, &p.signed_intent, p.offer.expires).is_err(), "expired");
    let mut other = p.offer.clone();
    other.offer = id(99);
    assert!(open(&other, &p.commit, &p.nonce, &p.signed_intent, 1).is_err(), "another offer");
    let mut nonce = p.nonce.clone();
    nonce.commitment = id(98);
    assert!(open(&p.offer, &p.commit, &nonce, &p.signed_intent, 1).is_err(), "a nonce for another commitment");
    // An intent swapped after the commitment: other keys cannot be revealed under it.
    let mut swapped = intent(&p.offer, true);
    swapped.name = "Чужой".into();
    let swapped = encode(&sign(Body::PairIntent(swapped))).unwrap();
    assert_eq!(open(&p.offer, &p.commit, &p.nonce, &swapped, 1), Err("pairing mismatch"));
    // An intent signed by a key other than the link key it names.
    let mut forged = decode(&p.signed_intent).unwrap();
    forged.signature = raw_sign(Role::Device, &preimage(&forged.body, forged.key).unwrap());
    let forged = encode(&forged).unwrap();
    let commit = Commit { offer: p.commit.offer, commitment: commitment(&forged) };
    let nonce = Nonce { commitment: commit.commitment, nonce: id(32) };
    assert_eq!(open(&p.offer, &commit, &nonce, &forged, 1), Err("signature"));
    // Another nonce is another code: a relay cannot keep the code while changing the run.
    let mut renonced = p.nonce.clone();
    renonced.nonce = id(33);
    assert_ne!(open(&p.offer, &p.commit, &renonced, &p.signed_intent, 1).unwrap().code, p.opened.code);
}

#[test]
fn the_device_refuses_a_receipt_about_other_keys_another_pairing_or_another_root() {
    let p = pairing(true);
    let check = |receipt: Receipt| {
        let bytes = encode(&sign(Body::Receipt(receipt))).unwrap();
        check_receipt(&p.offer, &p.opened.transcript, &p.opened.intent, &bytes)
    };
    let good = receipt_for(&p.offer, &p.opened, true);
    assert!(check(good.clone()).is_ok());
    type Change = fn(&mut Receipt);
    let cases: [(&str, Change); 6] = [
        ("transcript", |r| r.transcript = id(77)),
        ("declaration", |r| r.declaration = id(77)),
        ("computer", |r| r.computer = id(77)),
        ("request key", |r| r.request = id(77)),
        ("link key", |r| r.link = id(77)),
        ("decision key in the request slot", |r| std::mem::swap(&mut r.request, r.decision.as_mut().unwrap())),
    ];
    for (name, change) in cases {
        let mut receipt = good.clone();
        change(&mut receipt);
        assert_eq!(check(receipt).unwrap_err(), "pairing mismatch", "{name}");
    }
    let mut dropped = good.clone();
    dropped.decision = None;
    dropped.grants.decide = false;
    assert_eq!(check(dropped).unwrap_err(), "pairing mismatch", "a registered decision key cannot be dropped silently");
    // The same receipt under another scanned root.
    let mut offer = p.offer.clone();
    offer.root = [9; 32];
    assert!(check_receipt(&offer, &p.opened.transcript, &p.opened.intent, &p.receipt).is_err());
}

#[test]
fn a_signature_never_crosses_roles() {
    let p = pairing(true);
    let digest = p.receipt_digest;
    // The request key cannot stand in for the decision key, and the reverse; nor the link key for either.
    for (signer, purpose) in [(Role::Device, Role::Decision), (Role::Decision, Role::Device), (Role::Link, Role::Device), (Role::Link, Role::Decision),
        (Role::Device, Role::Link)] {
        let body = match purpose { Role::Link => Body::PairConfirm { receipt: digest }, Role::Device => Body::RequestKey { receipt: digest },
            _ => Body::DecisionKey { receipt: digest } };
        // Signed by `signer` under its own key id …
        let own = device_key(signer).id();
        let stolen = Signed { key: own, signature: raw_sign(signer, &preimage(&body, own).unwrap()), body: body.clone() };
        assert!(Possession::new(p.opened.clone(), digest).confirm(&encode(&stolen).unwrap()).is_err(), "{signer:?} as {purpose:?}, own id");
        // … or under the id of the key the purpose expects.
        let named = device_key(purpose).id();
        let stolen = Signed { key: named, signature: raw_sign(signer, &preimage(&body, named).unwrap()), body };
        assert_eq!(Possession::new(p.opened.clone(), digest).confirm(&encode(&stolen).unwrap()), Err("signature"), "{signer:?} as {purpose:?}");
    }
    // One public key registered in two slots is refused as a document.
    let mut twice = intent(&p.offer, true);
    twice.decision = Some(twice.request.clone());
    assert_eq!(preimage(&Body::PairIntent(twice), id(1)), Err("typed semantics"));
    // A confirmation of another receipt.
    assert_eq!(check_confirm(&id(5), &device_key(Role::Link), &confirm(Role::Link, digest)), Err("not a confirmation of this receipt"));
    // A role byte that does not belong to the purpose is refused at decoding, even with a valid signature over it.
    let good = confirm(Role::Device, digest);
    let at = MAGIC.len() + 2;
    let mut bytes = good[..good.len() - 64].to_vec();
    bytes[at] = 5; // Decision
    let mut forged = bytes.clone();
    forged.extend(raw_sign(Role::Decision, &bytes));
    assert_eq!(decode(&forged), Err("purpose role/algorithm"));
}

#[test]
fn a_declaration_moves_forward_only_and_never_forks() {
    let (first, second) = (encode(&declaration(1)).unwrap(), encode(&declaration(2)).unwrap());
    let (_, seen1) = accept_declaration(&root(), &first, None).unwrap();
    assert_eq!(accept_declaration(&root(), &first, Some(&seen1)).unwrap().1, seen1, "the same one again");
    let (d2, seen2) = accept_declaration(&root(), &second, Some(&seen1)).unwrap();
    assert_eq!(d2.generation, 2);
    assert_eq!(accept_declaration(&root(), &first, Some(&seen2)), Err("stale declaration"));
    let mut fork = declaration(2);
    let Body::Declaration(d) = &mut fork.body else { unreachable!() };
    d.response = [22; 32];
    let fork = encode(&sign(fork.body)).unwrap();
    assert_eq!(accept_declaration(&root(), &fork, Some(&seen2)), Err("declaration fork"));
    assert!(accept_declaration(&[9; 32], &first, None).is_err(), "another root");
    // A declaration naming another computer than its signer.
    let mut alien = declaration(3);
    let Body::Declaration(d) = &mut alien.body else { unreachable!() };
    d.computer = id(66);
    assert_eq!(accept_declaration(&root(), &encode(&sign(alien.body)).unwrap(), None), Err("pairing mismatch"));
}

#[test]
fn unsigned_steps_are_canonical_and_bounded() {
    let p = pairing(true);
    let offer = p.offer.encode().unwrap();
    assert_eq!(Offer::decode(&offer).unwrap(), p.offer);
    assert_eq!(Commit::decode(&p.commit.encode().unwrap()).unwrap(), p.commit);
    assert_eq!(Nonce::decode(&p.nonce.encode().unwrap()).unwrap(), p.nonce);
    let mut long = offer.clone();
    long.push(0);
    assert_eq!(Offer::decode(&long), Err("trailing bytes"));
    assert_eq!(Offer::decode(&offer[..offer.len() - 1]), Err("truncated"));
    let mut zero = p.offer.clone();
    zero.offer = [0; 32];
    assert!(zero.encode().is_err() && zero.digest().is_err());
}

#[test]
fn a_rebind_never_lowers_the_kind_of_a_key() {
    let (with, without) = (pairing(true), pairing(false));
    assert_eq!(check_rebind(&with.opened, &with.opened), Ok(()));
    assert_eq!(check_rebind(&without.opened, &with.opened), Ok(()), "gaining a decision key is not a downgrade");
    assert_eq!(check_rebind(&with.opened, &without.opened), Err("rebind drops the decision key"));
    // The old decision key offered again as the request key: the person-gated key would sign ordinary requests' role.
    let mut moved = with.opened.clone();
    moved.request.public = with.opened.decision.as_ref().unwrap().public.clone();
    moved.decision.as_mut().unwrap().public = with.opened.request.public.clone();
    assert_eq!(check_rebind(&with.opened, &moved), Err("rebind moves a key into another role"));
}

#[test]
fn confirmations_of_two_registrations_never_add_up() {
    // Review 570, medium 3: the link key of one registration and the request key of another activate nothing.
    let (a, b) = (pairing(true), pairing(true));
    assert_ne!(a.receipt_digest, b.receipt_digest);
    let mut possession = Possession::new(a.opened.clone(), a.receipt_digest);
    possession.confirm(&confirm(Role::Link, a.receipt_digest)).unwrap();
    assert_eq!(possession.confirm(&confirm(Role::Device, b.receipt_digest)), Err("not a confirmation of this receipt"));
    assert_eq!(possession.confirm(&confirm(Role::Decision, b.receipt_digest)), Err("not a confirmation of this receipt"));
    assert!(!possession.active() && !possession.decides());
}

#[test]
fn the_code_cannot_be_known_before_the_reveal() {
    // Review 570, high 1: a relay that holds the device's commitment and chooses the nonce handed to the device must
    // not be able to compute the device's code. Two intents with the same public fields and different secret nonces
    // give different codes under the same offer and the same nonce value …
    let offer = offer();
    let reveal = |salt: u8| {
        let mut i = intent(&offer, true);
        i.nonce = id(salt);
        encode(&sign(Body::PairIntent(i))).unwrap()
    };
    let (first, second) = (reveal(31), reveal(77));
    let code_of = |signed: &[u8]| {
        let nonce = Nonce { commitment: commitment(signed), nonce: id(32) };
        code(&transcript(&offer, &nonce, signed).unwrap())
    };
    assert_ne!(code_of(&first), code_of(&second));
    // … and the transcript is not a function of the commitment: it needs the revealed bytes, and exactly those.
    let nonce = Nonce { commitment: commitment(&first), nonce: id(32) };
    assert_eq!(transcript(&offer, &nonce, &second), Err("pairing mismatch"));
    // The reviewer's search (a nonce for the device that reproduces the authority's code) needs the device's code as
    // a function of public values. With the published commitment and offer only, every candidate formula of the
    // old transcript gives another value than the real one.
    let old = |n: &Nonce| {
        let mut raw = b"NAVISION-CONNECT-PAIR-TRANSCRIPT\0".to_vec();
        raw.extend(offer.digest().unwrap());
        raw.extend(n.commitment);
        raw.extend(n.nonce);
        digest(&raw)
    };
    assert_ne!(old(&nonce), transcript(&offer, &nonce, &first).unwrap());
}
