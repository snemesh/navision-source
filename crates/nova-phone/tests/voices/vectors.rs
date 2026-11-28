// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The computer's voices (intent tag 34, result tag 34): retained vectors in their own file (every earlier vector file
//! stays byte-identical), negatives an independent implementation must refuse, the fields' order and the binding of the
//! answer to its intent. `NOVA_PHONE_RECORD_VOICES=yes` rewrites the file (the P-256 signatures are randomized: a
//! recording changes the signatures, never the preimages).
use super::support::*;
use nova_phone::app::*;
use serde_json::{json, Value};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/voices/vectors.json");
/// Where the payload's tag stands in every application frame: magic, profile, role, algorithm, key, the context.
const PURPOSE: usize = MAGIC.len() + 4 + 32 + 32 * 10 + 16;
/// Two voices' ids of one length, which no other field of the frames has: one patched into the other is a voice twice.
const SECOND: &[u8] = b"voice-marker-A";
const THIRD: &[u8] = b"voice-marker-B";

fn row(id: &str, gender: VoiceGender, languages: &[&str], note: &str) -> VoiceRow {
    VoiceRow { id: id.into(), name: id.into(), gender, languages: languages.iter().map(|l| l.to_string()).collect(), note: note.into() }
}
fn spoken() -> Spoken { Spoken { model: "tts-rt-v2".into(), voice: "Nina".into(), language: "ru".into() } }
fn listed() -> Vec<VoiceRow> {
    let name = |b: &[u8]| std::str::from_utf8(b).unwrap().to_string();
    vec![row("Nina", VoiceGender::Female, &["ru"], "A warm Russian female voice."),
        row(&name(SECOND), VoiceGender::Male, &["ru", "uk"], "A neutral Russian male voice."),
        // A cloned voice: the provider's id, the name the person gave it, nothing else known.
        VoiceRow { name: "Мой голос".into(), ..row(&name(THIRD), VoiceGender::Unknown, &[], "") }]
}
pub fn documents() -> Vec<Document> {
    let told = |voices: Vec<VoiceRow>, complete: bool| Document { context: full(),
        payload: Payload::Result { proof: id(15), body: ResultBody::Voices { spoken: spoken(), voices, complete } } };
    vec![Document { context: initial(id(6)), payload: Payload::Intent(Intent::Voices) }, told(listed(), true), told(vec![], false)]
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
    vec![
        // 255 is never allocated: the next free tag of b2-app-candidate.md may be given without recording this again.
        negative("unknown-operation", "unknown operation", 0, Role::Device, |b| b[PURPOSE + 1] = 255),
        negative("intent-with-a-field", "trailing bytes", 0, Role::Device, |b| b.push(0)),
        negative("unknown-result", "result tag", 1, Role::Owner, |b| b[PURPOSE + 1 + 32] = 255),
        // The third voice's id patched into the second's: a picker would show one voice twice.
        negative("voice-twice", "typed semantics", 1, Role::Owner, |b| { let at = find(b, THIRD); b[at..at + THIRD.len()].copy_from_slice(SECOND); }),
        negative("note-of-two-lines", "typed semantics", 1, Role::Owner, |b| { let at = find(b, b"neutral Russian"); b[at + 7] = b'\n'; }),
        // A voice is its id, its name, then whose it sounds like: the byte after the second voice's name.
        negative("gender-unknown", "voice gender", 1, Role::Owner, |b| {
            let id = find(b, SECOND);
            let name = id + SECOND.len() + find(&b[id + SECOND.len()..], SECOND);
            b[name + SECOND.len()] = 3;
        }),
        negative("complete-not-a-boolean", "noncanonical boolean", 2, Role::Owner, |b| { let n = b.len(); b[n - 1] = 2; }),
        negative("trailing-field", "trailing bytes", 1, Role::Owner, |b| b.push(0)),
    ]
}

#[test]
fn record_only_with_explicit_fixture_environment() {
    if std::env::var("NOVA_PHONE_RECORD_VOICES").as_deref() != Ok("yes") { return; }
    let positive: Vec<_> = documents().into_iter().enumerate().map(|(i, d)| {
        let s = sign(d);
        let key = key_of(s.document.payload.role());
        json!({"case": i, "frame": hex(&encode(&s).unwrap()), "public": hex(&key.public), "algorithm": if key.role == Role::Owner { 1 } else { 2 }})
    }).collect();
    let file = json!({"not_canonical": true, "production_release": false, "domain": "The computer's voices (intent and result tag 34)",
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
fn the_intent_is_its_tag_alone_and_the_answer_names_the_voice_in_force_first() {
    let docs = documents();
    let (intent, answer) = (bytes(docs[0].clone()), bytes(docs[1].clone()));
    assert_eq!((intent[PURPOSE], intent[PURPOSE + 1]), (1, 34), "Intent::Voices");
    assert_eq!(intent.len(), PURPOSE + 2, "of the computer, not of a project: no field");
    assert_eq!((answer[PURPOSE], answer[PURPOSE + 1 + 32]), (4, 34), "ResultBody::Voices, after the proof's digest");
    // The voice in force (model, voice, language), then the list, then whether it is whole.
    let body = &answer[PURPOSE + 2 + 32..];
    assert!(find(body, b"tts-rt-v2") < find(body, b"Nina") && find(body, b"Nina") < find(body, SECOND));
    assert_eq!(*answer.last().unwrap(), 1, "complete");
    assert_eq!(*bytes(docs[2].clone()).last().unwrap(), 0, "a list that was cut says so");
    // The earlier intents keep their tags.
    let voice = bytes(Document { context: initial(id(6)), payload: Payload::Intent(Intent::Companion { target: target() }) });
    assert_eq!(voice[PURPOSE + 1], 33);
}

#[test]
fn the_answer_is_bound_to_its_intent() {
    let (owner, ctx, proof) = (public(true), full(), id(15));
    let answer = sign(documents()[1].clone());
    let check = |intent: &Intent| validate_answer(&answer, &owner, &ctx, proof, intent, 0);
    check(&Intent::Voices).unwrap();
    assert!(check(&Intent::Mode { target: target() }).is_err(), "voices answer no Mode");
    assert!(check(&Intent::Companion { target: target() }).is_err(), "nor a task's voice");
    let ask = Intent::Voices;
    assert!(ask.message().is_none() && !ask.approved(), "a read: no delivery, no approval");
    assert!(ask.target().is_none() && ask.project().is_none() && ask.scope() == Scope::Projects, "of the computer");
}
