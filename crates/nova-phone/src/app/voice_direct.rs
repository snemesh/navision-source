// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Direct voice of the phone (docs/phone/b2-voice-direct.md, agreed with 642 on 18.11): a talk lease in which the
//! phone hears and speaks itself through Soniox with temporary keys the owner issues, and the voice frames carry
//! words instead of audio. The fields below are what those frames hold besides the existing tags of
//! [`super::voice`]; their tags continue that module's numbering, so an owner or phone of PCM leases is unaffected.
//!
//! Every phrase is named by the phone (`Turn`) and gets exactly one terminal [`Outcome`]; a temporary key is named
//! by the phone's request number and is never shown by `Debug`. A lease the phone opens with `Up::DirectStream`
//! (19.11) also gets each turn's spoken text as it exists — `Down::Taken` when the Hub took the phrase, then
//! `Down::Piece`s (the quick voice's phrase, then the reply's sentences) — and ends a turn so spoken with
//! [`Outcome::Streamed`]; a lease opened with `Up::Direct` gets none of it, as before.
use super::{Id, Result};
use crate::wire::{token_get, token_put, Wire, R, W};

/// The longest text of one reply the phone speaks (Soniox's TTS takes a bounded text; what is past it is told to the
/// Hub as unheard, never cut mid-sentence).
pub const MAX_REPLY: usize = 16 * 1024;
/// Language hints, at most: Soniox's `language_hints` (ISO codes, `ru`, `en`, `pt-BR`).
pub const MAX_LANGUAGES: usize = 8;
pub const MAX_LANGUAGE: usize = 8;
/// Dictionary terms (`context.terms`): the computer's dictionary keeps 200 words of 80 characters.
pub const MAX_TERMS: usize = 200;
pub const MAX_TERM: usize = 320;
/// All terms together and the background text (`context.text`), in bytes.
pub const MAX_TERMS_BYTES: usize = 16 * 1024;
pub const MAX_CONTEXT_TEXT: usize = 8 * 1024;
/// A voice name or id, a model name, a language of speech.
pub const MAX_NAME: usize = 128;
/// A temporary key as Soniox issues it (well below this).
pub const MAX_KEY: usize = 1024;

/// The phone's name of one phrase: random, never reused within a lease (the owner keeps every one it saw).
pub type Turn = Id;

/// Where the owner's Soniox project lives: the phone opens that region's endpoints (no URL travels).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region { Us, Eu }

/// Recognition hints taken from the computer's dictation (its languages and dictionary), as plain Soniox fields; the
/// phone uses them as non-strict hints and chooses model, format and endpointing itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hints { pub languages: Vec<String>, pub terms: Vec<String>, pub text: Option<String> }

/// Why the owner did not take the lease as direct: the lease ends with it, it never falls back to audio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirectRefusal {
    /// The computer's talk speaks with a voice of another provider, or one that does not resolve.
    Voice,
    /// No temporary keys can be issued here (no Soniox key, the voice service failed).
    Unavailable,
    /// `Direct` came after audio, or twice.
    Late,
}

/// Why a phrase's turn ends without speech.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Silence {
    /// The agent said nothing to speak (`[молчу]`, only tools, the turn stopped).
    Quiet,
    /// The words were judged said to someone else: the agent never heard them.
    Aside,
    /// The phone cut the turn before its reply.
    Cut,
    /// The Hub did not take the phrase, or the lease took too many.
    Refused,
}

/// The one terminal result of a phrase.
#[derive(Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Speak `text` with this voice: the computer's talk voice as its settings resolve it now (model, voice name or
    /// id, language; an empty language: the text's own).
    Speak { utterance: u32, text: String, model: String, voice: String, language: String },
    Silent(Silence),
    /// There was a reply, but the computer's voice is not one the phone can speak (another provider now): not spoken,
    /// told to the Hub as unheard.
    NoVoice,
    /// A streamed lease only (`Up::DirectStream`): the turn's spoken text was the pieces `0..pieces` already sent
    /// (`Down::Piece`) as `utterance` (`Down::Taken`); nothing more of it comes, the phone ends its speech after them.
    Streamed { utterance: u32, pieces: u32 },
}

/// What a streamed piece of a turn's spoken text is (`Down::Piece`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PieceKind {
    /// A phrase of the quick voice («Быстрый голос»), said while the agent thinks, before any of its reply.
    Quick,
    /// Whole words of the reply, after the piece before them with a space: up to a clause's end (its first
    /// punctuation mark) or a few words (`nova_words::speech::WORDS`), whichever came first, or the words written by
    /// a short wait (150 ms) with no end yet.
    Words,
    /// Words that begin another message of the reply (a blank line before them in the reply's text).
    Paragraph,
}

/// What a temporary key is for; `Tts` names the reply it speaks (one key per reply). In a streamed lease the reply
/// may be keyed from its `Down::Taken` on, before any of its text exists, and keyed again (a fresh single-use key,
/// a few per turn) whenever its speech stream ended before the turn's terminal `Reply`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose { Stt, Tts { turn: Turn, utterance: u32 } }

/// Why a key was not issued; terminal for its request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyRefusal {
    /// Too soon, or one of this purpose is still outstanding.
    Budget,
    /// Not the current reply (or, streamed, the turn taken now), a reply cut or already keyed, or a streamed turn
    /// past its keys.
    Turn,
    /// Request numbers go up within a lease.
    Order,
    /// The voice service or Soniox did not issue it.
    Unavailable,
}

/// A temporary single-use key; `Debug` never shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(pub String);

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "Key(<redacted> {} bytes)", self.0.len()) }
}

impl std::fmt::Debug for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Speak { utterance, text, model, voice, language } =>
                write!(f, "Speak {{ utterance: {utterance}, text: {} bytes, model: {model:?}, voice: {voice:?}, language: {language:?} }}", text.len()),
            Self::Silent(s) => write!(f, "Silent({s:?})"),
            Self::NoVoice => f.write_str("NoVoice"),
            Self::Streamed { utterance, pieces } => write!(f, "Streamed {{ utterance: {utterance}, pieces: {pieces} }}"),
        }
    }
}

fn require(ok: bool, why: &'static str) -> Result<()> { if ok { Ok(()) } else { Err(why) } }

/// A string within `limit` bytes; `empty`: may it be empty.
fn bounded(s: &str, limit: usize, empty: bool) -> Result<()> { require(s.len() <= limit && (empty || !s.trim().is_empty()), "voice field budget") }

fn language(s: &str) -> Result<()> {
    require(!s.is_empty() && s.len() <= MAX_LANGUAGE && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'), "language hint")
}

/// A list of strings with a count limit of its own (the generic list stops at 128).
fn list_put(items: &[String], w: &mut W, count: usize, check: fn(&str) -> Result<()>) -> Result<()> {
    require(items.len() <= count, "voice list budget")?;
    (items.len() as u16).put(w)?;
    for s in items { check(s)?; s.put(w)?; }
    Ok(())
}
fn list_get(r: &mut R<'_>, count: usize, check: fn(&str) -> Result<()>) -> Result<Vec<String>> {
    let n = u16::get(r)? as usize;
    require(n <= count, "voice list budget")?;
    (0..n).map(|_| { let s = String::get(r)?; check(&s)?; Ok(s) }).collect()
}

impl Hints {
    fn check(&self) -> Result<()> {
        require(self.terms.iter().map(String::len).sum::<usize>() <= MAX_TERMS_BYTES, "terms budget")?;
        if let Some(t) = &self.text { bounded(t, MAX_CONTEXT_TEXT, false)?; }
        Ok(())
    }
}

fn term(s: &str) -> Result<()> { bounded(s, MAX_TERM, false) }

impl Wire for Hints {
    fn put(&self, w: &mut W) -> Result<()> {
        self.check()?;
        list_put(&self.languages, w, MAX_LANGUAGES, language)?;
        list_put(&self.terms, w, MAX_TERMS, term)?;
        self.text.put(w)
    }
    fn get(r: &mut R<'_>) -> Result<Self> {
        let v = Self { languages: list_get(r, MAX_LANGUAGES, language)?, terms: list_get(r, MAX_TERMS, term)?, text: Wire::get(r)? };
        v.check()?;
        Ok(v)
    }
}

macro_rules! tags { ($t:ty, $why:literal { $($v:ident = $n:literal),+ }) => {
    impl Wire for $t {
        fn put(&self, w: &mut W) -> Result<()> { match self { $(Self::$v => $n as u8),+ }.put(w) }
        fn get(r: &mut R<'_>) -> Result<Self> { match u8::get(r)? { $($n => Ok(Self::$v),)+ _ => Err($why) } }
    }
}; }
tags!(Region, "voice region" { Us = 1, Eu = 2 });
tags!(DirectRefusal, "direct refusal" { Voice = 1, Unavailable = 2, Late = 3 });
tags!(Silence, "silence" { Quiet = 1, Aside = 2, Cut = 3, Refused = 4 });
tags!(KeyRefusal, "key refusal" { Budget = 1, Turn = 2, Order = 3, Unavailable = 4 });
tags!(PieceKind, "piece kind" { Quick = 1, Words = 2, Paragraph = 3 });

/// A reply to speak: a text within `MAX_REPLY`, a voice named, short names.
fn speak(text: &str, model: &str, voice: &str, language: &str) -> Result<()> {
    bounded(text, MAX_REPLY, false)?;
    named(model, voice, language)
}

/// A voice to speak with: short names, the voice itself named.
pub(super) fn named(model: &str, voice: &str, language: &str) -> Result<()> {
    for s in [model, voice, language] { bounded(s, MAX_NAME, true)?; }
    require(!voice.is_empty(), "voice name")
}

/// A streamed piece's text: not empty, within `MAX_REPLY` (the owner keeps the whole reply within it too).
pub(super) fn piece(text: &str) -> Result<()> { bounded(text, MAX_REPLY, false) }

impl Wire for Outcome {
    fn put(&self, w: &mut W) -> Result<()> {
        match self {
            Self::Speak { utterance, text, model, voice, language } => {
                speak(text, model, voice, language)?;
                1u8.put(w)?; utterance.put(w)?; text.put(w)?; model.put(w)?; voice.put(w)?; language.put(w)
            }
            Self::Silent(s) => { 2u8.put(w)?; s.put(w) }
            Self::NoVoice => 3u8.put(w),
            Self::Streamed { utterance, pieces } => {
                require(*pieces > 0, "streamed pieces")?;
                4u8.put(w)?; utterance.put(w)?; pieces.put(w)
            }
        }
    }
    fn get(r: &mut R<'_>) -> Result<Self> {
        Ok(match u8::get(r)? {
            1 => {
                let (utterance, text, model, voice, language) = (u32::get(r)?, String::get(r)?, String::get(r)?, String::get(r)?, String::get(r)?);
                speak(&text, &model, &voice, &language)?;
                Self::Speak { utterance, text, model, voice, language }
            }
            2 => Self::Silent(Silence::get(r)?),
            3 => Self::NoVoice,
            4 => {
                let (utterance, pieces) = (u32::get(r)?, u32::get(r)?);
                require(pieces > 0, "streamed pieces")?;
                Self::Streamed { utterance, pieces }
            }
            _ => return Err("outcome"),
        })
    }
}

impl Wire for Purpose {
    fn put(&self, w: &mut W) -> Result<()> {
        match self { Self::Stt => 1u8.put(w), Self::Tts { turn, utterance } => { 2u8.put(w)?; turn.put(w)?; utterance.put(w) } }
    }
    fn get(r: &mut R<'_>) -> Result<Self> {
        match u8::get(r)? { 1 => Ok(Self::Stt), 2 => Ok(Self::Tts { turn: Wire::get(r)?, utterance: u32::get(r)? }), _ => Err("key purpose") }
    }
}

impl Wire for Key {
    fn put(&self, w: &mut W) -> Result<()> {
        require(!self.0.is_empty() && self.0.is_ascii(), "temporary key")?;
        token_put(self.0.as_bytes(), w, MAX_KEY)
    }
    fn get(r: &mut R<'_>) -> Result<Self> {
        let bytes = token_get(r, MAX_KEY)?;
        require(!bytes.is_empty() && bytes.is_ascii(), "temporary key")?;
        Ok(Self(String::from_utf8(bytes).map_err(|_| "temporary key")?))
    }
}

/// A phrase's text: what the phone's recognition finished, not empty.
pub(super) fn phrase(text: &str) -> Result<()> { bounded(text, super::MAX_TEXT, false) }

#[cfg(test)]
mod tests {
    use super::*;

    fn round<T: Wire + PartialEq + std::fmt::Debug>(v: T) {
        let mut w = W(vec![]);
        v.put(&mut w).unwrap();
        let mut r = R { bytes: &w.0, at: 0 };
        assert_eq!(T::get(&mut r).unwrap(), v);
        assert_eq!(r.at, w.0.len());
    }

    #[test]
    fn fields_round_trip_within_their_bounds() {
        round(Hints { languages: vec!["ru".into(), "en".into()], terms: vec!["Novision".into()], text: Some("«Novision» произносится как «нова вижн».".into()) });
        round(Hints::default());
        round(Outcome::Speak { utterance: 3, text: "Готово.".into(), model: "tts-rt-v2".into(), voice: "Andrei".into(), language: "ru".into() });
        round(Outcome::Silent(Silence::Aside));
        round(Outcome::NoVoice);
        round(Outcome::Streamed { utterance: 2, pieces: 5 });
        for k in [PieceKind::Quick, PieceKind::Words, PieceKind::Paragraph] { round(k); }
        round(Purpose::Tts { turn: [4; 32], utterance: 1 });
        round(Key("temp:abc".into()));
        let mut w = W(vec![]);
        assert!(Hints { languages: vec!["ru;drop".into()], ..Hints::default() }.put(&mut w).is_err(), "a language hint is a code");
        assert!(Hints { terms: vec!["x".repeat(MAX_TERM + 1)], ..Hints::default() }.put(&mut w).is_err());
        assert!(Hints { terms: vec!["a".into(); MAX_TERMS + 1], ..Hints::default() }.put(&mut w).is_err());
        assert!(Outcome::Speak { utterance: 0, text: "x".repeat(MAX_REPLY + 1), model: String::new(), voice: "v".into(), language: String::new() }.put(&mut w).is_err());
        assert!(Outcome::Speak { utterance: 0, text: " ".into(), model: String::new(), voice: "v".into(), language: String::new() }.put(&mut w).is_err());
        assert!(Key(String::new()).put(&mut w).is_err());
        assert!(Outcome::Streamed { utterance: 0, pieces: 0 }.put(&mut w).is_err(), "nothing streamed is a silence, not a stream");
    }

    #[test]
    fn a_key_and_a_reply_never_show_their_text_in_debug() {
        assert!(!format!("{:?}", Key("temp:SECRET".into())).contains("SECRET"));
        let o = Outcome::Speak { utterance: 0, text: "личное".into(), model: String::new(), voice: "Andrei".into(), language: "ru".into() };
        assert!(!format!("{o:?}").contains("личное"));
    }
}
