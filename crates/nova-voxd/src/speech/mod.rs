// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Reading text aloud: a [`Speaker`] turns text into audio, as it is made,
//! and a [`play::Player`] plays it; [`queue::Queue`] reads what it is given
//! by priority and in order, one piece after another, and silences a piece
//! on request.
//!
//! Each provider is an adapter behind [`provider::VoiceProvider`] (a
//! speaker that also lists its voices, checks its key and maybe clones
//! voices): Soniox's realtime voice ([`soniox`], which also reads text that
//! is still being written), OpenAI ([`openai`]) and xAI ([`xai`]), whose
//! REST answers come sentence by sentence ([`sentences`]). Which one reads
//! is the [`Voice`]'s provider; what each offers is its descriptor
//! ([`nova_voice::Caps`]). Audio comes as WAV or raw s16le; [`wav::Decoder`]
//! tells them apart. A voice that says where each character of the text
//! sounds lets a piece cut off tell how much of it was heard ([`heard`]).
//!
//! Where a speech's sound goes is an adapter behind [`Aloud`]: the
//! speakers' [`queue::Queue`], or the client that plays it itself
//! ([`client::ToClient`]); [`route::Route`] sends each speech to its own.

pub mod chunks;
pub mod client;
pub mod cloning;
pub mod heard;
pub mod openai;
pub mod play;
mod playing;
pub mod provider;
pub mod queue;
pub mod route;
pub mod sentences;
pub mod soniox;
pub mod spans;
mod tape;
mod trace;
pub mod wav;
pub mod xai;

use nova_voice::{Provider, Voice};
use provider::{KeyringKey, VoiceProvider};
use std::sync::Arc;
use tokio::sync::mpsc;

/// Longest text one speech reads: more than a request carries (16 KiB in
/// `nova-voice-shell`) and all that an open piece takes in ([`queue`] holds
/// it to this). Longer is refused with a reason, never cut short; each
/// provider splits what it is given into what it reads at once.
pub const MAX_TEXT: usize = 64 << 10;

/// Raw audio: signed 16-bit little-endian samples, interleaved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pcm {
    pub rate: u32,
    pub channels: u16,
}

/// What OpenAI's and xAI's `pcm` are; a raw answer without a WAV header is taken as this.
pub const OPENAI_PCM: Pcm = Pcm { rate: 24_000, channels: 1 };

/// Audio being made: its pieces as they come (an error ends it), and the
/// format of raw audio without a WAV header. Dropping it stops the making.
pub struct Audio {
    pub fallback: Pcm,
    pub chunks: mpsc::Receiver<Result<Vec<u8>, String>>,
    /// Where the text's characters sound, when the voice says it: the marks
    /// of a chunk come no later than the chunk (at most one a character of
    /// the text, itself bounded).
    pub marks: Option<mpsc::UnboundedReceiver<Vec<heard::Mark>>>,
    _task: Abort,
}

/// Aborts a spawned task when dropped.
struct Abort(tokio::task::JoinHandle<()>);
impl Drop for Abort {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Audio {
    /// Runs `make` on the current runtime; what it sends is the audio.
    pub fn spawn<F>(fallback: Pcm, make: impl FnOnce(mpsc::Sender<Result<Vec<u8>, String>>) -> F) -> Self
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        let (tx, chunks) = mpsc::channel(64);
        Self { fallback, chunks, marks: None, _task: Abort(tokio::spawn(make(tx))) }
    }

    /// With the marks of its text coming through `marks`.
    pub fn marked(mut self, marks: mpsc::UnboundedReceiver<Vec<heard::Mark>>) -> Self {
        self.marks = Some(marks);
        self
    }

    /// Audio that is only an error.
    pub fn failed(reason: String) -> Self {
        Self::spawn(OPENAI_PCM, move |tx| async move {
            let _ = tx.send(Err(reason)).await;
        })
    }
}

/// Where speeches go and how they are told: what a `speak`, `append`,
/// `stop`, `pause` and `resume` do to a speech of this outlet.
pub trait Aloud: Send {
    /// A new speech: `speaking`, then `spoken`, `failed` or `cut`.
    fn ask(&mut self, ask: queue::Ask);
    /// More text of open speech `id`; `more: false` closes it.
    fn append(&mut self, id: u64, text: String, more: bool);
    /// Speech `id` ends at once.
    fn hush(&mut self, id: u64);
    /// Speech `id` pauses (`paused`) or goes on.
    fn hold(&mut self, id: u64, paused: bool);
}

/// Text of a piece that is still being written, on its way to a
/// streaming provider; dropping it says that was all.
pub type Feed = mpsc::UnboundedSender<String>;

/// Text to audio. `open` starts the work and returns at once (it is called
/// inside the speech runtime); the audio comes as it is made.
pub trait Speaker: Send + Sync {
    fn open(&self, text: &str, voice: &Voice) -> Audio;

    /// Starts reading text that comes in pieces through the [`Feed`]
    /// returned: the first words are heard while the rest is still being
    /// written. `None`: this speaker needs the whole text, and the queue
    /// waits for it before [`Speaker::open`].
    fn stream(&self, _voice: &Voice) -> Option<(Feed, Audio)> {
        None
    }
}

/// The adapters, one per provider.
#[derive(Clone)]
pub struct Providers(Arc<Vec<(Provider, Arc<dyn VoiceProvider>)>>);

impl Providers {
    /// The real ones, with their keys from the keyring.
    pub fn live() -> Self {
        Self::of(vec![
            (Provider::Soniox, Arc::new(soniox::Soniox::new(Arc::new(KeyringKey(nova_voice::KeyOf::Soniox)), soniox::URL, soniox::API))),
            (Provider::OpenAi, Arc::new(openai::OpenAi::new(Arc::new(KeyringKey(nova_voice::KeyOf::OpenAi)), openai::URL))),
            (Provider::Xai, Arc::new(xai::Xai::new(Arc::new(KeyringKey(nova_voice::KeyOf::Xai)), xai::URL))),
        ])
    }

    pub fn of(all: Vec<(Provider, Arc<dyn VoiceProvider>)>) -> Self {
        Self(Arc::new(all))
    }

    /// The same adapter for every provider (tests, the fake service).
    pub fn all(one: Arc<dyn VoiceProvider>) -> Self {
        Self::of(Provider::ALL.iter().map(|p| (*p, one.clone())).collect())
    }

    /// The adapter of `provider`.
    pub fn get(&self, provider: Provider) -> Option<&Arc<dyn VoiceProvider>> {
        self.0.iter().find(|(p, _)| *p == provider).map(|(_, a)| a)
    }

    fn of_voice(&self, voice: &Voice) -> Result<&Arc<dyn VoiceProvider>, String> {
        self.get(voice.provider).ok_or_else(|| format!("{} не подключён в этой сборке", voice.provider.caps().name))
    }

    /// Starts reading `text` with the provider of `voice`.
    pub fn open(&self, text: &str, voice: &Voice) -> Audio {
        match self.of_voice(voice) {
            Ok(_) if text.len() > MAX_TEXT => {
                tracing::warn!(bytes = text.len(), max = MAX_TEXT, "speech: text too long to read, refused");
                Audio::failed(format!("Текст слишком длинный, чтобы прочесть его вслух: {} КБ, можно до {} КБ", text.len() >> 10, MAX_TEXT >> 10))
            }
            Ok(speaker) => speaker.open(text, voice),
            Err(reason) => Audio::failed(reason),
        }
    }

    /// Starts reading text still being written, when the provider of
    /// `voice` can; one that is missing fails at once.
    pub fn stream(&self, voice: &Voice) -> Option<(Feed, Audio)> {
        match self.of_voice(voice) {
            Ok(speaker) => speaker.stream(voice),
            Err(reason) => Some((mpsc::unbounded_channel().0, Audio::failed(reason))),
        }
    }
}

/// The language of `text` when none is chosen: Russian for Cyrillic, else English.
pub fn language_of(text: &str) -> &'static str {
    let cyrillic = text.chars().filter(|c| matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё')).count();
    let latin = text.chars().filter(char::is_ascii_alphabetic).count();
    if cyrillic > 0 && 2 * cyrillic >= latin { "ru" } else { "en" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_follows_the_letters() {
        assert_eq!(language_of("Готово, файл сохранён"), "ru");
        assert_eq!(language_of("Done, see main.rs"), "en");
        assert_eq!(language_of("Запусти cargo test"), "ru");
    }

    #[test]
    fn every_provider_has_its_adapter() {
        let live = Providers::live();
        for p in Provider::ALL {
            assert_eq!(live.get(p).map(|a| a.caps().provider), Some(p), "{p:?}");
        }
        let none = Providers::of(Vec::new());
        assert!(none.of_voice(&Voice::default()).is_err_and(|e| e.contains("Soniox")));
    }
}
