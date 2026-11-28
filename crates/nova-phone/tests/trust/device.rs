// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The device's pairing automaton: one signed intent per offer, the first nonce for good, a new offer after doubt.
use super::support::*;
use nova_phone::trust::*;
use std::collections::BTreeSet;

/// The durable memory of used offers; `full` makes the next write fail.
#[derive(Default)]
struct Marks { used: BTreeSet<Id>, full: bool }

impl Burnt for Marks {
    fn burn(&mut self, offer: Id) -> std::result::Result<(), BurnError> {
        if self.full { return Err(BurnError::Store); }
        if self.used.insert(offer) { Ok(()) } else { Err(BurnError::Used) }
    }
}

const NOW: u64 = 1_800_000_000;

fn keys(decision: bool) -> Keys {
    Keys { link: device_key(Role::Link).public, request: device_key(Role::Device).public, decision: decision.then(|| device_key(Role::Decision).public) }
}

fn draft(offer: &Offer, marks: &mut Marks, salt: u8) -> std::result::Result<Draft, PairError> {
    Draft::new(offer.clone(), keys(true), "iPhone Тест".into(), id(salt), NOW, marks)
}

fn attempt(offer: &Offer, marks: &mut Marks, salt: u8) -> Attempt {
    let draft = draft(offer, marks, salt).unwrap();
    let signature = raw_sign(Role::Link, &draft.preimage().unwrap());
    draft.sign(&signature).unwrap()
}

/// The authority's side of one run, by the plain functions.
fn authority(offer: &Offer, commit: &Commit, signed_intent: &[u8], nonce: u8) -> (Nonce, Opened, Vec<u8>) {
    let nonce = Nonce { commitment: commit.commitment, nonce: id(nonce) };
    let opened = open_intent(offer, commit, &nonce, signed_intent, NOW).unwrap();
    let receipt = encode(&sign(Body::Receipt(receipt_for(offer, &opened, true)))).unwrap();
    (nonce, opened, receipt)
}

#[test]
fn an_honest_run_ends_in_a_record_and_confirmations_the_authority_accepts() {
    let (offer, mut marks) = (offer(), Marks::default());
    let mut attempt = attempt(&offer, &mut marks, 31);
    let commit = attempt.commit().clone();
    let nonce = Nonce { commitment: commit.commitment, nonce: id(32) };
    let reveal = attempt.nonce(&nonce, NOW).unwrap();
    let (code, signed_intent) = (reveal.code, reveal.signed_intent.to_vec());
    let (_, opened, receipt) = authority(&offer, &commit, &signed_intent, 32);
    assert_eq!(code, opened.code, "both sides show one code");
    let paired = attempt.receipt(&receipt).unwrap().clone();
    assert_eq!((paired.root, paired.declaration), (offer.root, offer.declaration));
    assert_eq!(paired.confirmations.iter().map(|c| c.role).collect::<Vec<_>>(), [Role::Link, Role::Device, Role::Decision]);
    let mut possession = Possession::new(opened, paired.receipt_digest);
    for c in &paired.confirmations {
        let signed = paired.confirmation(c.role, &raw_sign(c.role, &c.preimage)).unwrap();
        assert_eq!(possession.confirm(&signed), Ok(c.role));
    }
    assert!(possession.decides());
    // A key signing another role's confirmation gives a document the authority refuses.
    let crossed = paired.confirmation(Role::Decision, &raw_sign(Role::Device, &paired.confirmations[2].preimage)).unwrap();
    assert_eq!(Possession::new(open_again(&offer, &commit, &nonce, &signed_intent), paired.receipt_digest).confirm(&crossed), Err("signature"));
    assert_eq!(paired.confirmation(Role::Root, &[1; 64]), Err(PairError::Input));
}

fn open_again(offer: &Offer, commit: &Commit, nonce: &Nonce, signed_intent: &[u8]) -> Opened {
    open_intent(offer, commit, nonce, signed_intent, NOW).unwrap()
}

#[test]
fn an_offer_gives_one_intent_and_one_signature() {
    let (offer, mut marks) = (offer(), Marks::default());
    let first = draft(&offer, &mut marks, 31).unwrap();
    // A second draft while the first waits for its signature, with another secret nonce or the same.
    assert_eq!(draft(&offer, &mut marks, 77).unwrap_err(), PairError::Used);
    assert_eq!(draft(&offer, &mut marks, 31).unwrap_err(), PairError::Used);
    // The same one-use id under another expiry (earlier or later) or declaration is still the same offer: the mark
    // is the id's, and it is never dropped — an unsigned `expires` cannot say when the authority forgot the offer
    // (review 572, high 1: a short end, a dropped mark, then the same id with a later end).
    for (expires, declaration) in [(offer.expires + 600, 55), (NOW + 1, 56), (u64::MAX, 57)] {
        let mut variant = offer.clone();
        (variant.expires, variant.declaration) = (expires, id(declaration));
        assert_eq!(draft(&variant, &mut marks, 31).unwrap_err(), PairError::Used);
    }
    // `sign` takes the draft by value: there is no second signature to give it (a compile-time property), and
    // after it — signed, or failed — the offer stays used.
    let signature = raw_sign(Role::Link, &first.preimage().unwrap());
    first.sign(&signature).unwrap();
    assert_eq!(draft(&offer, &mut marks, 31).unwrap_err(), PairError::Used);
}

#[test]
fn a_failed_signature_or_a_restart_costs_the_offer() {
    let (offer, mut marks) = (offer(), Marks::default());
    // A signature by another key, a mangled one, a wrong width: the draft is gone and the offer with it.
    type Spoil = fn(&[u8]) -> Vec<u8>;
    let cases: [(u8, Spoil); 3] = [
        (1, |p| raw_sign(Role::Device, p)),
        (2, |p| { let mut s = raw_sign(Role::Link, p); s[5] ^= 1; s }),
        (3, |p| raw_sign(Role::Link, p)[..63].to_vec()),
    ];
    for (n, spoil) in cases {
        let mut one = offer.clone();
        one.offer = id(n);
        let draft = draft(&one, &mut marks, 31).unwrap();
        let signature = spoil(&draft.preimage().unwrap());
        assert_eq!(draft.sign(&signature).unwrap_err(), PairError::Signature, "case {n}");
        assert_eq!(self::draft(&one, &mut marks, 31).unwrap_err(), PairError::Used, "case {n}");
    }
    // A restart in the middle: the attempt lived in memory only, the mark is durable. Nothing resumes it.
    let mut running = attempt(&offer, &mut marks, 31);
    let nonce = Nonce { commitment: running.commit().commitment, nonce: id(32) };
    running.nonce(&nonce, NOW).unwrap();
    drop(running);
    let mut after_restart = Marks { used: marks.used.clone(), full: false };
    assert_eq!(draft(&offer, &mut after_restart, 31).unwrap_err(), PairError::Used);
}

#[test]
fn nothing_is_signed_when_the_mark_cannot_be_stored_or_the_offer_is_bad() {
    let offer = offer();
    let mut marks = Marks { full: true, ..Marks::default() };
    assert_eq!(draft(&offer, &mut marks, 31).unwrap_err(), PairError::Store);
    // Refused before the offer is spent: expired, a zero secret, one key in two slots, a bad name.
    let mut marks = Marks::default();
    let refused = |r: std::result::Result<Draft, PairError>| r.unwrap_err();
    assert_eq!(refused(Draft::new(offer.clone(), keys(true), "x".into(), id(31), offer.expires, &mut marks)), PairError::Expired);
    assert_eq!(refused(Draft::new(offer.clone(), keys(true), "x".into(), [0; 32], NOW, &mut marks)), PairError::Input);
    let mut alien = offer.clone();
    alien.root = [0; 32];
    assert_eq!(refused(Draft::new(alien, keys(true), "x".into(), id(31), NOW, &mut marks)), PairError::Offer);
    let mut twice = keys(true);
    twice.decision = Some(twice.request.clone());
    assert_eq!(refused(Draft::new(offer.clone(), twice, "x".into(), id(31), NOW, &mut marks)), PairError::Input);
    assert_eq!(refused(Draft::new(offer.clone(), keys(true), String::new(), id(31), NOW, &mut marks)), PairError::Input);
    assert_eq!(refused(Draft::new(offer.clone(), keys(true), "я".repeat(33), id(31), NOW, &mut marks)), PairError::Input, "64 bytes of UTF-8 at most");
    assert!(marks.used.is_empty(), "a refused draft spends nothing");
    draft(&offer, &mut marks, 31).unwrap();
}

#[test]
fn a_resend_carries_the_same_bytes() {
    let (offer, mut marks) = (offer(), Marks::default());
    let mut attempt = attempt(&offer, &mut marks, 31);
    let commit = attempt.commit().clone();
    assert_eq!(attempt.commit(), &commit);
    let nonce = Nonce { commitment: commit.commitment, nonce: id(32) };
    let first = attempt.nonce(&nonce, NOW).unwrap();
    let (code, bytes) = (first.code, first.signed_intent.to_vec());
    assert_eq!(commitment(&bytes), commit.commitment, "the reveal is what the commitment hides");
    // The same nonce again (the reveal was lost on the way): the same code and the same signed bytes, even late.
    let again = attempt.nonce(&nonce, offer.expires + 1).unwrap();
    assert_eq!((again.code, again.signed_intent), (code, &bytes[..]));
    assert_eq!(attempt.commit(), &commit);
}

#[test]
fn the_first_nonce_stays_and_any_other_ends_the_attempt() {
    let (offer, mut marks) = (offer(), Marks::default());
    // Not a nonce of this commitment, a zero nonce, a nonce after the end: refused, and the attempt is over.
    type Bad = fn(Id, u64) -> (Nonce, u64);
    let cases: [(u8, Bad, PairError); 3] = [
        (1, |_, now| (Nonce { commitment: id(9), nonce: id(32) }, now), PairError::Nonce),
        (2, |c, now| (Nonce { commitment: c, nonce: [0; 32] }, now), PairError::Nonce),
        (3, |c, _| (Nonce { commitment: c, nonce: id(32) }, 2_000_000_000), PairError::Expired),
    ];
    for (n, bad, error) in cases {
        let mut one = offer.clone();
        one.offer = id(n);
        let mut attempt = attempt(&one, &mut marks, 31);
        let commitment = attempt.commit().commitment;
        let (nonce, now) = bad(commitment, NOW);
        assert_eq!(attempt.nonce(&nonce, now), Err(error), "case {n}");
        assert_eq!(attempt.nonce(&Nonce { commitment, nonce: id(32) }, NOW), Err(PairError::Ended), "case {n}");
        assert_eq!(attempt.receipt(&[1]).unwrap_err(), PairError::Ended, "case {n}");
    }
    let mut attempt = attempt(&offer, &mut marks, 31);
    let commitment = attempt.commit().commitment;
    let code = attempt.nonce(&Nonce { commitment, nonce: id(32) }, NOW).unwrap().code;
    assert_eq!(attempt.nonce(&Nonce { commitment, nonce: id(32) }, NOW).unwrap().code, code, "the same nonce repeats the code");
    // Another nonce after the first: refused, and nothing comes out of the attempt any more — not even the code.
    assert_eq!(attempt.nonce(&Nonce { commitment, nonce: id(33) }, NOW), Err(PairError::Nonce));
    assert_eq!(attempt.nonce(&Nonce { commitment, nonce: id(32) }, NOW), Err(PairError::Ended));
}

#[test]
fn nothing_secret_is_printable() {
    // Review 572, medium 2: a log or a crash report must not hold the signed intent before the nonce.
    let (offer, mut marks) = (offer(), Marks::default());
    let draft = draft(&offer, &mut marks, 31).unwrap();
    let preimage = draft.preimage().unwrap();
    let printed_draft = format!("{draft:?} {draft:#?}");
    let mut attempt = draft.sign(&raw_sign(Role::Link, &preimage)).unwrap();
    let printed = format!("{printed_draft} {attempt:?} {attempt:#?}");
    let commitment = attempt.commit().commitment;
    let signed = attempt.nonce(&Nonce { commitment, nonce: id(32) }, NOW).unwrap().signed_intent.to_vec();
    let printed = format!("{printed} {attempt:?}");
    let dump = |bytes: &[u8]| [format!("{bytes:?}"), hex(bytes)];
    let fragments = dump(&signed).into_iter().chain(dump(&preimage)).chain(dump(&id(31)))
        .chain([format!("{:?}", &signed[signed.len() - 64..]), "iPhone".into(), "intent".into(), "signed".into(), "nonce".into()]);
    for fragment in fragments {
        assert!(!printed.contains(&fragment), "{fragment} in {printed}");
    }
    assert!(printed.contains("Draft") && printed.contains("revealed"));
}

#[test]
fn a_relay_gets_one_comparison_per_offer() {
    // Review 570, second pass. The relay holds one fixed code at the authority (its own commitment, the authority's
    // one nonce) and wants several independent codes from the phone under the same offer. Every way to get a second
    // one is closed: a new attempt, a new signature, a new nonce.
    let (offer, mut marks) = (offer(), Marks::default());
    let mut codes = BTreeSet::new();
    let mut attempt = attempt(&offer, &mut marks, 31);
    let commitment = attempt.commit().commitment;
    for round in 0..50u8 {
        if let Ok(reveal) = attempt.nonce(&Nonce { commitment, nonce: id(100 + round) }, NOW) { codes.insert(reveal.code); }
        if let Ok(draft) = draft(&offer, &mut marks, round + 1) {
            let signature = raw_sign(Role::Link, &draft.preimage().unwrap());
            let mut next = draft.sign(&signature).unwrap();
            let commitment = next.commit().commitment;
            codes.insert(next.nonce(&Nonce { commitment, nonce: id(100 + round) }, NOW).unwrap().code);
        }
    }
    assert_eq!(codes.len(), 1, "one offer, one code shown by the phone");
}

#[test]
fn a_receipt_is_taken_once_after_the_nonce_and_only_about_this_run() {
    let (offer, mut marks) = (offer(), Marks::default());
    let mut attempt = attempt(&offer, &mut marks, 31);
    let commit = attempt.commit().clone();
    let nonce = Nonce { commitment: commit.commitment, nonce: id(32) };
    let signed_intent = attempt.nonce(&nonce, NOW).unwrap().signed_intent.to_vec();
    let (_, opened, receipt) = authority(&offer, &commit, &signed_intent, 32);
    let digest = attempt.receipt(&receipt).unwrap().receipt_digest;
    // The same receipt again is the same record; another valid receipt of this run (other grants) is refused.
    assert_eq!(attempt.receipt(&receipt).unwrap().receipt_digest, digest);
    let mut narrower = receipt_for(&offer, &opened, true);
    narrower.grants.say = false;
    let narrower = encode(&sign(Body::Receipt(narrower))).unwrap();
    assert_eq!(attempt.receipt(&narrower).unwrap_err(), PairError::Receipt);
    assert_eq!(attempt.receipt(&receipt).unwrap_err(), PairError::Ended, "a refused receipt ends the attempt");
    // A receipt before the nonce, and one of the same keys under another nonce (another transcript): each ends it.
    let mut early = self::attempt(&with_id(&offer, 1), &mut marks, 31);
    assert_eq!(early.receipt(&receipt).unwrap_err(), PairError::Receipt);
    let commitment = early.commit().commitment;
    assert_eq!(early.nonce(&Nonce { commitment, nonce: id(32) }, NOW), Err(PairError::Ended));
    let other = with_id(&offer, 2);
    let mut late = self::attempt(&other, &mut marks, 31);
    let commit = late.commit().clone();
    let signed_intent = late.nonce(&Nonce { commitment: commit.commitment, nonce: id(32) }, NOW).unwrap().signed_intent.to_vec();
    let (_, _, other_run) = authority(&other, &commit, &signed_intent, 33);
    assert_eq!(late.receipt(&other_run).unwrap_err(), PairError::Receipt);
}

fn with_id(offer: &Offer, n: u8) -> Offer {
    let mut one = offer.clone();
    one.offer = id(n);
    one
}

#[test]
fn a_high_s_signature_is_normalised_before_it_is_committed() {
    let (offer, mut marks) = (offer(), Marks::default());
    let draft = draft(&offer, &mut marks, 31).unwrap();
    let low = raw_sign(Role::Link, &draft.preimage().unwrap());
    // n − s: the other valid form of the same signature, as CryptoKit may give it.
    const ORDER: [u8; 32] = [255, 255, 255, 255, 0, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255,
        188, 230, 250, 173, 167, 23, 158, 132, 243, 185, 202, 194, 252, 99, 37, 81];
    let mut high = low.clone();
    let mut borrow = 0i16;
    for i in (0..32).rev() {
        let v = i16::from(ORDER[i]) - i16::from(low[32 + i]) - borrow;
        high[32 + i] = v.rem_euclid(256) as u8;
        borrow = i16::from(v < 0);
    }
    let mut attempt = draft.sign(&high).unwrap();
    let commitment = attempt.commit().commitment;
    let reveal = attempt.nonce(&Nonce { commitment, nonce: id(32) }, NOW).unwrap();
    assert_eq!(decode(reveal.signed_intent).unwrap().signature, low);
}
