// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-voxd --fake`: scripted sessions, scripted speech, an in-memory
//! keyring and a scripted voice page ([`page`]), for checking the transport
//! and Settings → Голос end to end without a microphone, a network, a
//! speaker or the user's keyring. Nothing here touches any of them.
//! A session of the client's sound (`source: client`) goes the real way
//! ([`crate::ingress`]) to a scripted engine ([`ear`]); a speech to the
//! client, the real way ([`crate::speech::client`]) with the silent voice.
//! Speech goes through the real queue (priorities, open pieces, hushes)
//! with a silent voice and a player that only takes its time.

mod ear;
mod page;

use crate::keyring::valid_key;
use crate::serve::{Engine, Recording};
use crate::speech::{self, play, provider::{Pending, VoiceProvider}, queue::Ask, Audio, Feed, Pcm, Speaker};
use nova_voice::{Caps, Event, KeyJob, KeyOf, Provider, SessionOptions, Source, Voice, VoiceInfo};
use std::{
    sync::{mpsc, Arc},
    time::Duration,
};

/// Level cadence of the real engine's upper bound (one per 16 ms).
const LEVEL_EVERY: Duration = Duration::from_millis(16);
/// A new word every this many levels.
const WORD_EVERY: u32 = 6;
const WORDS: [&str; 6] = ["Проверка", " связи", " раз", " два", " три", " четыре"];
/// With utterances asked for, a pause after every this many words.
const PHRASE_WORDS: u32 = 3;
/// The silent voice's format: each character "sounds" for 3 ms.
const PCM: Pcm = Pcm { rate: 24_000, channels: 1 };
const BYTES_PER_CHAR: usize = 144;

/// How much slower than the defaults the scripted microphone speaks and
/// the silent voice "sounds" (`NOVA_FAKE_PACE`, 1–100): headless pictures
/// of a conversation catch each phase this way.
fn pace() -> u32 {
    static PACE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *PACE.get_or_init(|| std::env::var("NOVA_FAKE_PACE").ok().and_then(|v| v.parse().ok()).unwrap_or(1).clamp(1, 100))
}

/// A file of phrases to say instead of the scripted words
/// (`NOVA_FAKE_SAY`): each line added to it is one phrase, said whole as the
/// microphone's next utterance — a check's lines of a conversation, said
/// when the check writes them.
fn script() -> Option<std::path::PathBuf> {
    std::env::var_os("NOVA_FAKE_SAY").map(Into::into)
}

/// A line `late:MS words` of the script: its voice is heard at once and
/// ends, its words come MS later — as the cloud's words come after the
/// local voice's end (#1584). The words of other lines come with their voice.
fn late(line: &str) -> Option<(Duration, &str)> {
    let (ms, words) = line.strip_prefix("late:")?.split_once(' ')?;
    Some((Duration::from_millis(ms.parse().ok()?), words))
}

/// A line `interim:SETTLED|TAIL` of the script: the voice goes on and the
/// engine's interim is SETTLED with TAIL still changing; the phrase ends with
/// the next plain line — words heard while the agent works (#1699).
fn interim(line: &str) -> Option<(&str, &str)> {
    let words = line.strip_prefix("interim:")?;
    Some(words.split_once('|').unwrap_or((words, "")))
}

/// The words of a scripted phrase: what is heard, and the phrase when utterances are asked for.
fn say_words(events: &mpsc::Sender<Event>, line: &str, heard: &mut String, uttered: &mut usize, utterances: bool) {
    let _ = events.send(Event::Hypothesis { final_text: line.to_string(), tail: String::new() });
    heard.push_str(line);
    if utterances {
        let _ = events.send(Event::Utterance(line.trim().to_string()));
        *uttered = heard.len();
    }
}

/// The lines of the script after the first `said`.
fn unsaid(path: &std::path::Path, said: usize) -> Vec<String> {
    std::fs::read_to_string(path).unwrap_or_default().lines().skip(said).map(String::from).collect()
}

/// How many phrases a session says before it falls silent
/// (`NOVA_FAKE_PHRASES`; none: no end).
fn phrases() -> Option<u32> {
    std::env::var("NOVA_FAKE_PHRASES").ok().and_then(|v| v.parse().ok())
}

pub struct Fake {
    page: page::Page,
    speech: speech::route::Route,
    /// Temporary keys made, to number the next.
    temporary: u32,
}

impl Default for Fake {
    fn default() -> Self {
        let providers = speech::Providers::all(Arc::new(Silent));
        let speakers: speech::route::Speakers = {
            let providers = providers.clone();
            let said = crate::said::Said::default();
            Box::new(move || Box::new(speech::queue::Queue::start(providers.clone(), Arc::new(Patient), Arc::new(crate::duck::Nothing), said.clone())))
        };
        Self { page: page::Page::new(), speech: speech::route::Route::new(providers, speakers), temporary: 0 }
    }
}

enum Control {
    Stop,
    Cancel,
}

struct Session {
    control: mpsc::Sender<Control>,
}

impl Recording for Session {
    fn stop(&self) {
        let _ = self.control.send(Control::Stop);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.control.send(Control::Cancel);
    }
}


impl Engine for Fake {
    fn start(&mut self, options: SessionOptions, events: mpsc::Sender<Event>) -> Box<dyn Recording> {
        if options.source == Source::Client {
            // The client's sound through the real path, heard by a scripted engine.
            return Box::new(crate::ingress::Session::start_with(events, options, Ok(ear::ear()), nova_voice::Dictionary::default()));
        }
        let (control, orders) = mpsc::channel();
        std::thread::spawn(move || record(&orders, &events, options.utterances));
        Box::new(Session { control })
    }

    fn key_job(&mut self, job: KeyJob, of: KeyOf, events: mpsc::Sender<Event>) {
        let keys = self.page.keys.clone();
        std::thread::spawn(move || {
            let mut keys = keys.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let whose = crate::keyring::whose(of);
            let _ = events.send(match job {
                KeyJob::Check if keys.contains_key(&of) => Event::KeyReady("Ключ сохранён".into()),
                KeyJob::Check => Event::MissingKey(format!("Добавьте или разблокируйте ключ {whose}")),
                KeyJob::Store(new) if valid_key(&new.0) => {
                    keys.insert(of, new.0.trim().to_string());
                    Event::KeyReady("Ключ сохранён".into())
                }
                KeyJob::Store(_) => Event::Error(format!("Некорректный ключ {whose}")),
                KeyJob::Delete => {
                    keys.remove(&of);
                    Event::MissingKey("Ключ удалён".into())
                }
            });
            let _ = events.send(Event::KeyJobDone);
        });
    }

    fn speak(&mut self, ask: Ask) {
        self.speech.speak(ask);
    }

    fn append(&mut self, id: u64, text: String, more: bool) {
        self.speech.append(id, text, more);
    }

    fn hush(&mut self, id: u64) {
        self.speech.hush(id);
    }

    fn hold(&mut self, id: u64, paused: bool) {
        self.speech.hold(id, paused);
    }

    fn took(&mut self, id: u64, through: u64) {
        self.speech.took(id, through);
    }

    fn voices(&mut self, voice: Voice, events: mpsc::Sender<Event>) {
        let _ = events.send(self.page.voices(&voice));
    }

    fn verify(&mut self, voice: Voice, events: mpsc::Sender<Event>) {
        self.page.verify(&voice, events);
    }

    fn record(&mut self, path: String, max_ms: u64, events: mpsc::Sender<Event>) -> Box<dyn Recording> {
        Box::new(page::record(path, max_ms, events))
    }

    fn play(&mut self, _path: String, events: mpsc::Sender<Event>) -> Box<dyn Recording> {
        Box::new(page::play(events))
    }

    fn clones(&mut self, provider: Provider, events: mpsc::Sender<Event>) {
        let _ = events.send(self.page.clones(provider));
    }

    fn clone_voice(&mut self, provider: Provider, name: String, path: String, events: mpsc::Sender<Event>) {
        self.page.clone_voice(provider, name, path, events);
    }

    fn unclone(&mut self, _provider: Provider, voice: String, events: mpsc::Sender<Event>) {
        let _ = events.send(self.page.unclone(&voice));
    }

    /// A key that opens nothing, numbered, never from the keyring or the network.
    fn temporary_key(&mut self, ask: crate::temporary::Ask, events: mpsc::Sender<Event>) {
        self.temporary += 1;
        let expires_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) + u64::from(ask.expires_in);
        let key = nova_voice::Secret(format!("fake-temporary-{}", self.temporary));
        let _ = events.send(Event::TemporaryKey { key, expires_at });
    }
}

/// Silence as long as the text: [`BYTES_PER_CHAR`] per character; a text
/// with «сбой» fails. It streams like Soniox, for every provider.
struct Silent;

impl VoiceProvider for Silent {
    fn caps(&self) -> &'static Caps {
        Provider::Soniox.caps()
    }

    fn voices<'a>(&'a self, _: &'a Voice) -> Pending<'a, Vec<VoiceInfo>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

fn silence(text: &str) -> Result<Vec<u8>, String> {
    if text.contains("сбой") {
        return Err("Голос не прислал звука".into());
    }
    Ok(vec![0; text.chars().count().min(4000) * BYTES_PER_CHAR * pace() as usize])
}

impl Speaker for Silent {
    fn open(&self, text: &str, _: &Voice) -> Audio {
        let sound = silence(text);
        Audio::spawn(PCM, move |tx| async move {
            let _ = tx.send(sound).await;
        })
    }

    fn stream(&self, _: &Voice) -> Option<(Feed, Audio)> {
        let (feed, mut text) = tokio::sync::mpsc::unbounded_channel::<String>();
        let audio = Audio::spawn(PCM, move |tx| async move {
            while let Some(piece) = text.recv().await {
                if tx.send(silence(&piece)).await.is_err() {
                    return;
                }
            }
        });
        Some((feed, audio))
    }
}

/// Takes the sound in and is done when it would have been heard.
struct Patient;

impl play::Player for Patient {
    fn open(&self, pcm: Pcm) -> Result<play::Playback, String> {
        let (input, mut output) = tokio::io::duplex(1 << 16);
        let per_second = pcm.rate as usize * 2 * usize::from(pcm.channels);
        // It listens all the time, as `pw-play` does: a sound longer than
        // the pipe never waits for the end to be taken in.
        let listening = tokio::spawn(async move {
            use tokio::io::AsyncReadExt;
            let started = tokio::time::Instant::now();
            let mut heard = 0usize;
            let mut buffer = vec![0u8; 16 << 10];
            loop {
                match output.read(&mut buffer).await {
                    Ok(0) => break,
                    Ok(n) => heard += n,
                    Err(_) => return Err("Проигрыватель остановился".to_string()),
                }
            }
            let length = Duration::from_secs_f64(heard as f64 / per_second as f64);
            tokio::time::sleep_until(started + length).await;
            Ok(())
        });
        let done = Box::pin(async move { listening.await.unwrap_or_else(|_| Err("Проигрыватель остановился".to_string())) });
        Ok(play::Playback { input: Box::new(input), done })
    }
}

/// Recording at once, a level every 16 ms and a word every few levels; Stop
/// finalizes what was "heard", Cancel ends with `Exited` alone, as the engine
/// does. With `utterances`, every few words make a phrase, a voice begun
/// before its first word and ended after it.
fn record(orders: &mpsc::Receiver<Control>, events: &mpsc::Sender<Event>, utterances: bool) {
    let _ = events.send(Event::Recording);
    let mut heard = String::new();
    let mut uttered = 0;
    let mut tick = 0u32;
    let (every, mut left) = (WORD_EVERY * pace(), phrases());
    let mut levels = if utterances { crate::level::LevelGate::talk() } else { crate::level::LevelGate::dictation() };
    let script = script();
    let mut said = script.as_deref().map_or(0, |p| unsaid(p, 0).len());
    // Words of `late:` lines, and when they come.
    let mut due: Vec<(std::time::Instant, String)> = Vec::new();
    loop {
        match orders.recv_timeout(LEVEL_EVERY) {
            Ok(Control::Stop) => {
                let _ = events.send(Event::Finalizing);
                std::thread::sleep(Duration::from_millis(20));
                let _ = events.send(Event::Final(heard));
                break;
            }
            Ok(Control::Cancel) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            // Scripted: silence but for the lines the check writes.
            Err(mpsc::RecvTimeoutError::Timeout) if script.is_some() => {
                let lines = script.as_deref().map(|p| unsaid(p, said)).unwrap_or_default();
                let level = if lines.is_empty() { 0.02 } else { 0.6 };
                if levels.feed(level, tokio::time::Instant::now()).is_some_and(|level| events.send(Event::Level(level)).is_err()) {
                    break;
                }
                for line in lines {
                    said += 1;
                    let _ = events.send(Event::Voice(true));
                    if let Some((settled, tail)) = interim(&line) {
                        let _ = events.send(Event::Hypothesis { final_text: format!("{heard}{settled}"), tail: tail.to_string() });
                        continue;
                    }
                    match late(&line) {
                        Some((after, words)) => due.push((std::time::Instant::now() + after, words.to_string())),
                        None => say_words(events, &line, &mut heard, &mut uttered, utterances),
                    }
                    let _ = events.send(Event::Voice(false));
                }
                let now = std::time::Instant::now();
                for (_, words) in due.extract_if(.., |(at, _)| *at <= now) {
                    say_words(events, &words, &mut heard, &mut uttered, utterances);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                tick += 1;
                let silent = left == Some(0);
                let level = if silent { 0.02 } else { 0.5 + 0.4 * (tick as f32 * 0.3).sin() };
                // Told as the engine tells it: a conversation's only when it moved.
                if levels.feed(level, tokio::time::Instant::now()).is_some_and(|level| events.send(Event::Level(level)).is_err()) {
                    break;
                }
                if !silent && tick.is_multiple_of(every) {
                    let word = tick / every;
                    if utterances && word % PHRASE_WORDS == 1 {
                        let _ = events.send(Event::Voice(true));
                    }
                    heard.push_str(WORDS[(word - 1) as usize % WORDS.len()]);
                    let _ = events.send(Event::Hypothesis { final_text: heard.clone(), tail: " …".into() });
                    if utterances && word.is_multiple_of(PHRASE_WORDS) {
                        let _ = events.send(Event::Utterance(heard[uttered..].trim().to_string()));
                        uttered = heard.len();
                        left = left.map(|n| n.saturating_sub(1));
                        let _ = events.send(Event::Voice(false));
                    }
                }
            }
        }
    }
    let _ = events.send(Event::Exited);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interim_line_names_its_settled_words_and_tail() {
        assert_eq!(interim("interim:а если там|тот же тест"), Some(("а если там", "тот же тест")));
        assert_eq!(interim("interim:слово"), Some(("слово", "")));
        assert_eq!(interim("Да."), None);
    }

    #[test]
    fn a_late_line_names_when_its_words_come() {
        assert_eq!(late("late:6000 Да."), Some((Duration::from_secs(6), "Да.")));
        assert_eq!(late("Да."), None);
        assert_eq!(late("late:скоро Да."), None, "not a number: said as it is");
    }
}
