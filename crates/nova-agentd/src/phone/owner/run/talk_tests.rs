// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The phone's voice end to end (plan R8): the nova-phone client's `voice::claim` → relay → TLS → the production owner
//! → the real Hub actor and a real `nova-voxd --fake` (counting ear, silent voice: no network, no keys). The lease is
//! granted, the phone's audio is acknowledged and heard as a phrase, the agent's answer comes back as speech chunks
//! in order and is told spoken, and `Release` ends the lease with its reason. `scripts/check-phone-stand` runs it.
use super::{harness::{Stand, GRANTED}, End};
use crate::phone::{d1_fixture::{Keys, Rng}, owner::admission::Profile};
use nova_phone::app::{client, voice::{Codec, Down, LostReason, Up, MAX_VOICE_FRAME}};
use nova_phone::app::voice_direct::{DirectRefusal, Outcome, Purpose, Region};
use std::io::{Read, Write};

fn up(conn: &mut crate::phone::owner::tls_client::Phone, frame: Up) {
    let body = frame.encode().unwrap();
    let tls = conn.stream_for_tests();
    tls.write_all(&(body.len() as u32).to_be_bytes()).unwrap();
    tls.write_all(&body).unwrap();
    tls.flush().unwrap();
}
fn down(conn: &mut crate::phone::owner::tls_client::Phone) -> Down {
    let tls = conn.stream_for_tests();
    let mut n = [0; 4];
    tls.read_exact(&mut n).unwrap();
    let n = u32::from_be_bytes(n) as usize;
    assert!(n <= MAX_VOICE_FRAME);
    let mut body = vec![0; n];
    tls.read_exact(&mut body).unwrap();
    Down::decode(&body).unwrap()
}
/// Frames until `stop` says so, all of them.
fn until(conn: &mut crate::phone::owner::tls_client::Phone, stop: impl Fn(&Down) -> bool) -> Vec<Down> {
    let mut got = vec![];
    loop { let d = down(conn); let last = stop(&d); got.push(d); if last { return got; } }
}

#[test]
#[ignore = "needs the nova-phoned and nova-voxd binaries: scripts/check-phone-stand"]
fn a_talk_lease_hears_the_phone_speaks_the_answer_and_ends_on_release() {
    if std::env::var_os("NOVA_VOXD").is_none() { return; }
    // SAFETY-free in edition 2021: only this test reads it, and `voxd()` reads it when the lease starts.
    std::env::set_var("NOVA_VOXD_FAKE", "1");
    let Some(s) = Stand::quiet(Profile::ONE) else { return };
    let session = s.r.dispatcher(GRANTED[0]).expect("the project's dispatcher talks by voice");
    let target = s.target_of(session, GRANTED[0]);
    let mut conn = s.open().unwrap();
    client::voice::claim(&s.device(), &Keys, &mut Rng, &mut conn, target).unwrap();
    let Down::Lease { window, ingress_rate, egress_rate, codec, .. } = down(&mut conn) else { panic!("a lease first") };
    assert_eq!((window, ingress_rate, egress_rate, codec), (25, 16_000, 24_000, Codec::Pcm16));
    // 200 ms of audio, then a gap: one phrase, heard by the counting ear and sent to the session as heard words.
    up(&mut conn, Up::Audio { seq: 0, codec: Codec::Pcm16, payload: vec![1; 10 * 640] });
    up(&mut conn, Up::Discontinuity { seq: 10 });
    let got = until(&mut conn, |d| matches!(d, Down::Heard { done: true, .. }));
    assert!(got.contains(&Down::Ack { through: 9 }), "{got:?}");
    assert_eq!(got.last(), Some(&Down::Heard { text: "Фраза 1: 200 мс.".into(), done: true }));
    // The agent answers: its text, then speech chunks numbered in a row from 0, then spoken.
    s.r.gateway.on_hub(move |hub| { hub.phone_test_said(session, "Сборка прошла, все тесты зелёные. ", std::time::Instant::now()); Ok(()) })
        .unwrap();
    let got = until(&mut conn, |d| matches!(d, Down::Spoken { .. }));
    assert!(got.iter().any(|d| matches!(d, Down::Says { text, .. } if text.contains("Сборка прошла"))), "{got:?}");
    let chunks: Vec<u32> = got.iter().filter_map(|d| if let Down::Speech { chunk, .. } = d { Some(*chunk) } else { None }).collect();
    assert!(!chunks.is_empty() && chunks.iter().enumerate().all(|(i, c)| *c as usize == i), "{chunks:?}");
    up(&mut conn, Up::Played { utterance: 0, through: *chunks.last().unwrap() });
    up(&mut conn, Up::Release);
    assert_eq!(until(&mut conn, |d| matches!(d, Down::LeaseLost { .. })).last(), Some(&Down::LeaseLost { reason: LostReason::Released }));
    client::Connection::end(&mut conn).ok();
    assert_eq!(s.ended(), End::Answered("talk"));
}

#[test]
#[ignore = "needs the nova-phoned and nova-voxd binaries: scripts/check-phone-stand"]
fn a_direct_lease_takes_phrases_answers_each_once_and_issues_keys_only_with_a_stored_key() {
    if std::env::var_os("NOVA_VOXD").is_none() { return; }
    // Only this test reads them; `voxd()` passes them to the fake when a lease starts (no network, no keys).
    std::env::set_var("NOVA_VOXD_FAKE", "1");
    std::env::remove_var("NOVA_FAKE_KEYS");
    let Some(s) = Stand::start(Profile::ONE) else { return };
    let session = s.r.dispatcher(GRANTED[0]).expect("the project's dispatcher talks by voice");
    let target = s.target_of(session, GRANTED[0]);
    // No Soniox key on the computer: refused, and the lease ends — never audio instead.
    let mut conn = s.open().unwrap();
    client::voice::claim(&s.device(), &Keys, &mut Rng, &mut conn, target.clone()).unwrap();
    assert!(matches!(down(&mut conn), Down::Lease { .. }));
    up(&mut conn, Up::Direct);
    assert_eq!(down(&mut conn), Down::DirectRefused { reason: DirectRefusal::Unavailable });
    client::Connection::end(&mut conn).ok();
    assert_eq!(s.ended(), End::Answered("talk"));
    // The computer's voices are asked of the same service (docs/phone/b2-voices.md): none without the key either.
    super::voices_tests::none_without_a_key(&s);
    // With a key: granted with the region and the dictation's hints.
    std::env::set_var("NOVA_FAKE_KEYS", "soniox");
    super::voices_tests::told_with_a_key(&s);
    let mut conn = s.open().unwrap();
    client::voice::claim(&s.device(), &Keys, &mut Rng, &mut conn, target).unwrap();
    assert!(matches!(down(&mut conn), Down::Lease { .. }));
    up(&mut conn, Up::Direct);
    let Down::Direct { region, hints } = down(&mut conn) else { panic!("granted") };
    assert_eq!(region, Region::Us);
    assert!(hints.languages.contains(&"ru".to_string()), "{hints:?}");
    up(&mut conn, Up::Key { request: 1, purpose: Purpose::Stt });
    let Down::Key { request: 1, key, .. } = down(&mut conn) else { panic!("an STT key") };
    assert!(key.0.starts_with("fake-temporary-") && !format!("{key:?}").contains("fake-temporary"));
    // The phrase goes to the dispatcher; its echo comes back as the turn's one reply.
    let turn = [7; 32];
    up(&mut conn, Up::Phrase { turn, text: "Покажи задачи".into() });
    let got = until(&mut conn, |d| matches!(d, Down::Reply { .. }));
    let Some(Down::Reply { turn: t, outcome: Outcome::Speak { utterance, text, voice, .. } }) = got.last() else { panic!("{got:?}") };
    // The echo agent repeats what the session was given: the phrase under the Hub's note to the agent about words
    // heard by the microphone. So the reply begins as an echo and ends with the phrase.
    assert!(*t == turn && text.starts_with("echo: ") && text.ends_with("Покажи задачи"), "{text:?}");
    assert!(!voice.is_empty(), "the computer's voice, named");
    up(&mut conn, Up::Key { request: 2, purpose: Purpose::Tts { turn, utterance: *utterance } });
    assert!(matches!(down(&mut conn), Down::Key { request: 2, .. }));
    // The same phrase again is never said again: the next frame is the lease's end, not a second reply.
    up(&mut conn, Up::Phrase { turn, text: "Покажи задачи".into() });
    up(&mut conn, Up::Release);
    assert_eq!(down(&mut conn), Down::LeaseLost { reason: LostReason::Released });
    client::Connection::end(&mut conn).ok();
    assert_eq!(s.ended(), End::Answered("talk"));
    // Streamed (`DirectStream`, in this test: the process's environment is shared by tests running at once): told the
    // turn taken first, its speech keyed then, the reply in pieces (at the colon) and one terminal saying how many.
    let mut conn = s.open().unwrap();
    client::voice::claim(&s.device(), &Keys, &mut Rng, &mut conn, s.target_of(session, GRANTED[0])).unwrap();
    assert!(matches!(down(&mut conn), Down::Lease { .. }));
    up(&mut conn, Up::DirectStream);
    assert!(matches!(down(&mut conn), Down::Direct { region: Region::Us, .. }));
    let turn = [8; 32];
    up(&mut conn, Up::Phrase { turn, text: "Покажи задачи".into() });
    let Down::Taken { turn: t, utterance, voice, .. } = down(&mut conn) else { panic!("taken first") };
    assert!(t == turn && !voice.is_empty());
    up(&mut conn, Up::Key { request: 3, purpose: Purpose::Tts { turn, utterance } });
    let mut got = until(&mut conn, |d| matches!(d, Down::Reply { .. }));
    if !got.iter().any(|d| matches!(d, Down::Key { request: 3, .. })) { got.push(down(&mut conn)); }
    assert!(got.iter().any(|d| matches!(d, Down::Key { request: 3, .. })), "the key as soon as asked: {got:?}");
    let pieces: Vec<(u32, &str)> = got.iter().filter_map(|d| match d { Down::Piece { index, text, .. } => Some((*index, text.as_str())), _ => None }).collect();
    // The echo of the Hub's note and the phrase, at their clauses: numbered in a row from 0, the phrase last.
    assert!(pieces.len() >= 2 && pieces.iter().enumerate().all(|(n, p)| p.0 as usize == n), "{pieces:?}");
    assert!(pieces[0].1.starts_with("echo") && pieces.last().is_some_and(|p| p.1.ends_with("Покажи задачи")), "{pieces:?}");
    assert!(got.contains(&Down::Reply { turn, outcome: Outcome::Streamed { utterance, pieces: pieces.len() as u32 } }), "{got:?}");
    up(&mut conn, Up::Release);
    assert_eq!(down(&mut conn), Down::LeaseLost { reason: LostReason::Released });
    client::Connection::end(&mut conn).ok();
    assert_eq!(s.ended(), End::Answered("talk"));
}
