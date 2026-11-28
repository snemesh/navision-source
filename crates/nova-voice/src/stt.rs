// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The engines that hear speech (speech-to-text) and what each one can do:
//! a [`SttCaps`] descriptor per [`SttEngine`]. `nova-voxd` has an adapter
//! for each behind its `Recognizer` trait; the compositor names the engine
//! in [`crate::SessionOptions`], and Settings → Голосовой ввод is drawn from
//! the descriptors alone, so a new engine is a new descriptor and a new
//! adapter, not new branches in the page or the dictation.
//!
//! Facts are from the engines' docs as of 2026-10-26: Soniox
//! (`stt-rt-v6`, realtime WebSocket), OpenAI (realtime transcription,
//! `gpt-live-transcribe`).

use crate::wire::KeyOf;
use serde::{Deserialize, Serialize};

/// Who hears dictation and the conversation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SttEngine {
    /// Soniox's realtime recognition over a WebSocket.
    #[default]
    #[serde(rename = "soniox")]
    Soniox,
    /// OpenAI's realtime transcription (`gpt-live-transcribe`), with the key
    /// of OpenAI's voice.
    #[serde(rename = "openai")]
    OpenAi,
}

/// How an engine takes the dictionary's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vocabulary {
    /// It takes none: only the rewrite of what was heard works.
    None,
    /// Terms and background text (Soniox `context`).
    Context,
    /// A free-text prompt (OpenAI, Whisper's `initial_prompt`).
    Prompt,
    /// Words with a weight (Deepgram `keyterm`, Google phrase sets).
    Boost,
}

/// What an engine can do. The dictation uses what is there and lives
/// without the rest: an engine that does not stream is fed phrase by phrase,
/// one without timings or confidence gives words without them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SttCaps {
    pub engine: SttEngine,
    pub name: &'static str,
    /// One line about it under the choice in Settings.
    pub note: &'static str,
    /// Whose key it reads; `None`: it needs none (a local engine).
    pub key: Option<KeyOf>,
    /// Where a key is made (empty: no key).
    pub site: &'static str,
    /// Words come while the user speaks, not only after a phrase.
    pub interim: bool,
    /// Words carry their time in the audio.
    pub timings: bool,
    /// Words carry how sure the engine is.
    pub confidence: bool,
    /// It tells speakers apart.
    pub diarization: bool,
    pub vocabulary: Vocabulary,
    /// Languages it is told to expect, in order; empty: it detects them.
    pub languages: &'static [&'static str],
}

const SONIOX: SttCaps = SttCaps {
    engine: SttEngine::Soniox,
    name: "Soniox",
    note: "Слова появляются по ходу речи, русский и английский вперемешку",
    key: Some(KeyOf::Soniox),
    site: "console.soniox.com",
    interim: true,
    timings: true,
    confidence: true,
    diarization: true,
    vocabulary: Vocabulary::Context,
    languages: &["ru", "en"],
};

const OPENAI: SttCaps = SttCaps {
    engine: SttEngine::OpenAi,
    name: "OpenAI",
    note: "gpt-live-transcribe: слова по ходу речи, тот же ключ, что у голоса OpenAI",
    key: Some(KeyOf::OpenAi),
    site: "platform.openai.com/api-keys",
    interim: true,
    timings: false,
    confidence: false,
    diarization: false,
    vocabulary: Vocabulary::Prompt,
    languages: &[],
};

impl SttEngine {
    /// In the order Settings → Голосовой ввод shows them.
    pub const ALL: [SttEngine; 2] = [SttEngine::Soniox, SttEngine::OpenAi];

    pub fn caps(self) -> &'static SttCaps {
        match self {
            SttEngine::Soniox => &SONIOX,
            SttEngine::OpenAi => &OPENAI,
        }
    }

    /// Its name in `settings.json`, the protocols and logs.
    pub fn id(self) -> &'static str {
        match self {
            SttEngine::Soniox => "soniox",
            SttEngine::OpenAi => "openai",
        }
    }

    pub fn parse(id: &str) -> Option<SttEngine> {
        SttEngine::ALL.into_iter().find(|e| e.id() == id.trim())
    }

    /// Where it is in [`SttEngine::ALL`].
    pub fn index(self) -> usize {
        SttEngine::ALL.iter().position(|e| *e == self).unwrap_or(0)
    }

    pub fn is_soniox(&self) -> bool {
        *self == SttEngine::Soniox
    }

    /// Read leniently: an engine of a newer build is Soniox here.
    pub fn lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<SttEngine, D::Error> {
        Ok(SttEngine::parse(&String::deserialize(d)?).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_unknown_is_soniox() {
        for e in SttEngine::ALL {
            assert_eq!(SttEngine::parse(e.id()), Some(e));
            assert_eq!(serde_json::to_string(&e).unwrap(), format!("\"{}\"", e.id()));
            assert_eq!(e.caps().engine, e);
            assert_eq!(SttEngine::ALL[e.index()], e);
        }
        #[derive(Deserialize)]
        struct S {
            #[serde(deserialize_with = "SttEngine::lenient")]
            e: SttEngine,
        }
        let s: S = serde_json::from_str(r#"{"e":"whisper-9000"}"#).unwrap();
        assert_eq!(s.e, SttEngine::Soniox);
    }

    #[test]
    fn every_engine_with_a_key_says_where_to_get_it() {
        for e in SttEngine::ALL {
            let caps = e.caps();
            assert_eq!(caps.key.is_some(), !caps.site.is_empty(), "{}", caps.name);
        }
    }
}
