// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Retained vectors of the voice frames (plan R8): every `Up` and `Down` frame as bytes, and negatives an independent
//! implementation must refuse. Frames are deterministic (no signature), so the file is checked byte for byte.
//! `NOVA_VOICE_RECORD=yes` rewrites it.
use nova_phone::app::voice::*;
use nova_phone::app::voice_direct::{DirectRefusal, Hints, Key, KeyRefusal, Outcome, PieceKind, Purpose, Region, Silence};
use serde_json::{json, Value};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/voice/vectors.json");

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }
fn unhex(s: &str) -> Vec<u8> { (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect() }

fn ups() -> Vec<(&'static str, Up)> {
    vec![("audio", Up::Audio { seq: 1, codec: Codec::Pcm16, payload: (0..640u32).map(|i| i as u8).collect() }), ("discontinuity", Up::Discontinuity { seq: 9 }),
        ("played", Up::Played { utterance: 2, through: 5 }), ("cut", Up::Cut { utterance: 2, confirmed: 3, rest: true }), ("release", Up::Release),
        ("direct", Up::Direct), ("phrase", Up::Phrase { turn: [5; 32], text: "Покажи задачи".into() }),
        ("key-stt", Up::Key { request: 1, purpose: Purpose::Stt }), ("key-tts", Up::Key { request: 2, purpose: Purpose::Tts { turn: [5; 32], utterance: 0 } }),
        ("cut-turn", Up::CutTurn { turn: [5; 32], started: true }), ("direct-stream", Up::DirectStream),
        // Reading a reply aloud (23.11): appended, the frames above unchanged.
        ("read", Up::Read { turn: [8; 32], entry: 15_364 })]
}
fn downs() -> Vec<(&'static str, Down)> {
    vec![("lease", Down::Lease { lease: [7; 32], window: 25, ingress_rate: INGRESS_RATE, egress_rate: EGRESS_RATE, codec: Codec::Pcm16 }),
        ("ack", Down::Ack { through: 1 }), ("heard", Down::Heard { text: "Привет".into(), done: true }), ("quick", Down::Quick { text: "Секунду.".into() }),
        ("says", Down::Says { utterance: 2, text: "Готово.".into() }),
        ("speech", Down::Speech { utterance: 2, chunk: 0, sample: 0, codec: Codec::Pcm16, payload: vec![0, 1, 2, 3] }),
        ("spoken", Down::Spoken { utterance: 2 }), ("lease-lost", Down::LeaseLost { reason: LostReason::Replaced }), ("lease-full", Down::LeaseLost { reason: LostReason::Full }),
        ("direct", Down::Direct { region: Region::Us, hints: Hints { languages: vec!["ru".into(), "en".into()], terms: vec!["Novision".into()],
            text: Some("«Novision» произносится как «нова вижн».".into()) } }),
        ("direct-plain", Down::Direct { region: Region::Eu, hints: Hints::default() }),
        ("direct-refused", Down::DirectRefused { reason: DirectRefusal::Voice }),
        ("reply-speak", Down::Reply { turn: [5; 32], outcome: Outcome::Speak { utterance: 0, text: "Две задачи ждут ответа.".into(), model: "tts-rt-v2".into(),
            voice: "Andrei".into(), language: "ru".into() } }),
        ("reply-quiet", Down::Reply { turn: [6; 32], outcome: Outcome::Silent(Silence::Quiet) }),
        ("reply-aside", Down::Reply { turn: [6; 32], outcome: Outcome::Silent(Silence::Aside) }),
        ("reply-cut", Down::Reply { turn: [6; 32], outcome: Outcome::Silent(Silence::Cut) }),
        ("reply-refused", Down::Reply { turn: [6; 32], outcome: Outcome::Silent(Silence::Refused) }),
        ("reply-no-voice", Down::Reply { turn: [6; 32], outcome: Outcome::NoVoice }),
        ("key", Down::Key { request: 2, key: Key("temp:fake".into()), expires_at: 1_800_000_000 }),
        ("key-refused", Down::KeyRefused { request: 3, reason: KeyRefusal::Budget }),
        // Streamed leases (`Up::DirectStream`, 19.11): appended, the frames above unchanged.
        ("taken", Down::Taken { turn: [5; 32], utterance: 1, model: "tts-rt-v2".into(), voice: "Andrei".into(), language: "ru".into() }),
        ("piece-quick", Down::Piece { turn: [5; 32], index: 0, kind: PieceKind::Quick, text: "Секунду, гляну.".into() }),
        ("piece-words", Down::Piece { turn: [5; 32], index: 1, kind: PieceKind::Words, text: "Две задачи ждут ответа.".into() }),
        ("piece-paragraph", Down::Piece { turn: [5; 32], index: 2, kind: PieceKind::Paragraph, text: "Ещё одна готова.".into() }),
        ("reply-streamed", Down::Reply { turn: [5; 32], outcome: Outcome::Streamed { utterance: 1, pieces: 3 } })]
}
fn negatives() -> Vec<(&'static str, Vec<u8>)> {
    let release = Up::Release.encode().unwrap();
    let mut magic = release.clone();
    magic[0] ^= 1;
    let mut odd = Up::Audio { seq: 1, codec: Codec::Pcm16, payload: vec![0; 2] }.encode().unwrap();
    let len = odd.len();
    odd[len - 3] = 3; // the payload length (last byte of its u32) says 3 bytes: half a sample
    odd.push(0);
    vec![("magic", magic), ("trailing", [release.clone(), vec![0]].concat()), ("unknown-tag", [&release[..release.len() - 1], &[99]].concat()),
        ("odd-audio", odd), ("empty-phrase", empty_phrase()), ("bad-language", bad_language()), ("empty-key", empty_key()), ("voiceless-reply", voiceless()),
        ("zero-window", { let mut l = downs()[0].1.encode().unwrap(); let n = l.len(); l[n - 11] = 0; l[n - 10] = 0; l }),
        ("empty-piece", frame(&[&[15u8][..], &[5; 32], &0u32.to_be_bytes(), &[2], &0u32.to_be_bytes()].concat())),
        ("streamed-nothing", frame(&[&[11u8][..], &[5; 32], &[4], &1u32.to_be_bytes(), &0u32.to_be_bytes()].concat())),
        ("read-no-entry", frame(&[&[11u8][..], &[8; 32], &0u64.to_be_bytes()].concat())),
        ("voiceless-taken", frame(&[&[14u8][..], &[5; 32], &1u32.to_be_bytes(), &0u32.to_be_bytes(), &0u32.to_be_bytes(), &0u32.to_be_bytes()].concat()))]
}

/// A frame body of `head` (magic and profile) and these bytes.
fn frame(bytes: &[u8]) -> Vec<u8> { [&Up::Release.encode().unwrap()[..VOICE_MAGIC.len() + 2], bytes].concat() }
fn empty_phrase() -> Vec<u8> { frame(&[&[7u8][..], &[5; 32], &0u32.to_be_bytes()].concat()) }
fn bad_language() -> Vec<u8> {
    let hint = b"r u";
    frame(&[&[9u8, 1][..], &1u16.to_be_bytes(), &(hint.len() as u32).to_be_bytes(), hint, &0u16.to_be_bytes(), &[0]].concat())
}
fn empty_key() -> Vec<u8> { frame(&[&[12u8][..], &2u32.to_be_bytes(), &0u32.to_be_bytes(), &0u64.to_be_bytes()].concat()) }
fn voiceless() -> Vec<u8> {
    let text = "Готово.".as_bytes();
    frame(&[&[11u8][..], &[6; 32], &[1], &0u32.to_be_bytes(), &(text.len() as u32).to_be_bytes(), text, &0u32.to_be_bytes(), &0u32.to_be_bytes(),
        &0u32.to_be_bytes()].concat())
}

fn current() -> Value {
    json!({"magic": "NAVISION-CONNECT-VOICE-1", "profile": 1,
        "up": ups().iter().map(|(n, u)| json!({"name": n, "frame": hex(&u.encode().unwrap())})).collect::<Vec<_>>(),
        "down": downs().iter().map(|(n, d)| json!({"name": n, "frame": hex(&d.encode().unwrap())})).collect::<Vec<_>>(),
        "negative": negatives().iter().map(|(n, f)| json!({"name": n, "frame": hex(f)})).collect::<Vec<_>>()})
}

#[test]
fn record_only_with_explicit_environment() {
    if std::env::var("NOVA_VOICE_RECORD").as_deref() != Ok("yes") { return; }
    std::fs::write(FILE, serde_json::to_string_pretty(&current()).unwrap() + "\n").unwrap();
}

#[test]
fn retained_frames_decode_to_their_values_and_negatives_are_refused() {
    let retained: Value = serde_json::from_str(include_str!("vectors.json")).unwrap();
    assert_eq!(retained, current(), "the frames' bytes never change under the same magic");
    for (v, (_, u)) in retained["up"].as_array().unwrap().iter().zip(ups()) { assert_eq!(Up::decode(&unhex(v["frame"].as_str().unwrap())).unwrap(), u); }
    for (v, (_, d)) in retained["down"].as_array().unwrap().iter().zip(downs()) { assert_eq!(Down::decode(&unhex(v["frame"].as_str().unwrap())).unwrap(), d); }
    for v in retained["negative"].as_array().unwrap() {
        let f = unhex(v["frame"].as_str().unwrap());
        assert!(Up::decode(&f).is_err() && Down::decode(&f).is_err() || v["name"] == "zero-window" && Down::decode(&f).is_err(), "{}", v["name"]);
    }
}
