// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! voices(): the computer's voices are the owner's answer to this ask — the voice in force and the list — or the
//! owner's typed refusal; anything else is no answer.
use super::*;

fn spoken() -> Spoken { Spoken { model: "tts-rt-v2".into(), voice: "Nina".into(), language: "ru".into() } }
fn row(id: &str) -> VoiceRow { VoiceRow { id: id.into(), name: id.into(), gender: VoiceGender::Female, languages: vec!["ru".into()], note: String::new() } }
fn answering(body: ResultBody) -> Owner { Owner::new(Box::new(move |_, c, p| vec![owner_doc(c, Payload::Result { proof: p, body: body.clone() })])) }

#[test]
fn the_voices_of_the_computer_are_its_answer() {
    let listed = vec![row("Nina"), row("Elena")];
    let mut o = answering(ResultBody::Voices { spoken: spoken(), voices: listed.clone(), complete: true });
    let got = client::voices(&device(), &Keys, &mut Counter(0), &mut o).unwrap();
    assert_eq!(got, Ok(client::Voices { spoken: spoken(), voices: listed, complete: true }));
    assert!(o.ended && o.proofs == 1 && o.decisions == 0, "proven by the request key, as any read");
    for code in [nova_phone::ErrorCode::Unsupported, nova_phone::ErrorCode::Unavailable, nova_phone::ErrorCode::Forbidden] {
        let mut o = answering(ResultBody::Error(code));
        assert_eq!(client::voices(&device(), &Keys, &mut Counter(0), &mut o).unwrap(), Err(code));
    }
}

#[test]
fn another_answer_or_a_voice_named_twice_is_no_answer() {
    let mut o = answering(ResultBody::Mode { target: target(), mode: Mode::Ask, offered: vec![Mode::Ask] });
    assert!(matches!(client::voices(&device(), &Keys, &mut Counter(0), &mut o), Err(Error::Rejected(_))));
    // A list that names a voice twice is no document at all: nobody signs or verifies it.
    let payload = Payload::Result { proof: id(15), body: ResultBody::Voices { spoken: spoken(), voices: vec![row("Nina"), row("Nina")], complete: true } };
    assert_eq!(preimage(&Document { context: full(), payload }, Algorithm::Ed25519, public(true).id()).err(), Some("typed semantics"));
}
