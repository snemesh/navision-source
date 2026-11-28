// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The activity of a conversation (intent tags 30–32, result tags 30 and 32, content tags 6–11, read kinds 7 and 8):
//! retained vectors in their own file (every earlier vector file stays byte-identical), negatives an independent
//! implementation must refuse, and the binding of each answer to its intent. `NOVA_PHONE_RECORD_ACTIVITY=yes` rewrites
//! the file (the P-256 signatures are randomized: a recording changes the signatures, never the preimages).
use super::support::*;
use nova_phone::{activity::{AskKind, NoteKind, Settlement, StepKind}, app::*, Content, Entry};
use serde_json::{json, Value};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/activity/vectors.json");
/// Where the payload's tag stands in every application frame: magic, profile, role, algorithm, key, the context.
const PURPOSE: usize = MAGIC.len() + 4 + 32 + 32 * 10 + 16;

const CALL: &str = "call-STEP";
const LINE: &str = "$ git push origin HEAD …";
const ASKED: &str = "Approve STEPASK";
const ITEM: &str = "item-SETTLE";
const NOTE: &str = "[обновления задач]\nЗадача 2: NOTEWORD";
const AT: i64 = 0x0000_0191_2233_4455;

pub fn contents() -> Vec<Content> {
    vec![
        Content::Step { call: CALL.into(), kind: StepKind::Command, text: LINE.into() },
        Content::StepEnded { call: CALL.into(), ok: true },
        Content::Asked { item: "toolu_1".into(), kind: AskKind::Approval, text: ASKED.into(), open: true },
        Content::Settled { item: ITEM.into(), how: Settlement::AllowedForSession },
        Content::Note { kind: NoteKind::Updates, text: NOTE.into() },
        Content::Stalled,
    ]
}
fn entries() -> Vec<Entry> { contents().into_iter().enumerate().map(|(n, content)| Entry { seq: n as u64 + 1, at: 1_000 + n as i64, content }).collect() }
fn intents() -> Vec<Intent> {
    vec![Intent::Activity { target: target(), after: 0, page: page() }, Intent::WatchActivity { target: target(), after: 0, budget: 512 * 1024 },
        Intent::DecisionsAt { project: target().project, page: page() }]
}
fn card() -> Card {
    Card { target: target(), kind: CardKind::Approval, item: "toolu_1".into(), revision: 3, prompt: "$ git push origin HEAD".into(),
        tool: Some("command".into()), input: Some(r#"{"command":{"command":"git push origin HEAD"}}"#.into()), options: vec![] }
}
fn answer(body: ResultBody) -> Document { Document { context: full(), payload: Payload::Result { proof: id(15), body } } }
fn cursor(operation: ReadKind, scope: Scope, selection: Id) -> Document {
    let mut context = full();
    (context.channel, context.attempt, context.client_nonce, context.server_nonce, context.challenge, context.deadline) =
        ([0; 32], [0; 32], [0; 32], [0; 32], [0; 32], 0);
    Document { context, payload: Payload::Cursor(Cursor { operation, scope, snapshot: id(11), selection, next: 1, expires: 60 }) }
}
pub fn documents() -> Vec<Document> {
    let mut out: Vec<_> = intents().into_iter().map(|i| Document { context: initial(id(6)), payload: Payload::Intent(i) }).collect();
    out.push(answer(ResultBody::Activity { target: target(), entries: entries(), last_seq: 6, page: info() }));
    out.push(answer(ResultBody::DecisionsAt { project: target().project, cards: vec![Dated { card: card(), at: AT }], page: info() }));
    out.push(cursor(ReadKind::Activity, Scope::Session(target()), intents()[0].selection().unwrap()));
    out.push(cursor(ReadKind::DecisionsAt, Scope::Project(target().project), intents()[2].selection().unwrap()));
    for e in entries() {
        out.push(Document { context: full(), payload: Payload::Stream(Stream { proof: id(15), subscription: id(18), sequence: e.seq, previous: id(19),
            cutoff: 1, event: StreamEvent::Entry(e) }) });
    }
    out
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
    let at = |b: &[u8], needle: &[u8]| find(b, needle);
    vec![
        // Tag 33 was the first free one when this was recorded; it is a task's voice's now (b2-companion.md): 255 is never allocated.
        negative("unknown-operation", "unknown operation", 0, Role::Device, |b| b[PURPOSE + 1] = 255),
        negative("watch-activity-no-budget", "typed semantics", 1, Role::Device, |b| { let n = b.len(); b[n - 4..].fill(0); }),
        negative("step-unknown-kind", "unknown enum", 3, Role::Owner, |b| { let c = at(b, CALL.as_bytes()) + CALL.len(); b[c] = 10; }),
        negative("step-two-lines", "typed semantics", 3, Role::Owner, |b| { let l = at(b, b"origin"); b[l - 1] = b'\n'; }),
        negative("step-blank-call", "typed semantics", 3, Role::Owner, |b| { let c = at(b, CALL.as_bytes()); b[c..c + CALL.len()].fill(b'\t'); }),
        negative("asked-noncanonical-open", "noncanonical boolean", 3, Role::Owner, |b| { let a = at(b, ASKED.as_bytes()) + ASKED.len(); b[a] = 2; }),
        negative("settled-unknown", "unknown enum", 3, Role::Owner, |b| { let i = at(b, ITEM.as_bytes()) + ITEM.len(); b[i] = 5; }),
        negative("note-blank", "typed semantics", 3, Role::Owner, |b| { let t = at(b, NOTE.as_bytes()); b[t..t + NOTE.len()].fill(b' '); }),
        // Activity in a text answer: the same entries under the result tag of `Entries`.
        negative("activity-in-entries", "typed semantics", 3, Role::Owner, |b| b[PURPOSE + 1 + 32] = 4),
        negative("unknown-result", "result tag", 3, Role::Owner, |b| b[PURPOSE + 1 + 32] = 31),
        negative("dated-before-1970", "typed semantics", 4, Role::Owner, |b| { let t = at(b, &AT.to_be_bytes()); b[t] = 0x80; }),
        negative("unknown-read-kind", "unknown enum", 5, Role::Owner, |b| b[PURPOSE + 1] = 9),
        negative("read-kind-of-another-scope", "cursor operation scope", 6, Role::Owner, |b| b[PURPOSE + 1] = 7),
        negative("unknown-content", "unknown content", 12, Role::Owner, |b| { let n = b.len(); b[n - 1] = 12; }),
    ]
}

/// One negative recorded again alone (`NOVA_PHONE_RECORD_ACTIVITY_NEGATIVE=<name>`): the positives keep their bytes.
#[test]
fn record_one_negative_only_with_explicit_fixture_environment() {
    let Ok(name) = std::env::var("NOVA_PHONE_RECORD_ACTIVITY_NEGATIVE") else { return };
    let mut file: Value = serde_json::from_str(&std::fs::read_to_string(FILE).unwrap()).unwrap();
    let fresh = negatives().into_iter().find(|v| v["name"] == name.as_str()).expect("a negative of that name");
    let slot = file["negative"].as_array_mut().unwrap().iter_mut().find(|v| v["name"] == name.as_str()).expect("retained");
    *slot = fresh;
    std::fs::write(FILE, serde_json::to_string_pretty(&file).unwrap() + "\n").unwrap();
}

#[test]
fn record_only_with_explicit_fixture_environment() {
    if std::env::var("NOVA_PHONE_RECORD_ACTIVITY").as_deref() != Ok("yes") { return; }
    let positive: Vec<_> = documents().into_iter().enumerate().map(|(i, d)| {
        let s = sign(d);
        let key = key_of(s.document.payload.role());
        json!({"case": i, "frame": hex(&encode(&s).unwrap()), "public": hex(&key.public), "algorithm": if key.role == Role::Owner { 1 } else { 2 }})
    }).collect();
    let file = json!({"not_canonical": true, "production_release": false, "domain": "Activity of a conversation (tags 30–32, contents 6–11)",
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

#[test]
fn every_new_value_has_its_own_tag_and_the_old_bytes_stay() {
    let docs = documents();
    for (n, tag) in [(0, 30), (1, 31), (2, 32)] {
        let bytes = encode(&sign(docs[n].clone())).unwrap();
        assert_eq!((bytes[PURPOSE], bytes[PURPOSE + 1]), (1, tag), "intent {n}");
    }
    for (n, tag) in [(3, 30), (4, 32)] {
        let bytes = encode(&sign(docs[n].clone())).unwrap();
        assert_eq!((bytes[PURPOSE], bytes[PURPOSE + 1 + 32]), (4, tag), "result {n}");
    }
    for (n, kind) in [(5, 7), (6, 8)] {
        let bytes = encode(&sign(docs[n].clone())).unwrap();
        assert_eq!((bytes[PURPOSE], bytes[PURPOSE + 1]), (6, kind), "read kind {n}");
    }
    // The content's tag is the byte after an entry's seq and at; the stream frame ends with the entry, then the signature.
    for (n, tag) in (7..13).zip(6u8..) {
        let s = sign(docs[n].clone());
        let bytes = preimage(&s.document, s.algorithm, s.key).unwrap();
        let Payload::Stream(Stream { event: StreamEvent::Entry(e), .. }) = &s.document.payload else { unreachable!() };
        let tail = bytes.len() - content_len(&e.content);
        assert_eq!(bytes[tail], tag, "content {n}");
    }
    // The earlier answers keep theirs: an Entries answer with text only encodes as before (tag 4, content 2).
    let text = answer(ResultBody::Entries { target: target(), entries: vec![entry()], last_seq: 1, page: info() });
    assert_eq!(encode(&sign(text)).unwrap()[PURPOSE + 1 + 32], 4);
}

/// Bytes of `content` encoded: its tag, then its fields.
fn content_len(content: &Content) -> usize {
    let text = |s: &str| 4 + s.len();
    1 + match content {
        Content::Step { call, text: t, .. } => text(call) + 1 + text(t),
        Content::StepEnded { call, .. } => text(call) + 1,
        Content::Asked { item, text: t, .. } => text(item) + 1 + text(t) + 1,
        Content::Settled { item, .. } => text(item) + 1,
        Content::Note { text: t, .. } => 1 + text(t),
        _ => 0,
    }
}

#[test]
fn each_answer_is_bound_to_its_intent() {
    let (owner, ctx, proof) = (public(true), full(), id(15));
    let docs = documents();
    let check = |n: usize, intent: &Intent| validate_answer(&sign(docs[n].clone()), &owner, &ctx, proof, intent, 0);
    let i = intents();
    check(3, &i[0]).unwrap();
    assert!(check(3, &Intent::Entries { target: target(), after: 0, page: page() }).is_err(), "activity answers no Entries");
    let mut elsewhere = i[0].clone();
    let Intent::Activity { target: other, .. } = &mut elsewhere else { unreachable!() };
    other.session = 8;
    assert!(check(3, &elsewhere).is_err(), "the activity of another session");
    check(4, &i[2]).unwrap();
    assert!(check(4, &Intent::Decisions { project: target().project, page: page() }).is_err(), "dated cards answer no Decisions");
    assert!(check(4, &Intent::DecisionsAt { project: "other-project".into(), page: page() }).is_err());
    // The stream of activity is WatchActivity's; a text Watch refusing it is the client's test (`d1_client/activity.rs`).
    assert!(StreamVerifier::new(ctx, proof, &i[1]).is_ok());
    assert!(i.iter().all(|i| i.message().is_none() && !i.approved()), "reads: no delivery, no approval");
}
