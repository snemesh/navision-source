// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Retained vectors of the released trust layer (profile 1): every signed purpose, the unsigned pairing steps with their
//! derived values, and negatives an independent implementation must refuse. `NOVA_TRUST_RECORD=yes` rewrites them.
use super::support::*;
use nova_phone::trust::*;
use serde_json::{json, Value};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/trust/vectors.json");
const ORDER: &str = "ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551";

fn algorithm(role: Role) -> u8 { if role.algorithm() == Algorithm::Ed25519 { 1 } else { 2 } }
fn public(role: Role) -> Vec<u8> { if role == Role::Root { root().to_vec() } else { device_key(role).public } }

/// One body per purpose, in tag order, plus the variants with an absent decision key.
fn bodies(with: &Pairing, without: &Pairing) -> Vec<(&'static str, Body)> {
    let receipt = |p: &Pairing| decode(&p.receipt).unwrap().body;
    vec![
        ("declaration", declaration(1).body),
        ("pair-intent", decode(&with.signed_intent).unwrap().body),
        ("pair-intent-no-decision-key", decode(&without.signed_intent).unwrap().body),
        ("receipt", receipt(with)),
        ("receipt-no-decision-key", receipt(without)),
        ("pair-confirm", Body::PairConfirm { receipt: with.receipt_digest }),
        ("request-key", Body::RequestKey { receipt: with.receipt_digest }),
        ("decision-key", Body::DecisionKey { receipt: with.receipt_digest }),
    ]
}

fn entry(name: &str, role: Role, frame: &[u8], valid: bool) -> Value {
    json!({"name": name, "frame": hex(frame), "public": hex(&public(role)), "algorithm": algorithm(role),
        "preimage_len": frame.len() - 64, "crypto_valid": valid})
}

/// `change` edits the preimage of a valid frame; the result is signed again by `signer`, so only the form is wrong.
fn resigned(name: &str, frame: &[u8], signer: Role, change: impl FnOnce(&mut Vec<u8>)) -> Value {
    let mut bytes = frame[..frame.len() - 64].to_vec();
    change(&mut bytes);
    let mut signed = bytes.clone();
    signed.extend(raw_sign(signer, &bytes));
    entry(name, signer, &signed, true)
}

#[test]
fn record_only_with_explicit_environment() {
    if std::env::var("NOVA_TRUST_RECORD").as_deref() != Ok("yes") { return; }
    let (p, without) = (pairing(true), pairing(false));
    // The two intents keep the signatures the rest of the run was built on.
    let frames: Vec<(&str, Role, Vec<u8>)> = bodies(&p, &without).into_iter().map(|(n, b)| (n, b.role(), match n {
        "pair-intent" => p.signed_intent.clone(),
        "pair-intent-no-decision-key" => without.signed_intent.clone(),
        _ => encode(&sign(b)).unwrap(),
    })).collect();
    let positive: Vec<Value> = frames.iter().map(|(n, role, f)| entry(n, *role, f, true)).collect();
    let unsigned = json!({
        "offer": hex(&p.offer.encode().unwrap()), "offer_digest": hex(&p.offer.digest().unwrap()),
        "commit": hex(&p.commit.encode().unwrap()), "nonce": hex(&p.nonce.encode().unwrap()),
        "signed_intent": hex(&p.signed_intent), "commitment": hex(&p.commit.commitment),
        "transcript": hex(&p.opened.transcript), "code": format!("{:06}", p.opened.code),
        "key_ids": {"root": hex(&key_id(Role::Root, &root())), "link": hex(&p.opened.link.id()),
            "request": hex(&p.opened.request.id()), "decision": hex(&p.opened.decision.as_ref().unwrap().id())},
    });
    let (head, key) = (MAGIC.len(), MAGIC.len() + 4);
    let body = key + 32; // the purpose tag
    let confirm = &frames[6].2; // request-key: Device
    let intent = &frames[1].2;
    let receipt = &frames[3].2;
    let mut negative = vec![
        resigned("unknown-profile", confirm, Role::Device, |b| b[head + 1] = 9),
        resigned("unknown-role", confirm, Role::Device, |b| b[head + 2] = 9),
        resigned("role-of-another-purpose", confirm, Role::Decision, |b| b[head + 2] = 5),
        resigned("algorithm-of-another-role", confirm, Role::Device, |b| b[head + 3] = 1),
        resigned("unknown-purpose", confirm, Role::Device, |b| b[body] = 99),
        resigned("purpose-of-another-role", confirm, Role::Device, |b| b[body] = 6),
        resigned("zero-key", confirm, Role::Device, |b| b[key..key + 32].fill(0)),
        resigned("zero-receipt", confirm, Role::Device, |b| b[body + 1..].fill(0)),
        resigned("trailing", confirm, Role::Device, |b| b.push(0)),
        resigned("compressed-point", intent, Role::Link, |b| { let at = b.len() - 32 - 1 - 65 - 65 - 65; b[at] = 2 }),
        resigned("optional-tag", intent, Role::Link, |b| { let at = b.len() - 32 - 66; b[at] = 2 }),
        resigned("name-control-character", intent, Role::Link, |b| b[body + 1 + 64 + 4] = 7),
        resigned("magic-of-the-fixture", confirm, Role::Device, |b| b[..4].copy_from_slice(b"NOVA")),
    ];
    for (name, change) in [
        ("receipt-decide-without-key", (|r: &mut Receipt| r.decision = None) as fn(&mut Receipt)),
        ("receipt-projects-unsorted", |r| r.grants.projects.reverse()),
        ("receipt-grant-revision-zero", |r| r.grants.revision = 0),
    ] {
        // Built field by field: the typed encoder refuses these, an attacker's encoder would not.
        let Body::Receipt(mut r) = decode(receipt).unwrap().body else { unreachable!() };
        let valid = decode(receipt).unwrap();
        let prefix = &receipt[..body + 1];
        change(&mut r);
        let mut bytes = prefix.to_vec();
        for v in [&r.computer, &r.device, &r.epoch, &r.declaration, &r.transcript, &r.link, &r.request] { bytes.extend_from_slice(v); }
        match &r.decision { None => bytes.push(0), Some(d) => { bytes.push(1); bytes.extend_from_slice(d) } }
        bytes.extend(r.grants.revision.to_be_bytes());
        bytes.extend((r.grants.projects.len() as u16).to_be_bytes());
        for p in &r.grants.projects { bytes.extend((p.len() as u32).to_be_bytes()); bytes.extend(p.as_bytes()); }
        bytes.extend([r.grants.say as u8, r.grants.decide as u8]);
        bytes.extend(r.issued.to_be_bytes());
        let mut signed = bytes.clone();
        signed.extend(raw_sign(Role::Root, &bytes));
        assert_eq!(valid.key, key_id(Role::Root, &root()));
        negative.push(entry(name, Role::Root, &signed, true));
    }
    let n = confirm.len();
    let mut bad = confirm.clone();
    bad[n - 1] ^= 1;
    negative.push(entry("invalid-signature", Role::Device, &bad, false));
    let order = unhex(ORDER);
    let mut high = confirm.clone();
    let mut borrow = 0i16;
    for i in (0..32).rev() {
        let v = i16::from(order[i]) - i16::from(confirm[n - 32 + i]) - borrow;
        high[n - 32 + i] = v.rem_euclid(256) as u8;
        borrow = i16::from(v < 0);
    }
    negative.push(entry("high-S", Role::Device, &high, true));
    for (name, range) in [("zero-r", 0..32), ("zero-s", 32..64)] {
        let mut bytes = confirm.clone();
        bytes[n - 64 + range.start..n - 64 + range.end].fill(0);
        negative.push(entry(name, Role::Device, &bytes, false));
    }
    let mut twice = confirm[..n - 64].to_vec();
    twice.extend(raw_sign(Role::Device, &digest(&confirm[..n - 64])));
    negative.push(entry("double-hash", Role::Device, &twice, false));
    // A valid request-key signature offered where the decision key is expected: same bytes, other verifying key.
    let mut crossed = entry("request-signature-under-decision-key", Role::Decision, confirm, false);
    crossed["verify_with_role"] = json!("decision");
    negative.push(crossed);
    let out = json!({"contract": "profile-1", "release": true,
        "magic": String::from_utf8_lossy(&MAGIC[..MAGIC.len() - 1]), "profile": PROFILE,
        "positive": positive, "unsigned": unsigned, "negative": negative});
    std::fs::write(FILE, serde_json::to_string_pretty(&out).unwrap() + "\n").unwrap();
}

fn role_of(v: &Value) -> Role {
    let frame = unhex(v["frame"].as_str().unwrap());
    match v["verify_with_role"].as_str() {
        Some("decision") => Role::Decision,
        _ => match frame[MAGIC.len() + 2] { 1 => Role::Root, 3 => Role::Link, 5 => Role::Decision, _ => Role::Device },
    }
}

#[test]
fn retained_vectors_every_byte_and_every_truncation() {
    let retained: Value = serde_json::from_str(&std::fs::read_to_string(FILE).unwrap()).unwrap();
    assert_eq!(retained["release"], true);
    let positives = retained["positive"].as_array().unwrap();
    let frame = |i: usize| unhex(positives[i]["frame"].as_str().unwrap());
    let bodies = bodies(&pairing_with(frame(1)), &pairing_with(frame(2)));
    assert_eq!(positives.len(), bodies.len());
    for ((name, body), v) in bodies.into_iter().zip(positives) {
        assert_eq!(v["name"], name);
        let bytes = unhex(v["frame"].as_str().unwrap());
        let signed = decode(&bytes).unwrap();
        assert_eq!(signed.body, body, "{name}");
        let role = body.role();
        let key = PublicKey { role, public: public(role) };
        assert_eq!(v["public"], hex(&key.public));
        assert_eq!(v["algorithm"], algorithm(role));
        verify(&signed, &key).unwrap();
        assert_eq!(encode(&signed).unwrap(), bytes);
        assert_eq!(sign(body).digest().unwrap(), signed.digest().unwrap(), "{name}: a fresh signature covers the same preimage");
        for end in 0..bytes.len() { assert!(decode(&bytes[..end]).is_err(), "{name}: truncation {end}"); }
        for at in 0..bytes.len() {
            let mut bad = bytes.clone();
            bad[at] ^= 1;
            assert!(decode(&bad).and_then(|s| verify(&s, &key)).is_err(), "{name}: mutation {at}");
        }
        // The same bytes under a key trusted in any other role, or the right role with another key.
        for other in [Role::Root, Role::Owner, Role::Link, Role::Device, Role::Decision] {
            if other != role { assert!(verify(&signed, &PublicKey { role: other, public: key.public.clone() }).is_err(), "{name} as {other:?}"); }
        }
        let mut wrong = key.clone();
        let last = wrong.public.len() - 1;
        wrong.public[last] ^= 1;
        assert!(verify(&signed, &wrong).is_err());
    }
    let negatives = retained["negative"].as_array().unwrap();
    assert!(negatives.len() >= 20);
    for v in negatives {
        let bytes = unhex(v["frame"].as_str().unwrap());
        let role = role_of(v);
        let key = PublicKey { role, public: unhex(v["public"].as_str().unwrap()) };
        assert!(decode(&bytes).and_then(|s| verify(&s, &key)).is_err(), "{}", v["name"]);
    }
    assert!(decode(&vec![0; MAX_DOCUMENT + 65]).is_err());
}

#[test]
fn retained_unsigned_steps_and_derived_values() {
    let retained: Value = serde_json::from_str(&std::fs::read_to_string(FILE).unwrap()).unwrap();
    let u = &retained["unsigned"];
    let get = |name: &str| unhex(u[name].as_str().unwrap());
    let offer = Offer::decode(&get("offer")).unwrap();
    let (commit, nonce) = (Commit::decode(&get("commit")).unwrap(), Nonce::decode(&get("nonce")).unwrap());
    assert_eq!(offer.digest().unwrap().to_vec(), get("offer_digest"));
    assert_eq!(commitment(&get("signed_intent")).to_vec(), get("commitment"));
    let opened = open_intent(&offer, &commit, &nonce, &get("signed_intent"), 1_800_000_000).unwrap();
    assert_eq!(opened.transcript.to_vec(), get("transcript"));
    assert_eq!(format!("{:06}", opened.code), u["code"].as_str().unwrap());
    let ids = &u["key_ids"];
    assert_eq!(hex(&key_id(Role::Root, &offer.root)), ids["root"].as_str().unwrap());
    assert_eq!(hex(&opened.link.id()), ids["link"].as_str().unwrap());
    assert_eq!(hex(&opened.request.id()), ids["request"].as_str().unwrap());
    assert_eq!(hex(&opened.decision.unwrap().id()), ids["decision"].as_str().unwrap());
    // One public key gets a different id in every role.
    let point = device_key(Role::Link).public;
    assert_ne!(key_id(Role::Link, &point), key_id(Role::Device, &point));
    assert_ne!(key_id(Role::Device, &point), key_id(Role::Decision, &point));
}
