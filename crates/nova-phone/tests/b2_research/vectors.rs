// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Retained R0 bytes plus semantic/signature negatives. Not a canonical release vector set.
use super::{codec::{self, Frame, Op, Phase, Status, Stream}, crypto, hash, hex, id, unhex};
use serde_json::{Value, json};

pub(crate) fn samples() -> Vec<Frame> {
    let mut frames: Vec<_> = [Op::Overview, Op::Tasks, Op::Questions, Op::Entries, Op::Watch, Op::Say].into_iter().map(codec::sample).collect();
    let c = codec::challenge(&codec::sample(Op::Tasks));
    frames.push(c.clone());
    frames.push(codec::proof(&c));
    let p = codec::proof(&codec::challenge(&codec::sample(Op::Say)));
    frames.push(p.clone());
    let mut response = codec::proof(&c);
    response.parent = response.digest(); response.phase = Phase::Response; response.algorithm = 1;
    response.status = Status::Result; response.result = hash(b"fixture result");
    frames.push(response);
    let mut receipt = p.clone(); receipt.parent = p.digest(); receipt.phase = Phase::Receipt; receipt.algorithm = 1;
    receipt.status = Status::Accepted; receipt.result = hash(b"durably admitted fixture");
    frames.push(receipt.clone());
    receipt.status = Status::Uncertain; frames.push(receipt.clone());
    receipt.status = Status::Conflict; frames.push(receipt);
    let mut ack = codec::proof(&codec::challenge(&codec::sample(Op::Watch)));
    ack.parent = ack.digest(); ack.phase = Phase::Response; ack.algorithm = 1;
    ack.status = Status::Watching; ack.result = hash(b"fixture watch ack");
    ack.stream = Some(Stream { id: id(14), sequence: 0, previous: [0; 32] });
    frames.push(ack.clone());
    let mut entry = ack.clone(); entry.phase = Phase::Stream; entry.status = Status::Entry;
    entry.stream.as_mut().unwrap().sequence = 1; entry.stream.as_mut().unwrap().previous = ack.digest();
    entry.result = hash(b"fixture entry"); frames.push(entry.clone());
    entry.status = Status::Gap; frames.push(entry.clone());
    entry.status = Status::Revoked; frames.push(entry);
    frames
}

#[test]
fn record_research_vectors_only_when_explicitly_requested() {
    if std::env::var_os("NOVA_B2_RESEARCH_RECORD").as_deref() != Some(std::ffi::OsStr::new("1")) { return; }
    let positive: Vec<_> = samples().iter().enumerate().map(|(index, frame)| {
        let bytes = frame.encode().unwrap();
        json!({"name":format!("research-r0-{index}"), "phase":frame.phase as u8, "algorithm":frame.algorithm,
            "public_key":hex(&if frame.algorithm == 1 { crypto::owner_public() } else { crypto::device_public() }),
            "preimage":hex(&bytes), "sha256":hex(&hash(&bytes)), "signature":hex(&crypto::sign(frame).unwrap())})
    }).collect();
    let mut negative = Vec::new();
    let sample = codec::sample(Op::Tasks);
    let good = sample.encode().unwrap();
    let mut semantic = good.clone(); let status = semantic.len() - 34;
    semantic[status] = Status::Accepted as u8; // A correctly signed but forbidden Hello/status combination.
    negative.push(json!({"name":"signed-semantic-invalid", "reference":1, "preimage":hex(&semantic),
        "signature":hex(&crypto::sign_raw_fixture(2, &semantic))}));
    negative.push(json!({"name":"double-hash-instead-of-message", "reference":1, "preimage":hex(&good),
        "signature":hex(&crypto::sign_raw_fixture(2, &hash(&good)))}));
    let mut unsupported = good.clone();
    let op_offset = codec::MAGIC.len() + 2 + 96 + 8 + 32;
    unsupported[op_offset] = 99; // H4 is closed even if a key signs it.
    negative.push(json!({"name":"signed-H4-operation", "reference":1, "preimage":hex(&unsupported),
        "signature":hex(&crypto::sign_raw_fixture(2, &unsupported))}));
    let result = json!({"research_only":true, "production_release":false, "schema":"NOVA-PHONE-B2-RESEARCH-R0",
        "positive":positive, "negative":negative});
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/b2_research/vectors.json");
    std::fs::write(path, serde_json::to_string_pretty(&result).unwrap() + "\n").unwrap();
}

fn retained() -> Value { serde_json::from_str(include_str!("vectors.json")).unwrap() }

fn phase(n: u64) -> Phase {
    match n { 1 => Phase::Hello, 2 => Phase::Challenge, 3 => Phase::ReadProof, 4 => Phase::SayProof,
        5 => Phase::Response, 6 => Phase::Receipt, 7 => Phase::Stream, _ => panic!("bad retained purpose"), }
}

#[test]
fn retained_vectors_and_new_signatures_verify_with_single_codec() {
    let data = retained();
    assert_eq!(data["research_only"], true); assert_eq!(data["production_release"], false);
    let vectors = data["positive"].as_array().unwrap();
    assert_eq!(vectors.len(), samples().len(), "record the explicitly non-production research set first");
    for (vector, sample) in vectors.iter().zip(samples()) {
        let bytes = unhex(vector["preimage"].as_str().unwrap());
        let public = unhex(vector["public_key"].as_str().unwrap());
        let signature = unhex(vector["signature"].as_str().unwrap());
        assert_eq!(bytes, sample.encode().unwrap());
        assert_eq!(vector["phase"], sample.phase as u8);
        assert_eq!(vector["algorithm"], sample.algorithm);
        assert_eq!(vector["sha256"].as_str().unwrap(), hex(&hash(&bytes)));
        assert_eq!(crypto::verify(&bytes, &public, &signature, sample.phase).unwrap(), sample);
        assert_eq!(codec::decode(&bytes).unwrap().encode().unwrap(), bytes);
        // P-256 signatures need not be byte-identical: random signing nonce is allowed.
        crypto::verify(&bytes, &public, &crypto::sign(&sample).unwrap(), sample.phase).unwrap();
    }
    for vector in data["negative"].as_array().unwrap() {
        let reference = &vectors[vector["reference"].as_u64().unwrap() as usize];
        assert!(crypto::verify(&unhex(vector["preimage"].as_str().unwrap()), &unhex(reference["public_key"].as_str().unwrap()),
            &unhex(vector["signature"].as_str().unwrap()), phase(reference["phase"].as_u64().unwrap())).is_err(), "{vector}");
    }
}

#[test]
fn every_encoded_byte_truncation_role_and_encoding_tamper_is_rejected() {
    let data = retained();
    for vector in data["positive"].as_array().unwrap() {
        let bytes = unhex(vector["preimage"].as_str().unwrap());
        let public = unhex(vector["public_key"].as_str().unwrap());
        let signature = unhex(vector["signature"].as_str().unwrap());
        let purpose = phase(vector["phase"].as_u64().unwrap());
        for index in 0..bytes.len() {
            let mut bad = bytes.clone(); bad[index] ^= 1;
            assert!(crypto::verify(&bad, &public, &signature, purpose).is_err(), "unsigned field byte {index}");
            assert!(codec::decode(&bytes[..index]).is_err(), "truncated frame {index}");
        }
        let mut extra = bytes.clone(); extra.push(0);
        assert!(crypto::verify(&extra, &public, &signature, purpose).is_err());
        assert!(crypto::verify(&bytes, &public, &signature[..63], purpose).is_err());
        let wrong_purpose = if purpose == Phase::Hello { Phase::ReadProof } else { Phase::Hello };
        assert!(crypto::verify(&bytes, &public, &signature, wrong_purpose).is_err());
        let mut wrong_key = public.clone(); wrong_key[1] ^= 1;
        assert!(crypto::verify(&bytes, &wrong_key, &signature, purpose).is_err());
        let mut bad_sig = signature.clone(); bad_sig[0] ^= 1;
        assert!(crypto::verify(&bytes, &public, &bad_sig, purpose).is_err());
        if vector["algorithm"] == 2 {
            assert!(crypto::verify(&bytes, &public, &crypto::reflected_s(&signature), purpose).is_err());
            let mut zero_r = signature.clone(); zero_r[..32].fill(0);
            assert!(crypto::verify(&bytes, &public, &zero_r, purpose).is_err());
            let mut zero_s = signature.clone(); zero_s[32..].fill(0);
            assert!(crypto::verify(&bytes, &public, &zero_s, purpose).is_err());
            let mut der = vec![0x30, 0x44, 0x02, 0x20]; der.extend(&signature[..32]); der.extend([0x02, 0x20]); der.extend(&signature[32..]);
            assert!(crypto::verify(&bytes, &public, &der, purpose).is_err());
        }
    }
    assert!(codec::decode(&vec![0; codec::MAX_FRAME + 1]).is_err());
}

#[test]
fn operation_specific_semantics_and_no_text_normalization() {
    let mut f = codec::sample(Op::Say);
    f.intent.message = None; assert!(f.encode().is_err());
    f = codec::sample(Op::Tasks); f.intent.session = 7; assert!(f.encode().is_err());
    f = codec::sample(Op::Watch); f.intent.incarnation = [0; 32]; assert!(f.encode().is_err());
    f = codec::sample(Op::Tasks); f.intent.project = "é".into();
    let composed = f.digest(); f.intent.project = "e\u{301}".into();
    assert_ne!(composed, f.digest(), "never normalize signed text");
    f.intent.project = "x".repeat(codec::MAX_PROJECT + 1); assert!(f.encode().is_err());
    f.intent.project = "bad\0project".into(); assert!(f.encode().is_err());
}
