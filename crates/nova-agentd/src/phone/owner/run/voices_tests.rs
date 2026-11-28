// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The computer's voices from the phone end to end (docs/phone/b2-voices.md): the nova-phone client's `client::voices` →
//! relay → TLS → the production owner → a real `nova-voxd` (run with `--fake`: no network, no keys). What the service
//! answers depends on the process's environment (`NOVA_FAKE_KEYS`), which tests running at once share: the two asks
//! that need `nova-voxd` are steps of the direct lease's test (`talk_tests`), which owns that environment.
use super::{harness::{registration, Stand}, End};
use crate::phone::{d1_fixture::{keys, Keys, Rng}, owner::{admission::{Profile, Refusal}, feed::Change, ports::Registration}};
use nova_phone::{app::{client, VoiceGender, MAX_VOICES}, ErrorCode};

/// The provider lists nothing without its key: the owner's signed «not now», never an empty list.
pub(super) fn none_without_a_key(s: &Stand) {
    assert_eq!(client::voices(&s.device(), &Keys, &mut Rng, &mut s.open().unwrap()).unwrap(), Err(ErrorCode::Unavailable));
    assert_eq!(s.ended(), End::Answered("voices"));
}

/// With a key: the voice in force and the provider's voices, within the contract's bounds; asked again, the same.
pub(super) fn told_with_a_key(s: &Stand) {
    let told = client::voices(&s.device(), &Keys, &mut Rng, &mut s.open().unwrap()).unwrap().expect("the computer's voices");
    assert_eq!(s.ended(), End::Answered("voices"));
    assert!(!told.spoken.voice.is_empty() && !told.spoken.model.is_empty() && !told.spoken.language.is_empty(), "{:?}", told.spoken);
    assert!(told.complete && told.voices.len() <= MAX_VOICES && told.voices.len() > 8, "{} voices", told.voices.len());
    let nina = told.voices.iter().find(|v| v.id == "Nina").expect("the provider's Nina");
    assert_eq!((nina.name.as_str(), nina.gender, nina.languages.as_slice()), ("Nina", VoiceGender::Female, &["ru".to_string()][..]));
    assert!(nina.note.contains("Russian"), "the provider's own words: {:?}", nina.note);
    let again = client::voices(&s.device(), &Keys, &mut Rng, &mut s.open().unwrap()).unwrap().expect("again");
    assert_eq!(s.ended(), End::Answered("voices"));
    assert_eq!(again, told, "the owner keeps nothing between two asks");
}

#[test]
#[ignore = "needs the nova-phoned binary: scripts/check-phone-stand"]
fn a_device_that_may_only_read_is_told_no_voices() {
    let Some(s) = Stand::quiet(Profile::DECISIONS) else { return };
    // It speaks nothing itself: refused before any challenge, and `nova-voxd` is never asked.
    s.update(Change::Live(Registration { grant: 2, say: false, ..registration(2) }));
    let sent = client::voices(&keys::pinned(2), &Keys, &mut Rng, &mut s.open().unwrap());
    assert!(matches!(sent, Err(client::Error::Transport { after_proof: false, .. })), "{sent:?}");
    assert_eq!(s.ended(), End::Refused(Refusal::Forbidden));
}
