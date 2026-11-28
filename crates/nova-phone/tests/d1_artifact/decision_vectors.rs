// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Profile «Decisions» (tags 18, 19, purpose 8): retained vectors in their own file, the role of the decision
//! proof and the binding of a receipt to the exact card and answer.
use super::*;
use serde_json::json;

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/d1_artifact/decision_vectors.json");

pub fn card(kind: CardKind) -> Card {
    let approval = kind == CardKind::Approval;
    let mut target = target();
    target.session = match kind { CardKind::Approval => 7, CardKind::Question => 8, CardKind::ArchiveAsk => 9, CardKind::Questions => 10 };
    Card {
        target,
        kind,
        item: "item-1".into(),
        revision: 4,
        prompt: "Разрешить команду?".into(),
        tool: approval.then(|| "Bash".into()),
        input: match kind {
            CardKind::Approval => Some("cargo test -p nova-phone".into()),
            CardKind::Questions => Some(r#"[{"question":"Формат?","header":"","multi":false,"options":["PDF","PNG"]},{"question":"Куда?","header":"","multi":false,"options":[]}]"#.into()),
            _ => None,
        },
        options: if kind == CardKind::Question { vec!["PDF".into(), "PNG".into()] } else { vec![] },
    }
}

fn decide(card: &Card, answer: Answer) -> Intent {
    Intent::Decide { target: card.target.clone(), card: card.digest().unwrap(), answer, message: [13; 16] }
}

fn proof(card: &Card, answer: &Answer) -> Payload {
    let digest = card.digest().unwrap();
    Payload::DecisionProof { challenge: id(14), card: digest, answer: answer.digest(&digest).unwrap() }
}

fn cards() -> Vec<Card> { vec![card(CardKind::Approval), card(CardKind::Question), card(CardKind::ArchiveAsk), card(CardKind::Questions)] }

fn decision_documents() -> Vec<Document> {
    let (approval, question) = (card(CardKind::Approval), card(CardKind::Questions));
    let words = Answer::Replies(vec!["PNG".into(), "свои слова".into()]);
    let intent = |i| Document { context: initial(id(6)), payload: Payload::Intent(i) };
    vec![
        intent(Intent::Decisions { project: target().project, page: page() }),
        intent(decide(&approval, Answer::Allow)),
        intent(decide(&approval, Answer::Deny)),
        intent(decide(&question, words.clone())),
        Document { context: full(), payload: proof(&approval, &Answer::Allow) },
        Document { context: full(), payload: proof(&question, &words) },
        Document { context: full(), payload: Payload::Result { proof: id(15),
            body: ResultBody::Decisions { project: target().project, cards: cards(), page: info() } } },
    ]
}

fn entry(name: &str, role: Role, frame: &[u8], valid: bool) -> serde_json::Value {
    json!({"name": name, "frame": hex(frame), "public": hex(&key_of(role).public), "algorithm": if role == Role::Owner { 1 } else { 2 },
        "preimage_len": frame.len() - 64, "crypto_valid": valid})
}

/// A changed preimage signed again by `signer`: only the form or the role is wrong, never the signature.
fn resigned(name: &str, frame: &[u8], signer: Role, change: impl FnOnce(&mut Vec<u8>)) -> serde_json::Value {
    let mut bytes = frame[..frame.len() - 64].to_vec();
    change(&mut bytes);
    let mut signed = bytes.clone();
    signed.extend(raw_sign_as(signer, &bytes));
    entry(name, signer, &signed, true)
}

#[test]
fn record_decisions_only_with_explicit_environment() {
    if std::env::var("NOVA_D1_RECORD_DECISIONS").as_deref() != Ok("yes") { return; }
    let frames: Vec<Vec<u8>> = decision_documents().into_iter().map(|d| encode(&sign(d)).unwrap()).collect();
    let positive: Vec<_> = decision_documents().iter().zip(&frames).enumerate().map(|(i, (d, f))| {
        let role = d.payload.role();
        json!({"case": i, "frame": hex(f), "public": hex(&key_of(role).public), "algorithm": if role == Role::Owner { 1 } else { 2 }})
    }).collect();
    let (role, key) = (MAGIC.len() + 2, MAGIC.len() + 4);
    let purpose = MAGIC.len() + 4 + 32 + 32 * 10 + 16;
    let (allow, proof) = (&frames[1], &frames[4]);
    let request = key_of(Role::Device).id();
    let mut negative = vec![
        // The request key in the decision purpose: with its own role byte, with the decision role byte under its own
        // key id, and under the decision key's id (the one case only the signature check refuses).
        resigned("decision-proof-by-request-key-own-role", proof, Role::Device, |b| { b[role] = 4; b[key..key + 32].copy_from_slice(&request) }),
        resigned("decision-proof-by-request-key-own-id", proof, Role::Device, |b| b[key..key + 32].copy_from_slice(&request)),
        // The decision key in the ordinary purposes.
        resigned("intent-by-decision-key", allow, Role::Decision, |b| b[role] = 5),
        resigned("decision-proof-as-ordinary-proof-tag", proof, Role::Decision, |b| b[purpose] = 3),
        // A well-formed ordinary Proof (one digest) under the decision key and its role byte: refused for the role alone.
        resigned("ordinary-proof-by-decision-key", proof, Role::Decision, |b| { b[purpose] = 3; let n = b.len(); b.truncate(n - 64) }),
        resigned("zero-card", allow, Role::Device, |b| { let n = b.len(); b[n - 17 - 32..n - 17].fill(0) }),
        resigned("unknown-answer", allow, Role::Device, |b| { let n = b.len(); b[n - 17] = 9 }),
        resigned("zero-message", allow, Role::Device, |b| { let n = b.len(); b[n - 16..].fill(0) }),
        resigned("zero-answer-digest", proof, Role::Decision, |b| { let n = b.len(); b[n - 32..].fill(0) }),
    ];
    let mut stolen = entry("decision-proof-by-request-key-under-decision-id", Role::Decision, proof, false);
    let n = proof.len();
    let mut frame = proof[..n - 64].to_vec();
    frame.extend(raw_sign_as(Role::Device, &proof[..n - 64]));
    stolen["frame"] = json!(hex(&frame));
    negative.push(stolen);
    // An empty list of replies, built by hand: the typed encoder refuses it.
    let words = &frames[3];
    let at = words.len() - 64 - 16;
    let replies = words[..at].windows(4).rposition(|w| w == [0, 0, 0, 3]).unwrap() - 2; // u16 count before the first reply «PNG»
    negative.push(resigned("no-replies", words, Role::Device, |b| { b.truncate(replies); b.extend([0, 0]); b.extend([13; 16]) }));
    // Why this implementation refuses each one: an independent one may name it otherwise, but must refuse.
    for v in &mut negative {
        let bytes = unhex(v["frame"].as_str().unwrap());
        v["refusal"] = json!(decode(&bytes).and_then(|s| verify(&s, &key_of(s.document.payload.role()))).unwrap_err());
    }
    std::fs::write(FILE, serde_json::to_string_pretty(&json!({"contract": "profile-1", "release": true,
        "domain": "Decisions (plan R6; the owner of profile 1 answers Unsupported)",
        "positive": positive, "negative": negative})).unwrap() + "\n").unwrap();
}

#[test]
fn retained_decision_vectors_decode_verify_and_reject_every_negative() {
    let retained: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(FILE).unwrap()).unwrap();
    assert_eq!(retained["release"], true);
    let (docs, positives) = (decision_documents(), retained["positive"].as_array().unwrap());
    assert_eq!(docs.len(), positives.len());
    for (d, v) in docs.into_iter().zip(positives) {
        let bytes = unhex(v["frame"].as_str().unwrap());
        let s = decode(&bytes).unwrap();
        assert_eq!(s.document, d);
        let key = key_of(d.payload.role());
        verify(&s, &key).unwrap();
        assert_eq!(encode(&s).unwrap(), bytes);
        for end in 0..bytes.len() { assert!(decode(&bytes[..end]).is_err(), "truncation {end}"); }
        for at in 0..bytes.len() {
            let mut bad = bytes.clone();
            bad[at] ^= 1;
            assert!(decode(&bad).and_then(|s| verify(&s, &key)).is_err(), "mutation {at}");
        }
        for other in [Role::Owner, Role::Device, Role::Decision] {
            if other != key.role { assert!(verify(&s, &key_of(other)).is_err(), "{other:?} key in a {:?} purpose", key.role); }
        }
    }
    let negatives = retained["negative"].as_array().unwrap();
    assert_eq!(negatives.len(), 11);
    for v in negatives {
        let bytes = unhex(v["frame"].as_str().unwrap());
        let refused = decode(&bytes).and_then(|s| verify(&s, &key_of(s.document.payload.role())));
        assert_eq!(refused.unwrap_err(), v["refusal"].as_str().unwrap(), "{}", v["name"]);
    }
}

#[test]
fn only_the_decision_key_proves_a_decision() {
    let approval = card(CardKind::Approval);
    let document = Document { context: full(), payload: proof(&approval, &Answer::Allow) };
    assert_eq!(document.payload.role(), Role::Decision);
    let good = sign(document.clone());
    verify(&good, &decision()).unwrap();
    assert!(verify(&good, &public(false)).is_err(), "the request key is not trusted in this purpose");
    // The request key signs the very same preimage: the signature is not the decision key's.
    let bytes = preimage(&document, Algorithm::P256, decision().id()).unwrap();
    let stolen = Signed { signature: raw_sign_as(Role::Device, &bytes), ..good.clone() };
    assert_eq!(verify(&stolen, &decision()), Err("signature"));
    // And the decision key proves nothing else: an ordinary proof or an intent under it is refused.
    for payload in [Payload::Proof { challenge: id(14) }, Payload::Intent(decide(&approval, Answer::Allow))] {
        let context = if matches!(payload, Payload::Intent(_)) { initial(id(6)) } else { full() };
        let ordinary = sign(Document { context, payload });
        assert!(verify(&ordinary, &decision()).is_err());
    }
}

#[test]
fn a_receipt_answers_exactly_the_card_and_the_answer_that_were_sent() {
    let approval = card(CardKind::Approval);
    let intent = decide(&approval, Answer::Allow);
    let receipt = |i: &Intent| sign(Document { context: full(), payload: Payload::Receipt { proof: id(15),
        delivery: i.delivery_digest(&binding()).unwrap(), outcome: Outcome::Accepted } });
    validate_answer(&receipt(&intent), &public(true), &full(), id(15), &intent, 0).unwrap();
    let mut revised = approval.clone();
    revised.revision += 1;
    for other in [decide(&approval, Answer::Deny), decide(&revised, Answer::Allow), decide(&card(CardKind::ArchiveAsk), Answer::Allow)] {
        assert!(validate_answer(&receipt(&other), &public(true), &full(), id(15), &intent, 0).is_err(), "a receipt for {other:?}");
    }
    // The delivery id is shared with messages: the same id cannot be a message and a decision.
    assert_eq!(intent.delivery_key(&binding()).unwrap(),
        Intent::Say { target: approval.target.clone(), message: [13; 16], text: "x".into() }.delivery_key(&binding()).unwrap());
    // Cards come only in the answer to the project that was asked.
    let asked = Intent::Decisions { project: target().project, page: page() };
    let listed = sign(decision_documents().pop().unwrap());
    validate_answer(&listed, &public(true), &full(), id(15), &asked, 0).unwrap();
    assert!(validate_answer(&listed, &public(true), &full(), id(15), &Intent::Decisions { project: "other".into(), page: page() }, 0).is_err());
    assert!(validate_answer(&listed, &public(true), &full(), id(15), &Intent::Questions { project: target().project, page: page() }, 0).is_err());
    // A card of another project, or cards out of order, are not a valid result at all.
    let mut foreign = cards();
    foreign[0].target.project = "other".into();
    let mut unordered = cards();
    unordered.swap(0, 1);
    for cards in [foreign, unordered] {
        let body = ResultBody::Decisions { project: target().project, cards, page: info() };
        assert!(preimage(&Document { context: full(), payload: Payload::Result { proof: id(15), body } }, Algorithm::Ed25519, public(true).id()).is_err());
    }
}
