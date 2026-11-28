// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A task's voice (intent tag 33, result tag 33): retained vectors in their own file (every earlier vector file stays
//! byte-identical), negatives an independent implementation must refuse, the fields' order and the binding of the answer
//! to its intent. `NOVA_PHONE_RECORD_COMPANION=yes` rewrites the file (the P-256 signatures are randomized: a recording
//! changes the signatures, never the preimages).
use super::support::*;
use nova_phone::app::*;
use serde_json::{json, Value};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/companion/vectors.json");
/// Where the payload's tag stands in every application frame: magic, profile, role, algorithm, key, the context.
const PURPOSE: usize = MAGIC.len() + 4 + 32 + 32 * 10 + 16;
/// The voice's session: bytes no other field of the frames has.
const VOICE: u64 = 0x0000_5e55_1011_2233;
/// The voice's project, as long as the task's: a name of another project patched in keeps the frame's layout.
const ELSEWHERE: &[u8] = b"fixture-projecX";

fn voice() -> Target { Target { project: target().project, session: VOICE, incarnation: id(12) } }
fn ask() -> Intent { Intent::Companion { target: target() } }
pub fn documents() -> Vec<Document> {
    vec![Document { context: initial(id(6)), payload: Payload::Intent(ask()) },
        Document { context: full(), payload: Payload::Result { proof: id(15), body: ResultBody::Companion { of: target(), companion: voice() } } }]
}

fn find(hay: &[u8], needle: &[u8]) -> usize { hay.windows(needle.len()).position(|w| w == needle).expect("marker in the frame") }
/// The preimage of positive `n` with `patch` applied, signed again as `role`: only the form is wrong, and `reason` is
/// why this implementation refuses it.
fn negative(name: &str, reason: &str, n: usize, role: Role, patch: impl FnOnce(&mut Vec<u8>)) -> Value {
    let s = sign(documents()[n].clone());
    let mut bytes = preimage(&s.document, s.algorithm, s.key).unwrap();
    patch(&mut bytes);
    let signature = raw_sign_as(role, &bytes);
    let len = bytes.len();
    bytes.extend(signature);
    json!({"name": name, "reason": reason, "frame": hex(&bytes), "public": hex(&key_of(role).public),
        "algorithm": if role == Role::Owner { 1 } else { 2 }, "preimage_len": len})
}
fn negatives() -> Vec<Value> {
    let project = target().project;
    let session = |b: &[u8]| find(b, project.as_bytes()) + project.len();
    vec![
        // 255 is never allocated: the next free tag of b2-app-candidate.md may be given without recording this again.
        negative("unknown-operation", "unknown operation", 0, Role::Device, |b| b[PURPOSE + 1] = 255),
        negative("task-session-zero", "typed semantics", 0, Role::Device, |b| { let s = session(b); b[s..s + 8].fill(0); }),
        negative("task-without-incarnation", "typed semantics", 0, Role::Device, |b| { let n = b.len(); b[n - 32..].fill(0); }),
        negative("voice-is-the-task", "typed semantics", 1, Role::Owner, |b| {
            let v = find(b, &VOICE.to_be_bytes());
            b[v..v + 8].copy_from_slice(&target().session.to_be_bytes());
        }),
        negative("voice-of-another-project", "typed semantics", 1, Role::Owner, |b| {
            let v = find(b, &VOICE.to_be_bytes()) - project.len();
            b[v..v + project.len()].copy_from_slice(ELSEWHERE);
        }),
        negative("unknown-result", "result tag", 1, Role::Owner, |b| b[PURPOSE + 1 + 32] = 255),
        negative("trailing-field", "trailing bytes", 0, Role::Device, |b| b.push(0)),
    ]
}

#[test]
fn record_only_with_explicit_fixture_environment() {
    if std::env::var("NOVA_PHONE_RECORD_COMPANION").as_deref() != Ok("yes") { return; }
    let positive: Vec<_> = documents().into_iter().enumerate().map(|(i, d)| {
        let s = sign(d);
        let key = key_of(s.document.payload.role());
        json!({"case": i, "frame": hex(&encode(&s).unwrap()), "public": hex(&key.public), "algorithm": if key.role == Role::Owner { 1 } else { 2 }})
    }).collect();
    let file = json!({"not_canonical": true, "production_release": false, "domain": "A task's voice (intent and result tag 33)",
        "positive": positive, "negative": negatives()});
    std::fs::write(FILE, serde_json::to_string_pretty(&file).unwrap() + "\n").unwrap();
}

#[test]
fn retained_vectors_decode_verify_and_reject_every_negative() {
    let retained: Value = serde_json::from_str(&std::fs::read_to_string(FILE).unwrap()).unwrap();
    assert_eq!(retained["production_release"], false);
    let docs = documents();
    let positives = retained["positive"].as_array().unwrap();
    assert_eq!(docs.len(), positives.len());
    for (d, v) in docs.into_iter().zip(positives) {
        let bytes = unhex(v["frame"].as_str().unwrap());
        let s = decode(&bytes).unwrap();
        assert_eq!(s.document, d);
        verify(&s, &key_of(s.document.payload.role())).unwrap();
        assert_eq!(encode(&s).unwrap(), bytes);
        assert_eq!(preimage(&d, s.algorithm, s.key).unwrap(), bytes[..bytes.len() - 64], "the preimage is a function of the value");
        for end in 0..bytes.len() { assert!(decode(&bytes[..end]).is_err(), "truncation {end}"); }
    }
    let refused = retained["negative"].as_array().unwrap();
    assert_eq!(refused.len(), negatives().len());
    for v in refused {
        let bytes = unhex(v["frame"].as_str().unwrap());
        assert_eq!(decode(&bytes).err(), v["reason"].as_str(), "{}", v["name"]);
    }
}

/// The preimage of `document` signed: what a frame carries before its signature.
fn bytes(document: Document) -> Vec<u8> { let s = sign(document); preimage(&s.document, s.algorithm, s.key).unwrap() }

#[test]
fn the_intent_and_its_answer_take_tag_33_and_their_fields_are_targets_in_order() {
    let docs = documents();
    let (intent, answer) = (bytes(docs[0].clone()), bytes(docs[1].clone()));
    assert_eq!((intent[PURPOSE], intent[PURPOSE + 1]), (1, 33), "Intent::Companion");
    assert_eq!((answer[PURPOSE], answer[PURPOSE + 1 + 32]), (4, 33), "ResultBody::Companion, after the proof's digest");
    // A target is encoded as Talk's (project, session, incarnation): the intent is the tag and the task's target; the
    // answer the tag, the task's target, then the voice's.
    let talk = |t: Target| bytes(Document { context: initial(id(6)), payload: Payload::Intent(Intent::Talk { target: t }) })[PURPOSE + 2..].to_vec();
    assert_eq!(intent[PURPOSE + 2..], talk(target())[..]);
    assert_eq!(answer[PURPOSE + 2 + 32..], [talk(target()), talk(voice())].concat()[..]);
    // The earlier intents keep their tags.
    let mode = bytes(Document { context: initial(id(6)), payload: Payload::Intent(Intent::Mode { target: target() }) });
    assert_eq!(mode[PURPOSE + 1], 21);
}

#[test]
fn the_answer_is_bound_to_its_intent() {
    let (owner, ctx, proof) = (public(true), full(), id(15));
    let answer = sign(documents()[1].clone());
    let check = |intent: &Intent| validate_answer(&answer, &owner, &ctx, proof, intent, 0);
    check(&ask()).unwrap();
    assert!(check(&Intent::Companion { target: Target { session: 8, ..target() } }).is_err(), "the voice of another task");
    assert!(check(&Intent::Mode { target: target() }).is_err(), "a voice answers no Mode");
    assert!(check(&Intent::Talk { target: target() }).is_err(), "a Talk is a lease, not this answer");
    assert!(ask().message().is_none() && !ask().approved(), "made twice it is the same voice: no delivery, no approval");
    assert_eq!(ask().target(), Some(&target()), "the release guard checks the task's incarnation and project");
}
