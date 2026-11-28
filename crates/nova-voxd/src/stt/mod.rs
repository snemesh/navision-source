// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The contract of speech recognition: a [`Recognizer`] opens a [`Stream`],
//! the dictation feeds it the microphone and reads [`Heard`] back. The
//! dictation ([`crate::engine`]) — microphone, pauses, the dictionary,
//! what reaches the field — sees only this trait; each engine is an adapter
//! beside it: Soniox ([`soniox`]), OpenAI's realtime transcription
//! ([`openai`]). What an engine can do is its descriptor
//! ([`nova_voice::SttCaps`]); which one hears is [`nova_voice::SessionOptions::engine`].
//!
//! The shape follows what the realtime engines share (Soniox, Deepgram,
//! AssemblyAI, OpenAI Realtime, Google's streaming recognize; LiveKit's
//! `stt.RecognizeStream` and Pipecat's `STTService` abstract the same):
//!
//! - **Audio in** is one format for every engine: s16le mono at [`RATE`],
//!   what the transport's microphone writes. An engine that wants another
//!   rate converts inside its adapter ([`resample`]), so pauses, the level
//!   meter and the pre-connect buffer work on one thing.
//! - **Words out** are committed words, appended for good, and a tail of
//!   words that may still change, replaced by every [`Heard`]. Each word
//!   may carry its time and the engine's confidence ([`Word`]). An engine
//!   that revises a whole segment (Deepgram's interim results, OpenAI's
//!   deltas) keeps the segment in its adapter and gives it as the tail.
//! - **Phrases** are closed by the dictation: after a pause it calls
//!   [`Stream::finalize`], and the engine answers with `phrase_end` once
//!   everything said before is committed. An engine without a finalize of
//!   its own emulates it (OpenAI: waits for the segments in flight).
//! - **The end** is [`Stream::finish`]: no more audio; the engine commits
//!   the rest and says `finished`.
//! - **The dictionary** goes as [`Hints`]; each adapter takes what its
//!   engine understands ([`nova_voice::stt::Vocabulary`]: Soniox's
//!   context, OpenAI's prompt). Writing heard phrases as their word, and
//!   holding back a tail that may still become one, is the dictation's
//!   ([`nova_voice::Dictionary::rewrite`], `settle`), the same for every engine.
//! - **The assistant's words** (a conversation's): an engine that can take
//!   them ([`Stream::hears_agent`], Soniox v6) is told what the speakers say
//!   as they say it ([`Stream::agent_text`], [`crate::said`]) and leaves its
//!   echo out of the user's words.
//! - **Keys** come through [`KeySource`], whose key the descriptor names;
//!   an engine without a key gets `None`.
//! - **Errors** are words for the user (`Err(String)`), never the
//!   engine's own text. There is no reconnect inside a dictation: words
//!   already typed stay, the error is shown, the next dictation connects
//!   anew (replaying audio would type words twice).

pub mod openai;
pub mod resample;
pub mod soniox;
pub mod transcript;
mod ws;

#[cfg(test)]
pub mod fake;

use crate::speech::provider::{key_or, KeySource, KeyringKey, Pending};
use nova_voice::{Dictionary, SttCaps, SttEngine};
use std::{collections::BTreeMap, sync::Arc};

/// Samples a second of the audio every stream takes (s16le mono).
pub const RATE: u32 = 16_000;
/// Bytes a second of that audio.
pub const BYTES_PER_SEC: usize = RATE as usize * 2;

/// A word as an engine heard it. `start_ms`/`end_ms` are from the start of
/// the stream's audio.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Word {
    /// The word with the spacing and punctuation the engine gives it.
    pub text: String,
    pub start_ms: Option<u32>,
    pub end_ms: Option<u32>,
    /// 0..=1.
    pub confidence: Option<f32>,
}

impl Word {
    pub fn plain(text: impl Into<String>) -> Word {
        Word { text: text.into(), ..Word::default() }
    }
}

/// What the engine said since the last [`Heard`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Heard {
    /// Committed for good, after everything committed before.
    pub words: Vec<Word>,
    /// Not sure yet: replaces the previous tail.
    pub tail: Vec<Word>,
    /// Everything said before the last [`Stream::finalize`] is committed.
    pub phrase_end: bool,
    /// After [`Stream::finish`]: everything is committed, nothing more comes.
    pub finished: bool,
}

#[cfg(test)]
impl Heard {
    /// Committed `words` and a `tail`, each as one word without timing.
    pub fn says(words: &str, tail: &str) -> Heard {
        let one = |t: &str| if t.is_empty() { Vec::new() } else { vec![Word::plain(t)] };
        Heard { words: one(words), tail: one(tail), ..Heard::default() }
    }
}

/// What a stream is told about the speech to come.
#[derive(Debug, Clone, Default)]
pub struct Hints {
    /// The user's words; the adapter gives the engine what it can take.
    pub dictionary: Dictionary,
    /// A conversation: the assistant's words will be told ([`Stream::agent_text`]).
    pub agent_text: bool,
}

/// An engine.
pub trait Recognizer: Send + Sync {
    fn caps(&self) -> &'static SttCaps;

    /// Connects (with `key`, when the engine needs one) and starts
    /// recognition; the stream is ready for audio.
    fn open<'a>(&'a self, key: Option<String>, hints: Hints) -> Pending<'a, Box<dyn Stream>>;
}

/// One recognition. Sending waits only for the connection to take the
/// message; [`Stream::next`] is cancel-safe — the dictation polls it
/// alongside the microphone and drops it whenever the microphone wins.
pub trait Stream: Send {
    /// Whole samples of [`RATE`] audio.
    fn audio<'a>(&'a mut self, pcm: &'a [u8]) -> Pending<'a, ()>;
    /// Keep the connection while no audio goes (an engine that needs it).
    fn keepalive(&mut self) -> Pending<'_, ()>;
    /// Close the phrase said so far: a `phrase_end` follows.
    fn finalize(&mut self) -> Pending<'_, ()>;
    /// No more audio: the rest is committed, then `finished`.
    fn finish(&mut self) -> Pending<'_, ()>;
    /// What the engine says next; an error ends the stream.
    fn next(&mut self) -> Pending<'_, Heard>;
    /// Whether it takes the assistant's words ([`Self::agent_text`]).
    fn hears_agent(&self) -> bool {
        false
    }
    /// What the speakers say now, a piece of it; `end`: that speech is over.
    fn agent_text<'a>(&'a mut self, text: &'a str, end: bool) -> Pending<'a, ()> {
        let _ = (text, end);
        done()
    }
}

/// A future already done: for a [`Stream`] method an engine has no use for.
pub fn done<'a>() -> Pending<'a, ()> {
    Box::pin(std::future::ready(Ok(())))
}

/// An engine and where its key comes from.
#[derive(Clone)]
pub struct Ear {
    pub recognizer: Arc<dyn Recognizer>,
    pub keys: Option<Arc<dyn KeySource>>,
}

impl Ear {
    /// The engine's key, or what to do without one; `None` for an engine
    /// that needs no key.
    pub async fn key(&self) -> Result<Option<String>, String> {
        let Some(keys) = &self.keys else { return Ok(None) };
        let name = self.recognizer.caps().name;
        key_or(&**keys, || format!("Добавьте или разблокируйте ключ {name} в настройках")).await.map(Some)
    }
}

/// The engines of this build.
#[derive(Clone, Default)]
pub struct Recognizers(BTreeMap<SttEngine, Ear>);

impl Recognizers {
    /// Every engine, with its key from the keyring.
    pub fn live() -> Self {
        let mut all = Self::default();
        all.add(Arc::new(soniox::Soniox::live()));
        all.add(Arc::new(openai::OpenAi::live()));
        all
    }

    /// `recognizer`, with the keyring's key its descriptor names.
    pub fn add(&mut self, recognizer: Arc<dyn Recognizer>) {
        let caps = recognizer.caps();
        let keys = caps.key.map(|of| Arc::new(KeyringKey(of)) as Arc<dyn KeySource>);
        self.0.insert(caps.engine, Ear { recognizer, keys });
    }

    /// `ear` as `engine` (tests: a fake engine, a fixed key).
    #[cfg(test)]
    pub fn put(&mut self, engine: SttEngine, ear: Ear) {
        self.0.insert(engine, ear);
    }

    /// `engine`, or what to say when this build has none.
    pub fn get(&self, engine: SttEngine) -> Result<Ear, String> {
        self.0.get(&engine).cloned().ok_or_else(|| format!("{} не подключён в этой сборке", engine.caps().name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_engine_of_the_descriptors_has_an_adapter() {
        let live = Recognizers::live();
        for engine in SttEngine::ALL {
            let ear = live.get(engine).unwrap();
            assert_eq!(ear.recognizer.caps().engine, engine);
            assert_eq!(ear.keys.is_some(), engine.caps().key.is_some());
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_missing_key_says_whose_and_a_keyless_engine_needs_none() {
        let (soniox, _) = fake::FakeRecognizer::new(SttEngine::Soniox);
        let ear = Ear { recognizer: Arc::new(soniox), keys: Some(Arc::new(fake::Key(None))) };
        assert_eq!(ear.key().await.unwrap_err(), "Добавьте или разблокируйте ключ Soniox в настройках");
        let ear = Ear { keys: Some(Arc::new(fake::Key(Some(" ".into())))), ..ear };
        assert!(ear.key().await.is_err(), "a blank key is no key");
        let ear = Ear { keys: None, ..ear };
        assert_eq!(ear.key().await, Ok(None));
    }
}
