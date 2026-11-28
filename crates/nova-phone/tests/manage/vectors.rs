// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Dispatcher's mode and the task actions (intent tags 21–29, result tags 21, 23–25, purpose 9, read kind 6):
//! retained vectors in their own file (every earlier vector file stays byte-identical), negatives an independent
//! implementation must refuse, and the binding of each answer to its intent. `NOVA_PHONE_RECORD_MANAGE=yes` rewrites
//! the file (the P-256 signatures are randomized: a recording changes the signatures, never the preimages).
use super::support::*;
use nova_phone::app::*;
use serde_json::{json, Value};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/manage/vectors.json");
/// Where the payload's tag stands in every application frame: magic, profile, role, algorithm, key, the context.
const PURPOSE: usize = MAGIC.len() + 4 + 32 + 32 * 10 + 16;

const MESSAGE: [u8; 16] = [0x5d; 16];
const UNTIL: u64 = 0x0000_0191_2233_4455;
const TITLE: &str = "Сборка XYZW";
const ROW: u64 = 0x0123;
const CLOSED: [u64; 2] = [0x0001_9000_0000_00a1, 0x0001_9000_0000_00a0];

fn menu() -> Vec<Mode> { vec![Mode::Reviewed, Mode::Ask, Mode::AcceptEdits, Mode::Plan, Mode::Auto] }
fn intents() -> Vec<Intent> {
    let t = target;
    vec![Intent::Mode { target: t() }, Intent::SetMode { target: t(), from: Mode::Auto, to: Mode::Plan, message: MESSAGE },
        Intent::TaskList { project: t().project, page: page() }, Intent::Archived { project: t().project },
        Intent::Archive { target: t(), message: MESSAGE, with_work: false }, Intent::Restore { target: t(), message: MESSAGE },
        Intent::Snooze { target: t(), message: MESSAGE, until: Some(UNTIL) }, Intent::Snooze { target: t(), message: MESSAGE, until: None },
        Intent::Stop { target: t(), message: MESSAGE }, Intent::Rename { target: t(), message: MESSAGE, title: TITLE.into() },
        Intent::Archive { target: t(), message: MESSAGE, with_work: true }]
}
fn rows() -> Vec<TaskRow> {
    let task = |id, title: &str| nova_phone::Task { id, session: id, project: target().project, title: title.into(),
        status: nova_phone::TaskStatus::Working };
    vec![TaskRow { task: task(ROW, "Отложенная"), snoozed: Some(UNTIL) }, TaskRow { task: task(ROW + 1, "Идёт"), snoozed: None }]
}
fn closed() -> Vec<ArchivedTask> {
    let at = |session, closed_at| ArchivedTask { target: Target { session, incarnation: id(30 + session as u8), ..target() }, title: "Старая".into(), closed_at };
    vec![at(4, CLOSED[0]), at(3, CLOSED[1])]
}
fn working() -> Vec<Working> {
    [WorkReason::Turn, WorkReason::Waits, WorkReason::Repeats, WorkReason::Resumes].into_iter().enumerate()
        .map(|(n, why)| Working { session: 7 + n as u64, title: format!("Задача {n}"), why }).collect()
}
fn answer(body: ResultBody) -> Document { Document { context: full(), payload: Payload::Result { proof: id(15), body } } }
fn documents() -> Vec<Document> {
    let mut out: Vec<_> = intents().into_iter().map(|i| Document { context: initial(id(6)), payload: Payload::Intent(i) }).collect();
    let approved = intents()[1].action().unwrap();
    out.push(Document { context: full(), payload: Payload::ActionProof { challenge: id(14), action: approved } });
    out.push(answer(ResultBody::Mode { target: target(), mode: Mode::Auto, offered: menu() }));
    out.push(answer(ResultBody::TaskList { project: target().project, tasks: rows(), page: info() }));
    out.push(answer(ResultBody::Archived { project: target().project, tasks: closed() }));
    out.push(answer(ResultBody::AtWork { target: target(), going: 4, working: working() }));
    out.push(answer(ResultBody::Archived { project: target().project, tasks: vec![] }));
    let mut context = full();
    (context.channel, context.attempt, context.client_nonce, context.server_nonce, context.challenge, context.deadline) =
        ([0; 32], [0; 32], [0; 32], [0; 32], [0; 32], 0);
    out.push(Document { context, payload: Payload::Cursor(Cursor { operation: ReadKind::TaskList, scope: Scope::Project(target().project),
        snapshot: id(11), selection: intents()[2].selection().unwrap(), next: 1, expires: 60 }) });
    out
}

fn find(hay: &[u8], needle: &[u8]) -> usize { hay.windows(needle.len()).position(|w| w == needle).expect("marker in the frame") }
/// The preimage of positive `n` with `patch` applied, signed again as `role`: only the form or the role is wrong,
/// and `reason` is why this implementation refuses it.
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
/// The role byte of the request key's purposes, as a `Proof` frame carries it.
fn device_role() -> u8 { encode(&sign(Document { context: full(), payload: Payload::Proof { challenge: id(14) } })).unwrap()[MAGIC.len() + 2] }
fn negatives() -> Vec<Value> {
    let at = |b: &[u8], needle: &[u8]| find(b, needle);
    vec![
        negative("set-mode-same", "typed semantics", 1, Role::Device, |b| { let m = at(b, &MESSAGE); b[m - 2] = 2; b[m - 1] = 2; }),
        negative("set-mode-unknown-mode", "mode", 1, Role::Device, |b| { let m = at(b, &MESSAGE); b[m - 1] = 6; }),
        negative("set-mode-zero-message", "typed semantics", 1, Role::Device, |b| { let m = at(b, &MESSAGE); b[m..m + 16].fill(0); }),
        negative("archive-noncanonical-flag", "noncanonical boolean", 4, Role::Device, |b| { let n = b.len(); b[n - 1] = 2; }),
        negative("snooze-at-zero", "typed semantics", 6, Role::Device, |b| { let u = at(b, &UNTIL.to_be_bytes()); b[u..u + 8].fill(0); }),
        negative("rename-blank", "typed semantics", 9, Role::Device, |b| { let t = at(b, TITLE.as_bytes()); b[t..t + TITLE.len()].fill(b' '); }),
        negative("rename-control", "typed semantics", 9, Role::Device, |b| { let t = at(b, b"XYZW"); b[t] = b'\n'; }),
        // Tag 30 was the first free one when this was recorded; it is the activity's now (b2-activity.md): 255 is never allocated.
        negative("unknown-operation", "unknown operation", 0, Role::Device, |b| b[PURPOSE + 1] = 255),
        // The action proof is the decision key's purpose: the role byte of the request key makes it no proof.
        negative("action-proof-by-request-key", "purpose role/algorithm", 11, Role::Device, |b| b[MAGIC.len() + 2] = device_role()),
        negative("mode-offered-twice", "typed semantics", 12, Role::Owner, |b| { let n = b.len(); b[n - 4] = b[n - 5]; }),
        negative("mode-offered-none", "typed semantics", 12, Role::Owner, |b| { let n = b.len(); b.truncate(n - 7); b.extend([0, 0]); }),
        negative("mode-unknown", "mode", 12, Role::Owner, |b| { let n = b.len(); b[n - 8] = 0; }),
        negative("task-list-unordered", "typed semantics", 13, Role::Owner, |b| { let r = at(b, &ROW.to_be_bytes()); b[r + 7] = 0x25; }),
        negative("task-list-snoozed-at-zero", "typed semantics", 13, Role::Owner, |b| { let u = at(b, &UNTIL.to_be_bytes()); b[u..u + 8].fill(0); }),
        negative("archived-oldest-first", "typed semantics", 14, Role::Owner, |b| { let c = at(b, &CLOSED[0].to_be_bytes()); b[c + 7] = 0x9f; }),
        negative("at-work-over-the-tree", "typed semantics", 15, Role::Owner, |b| { let g = at(b, &4u32.to_be_bytes()); b[g + 3] = 3; }),
        negative("at-work-nobody", "typed semantics", 15, Role::Owner, |b| { let g = at(b, &4u32.to_be_bytes()); b.truncate(g + 4); b.extend([0, 0]); }),
        negative("unknown-result", "result tag", 12, Role::Owner, |b| b[PURPOSE + 1 + 32] = 26),
    ]
}

/// One negative recorded again alone (`NOVA_PHONE_RECORD_MANAGE_NEGATIVE=<name>`): the positives keep their bytes.
#[test]
fn record_one_negative_only_with_explicit_fixture_environment() {
    let Ok(name) = std::env::var("NOVA_PHONE_RECORD_MANAGE_NEGATIVE") else { return };
    let mut file: Value = serde_json::from_str(&std::fs::read_to_string(FILE).unwrap()).unwrap();
    let fresh = negatives().into_iter().find(|v| v["name"] == name.as_str()).expect("a negative of that name");
    let slot = file["negative"].as_array_mut().unwrap().iter_mut().find(|v| v["name"] == name.as_str()).expect("retained");
    *slot = fresh;
    std::fs::write(FILE, serde_json::to_string_pretty(&file).unwrap() + "\n").unwrap();
}

#[test]
fn record_only_with_explicit_fixture_environment() {
    if std::env::var("NOVA_PHONE_RECORD_MANAGE").as_deref() != Ok("yes") { return; }
    let positive: Vec<_> = documents().into_iter().enumerate().map(|(i, d)| {
        let s = sign(d);
        let key = key_of(s.document.payload.role());
        json!({"case": i, "frame": hex(&encode(&s).unwrap()), "public": hex(&key.public), "algorithm": if key.role == Role::Owner { 1 } else { 2 }})
    }).collect();
    let file = json!({"not_canonical": true, "production_release": false, "domain": "Dispatcher mode and task actions (tags 21–29)",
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
        let key = key_of(s.document.payload.role());
        verify(&s, &key).unwrap();
        assert_eq!(encode(&s).unwrap(), bytes);
        assert_eq!(preimage(&d, s.algorithm, s.key).unwrap(), bytes[..bytes.len() - 64], "the preimage is a function of the value");
        for end in 0..bytes.len() { assert!(decode(&bytes[..end]).is_err(), "truncation {end}"); }
    }
    let refused = retained["negative"].as_array().unwrap();
    assert_eq!(refused.len(), negatives().len());
    for v in refused {
        let bytes = unhex(v["frame"].as_str().unwrap());
        // Refused for the reason it was made for, not by accident on the way.
        assert_eq!(decode(&bytes).err(), v["reason"].as_str(), "{}", v["name"]);
    }
}

#[test]
fn every_new_operation_has_its_own_tag_and_the_old_bytes_stay() {
    let tags = [21, 22, 23, 24, 25, 26, 27, 27, 28, 29, 25];
    for (n, d) in documents().into_iter().enumerate().take(tags.len()) {
        let bytes = encode(&sign(d)).unwrap();
        assert_eq!((bytes[PURPOSE], bytes[PURPOSE + 1]), (1, tags[n]), "intent {n}");
    }
    let docs = documents();
    let proof = encode(&sign(docs[11].clone())).unwrap();
    assert_eq!(proof[PURPOSE], 9, "the action proof is purpose 9");
    assert_eq!(proof[MAGIC.len() + 2], encode(&sign(Document { context: full(), payload: Payload::DecisionProof { challenge: id(14),
        card: id(1), answer: id(2) } })).unwrap()[MAGIC.len() + 2], "the decision key's role");
    for (n, tag) in [(12, 21), (13, 23), (14, 24), (15, 25)] {
        let bytes = encode(&sign(docs[n].clone())).unwrap();
        assert_eq!((bytes[PURPOSE], bytes[PURPOSE + 1 + 32]), (4, tag), "result {n}");
    }
    assert!(intents().iter().all(|i| i.message() == Some(MESSAGE) || matches!(i, Intent::Mode { .. } | Intent::TaskList { .. } | Intent::Archived { .. })));
    let approved: Vec<_> = intents().iter().map(Intent::approved).collect();
    assert_eq!(approved, [false, true, false, false, true, false, false, false, false, false, true], "a mode switch and an archive only");
}

#[test]
fn each_answer_is_bound_to_its_intent() {
    let (owner, ctx, proof) = (public(true), full(), id(15));
    let docs = documents();
    let check = |n: usize, intent: &Intent| validate_answer(&sign(docs[n].clone()), &owner, &ctx, proof, intent, 0);
    let i = intents();
    check(12, &i[0]).unwrap();
    let mut elsewhere = i[0].clone();
    let Intent::Mode { target: other } = &mut elsewhere else { unreachable!() };
    other.session = 8;
    assert!(check(12, &elsewhere).is_err(), "the mode of another session");
    assert!(check(12, &i[1]).is_err(), "a read is no answer to a switch");
    check(13, &i[2]).unwrap();
    check(14, &i[3]).unwrap();
    assert!(check(14, &Intent::Archived { project: "other-project".into() }).is_err());
    check(15, &i[4]).unwrap();
    assert!(check(15, &i[10]).is_err(), "«with the work» is never answered by who works");
    for intent in i.iter().filter(|i| i.message().is_some()) {
        let receipt = sign(Document { context: full(), payload: Payload::Receipt { proof, delivery: intent.delivery_digest(&ctx.binding).unwrap(),
            outcome: Outcome::Accepted } });
        validate_answer(&receipt, &owner, &ctx, proof, intent, 0).unwrap();
        for other in i.iter().filter(|o| o.message().is_some() && *o != intent) {
            assert!(validate_answer(&receipt, &owner, &ctx, proof, other, 0).is_err(), "{intent:?} → {other:?}");
        }
    }
    // A switch and an archive share the dedup namespace of Say: the same id names the same row.
    let say = Intent::Say { target: target(), message: MESSAGE, text: "x".into() };
    assert_eq!(i[1].delivery_key(&ctx.binding).unwrap(), say.delivery_key(&ctx.binding).unwrap());
    assert_ne!(i[4].action().unwrap(), i[10].action().unwrap(), "the approval names «with the work»");
    assert!(i[0].action().is_err(), "only an approved intent has an action digest");
}
