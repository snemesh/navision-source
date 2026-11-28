// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The computer's voices for what the phone speaks itself (tag 34, docs/phone/b2-voices.md): the voice the computer's
//! talk speaks with now and the voices of its provider. In a direct lease the phone opens the provider's stream and
//! names the voice there, so the person may choose another one of this list for the phone alone; the computer's own
//! choice does not change. Values, encoding and their bounds only.
use super::Result;
use crate::wire::{record, Wire, R, W};

/// Voices in one answer (the generic list's bound). A provider with more is cut to these, said so by `complete`.
pub const MAX_VOICES: usize = 128;
/// A voice's id or the name it is shown by, a model's name (`voice_direct::MAX_NAME`).
pub const MAX_VOICE_NAME: usize = super::voice_direct::MAX_NAME;
/// What the provider says of a voice, in its own words.
pub const MAX_VOICE_NOTE: usize = 512;
/// Languages a voice is named native in.
pub const MAX_VOICE_LANGUAGES: usize = 16;

/// Whose voice it sounds like, when the provider says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceGender { Unknown, Male, Female }

/// One voice of the provider: `id` is what the provider's stream is asked for, `name` what a picker shows (the id when
/// the provider gives no other), `languages` the ones it is native in (empty: none named; it speaks every language of
/// the model all the same), `note` the provider's own words about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceRow { pub id: String, pub name: String, pub gender: VoiceGender, pub languages: Vec<String>, pub note: String }

/// The voice the computer's talk speaks with now: what a reply's `Speak` and a streamed lease's `Taken` name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spoken { pub model: String, pub voice: String, pub language: String }

record!(VoiceRow { id, name, gender, languages, note });
record!(Spoken { model, voice, language });

impl Wire for VoiceGender {
    fn put(&self, w: &mut W) -> Result<()> { match self { Self::Unknown => 0u8, Self::Male => 1, Self::Female => 2 }.put(w) }
    fn get(r: &mut R<'_>) -> Result<Self> {
        Ok(match u8::get(r)? { 0 => Self::Unknown, 1 => Self::Male, 2 => Self::Female, _ => return Err("voice gender") })
    }
}

fn require(ok: bool) -> Result<()> { if ok { Ok(()) } else { Err("typed semantics") } }
/// A name as it is sent to the provider or shown: not blank, bounded, one line.
fn name(s: &str) -> Result<()> { require(!s.trim().is_empty() && s.len() <= MAX_VOICE_NAME && !s.chars().any(char::is_control)) }
fn language(s: &str) -> Result<()> {
    require(!s.is_empty() && s.len() <= super::voice_direct::MAX_LANGUAGE && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// The voice in force and the provider's voices: each voice once, every field within its bound.
pub(super) fn validate(spoken: &Spoken, voices: &[VoiceRow]) -> Result<()> {
    name(&spoken.model)?;
    name(&spoken.voice)?;
    language(&spoken.language)?;
    require(voices.len() <= MAX_VOICES)?;
    for (i, v) in voices.iter().enumerate() {
        name(&v.id)?;
        name(&v.name)?;
        require(v.note.len() <= MAX_VOICE_NOTE && !v.note.chars().any(char::is_control))?;
        require(v.languages.len() <= MAX_VOICE_LANGUAGES && v.languages.iter().enumerate().all(|(n, l)| !v.languages[..n].contains(l)))?;
        for l in &v.languages { language(l)?; }
        require(!voices[..i].iter().any(|o| o.id == v.id))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str) -> VoiceRow {
        VoiceRow { id: id.into(), name: id.into(), gender: VoiceGender::Female, languages: vec!["ru".into()], note: "A warm Russian female voice.".into() }
    }
    fn spoken() -> Spoken { Spoken { model: "tts-rt-v2".into(), voice: "Nina".into(), language: "ru".into() } }

    #[test]
    fn genders_keep_their_tags() {
        for (n, g) in [VoiceGender::Unknown, VoiceGender::Male, VoiceGender::Female].into_iter().enumerate() {
            let mut w = W(vec![]);
            g.put(&mut w).unwrap();
            assert_eq!(w.0, [n as u8]);
            assert_eq!(VoiceGender::get(&mut R { bytes: &w.0, at: 0 }).unwrap(), g);
        }
        assert!(VoiceGender::get(&mut R { bytes: &[3], at: 0 }).is_err());
    }

    #[test]
    fn a_list_names_each_voice_once_within_its_bounds() {
        validate(&spoken(), &[row("Nina"), row("Andrei")]).unwrap();
        validate(&spoken(), &[]).unwrap();
        // The voice in force need not be in the list: a provider may have dropped it, or the list was cut.
        validate(&spoken(), &[row("Andrei")]).unwrap();
        assert!(validate(&spoken(), &[row("Nina"), row("Nina")]).is_err(), "a voice twice");
        assert!(validate(&spoken(), &[row(" ")]).is_err(), "a blank id");
        assert!(validate(&spoken(), &[VoiceRow { name: String::new(), ..row("Nina") }]).is_err(), "nothing to show it by");
        assert!(validate(&spoken(), &[VoiceRow { note: "a\nb".into(), ..row("Nina") }]).is_err(), "a note of two lines");
        assert!(validate(&spoken(), &[VoiceRow { note: "x".repeat(MAX_VOICE_NOTE + 1), ..row("Nina") }]).is_err());
        assert!(validate(&spoken(), &[VoiceRow { languages: vec!["ru".into(), "ru".into()], ..row("Nina") }]).is_err(), "a language twice");
        assert!(validate(&spoken(), &[VoiceRow { languages: vec!["русский".into()], ..row("Nina") }]).is_err(), "not a language code");
        assert!(validate(&Spoken { voice: String::new(), ..spoken() }, &[]).is_err(), "no voice in force");
        assert!(validate(&Spoken { language: String::new(), ..spoken() }, &[]).is_err());
        let many: Vec<_> = (0..=MAX_VOICES).map(|n| row(&format!("v{n}"))).collect();
        assert!(validate(&spoken(), &many).is_err(), "more than an answer holds");
        validate(&spoken(), &many[..MAX_VOICES]).unwrap();
    }
}
