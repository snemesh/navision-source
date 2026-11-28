// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Голос NovaOS» over the control socket: the one voice of the system.
//! Any client may have text read aloud ([`crate::Request::Speak`]), stop it,
//! list the voices, and — one client at a time — listen to the user in a
//! conversation ([`crate::Request::Listen`]): the phrases the user says come
//! to that client as [`crate::Event::Heard`]. The compositor runs one
//! `nova-voxd` for all of it, started on demand and stopped when idle.
//!
//! ```text
//! → {"op":"speak","text":"Сборка готова.","priority":"notification"}
//! ← {"kind":"speech","utterance":12}
//! → {"op":"speak","text":"Сейчас посмотрю","priority":"conversation","more":true}
//! ← {"kind":"speech","utterance":13}
//! → {"op":"speak","text":" ваш вопрос.","utterance":13}
//! ← {"kind":"speech","utterance":13}
//! ← {"kind":"event","event":{"type":"speech_started","utterance":13}}
//! ← {"kind":"event","event":{"type":"speech_ended","utterance":13,"reason":"done"}}
//! → {"op":"listen","on":true}
//! ← {"kind":"ok"}
//! ← {"kind":"event","event":{"type":"listening","state":"on","echo":"cancelled"}}
//! ← {"kind":"event","event":{"type":"heard","text":"Который час?"}}
//! ```

use serde::{Deserialize, Serialize};

/// How urgent a speech is: the more urgent is read first; within one
/// priority, in the order asked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeechPriority {
    /// The answer in a voice conversation: first; it cuts off a
    /// notification being read.
    Conversation,
    #[default]
    Normal,
    /// A notification or an agent's progress: after everything else.
    Notification,
}

impl SpeechPriority {
    pub fn is_normal(&self) -> bool {
        *self == SpeechPriority::Normal
    }
}

/// Why a speech ended without an error.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeechEnd {
    /// Read to the end.
    #[default]
    Done,
    /// [`crate::Request::StopSpeech`] silenced it (or dropped it unread).
    Stopped,
    /// A conversation's answer cut it off.
    Cut,
}

/// What [`crate::Request::Listen`] listens for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListenMode {
    /// A voice conversation: each phrase the user finishes (a pause after
    /// it) comes as [`crate::Event::Heard`]; the speakers are taken out of
    /// the microphone (echo cancellation), so the user can talk over speech.
    #[default]
    Conversation,
    /// The user paused the conversation's microphone («выключи микрофон»)
    /// and only the phrase that brings it back is listened for: phrases
    /// still come as [`crate::Event::Heard`], but the recognizer hears the
    /// microphone only while a voice is on it (and a few seconds after), so
    /// a quiet room sends nothing to the engine for hours; no
    /// [`crate::Event::Level`]. Asked again with the other mode, the
    /// listening goes on in it.
    Wake,
}

/// Where the conversation's microphone is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListenState {
    #[default]
    Off,
    /// The microphone is starting.
    Starting,
    /// Listening.
    On,
    /// The user dictates into a field: the conversation waits, and goes on
    /// by itself when the dictation is over.
    Paused,
}

/// One voice of the engine in use, as [`crate::Message::Voices`] lists them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceInfo {
    /// What [`crate::Request::Speak`]'s `voice` names it by.
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub gender: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Languages it sounds native in; empty: any the engine speaks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
}

/// What [`crate::Request::SpeechStatus`] tells.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeechStatus {
    /// The engine and voice of Settings → Голос (`soniox`, `Andrei`; an
    /// empty voice is the engine's own for the language).
    pub engine: String,
    #[serde(default)]
    pub voice: String,
    #[serde(default)]
    pub language: String,
    /// The speech being heard now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaking: Option<u64>,
    /// Speeches asked for and not over yet (the one heard included), oldest first.
    #[serde(default)]
    pub queued: Vec<u64>,
    /// Speeches still taking text (`more`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open: Vec<u64>,
    #[serde(default)]
    pub listening: ListenState,
    /// `nova-voxd` runs now.
    #[serde(default)]
    pub running: bool,
    /// Agents may speak (Settings → Голос → «Агентам можно говорить»).
    #[serde(default = "yes")]
    pub agents: bool,
    /// Who hears dictation and the conversation (Settings → Голосовой
    /// ввод); empty from an older compositor.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hearing: String,
}

fn yes() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spellings_are_the_protocol() {
        assert_eq!(serde_json::to_string(&SpeechPriority::Notification).unwrap(), "\"notification\"");
        assert_eq!(serde_json::to_string(&SpeechEnd::Cut).unwrap(), "\"cut\"");
        assert_eq!(serde_json::to_string(&ListenState::Paused).unwrap(), "\"paused\"");
        assert_eq!(serde_json::to_string(&ListenMode::Conversation).unwrap(), "\"conversation\"");
        assert_eq!(serde_json::to_string(&ListenMode::Wake).unwrap(), "\"wake\"");
        let v: VoiceInfo = serde_json::from_str(r#"{"id":"Andrei","pitch":2}"#).unwrap();
        assert_eq!((v.id.as_str(), v.gender.as_str(), v.languages.len()), ("Andrei", "", 0));
        let old: SpeechStatus = serde_json::from_str(r#"{"engine":"soniox"}"#).unwrap();
        assert!(old.agents && old.queued.is_empty() && old.listening == ListenState::Off && old.hearing.is_empty());
    }
}
