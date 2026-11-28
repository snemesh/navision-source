// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The protocol between NovaOS and the `nova-voxd` voice service: JSON
//! lines over the service's stdin (requests) and stdout (messages).
//!
//! The service greets with [`Message::Hello`], then answers every request
//! with [`Message::Ack`] as soon as it has read it, before any work: an
//! overdue ack means the service hangs. Events of a session, a key job or a
//! speech carry the `id` of the request that started it; the client drops
//! events of ids it no longer waits for (a cancelled session, say).
//!
//! ```text
//! → {"op":"start","id":7,"options":{"pause_after_ms":5000,"keepalive_ms":10000,"quiet_peak":600}}
//! ← {"kind":"ack","id":7}
//! ← {"kind":"event","id":7,"event":"recording"}
//! ← {"kind":"event","id":7,"event":{"level":0.42}}
//! ← {"kind":"event","id":7,"event":{"hypothesis":{"final_text":"При","tail":"вет"}}}
//! → {"op":"stop","id":7}
//! ← {"kind":"event","id":7,"event":"finalizing"}
//! ← {"kind":"event","id":7,"event":{"final":"Привет"}}
//! ← {"kind":"event","id":7,"event":"exited"}
//! ```
//!
//! A session started with `utterances` also reports each finished phrase
//! (`utterance`): the text recognised up to a pause in speech. A session
//! started with `echo` records with the assistant's own voice taken out of
//! the microphone (acoustic echo cancellation) and says whether that works
//! (`{"echo":"cancelled"}`) or the window has only its text filter
//! (`{"echo":"text_only"}`).
//!
//! Speech goes the other way: `speak` reads text aloud with a [`Voice`]; the
//! service queues what it is given and plays it by [`Priority`], then in
//! order, `stop` with the id of a `speak` silences that piece (or drops it
//! from the queue) and nothing more of it is reported but how many
//! characters of its text were heard (`{"heard":{"chars":42,"exact":true}}`; a paused
//! one says it too). A `speak` with
//! `more` stays open: `append` adds text to it as it comes (a streaming
//! answer), the last piece without `more`. A conversation's piece cuts off
//! a notification being read (`cut`). `voices` lists the voices of a
//! provider.
//!
//! The page of Settings → Голос has jobs of its own: `verify` reads a word
//! with a provider's stored key (`verified`), `record` takes a voice sample
//! from the microphone into a WAV file (`level` as it goes, `recorded` at
//! the end, early on `stop`), `play` plays a file, and `clones`, `clone`
//! and `unclone` list, make and delete a provider's cloned voices (`clones`;
//! `cloning` while one is processed, then `cloned`; `done`).
//!
//! ```text
//! → {"op":"speak","id":8,"text":"Готово.","voice":{"provider":"openai","voice":"marin"}}
//! ← {"kind":"ack","id":8}
//! ← {"kind":"event","id":8,"event":"speaking"}
//! ← {"kind":"event","id":8,"event":"spoken"}
//! → {"op":"speak","id":9,"text":"Сейчас","voice":{"voice":"Andrei","language":"ru"},"priority":"conversation","more":true}
//! → {"op":"append","id":9,"text":" посмотрю."}
//! → {"op":"voices","id":10,"voice":{}}
//! ← {"kind":"event","id":10,"event":{"voices":[{"id":"Andrei","gender":"male","description":"A neutral Russian male voice…"}]}}
//! → {"op":"clone","id":11,"provider":"soniox","name":"Мой голос","path":"/run/user/1000/nova/voice-sample.wav"}
//! ← {"kind":"event","id":11,"event":{"cloning":{"id":"5b1e…","name":"Мой голос","status":"processing"}}}
//! ← {"kind":"event","id":11,"event":{"cloned":{"id":"5b1e…","name":"Мой голос","status":"ready"}}}
//! ```
//!
//! Sound may travel over the protocol itself ([`crate::audio`]): a session
//! started with `source: client` hears the `audio` frames its client sends,
//! and a `speak` with `sink: client` comes back as `chunk`s and `spans`
//! instead of playing here.
//!
//! ```text
//! → {"op":"start","id":12,"options":{"pause_after_ms":null,"keepalive_ms":10000,"quiet_peak":600,"utterances":true,"source":"client"}}
//! → {"op":"audio","id":12,"seq":0,"pcm":"AQD/f…"}
//! → {"op":"discontinuity","id":12,"seq":7}
//! ← {"kind":"event","id":12,"event":{"utterance":"Привет"}}
//! → {"op":"speak","id":13,"text":"Готово.","sink":"client"}
//! ← {"kind":"event","id":13,"event":"speaking"}
//! ← {"kind":"event","id":13,"event":{"chunk":{"chunk":0,"offset":0,"pcm":"AAAB…"}}}
//! ← {"kind":"event","id":13,"event":{"spans":[{"chars":7,"sample":16800,"exact":true}]}}
//! ← {"kind":"event","id":13,"event":"spoken"}
//! ```
//!
//! Lines are framed by [`nova_child::encode`] and [`nova_child::Lines`]. They
//! carry dictated or spoken text and, for `store_key`, a key: they are never
//! logged, only their length.

pub use crate::audio::{Chunk, Samples, Sink, Source, Span};
pub use crate::provider::Provider;
pub use crate::stt::SttEngine;
pub use crate::voices::{CloneStatus, ClonedVoice, VoiceInfo};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Bumped on any change a service of another build would misread.
/// 2: speech (`speak`, `stop` of a speech), utterances, the speech key.
/// 3: Soniox's voice, priorities, open speeches (`more`, `append`), `voices`.
/// 4: providers instead of engines (Soniox, OpenAI, xAI), their keys,
///    `verify`, `record`, `play`, cloned voices.
/// 5: the session names its recognition engine (`engine`).
/// 6: a conversation's session says when the user's voice begins and ends (`voice`).
/// 7: a conversation's session may doze (`wake`): the engine hears only a voice.
/// 8: a speech may pause and go on from where it was heard (`pause`, `resume`).
/// 9: a speech paused or stopped says how much of its text was heard (`heard`).
/// 10: sound over the protocol: a session hears its client (`source`, `audio`,
///     `discontinuity`), a speech goes to it (`sink`, `chunk`, `spans`).
/// 11: a speech to the client gives its sound within a window (`ahead`,
///     `took`): the voice waits for the client instead of filling memory.
///
/// Not bumped for `temporary_key`: a service of an older build answers it
/// as an op it does not know (`failed`), which is what it means.
pub const PROTOCOL: u32 = 11;

/// What a session, a key job or a speech reports.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    KeyReady(String),
    MissingKey(String),
    KeyJobDone,
    Level(f32),
    Recording,
    Finalizing,
    /// Accumulated final text plus the non-final tail of the latest response.
    /// A session with `utterances` begins its text anew after each
    /// [`Event::Utterance`] (one with an empty `final_text` follows it); an
    /// older service kept the whole session's, and a client takes both.
    Hypothesis { final_text: String, tail: String },
    Final(String),
    Exited,
    Error(String),
    /// A phrase finished by a pause in speech (sessions with `utterances`):
    /// the text recognised since the previous one.
    Utterance(String),
    /// A `speak` is heard now.
    Speaking,
    /// A `speak` was read to the end.
    Spoken,
    /// A `speak` could not be read; why, in words for the user.
    Failed(String),
    /// Of a session with `echo`: whether the echo is cancelled now. Comes
    /// once it is known and again whenever it changes.
    Echo(EchoStatus),
    /// Of a session with `utterances`: a voice began (`true`) or ended on
    /// the microphone, as a voice activity detector hears it, words or not.
    /// With the echo cancelled, it is the user's.
    Voice(bool),
    /// Of a session with `utterances`: the user's own voice began (`true`)
    /// or ended over what the speakers play — a double-talk detector set
    /// against their recording, not what the canceller left of them (a
    /// voice alone may be that). Ends a second and a half after the voice,
    /// so the words of it have come by then. Not said where the speakers
    /// cannot be recorded; an old client skips it.
    Near(bool),
    /// A `speak` paused or stopped (`stop`) with this many characters of its
    /// text heard — all the text given to it, `append`ed too, counted from
    /// its start: by the voice's own word of where each character sounds
    /// (Soniox: `exact`), else reckoned at the voice's pace — or by marks
    /// that did not all fit the text — and then a guess the client hedges.
    /// The last word of a stopped one; one stopped before its sound says 0.
    Heard {
        chars: u32,
        #[serde(default)]
        exact: bool,
    },
    /// A `speak` was cut off by a more urgent one (a conversation's piece
    /// over a notification); nothing more of it comes.
    Cut,
    /// What `voices` asked for: the provider's voices.
    Voices(Vec<VoiceInfo>),
    /// A `verify`: the provider read a word with the stored key.
    Verified,
    /// A `record` ended: this long a sample is in its file.
    Recorded { ms: u64 },
    /// What `clones` asked for: the provider's cloned voices.
    Clones(Vec<ClonedVoice>),
    /// A `clone`: the voice is made and being processed; more comes.
    Cloning(ClonedVoice),
    /// A `clone` ended: the voice is ready, or failed (its status says).
    Cloned(ClonedVoice),
    /// An `unclone` ended: the voice is gone.
    Done,
    /// Of a speech to the client (`sink: client`): its next piece of sound.
    Chunk(Chunk),
    /// Of a speech to the client: how far its text has sounded, by sample.
    Spans(Vec<Span>),
    /// What `temporary_key` asked for: a single-use key and when it
    /// expires (Unix seconds, by this computer's clock). `{:?}` never shows it.
    TemporaryKey { key: Secret, expires_at: u64 },
}

impl Event {
    /// The last event of a job (`voices`, a key job, `verify`, `record`,
    /// `play`, `clones`, `clone`, `unclone`) or of a speech.
    pub fn ends_job(&self) -> bool {
        matches!(
            self,
            Event::Voices(_) | Event::Failed(_) | Event::Spoken | Event::Cut | Event::Verified | Event::Recorded { .. } | Event::Clones(_) | Event::Cloned(_) | Event::Done | Event::KeyJobDone | Event::TemporaryKey { .. }
        )
    }
}

/// How urgent a speech is: the queue reads more urgent ones first, in the
/// order given within one priority.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    /// A notification or an agent's progress: after everything else, and
    /// cut off by a conversation's answer.
    Notification,
    #[default]
    Normal,
    /// The answer in a voice conversation: first, cuts off a notification.
    Conversation,
}

impl Priority {
    pub fn is_normal(&self) -> bool {
        *self == Priority::Normal
    }
}

/// Whether a session's echo is cancelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EchoStatus {
    /// The microphone hears no speaker: what plays is taken out of it.
    Cancelled,
    /// No canceller (none installed, it failed or stopped): the microphone
    /// hears the speakers, only the window's text filter tells them apart.
    TextOnly,
}

/// Echo cancellation for a session: off for dictation; for a conversation,
/// what the canceller takes as the sound to remove.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Echo {
    /// The microphone as it is: no cancelling, no gain control.
    #[default]
    Off,
    /// Everything the default output plays (its monitor): the assistant's
    /// voice and also a video or music playing.
    Monitor,
    /// Only what plays through the canceller's own sink: the assistant's
    /// voice, sent there by the service.
    Sink,
}

impl Echo {
    pub fn is_off(&self) -> bool {
        *self == Echo::Off
    }
}

/// Session behaviour knobs: pause finalization, keepalive interval, silence
/// threshold, whether each phrase is reported as an [`Event::Utterance`],
/// echo cancellation, and the engine that hears it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "OptionsWire", into = "OptionsWire")]
pub struct SessionOptions {
    pub pause_after: Option<Duration>,
    pub keepalive: Duration,
    pub quiet_peak: u16,
    pub utterances: bool,
    pub echo: Echo,
    pub engine: SttEngine,
    /// A conversation's microphone the user paused: the engine is connected
    /// only while a voice is on the microphone and a little after, to hear
    /// the phrase that brings it back (`nova-voxd`'s `doze`).
    pub wake: bool,
    /// Where the sound comes from: the microphone, or the client's `audio`.
    pub source: Source,
}
impl Default for SessionOptions {
    fn default() -> Self {
        Self {
            pause_after: Some(Duration::from_secs(5)),
            keepalive: Duration::from_secs(10),
            quiet_peak: 600,
            utterances: false,
            echo: Echo::Off,
            engine: SttEngine::Soniox,
            wake: false,
            source: Source::Microphone,
        }
    }
}
/// Durations travel as whole milliseconds.
#[derive(Serialize, Deserialize)]
struct OptionsWire {
    pause_after_ms: Option<u64>,
    keepalive_ms: u64,
    quiet_peak: u16,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    utterances: bool,
    #[serde(default, skip_serializing_if = "Echo::is_off")]
    echo: Echo,
    /// Soniox's lines keep their old shape; an engine of a newer build is Soniox.
    #[serde(default, skip_serializing_if = "SttEngine::is_soniox", deserialize_with = "SttEngine::lenient")]
    engine: SttEngine,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    wake: bool,
    #[serde(default, skip_serializing_if = "crate::audio::is_default")]
    source: Source,
}
impl From<SessionOptions> for OptionsWire {
    fn from(o: SessionOptions) -> Self {
        let ms = |d: Duration| u64::try_from(d.as_millis()).unwrap_or(u64::MAX);
        Self { pause_after_ms: o.pause_after.map(ms), keepalive_ms: ms(o.keepalive), quiet_peak: o.quiet_peak, utterances: o.utterances, echo: o.echo, engine: o.engine, wake: o.wake, source: o.source }
    }
}
impl From<OptionsWire> for SessionOptions {
    fn from(o: OptionsWire) -> Self {
        Self {
            pause_after: o.pause_after_ms.map(Duration::from_millis),
            keepalive: Duration::from_millis(o.keepalive_ms),
            quiet_peak: o.quiet_peak,
            utterances: o.utterances,
            echo: o.echo,
            engine: o.engine,
            wake: o.wake,
            source: o.source,
        }
    }
}

/// How to read text aloud: the provider and its voice. Keys are not here:
/// the service keeps them in the keyring ([`KeyOf`]). Empty fields mean the
/// provider's default ([`Provider::caps`]); unknown fields of a newer build
/// are ignored.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Voice {
    #[serde(default, skip_serializing_if = "is_soniox")]
    pub provider: Provider,
    /// The provider's model (`tts-rt-v2`, `gpt-4o-mini-tts`…).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// The voice: a built-in one (`Andrei`, `marin`, `eve`) or a cloned
    /// one's id.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub voice: String,
    /// The language to read in (`ru`, `en`…); empty: the text's own.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub language: String,
    /// Reading speed, percent of the provider's own; 0: its own.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub speed: u16,
    /// How to speak, in words, for a model that takes it («Манера речи»).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub instructions: String,
    /// How loud the rest of the machine's sound stays while this is heard.
    #[serde(default, skip_serializing_if = "Duck::is_default", deserialize_with = "Duck::lenient")]
    pub duck: Duck,
}

/// How much the other programs' sound is lowered while NovaOS speaks
/// (Settings → Голос, «Приглушать остальной звук»).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Duck {
    /// Left as it is.
    Off,
    Light,
    #[default]
    Strong,
}

impl Duck {
    pub const ALL: [Duck; 3] = [Duck::Off, Duck::Light, Duck::Strong];

    /// The others' loudness while speech is heard, as a share of their own.
    pub fn level(self) -> f32 {
        match self {
            Duck::Off => 1.0,
            Duck::Light => 0.5,
            Duck::Strong => 0.2,
        }
    }

    fn is_default(&self) -> bool {
        *self == Duck::default()
    }

    /// A value a newer build wrote reads as the default instead of failing the request.
    fn lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Duck, D::Error> {
        let value = serde_json::Value::deserialize(d)?;
        Ok(serde_json::from_value(value).unwrap_or_default())
    }
}

fn is_soniox(p: &Provider) -> bool {
    *p == Provider::Soniox
}

fn is_zero(n: &u16) -> bool {
    *n == 0
}

/// Whose key a key job is about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyOf {
    /// Soniox's: dictation's, and Soniox's voice.
    #[default]
    #[serde(rename = "soniox")]
    Soniox,
    #[serde(rename = "openai")]
    OpenAi,
    #[serde(rename = "xai")]
    Xai,
}

impl KeyOf {
    fn is_soniox(&self) -> bool {
        *self == KeyOf::Soniox
    }

    /// The key `provider` reads with.
    pub fn of(provider: Provider) -> KeyOf {
        provider.caps().key.of
    }
}

/// What a temporary key opens (Soniox's `usage_type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Usage {
    /// Real-time recognition over a WebSocket.
    TranscribeWebsocket,
    /// Real-time speech.
    TtsRt,
}

/// A key on its way to the keyring: `{:?}` never shows it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(pub String);
impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Secret({} bytes)", self.0.len())
    }
}

/// Keyring work: reported with `KeyReady` / `MissingKey` / `Error`, then `KeyJobDone`.
#[derive(Clone, Debug, PartialEq)]
pub enum KeyJob {
    Check,
    Store(Secret),
    Delete,
}

/// Compositor (or a window) → service.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// Start a session; a running one is cancelled (one microphone at a time).
    Start { id: u64, options: SessionOptions },
    /// End the recording of session `id`; it finishes with `final` or `error`, then `exited`.
    /// With the id of a `speak`: silence it, or drop it from the queue.
    Stop { id: u64 },
    /// Drop session `id` at once: no final text and no error, only `exited`.
    Cancel { id: u64 },
    CheckKey {
        id: u64,
        #[serde(default, skip_serializing_if = "KeyOf::is_soniox")]
        of: KeyOf,
    },
    StoreKey {
        id: u64,
        key: Secret,
        #[serde(default, skip_serializing_if = "KeyOf::is_soniox")]
        of: KeyOf,
    },
    DeleteKey {
        id: u64,
        #[serde(default, skip_serializing_if = "KeyOf::is_soniox")]
        of: KeyOf,
    },
    /// Read `text` aloud after what is queued before it (by `priority`):
    /// `speaking`, then `spoken`, `failed` or `cut`. With `more` the speech
    /// stays open for [`Request::Append`].
    Speak {
        id: u64,
        text: String,
        #[serde(default)]
        voice: Voice,
        #[serde(default, skip_serializing_if = "Priority::is_normal")]
        priority: Priority,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        more: bool,
        /// Played here, or given to the client as `chunk`s ([`crate::audio`]).
        #[serde(default, skip_serializing_if = "crate::audio::is_default")]
        sink: Sink,
        /// With [`Sink::Client`]: samples of its sound given at most beyond
        /// what the client [`Request::Took`] (none: as fast as the voice
        /// makes it). The voice waits while the window is full.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ahead: Option<u64>,
    },
    /// The client took speech `id`'s sound before sample `through` (counted
    /// from its start): a speech with `ahead` gives that much beyond it.
    Took { id: u64, through: u64 },
    /// More text of the open speech `id`; without `more` it closes.
    Append {
        id: u64,
        text: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        more: bool,
    },
    /// Speech `id` falls silent and keeps its sound (or does not start while
    /// queued); what is queued after it waits. Nothing is reported.
    Pause { id: u64 },
    /// Paused speech `id` goes on from where it was heard (from the pause
    /// before the word it was in), its events as before.
    Resume { id: u64 },
    /// The voices of `voice`'s provider: `voices`, or `failed` with why.
    Voices {
        id: u64,
        #[serde(default)]
        voice: Voice,
    },
    /// Read a word with `voice`, not aloud: `verified`, or `failed` with
    /// why (the key, the network, the balance).
    Verify {
        id: u64,
        #[serde(default)]
        voice: Voice,
    },
    /// Record a voice sample from the microphone into the WAV file `path`,
    /// at most `max_ms`: `level`s, then `recorded` (early on `stop`).
    Record { id: u64, path: String, max_ms: u64 },
    /// Play the sound file `path`: `speaking`, then `spoken` or `failed`;
    /// `stop` silences it.
    Play { id: u64, path: String },
    /// The cloned voices of `provider`: `clones`, or `failed`.
    Clones { id: u64, provider: Provider },
    /// Make a voice of `provider` named `name` from the recording at `path`:
    /// `cloning` as it is processed, then `cloned`; `failed` if refused.
    Clone { id: u64, provider: Provider, name: String, path: String },
    /// Delete cloned voice `voice` of `provider`: `done`, or `failed`.
    Unclone { id: u64, provider: Provider, voice: String },
    /// A temporary single-use key made from the stored Soniox key, for a
    /// client that opens Soniox itself (the phone's direct talk):
    /// `temporary_key`, or `failed` with why. `expires_in`: seconds to
    /// open its connection; `max_session`: seconds that connection may
    /// last; `reference`: an opaque tag Soniox keeps with it.
    TemporaryKey { id: u64, usage: Usage, expires_in: u32, max_session: u32, reference: String },
    /// A frame of sound for session `id` started with `source: client`
    /// ([`crate::audio`]): `seq` only grows; one skipped ends the phrase.
    Audio { id: u64, seq: u64, pcm: Samples },
    /// Sound of session `id` before frame `seq` was lost: the phrase being
    /// heard ends here, the sound goes on from `seq`.
    Discontinuity { id: u64, seq: u64 },
}
impl Request {
    pub fn id(&self) -> u64 {
        match self {
            Request::Start { id, .. }
            | Request::Stop { id }
            | Request::Cancel { id }
            | Request::CheckKey { id, .. }
            | Request::StoreKey { id, .. }
            | Request::DeleteKey { id, .. }
            | Request::Speak { id, .. }
            | Request::Append { id, .. }
            | Request::Took { id, .. }
            | Request::Pause { id }
            | Request::Resume { id }
            | Request::Voices { id, .. }
            | Request::Verify { id, .. }
            | Request::Record { id, .. }
            | Request::Play { id, .. }
            | Request::Clones { id, .. }
            | Request::Clone { id, .. }
            | Request::Unclone { id, .. }
            | Request::TemporaryKey { id, .. }
            | Request::Audio { id, .. }
            | Request::Discontinuity { id, .. } => *id,
        }
    }
    /// A job on the Soniox key.
    pub fn key_job(id: u64, job: KeyJob) -> Self {
        Self::key_job_of(id, job, KeyOf::Soniox)
    }
    pub fn key_job_of(id: u64, job: KeyJob, of: KeyOf) -> Self {
        match job {
            KeyJob::Check => Request::CheckKey { id, of },
            KeyJob::Store(key) => Request::StoreKey { id, key, of },
            KeyJob::Delete => Request::DeleteKey { id, of },
        }
    }
}

/// Service → client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Message {
    /// The first line: the service is up and speaks `protocol`.
    Hello { protocol: u32 },
    /// Request `id` has been read.
    Ack { id: u64 },
    /// An event of the session, key job or speech started by request `id`.
    Event { id: u64, event: Event },
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_child::encode;

    fn text(value: &impl Serialize) -> String {
        String::from_utf8(encode(value)).unwrap()
    }

    #[test]
    fn requests_have_a_stable_shape() {
        let start = Request::Start { id: 7, options: SessionOptions::default() };
        assert_eq!(
            text(&start),
            "{\"op\":\"start\",\"id\":7,\"options\":{\"pause_after_ms\":5000,\"keepalive_ms\":10000,\"quiet_peak\":600}}\n"
        );
        assert_eq!(text(&Request::Stop { id: 7 }), "{\"op\":\"stop\",\"id\":7}\n");
        assert_eq!(text(&Request::Cancel { id: 7 }), "{\"op\":\"cancel\",\"id\":7}\n");
        assert_eq!(text(&Request::key_job(8, KeyJob::Check)), "{\"op\":\"check_key\",\"id\":8}\n");
        assert_eq!(
            text(&Request::key_job(9, KeyJob::Store(Secret("k-1".into())))),
            "{\"op\":\"store_key\",\"id\":9,\"key\":\"k-1\"}\n"
        );
        assert_eq!(text(&Request::key_job(10, KeyJob::Delete)), "{\"op\":\"delete_key\",\"id\":10}\n");
        let no_pause = Request::Start { id: 1, options: SessionOptions { pause_after: None, ..Default::default() } };
        assert!(text(&no_pause).contains("\"pause_after_ms\":null"));
        // The engine is named only when it is not Soniox; a newer build's engine reads as Soniox.
        let openai = Request::Start { id: 2, options: SessionOptions { engine: SttEngine::OpenAi, ..Default::default() } };
        assert!(text(&openai).contains("\"engine\":\"openai\""));
        let newer: SessionOptions = serde_json::from_str(r#"{"pause_after_ms":1,"keepalive_ms":1,"quiet_peak":1,"engine":"whisper"}"#).unwrap();
        assert_eq!(newer.engine, SttEngine::Soniox);
    }

    #[test]
    fn messages_have_a_stable_shape() {
        let event = |event| text(&Message::Event { id: 3, event });
        assert_eq!(text(&Message::Hello { protocol: PROTOCOL }), "{\"kind\":\"hello\",\"protocol\":11}\n");
        assert_eq!(text(&Message::Ack { id: 3 }), "{\"kind\":\"ack\",\"id\":3}\n");
        assert_eq!(event(Event::Recording), "{\"kind\":\"event\",\"id\":3,\"event\":\"recording\"}\n");
        assert_eq!(event(Event::Level(0.5)), "{\"kind\":\"event\",\"id\":3,\"event\":{\"level\":0.5}}\n");
        assert_eq!(event(Event::Heard { chars: 42, exact: true }), "{\"kind\":\"event\",\"id\":3,\"event\":{\"heard\":{\"chars\":42,\"exact\":true}}}\n");
        assert!(!Event::Heard { chars: 42, exact: true }.ends_job(), "a paused speech goes on");
        // Said without it: a reckoning.
        let Message::Event { event: heard, .. } = serde_json::from_str(r#"{"kind":"event","id":3,"event":{"heard":{"chars":42}}}"#).unwrap() else { panic!() };
        assert_eq!(heard, Event::Heard { chars: 42, exact: false });
        assert_eq!(
            event(Event::Hypothesis { final_text: "При".into(), tail: "вет".into() }),
            "{\"kind\":\"event\",\"id\":3,\"event\":{\"hypothesis\":{\"final_text\":\"При\",\"tail\":\"вет\"}}}\n"
        );
        assert_eq!(event(Event::Final("Да".into())), "{\"kind\":\"event\",\"id\":3,\"event\":{\"final\":\"Да\"}}\n");
        assert_eq!(event(Event::KeyJobDone), "{\"kind\":\"event\",\"id\":3,\"event\":\"key_job_done\"}\n");
        assert_eq!(event(Event::Speaking), "{\"kind\":\"event\",\"id\":3,\"event\":\"speaking\"}\n");
        assert_eq!(event(Event::Spoken), "{\"kind\":\"event\",\"id\":3,\"event\":\"spoken\"}\n");
        assert_eq!(event(Event::Failed("Нет".into())), "{\"kind\":\"event\",\"id\":3,\"event\":{\"failed\":\"Нет\"}}\n");
        assert_eq!(event(Event::Utterance("Да".into())), "{\"kind\":\"event\",\"id\":3,\"event\":{\"utterance\":\"Да\"}}\n");
        assert_eq!(event(Event::Echo(EchoStatus::Cancelled)), "{\"kind\":\"event\",\"id\":3,\"event\":{\"echo\":\"cancelled\"}}\n");
        assert_eq!(event(Event::Echo(EchoStatus::TextOnly)), "{\"kind\":\"event\",\"id\":3,\"event\":{\"echo\":\"text_only\"}}\n");
        assert_eq!(event(Event::Voice(true)), "{\"kind\":\"event\",\"id\":3,\"event\":{\"voice\":true}}\n");
        assert_eq!(event(Event::Near(true)), "{\"kind\":\"event\",\"id\":3,\"event\":{\"near\":true}}\n");
    }

    #[test]
    fn echo_is_asked_for_and_old_lines_mean_none() {
        let talk = Request::Start { id: 4, options: SessionOptions { utterances: true, echo: Echo::Monitor, ..Default::default() } };
        assert!(text(&talk).contains("\"utterances\":true,\"echo\":\"monitor\""), "{}", text(&talk));
        let sink: SessionOptions = serde_json::from_str(r#"{"pause_after_ms":1200,"keepalive_ms":10000,"quiet_peak":600,"echo":"sink"}"#).unwrap();
        assert_eq!(sink.echo, Echo::Sink);
        // Dictation's start has no echo field at all, as before.
        assert!(!text(&Request::Start { id: 5, options: SessionOptions::default() }).contains("echo"));
        let old: SessionOptions = serde_json::from_str(r#"{"pause_after_ms":null,"keepalive_ms":10,"quiet_peak":1}"#).unwrap();
        assert_eq!(old.echo, Echo::Off);
    }

    #[test]
    fn speech_requests_have_a_stable_shape_and_old_lines_still_read() {
        let marin = Voice { provider: Provider::OpenAi, voice: "marin".into(), ..Default::default() };
        let speak = Request::Speak { id: 8, text: "Готово.".into(), voice: marin, priority: Priority::Normal, more: false, sink: Sink::Speakers, ahead: None };
        assert_eq!(text(&speak), "{\"op\":\"speak\",\"id\":8,\"text\":\"Готово.\",\"voice\":{\"provider\":\"openai\",\"voice\":\"marin\"}}\n");
        let styled = Voice { provider: Provider::OpenAi, model: "gpt-4o-mini-tts".into(), voice: "cedar".into(), speed: 120, instructions: "Тепло".into(), ..Default::default() };
        assert_eq!(serde_json::to_string(&styled).unwrap(), r#"{"provider":"openai","model":"gpt-4o-mini-tts","voice":"cedar","speed":120,"instructions":"Тепло"}"#);
        // A speak without a voice, and a voice with fields of a newer build.
        let bare: Request = serde_json::from_str(r#"{"op":"speak","id":1,"text":"a"}"#).unwrap();
        assert_eq!(bare, Request::Speak { id: 1, text: "a".into(), voice: Voice::default(), priority: Priority::Normal, more: false, sink: Sink::Speakers, ahead: None });
        let newer: Voice = serde_json::from_str(r#"{"provider":"xai","voice":"eve","pitch":3}"#).unwrap();
        assert_eq!((newer.provider, newer.voice.as_str()), (Provider::Xai, "eve"));
        // Lowering the others: strong unless said, an unknown value is the default.
        assert_eq!(newer.duck, Duck::Strong);
        let light = Voice { duck: Duck::Light, ..Default::default() };
        assert_eq!(serde_json::to_string(&light).unwrap(), r#"{"duck":"light"}"#);
        assert_eq!(serde_json::from_str::<Voice>(r#"{"duck":"off"}"#).unwrap().duck, Duck::Off);
        assert_eq!(serde_json::from_str::<Voice>(r#"{"voice":"eve","duck":"whisper"}"#).unwrap(), Voice { voice: "eve".into(), ..Default::default() });
        assert!(Duck::Off.level() == 1.0 && Duck::Strong.level() < Duck::Light.level());
        // Keys say whose; Soniox's lines keep their old shape.
        assert_eq!(text(&Request::key_job_of(4, KeyJob::Check, KeyOf::OpenAi)), "{\"op\":\"check_key\",\"id\":4,\"of\":\"openai\"}\n");
        assert_eq!(serde_json::from_str::<Request>(r#"{"op":"delete_key","id":5}"#).unwrap(), Request::DeleteKey { id: 5, of: KeyOf::Soniox });
        assert_eq!((KeyOf::of(Provider::Soniox), KeyOf::of(Provider::Xai)), (KeyOf::Soniox, KeyOf::Xai));
        // Utterances are asked for; a start without the flag is the old one.
        let start = Request::Start { id: 2, options: SessionOptions { utterances: true, ..Default::default() } };
        assert!(text(&start).contains("\"utterances\":true"));
        let old: Request = serde_json::from_str(r#"{"op":"start","id":2,"options":{"pause_after_ms":5000,"keepalive_ms":10000,"quiet_peak":600}}"#).unwrap();
        assert_eq!(old, Request::Start { id: 2, options: SessionOptions::default() });
    }

    #[test]
    fn jobs_of_the_voice_page_have_a_stable_shape() {
        assert_eq!(text(&Request::Verify { id: 1, voice: Voice { provider: Provider::Xai, ..Default::default() } }), "{\"op\":\"verify\",\"id\":1,\"voice\":{\"provider\":\"xai\"}}\n");
        assert_eq!(text(&Request::Record { id: 2, path: "/r/s.wav".into(), max_ms: 20000 }), "{\"op\":\"record\",\"id\":2,\"path\":\"/r/s.wav\",\"max_ms\":20000}\n");
        assert_eq!(text(&Request::Play { id: 3, path: "/r/s.wav".into() }), "{\"op\":\"play\",\"id\":3,\"path\":\"/r/s.wav\"}\n");
        assert_eq!(text(&Request::Clones { id: 4, provider: Provider::Soniox }), "{\"op\":\"clones\",\"id\":4,\"provider\":\"soniox\"}\n");
        assert_eq!(
            text(&Request::Clone { id: 5, provider: Provider::Soniox, name: "Мой".into(), path: "/r/s.wav".into() }),
            "{\"op\":\"clone\",\"id\":5,\"provider\":\"soniox\",\"name\":\"Мой\",\"path\":\"/r/s.wav\"}\n"
        );
        assert_eq!(text(&Request::Unclone { id: 6, provider: Provider::Soniox, voice: "v-1".into() }), "{\"op\":\"unclone\",\"id\":6,\"provider\":\"soniox\",\"voice\":\"v-1\"}\n");
        let event = |event| text(&Message::Event { id: 5, event });
        let mine = ClonedVoice { id: "v-1".into(), name: "Мой".into(), status: CloneStatus::Processing, error: String::new() };
        assert_eq!(event(Event::Cloning(mine.clone())), "{\"kind\":\"event\",\"id\":5,\"event\":{\"cloning\":{\"id\":\"v-1\",\"name\":\"Мой\",\"status\":\"processing\"}}}\n");
        assert_eq!(event(Event::Recorded { ms: 7400 }), "{\"kind\":\"event\",\"id\":5,\"event\":{\"recorded\":{\"ms\":7400}}}\n");
        assert_eq!(event(Event::Verified), "{\"kind\":\"event\",\"id\":5,\"event\":\"verified\"}\n");
        assert_eq!(event(Event::Done), "{\"kind\":\"event\",\"id\":5,\"event\":\"done\"}\n");
        // Which events end a job.
        assert!(Event::Cloned(mine.clone()).ends_job() && !Event::Cloning(mine).ends_job());
        assert!(Event::Recorded { ms: 1 }.ends_job() && !Event::Level(0.5).ends_job() && !Event::Speaking.ends_job());
        assert!(Event::KeyJobDone.ends_job() && !Event::KeyReady(String::new()).ends_job());
        let old: ClonedVoice = serde_json::from_str(r#"{"id":"a","name":"b"}"#).unwrap();
        assert_eq!(old.status, CloneStatus::Processing);
    }

    #[test]
    fn everything_round_trips() {
        let requests = [
            Request::Start { id: 1, options: SessionOptions { pause_after: Some(Duration::from_millis(3500)), keepalive: Duration::from_millis(20), quiet_peak: 64, utterances: false, echo: Echo::Off, engine: SttEngine::OpenAi, wake: false, source: Source::Microphone } },
            Request::Start { id: 10, options: SessionOptions { utterances: true, echo: Echo::Monitor, wake: true, ..Default::default() } },
            Request::Start { id: 9, options: SessionOptions { utterances: true, echo: Echo::Sink, ..Default::default() } },
            Request::Start { id: 2, options: SessionOptions { pause_after: None, ..Default::default() } },
            Request::Start { id: 8, options: SessionOptions { pause_after: Some(Duration::from_millis(1200)), utterances: true, ..Default::default() } },
            Request::Stop { id: 1 },
            Request::Cancel { id: 1 },
            Request::CheckKey { id: 3, of: KeyOf::Soniox },
            Request::StoreKey { id: 4, key: Secret("key\"with\\escapes".into()), of: KeyOf::Soniox },
            Request::StoreKey { id: 6, key: Secret("k".into()), of: KeyOf::Xai },
            Request::DeleteKey { id: 5, of: KeyOf::OpenAi },
            Request::Speak {
                id: 7,
                text: "Раз\nдва «три»".into(),
                voice: Voice { provider: Provider::OpenAi, model: "tts-1".into(), voice: "alloy".into(), ..Default::default() },
                priority: Priority::Normal,
                more: false,
                sink: Sink::Speakers,
                ahead: None,
            },
            Request::Speak {
                id: 11,
                text: "Сейчас".into(),
                voice: Voice { voice: "Andrei".into(), language: "ru".into(), speed: 110, ..Default::default() },
                priority: Priority::Conversation,
                more: true,
                sink: Sink::Speakers,
                ahead: None,
            },
            Request::Append { id: 11, text: " посмотрю.".into(), more: false },
            Request::Append { id: 11, text: " ещё".into(), more: true },
            Request::Pause { id: 11 },
            Request::Resume { id: 11 },
            Request::Voices { id: 12, voice: Voice::default() },
            Request::Verify { id: 13, voice: Voice { provider: Provider::OpenAi, instructions: "Шёпотом\n«тихо»".into(), ..Default::default() } },
            Request::Record { id: 14, path: "/tmp/a b.wav".into(), max_ms: 20_000 },
            Request::Play { id: 15, path: "/tmp/a b.wav".into() },
            Request::Clones { id: 16, provider: Provider::Soniox },
            Request::Clone { id: 17, provider: Provider::Soniox, name: "Голос «Мой»".into(), path: "/tmp/a.wav".into() },
            Request::Unclone { id: 18, provider: Provider::Soniox, voice: "5b1e".into() },
        ];
        for request in requests {
            let line = encode(&request);
            assert_eq!(serde_json::from_slice::<Request>(&line[..line.len() - 1]).unwrap(), request);
        }
        let mine = ClonedVoice { id: "5b1e".into(), name: "Мой".into(), status: CloneStatus::Failed, error: "Запись слишком тихая".into() };
        let events = [
            Event::KeyReady("Ключ сохранён".into()),
            Event::MissingKey("Ключ удалён".into()),
            Event::KeyJobDone,
            Event::Level(0.123),
            Event::Level(0.0),
            Event::Recording,
            Event::Finalizing,
            Event::Hypothesis { final_text: "Раз\nдва".into(), tail: " три".into() },
            Event::Final("Привет, мир. ".into()),
            Event::Exited,
            Event::Error("Нет сети".into()),
            Event::Utterance("Который час?".into()),
            Event::Speaking,
            Event::Spoken,
            Event::Failed("Голос не настроен".into()),
            Event::Echo(EchoStatus::Cancelled),
            Event::Echo(EchoStatus::TextOnly),
            Event::Voice(true),
            Event::Voice(false),
            Event::Near(true),
            Event::Near(false),
            Event::Cut,
            Event::Voices(vec![VoiceInfo { id: "Andrei".into(), gender: "male".into(), description: "Russian".into(), languages: vec!["ru".into()], ..Default::default() }]),
            Event::Voices(vec![VoiceInfo { id: "marin".into(), name: "Marin".into(), models: vec!["gpt-4o-mini-tts".into()], ..Default::default() }]),
            Event::Voices(Vec::new()),
            Event::Verified,
            Event::Recorded { ms: 19_990 },
            Event::Clones(vec![mine.clone()]),
            Event::Cloning(ClonedVoice { status: CloneStatus::Processing, ..mine.clone() }),
            Event::Cloned(mine),
            Event::Done,
        ];
        for event in events {
            let message = Message::Event { id: u64::MAX, event };
            let line = encode(&message);
            // A newline inside the text is escaped: one message, one line.
            assert_eq!(line.iter().filter(|&&b| b == b'\n').count(), 1);
            assert_eq!(serde_json::from_slice::<Message>(&line).unwrap(), message);
        }
    }

    #[test]
    fn open_speeches_priorities_and_voices_have_a_stable_shape() {
        let speak = Request::Speak {
            id: 9,
            text: "Сейчас".into(),
            voice: Voice { voice: "Andrei".into(), language: "ru".into(), ..Default::default() },
            priority: Priority::Conversation,
            more: true,
            sink: Sink::Speakers,
            ahead: None,
        };
        assert_eq!(
            text(&speak),
            "{\"op\":\"speak\",\"id\":9,\"text\":\"Сейчас\",\"voice\":{\"voice\":\"Andrei\",\"language\":\"ru\"},\"priority\":\"conversation\",\"more\":true}\n"
        );
        assert_eq!(text(&Request::Append { id: 9, text: " да".into(), more: false }), "{\"op\":\"append\",\"id\":9,\"text\":\" да\"}\n");
        assert_eq!(text(&Request::Voices { id: 3, voice: Voice::default() }), "{\"op\":\"voices\",\"id\":3,\"voice\":{}}\n");
        assert_eq!(text(&Message::Event { id: 9, event: Event::Cut }), "{\"kind\":\"event\",\"id\":9,\"event\":\"cut\"}\n");
        let speed: Voice = serde_json::from_str(r#"{"speed":120}"#).unwrap();
        assert_eq!((speed.provider, speed.speed), (Provider::Soniox, 120));
        assert!(Priority::Conversation > Priority::Normal && Priority::Normal > Priority::Notification);
        assert_eq!(serde_json::from_str::<Priority>("\"notification\"").unwrap(), Priority::Notification);
        let info = VoiceInfo { id: "ballad".into(), models: vec!["gpt-4o-mini-tts".into()], ..Default::default() };
        assert!(info.reads_with("") && info.reads_with("gpt-4o-mini-tts") && !info.reads_with("tts-1"));
        assert_eq!((info.shown(), VoiceInfo { id: "eve".into(), name: "Eve".into(), ..Default::default() }.shown()), ("ballad", "Eve"));
    }

    #[test]
    fn unknown_lines_are_errors_not_panics() {
        for line in ["", "{}", "null", "{\"kind\":\"event\",\"id\":1,\"event\":\"dance\"}", "{\"op\":\"reboot\",\"id\":1}", "\u{0}"] {
            assert!(serde_json::from_str::<Message>(line).is_err(), "{line}");
            assert!(serde_json::from_str::<Request>(line).is_err(), "{line}");
        }
    }

    #[test]
    fn secrets_stay_out_of_debug_output() {
        let request = Request::key_job(1, KeyJob::Store(Secret("sk-very-secret".into())));
        let shown = format!("{request:?} {:?}", KeyJob::Store(Secret("sk-very-secret".into())));
        assert!(!shown.contains("very-secret"), "{shown}");
        assert!(shown.contains("14 bytes"), "{shown}");
    }

    #[test]
    fn sound_over_the_protocol_has_a_stable_shape() {
        let client = SessionOptions { pause_after: None, utterances: true, source: Source::Client, ..SessionOptions::default() };
        assert_eq!(
            text(&Request::Start { id: 12, options: client.clone() }),
            "{\"op\":\"start\",\"id\":12,\"options\":{\"pause_after_ms\":null,\"keepalive_ms\":10000,\"quiet_peak\":600,\"utterances\":true,\"source\":\"client\"}}\n"
        );
        let back: Request = serde_json::from_str(text(&Request::Start { id: 12, options: client.clone() }).trim()).unwrap();
        assert_eq!(back, Request::Start { id: 12, options: client });
        let audio = Request::Audio { id: 12, seq: 0, pcm: Samples(vec![1, 0, 255, 127]) };
        assert_eq!(text(&audio), "{\"op\":\"audio\",\"id\":12,\"seq\":0,\"pcm\":\"AQD/fw==\"}\n");
        assert_eq!(serde_json::from_str::<Request>(text(&audio).trim()).unwrap(), audio);
        assert_eq!(text(&Request::Discontinuity { id: 12, seq: 7 }), "{\"op\":\"discontinuity\",\"id\":12,\"seq\":7}\n");
        assert_eq!(audio.id(), 12);
        let speak = Request::Speak { id: 13, text: "Готово.".into(), voice: Voice::default(), priority: Priority::Normal, more: false, sink: Sink::Client, ahead: None };
        assert_eq!(text(&speak), "{\"op\":\"speak\",\"id\":13,\"text\":\"Готово.\",\"voice\":{},\"sink\":\"client\"}\n");
        // A window for the client's sound, and what moves it.
        let windowed = Request::Speak { id: 14, text: "Да.".into(), voice: Voice::default(), priority: Priority::Normal, more: false, sink: Sink::Client, ahead: Some(240_000) };
        assert_eq!(text(&windowed), "{\"op\":\"speak\",\"id\":14,\"text\":\"Да.\",\"voice\":{},\"sink\":\"client\",\"ahead\":240000}\n");
        assert_eq!(serde_json::from_str::<Request>(text(&windowed).trim()).unwrap(), windowed);
        let took = Request::Took { id: 14, through: 4800 };
        assert_eq!(text(&took), "{\"op\":\"took\",\"id\":14,\"through\":4800}\n");
        assert_eq!(took.id(), 14);
        let event = |event| text(&Message::Event { id: 13, event });
        let chunk = Event::Chunk(Chunk { chunk: 0, offset: 0, pcm: Samples(vec![0, 0, 1, 0]) });
        assert_eq!(event(chunk.clone()), "{\"kind\":\"event\",\"id\":13,\"event\":{\"chunk\":{\"chunk\":0,\"offset\":0,\"pcm\":\"AAABAA==\"}}}\n");
        let spans = Event::Spans(vec![Span { chars: 7, sample: 16_800, exact: true }, Span { chars: 9, sample: 20_000, exact: false }]);
        assert_eq!(event(spans.clone()), "{\"kind\":\"event\",\"id\":13,\"event\":{\"spans\":[{\"chars\":7,\"sample\":16800,\"exact\":true},{\"chars\":9,\"sample\":20000}]}}\n");
        assert!(!chunk.ends_job() && !spans.ends_job(), "the speech goes on");
        // An older client's options and speeches mean the microphone and the speakers.
        let old: SessionOptions = serde_json::from_str(r#"{"pause_after_ms":1,"keepalive_ms":1,"quiet_peak":1}"#).unwrap();
        assert_eq!(old.source, Source::Microphone);
        let Request::Speak { sink, ahead, .. } = serde_json::from_str(r#"{"op":"speak","id":1,"text":"a"}"#).unwrap() else { panic!() };
        assert_eq!((sink, ahead), (Sink::Speakers, None));
    }

    #[test]
    fn a_temporary_key_has_a_stable_shape_and_never_shows_in_debug() {
        let req = Request::TemporaryKey { id: 4, usage: Usage::TtsRt, expires_in: 30, max_session: 120, reference: "lease:ab".into() };
        let line = serde_json::to_string(&req).unwrap();
        assert_eq!(line, r#"{"op":"temporary_key","id":4,"usage":"tts_rt","expires_in":30,"max_session":120,"reference":"lease:ab"}"#);
        assert_eq!(serde_json::from_str::<Request>(&line).unwrap(), req);
        let event = Event::TemporaryKey { key: Secret("temp:SECRET".into()), expires_at: 1_800_000_000 };
        assert!(event.ends_job());
        assert!(!format!("{event:?}").contains("SECRET"));
        let message = Message::Event { id: 4, event: event.clone() };
        assert_eq!(serde_json::from_str::<Message>(&serde_json::to_string(&message).unwrap()).unwrap(), message);
    }
}
