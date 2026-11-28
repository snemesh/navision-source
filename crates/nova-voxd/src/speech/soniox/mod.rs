// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Soniox's realtime voice: the default voice of NovaOS. A speech is one
//! or more Soniox streams over a shared connection ([`conn`]); its text may
//! come in pieces while it is being written (a streaming answer), and the
//! first words are heard before the rest exists.
//!
//! Soniox ends a stream that hears no text for a few seconds, and one
//! stream reads at most two minutes. So a speech whose text pauses for
//! [`GAP`] ends its stream there and opens the next with the following
//! text, and a long one moves to a new stream every [`ROTATE`] characters
//! at most, cut at a sentence's end; the streams' raw audio is played back
//! to back, in order, and where each character sounds ([`frame`]'s
//! timestamps, counted by Soniox from each stream's start) is told from the
//! speech's start. The key is
//! dictation's, from the keyring. Its REST API lists the voices
//! ([`voices`]) and makes voices from a recording ([`clone`]).

pub mod clone;
pub mod conn;
pub mod frame;
#[cfg(test)]
mod live;
pub mod voices;

use super::{
    provider::{Cloner, KeySource, Pending, VoiceProvider},
    heard::Mark,
    sentences, Audio, Feed, Pcm, Speaker,
};
use nova_voice::{Caps, Provider, Voice, VoiceInfo};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::{sync::mpsc, time::Instant};

pub const URL: &str = "wss://tts-rt.soniox.com/tts-websocket";
/// Its REST API: models and voices, cloned voices.
pub const API: &str = "https://api.soniox.com/v1";
/// How long the connection stays open with no speech.
pub const IDLE: Duration = Duration::from_secs(20);
/// A speech whose text pauses this long ends its stream; more text opens the next.
pub const GAP: Duration = Duration::from_millis(1200);
/// A stream takes at most this much text (characters) before the next one
/// starts: about 1.5 minutes of Russian, under Soniox's two minutes a
/// stream. Text is cut at sentences' ends to fit ([`sentences::parts`]).
pub const ROTATE: usize = 1500;
/// Streams of one speech being made at once, at most: the one heard and
/// the next. Soniox carries five on a connection, shared by all speeches;
/// the text of the others waits in the speech.
const STREAMS: usize = 2;
/// What Soniox sends.
pub const PCM: Pcm = Pcm { rate: frame::RATE, channels: 1 };

/// The adapter.
pub struct Soniox {
    line: Arc<Line>,
    rest: clone::Rest,
}

impl Soniox {
    /// Speech at `url` (the WebSocket), the rest at `api`.
    pub fn new(key: Arc<dyn KeySource>, url: &str, api: &str) -> Self {
        let dial = conn::Dial { url: url.into(), key: key.clone(), idle: IDLE, quiet: conn::QUIET, answer: conn::ANSWER };
        Self::with(dial, GAP, clone::Rest::new(key, api))
    }

    /// With its timings (tests).
    pub fn with(dial: conn::Dial, gap: Duration, rest: clone::Rest) -> Self {
        Self { line: Arc::new(Line { dial, gap, orders: Mutex::new(None), next: AtomicU64::new(1) }), rest }
    }
}

impl VoiceProvider for Soniox {
    fn caps(&self) -> &'static Caps {
        Provider::Soniox.caps()
    }

    fn voices<'a>(&'a self, voice: &'a Voice) -> Pending<'a, Vec<VoiceInfo>> {
        Box::pin(self.rest.voices(voice.model.trim()))
    }

    fn cloner(&self) -> Option<&dyn Cloner> {
        Some(&self.rest)
    }
}

impl Speaker for Soniox {
    fn open(&self, text: &str, voice: &Voice) -> Audio {
        let (feed, audio) = self.start(voice);
        let _ = feed.send(text.to_string());
        audio
    }

    fn stream(&self, voice: &Voice) -> Option<(Feed, Audio)> {
        Some(self.start(voice))
    }
}

impl Soniox {
    fn start(&self, voice: &Voice) -> (Feed, Audio) {
        let (feed, text) = mpsc::unbounded_channel();
        let (line, voice) = (self.line.clone(), voice.clone());
        let (marks, marked) = mpsc::unbounded_channel();
        (feed, Audio::spawn(PCM, move |tx| speech(line, voice, text, tx, marks)).marked(marked))
    }
}

/// The connection's task, started again when it has ended.
struct Line {
    dial: conn::Dial,
    gap: Duration,
    orders: Mutex<Option<mpsc::UnboundedSender<conn::Order>>>,
    next: AtomicU64,
}

/// A stream opened on a connection: its id and that connection's task.
struct Stream {
    id: String,
    to: mpsc::UnboundedSender<conn::Order>,
}

impl Line {
    /// Opens a stream for `voice` starting with `first`: its audio comes
    /// through the receiver returned.
    fn open(&self, voice: &Voice, first: &str) -> (Stream, conn::Incoming) {
        let id = format!("nova-{}-{}", std::process::id(), self.next.fetch_add(1, Ordering::Relaxed));
        let (audio, heard) = mpsc::unbounded_channel();
        let mut order = conn::Order::Open { stream: id.clone(), config: frame::config(&id, voice, first), audio };
        let mut orders = self.orders.lock().unwrap_or_else(|p| p.into_inner());
        // A task that ended (idle) takes nothing: a new one starts.
        loop {
            if let Some(to) = orders.as_ref() {
                match to.send(order) {
                    Ok(()) => return (Stream { id, to: to.clone() }, heard),
                    Err(mpsc::error::SendError(back)) => order = back,
                }
            }
            *orders = Some(conn::spawn(self.dial.clone()));
        }
    }
}

/// Cancels the streams of a speech that is dropped before they ended.
#[derive(Default)]
struct Open(Vec<Stream>);

impl Open {
    fn ended(&mut self, id: &str) {
        self.0.retain(|s| s.id != id);
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        for s in self.0.drain(..) {
            let _ = s.to.send(conn::Order::Cancel { stream: s.id });
        }
    }
}

/// The stream text goes to now, and how much it took.
struct Current {
    stream: Stream,
    chars: usize,
}

impl Current {
    fn say(&mut self, text: &str, end: bool) {
        for piece in frame::pieces(text) {
            self.chars += piece.chars().count();
            let _ = self.stream.to.send(conn::Order::Say { stream: self.stream.id.clone(), line: frame::text(&self.stream.id, piece, false) });
        }
        if end {
            let _ = self.stream.to.send(conn::Order::Say { stream: self.stream.id.clone(), line: frame::text(&self.stream.id, "", true) });
        }
    }
}

/// What of one speech's text is still on its way to its streams.
struct Text {
    line: Arc<Line>,
    voice: Voice,
    open: Open,
    current: Option<Current>,
    /// Text not given to a stream yet, in parts of at most [`ROTATE`]
    /// characters cut at sentences' ends: it waits for a stream to take it.
    parts: VecDeque<String>,
}

impl Text {
    fn push(&mut self, piece: &str) {
        self.parts.extend(sentences::parts(piece, ROTATE).into_iter().map(str::to_string));
    }

    /// Gives the waiting text to the streams: on in the current one while
    /// it has room, else in a new one while fewer than [`STREAMS`] of the
    /// speech are being made. With `done` (no more text comes) the last
    /// stream hears its end once all is given. Whether any text went out.
    fn flow(&mut self, heard: &mut VecDeque<(String, conn::Incoming)>, done: bool) -> bool {
        let mut gave = false;
        while let Some(n) = self.parts.front().map(|p| p.chars().count()) {
            if self.current.as_ref().is_some_and(|c| c.chars > 0 && c.chars + n > ROTATE) {
                self.end();
            }
            if self.current.is_none() {
                if heard.len() >= STREAMS {
                    break;
                }
                let (stream, audio) = self.line.open(&self.voice, &self.parts[0]);
                heard.push_back((stream.id.clone(), audio));
                self.open.0.push(Stream { id: stream.id.clone(), to: stream.to.clone() });
                self.current = Some(Current { stream, chars: 0 });
            }
            let part = self.parts.pop_front().expect("front");
            self.current.as_mut().expect("opened").say(&part, false);
            gave = true;
        }
        if done && self.parts.is_empty() {
            self.end();
        }
        gave
    }

    /// The current stream hears its end.
    fn end(&mut self) {
        if let Some(mut done) = self.current.take() {
            done.say("", true);
        }
    }
}

/// A speech's time across its streams: Soniox counts each stream's
/// characters from that stream's start; the speech's sound is the streams'
/// back to back.
#[derive(Default)]
struct Clock {
    /// Bytes of the streams that ended, and of the one heard now.
    before: u64,
    stream: u64,
}

impl Clock {
    /// A chunk of `bytes` came with `marks` in its stream's time: the marks
    /// in the speech's.
    fn took(&mut self, bytes: usize, mut marks: Vec<Mark>) -> Vec<Mark> {
        self.stream += bytes as u64;
        let before = self.before as f32 / (2 * frame::RATE) as f32;
        for mark in &mut marks {
            mark.start += before;
            mark.end += before;
        }
        marks
    }

    /// The stream heard now ended: the next one's time starts after its sound.
    fn next_stream(&mut self) {
        self.before += std::mem::take(&mut self.stream);
    }
}

/// One speech: text in as it comes, the audio of its streams out in order.
///
/// The speech never waits on its listener while text comes: a piece made
/// ahead is not read until the one before it is heard, and a speech stuck
/// on a full channel would send Soniox no more text nor its end, so Soniox
/// would time the stream out. A chunk taken waits in `out`; the rest waits
/// in its stream's own channel (unbounded, a stream being at most two
/// minutes of audio). This is the speech's back pressure on Soniox (#1558):
/// its listener takes no more than [`crate::speech::tape::MADE_AHEAD`]
/// ahead of the player, a stream whose audio is not taken does not end
/// here, and no stream after the [`STREAMS`] being made opens, so Soniox is
/// given no more text until the player catches up.
async fn speech(
    line: Arc<Line>,
    voice: Voice,
    mut text: mpsc::UnboundedReceiver<String>,
    tx: mpsc::Sender<Result<Vec<u8>, String>>,
    marks: mpsc::UnboundedSender<Vec<Mark>>,
) {
    let gap_of = line.gap;
    let mut w = Text { line, voice, open: Open::default(), current: None, parts: VecDeque::new() };
    // The audio of each stream, in the order they were opened.
    let mut heard: VecDeque<(String, conn::Incoming)> = VecDeque::new();
    let mut out: Option<Result<Vec<u8>, String>> = None;
    // How much sound the streams before the one heard now made, and that one so far.
    let mut clock = Clock::default();
    let mut writing = true;
    let mut gap: Option<Instant> = None;
    while writing || !w.parts.is_empty() || !heard.is_empty() || out.is_some() {
        tokio::select! {
            piece = text.recv(), if writing => match piece {
                Some(piece) if piece.is_empty() => {}
                Some(piece) => {
                    w.push(&piece);
                    if w.flow(&mut heard, false) {
                        gap = Some(Instant::now() + gap_of);
                    }
                }
                None => {
                    writing = false;
                    gap = None;
                    w.flow(&mut heard, true);
                }
            },
            () = tokio::time::sleep_until(gap.unwrap_or_else(Instant::now)), if gap.is_some() => {
                // The text paused: Soniox would time the stream out.
                gap = None;
                w.end();
            }
            permit = tx.reserve(), if out.is_some() => {
                let Ok(permit) = permit else { return };
                let chunk = out.take().expect("guarded");
                let failed = chunk.is_err();
                permit.send(chunk);
                if failed {
                    return;
                }
            }
            chunk = async { heard.front_mut().expect("guarded").1.recv().await }, if out.is_none() && !heard.is_empty() => match chunk {
                Some(Ok((bytes, stamped))) => {
                    // The marks first: who plays the chunk has them by then.
                    let stamped = clock.took(bytes.len(), stamped);
                    if !stamped.is_empty() {
                        let _ = marks.send(stamped);
                    }
                    if !bytes.is_empty() {
                        out = Some(Ok(bytes));
                    }
                }
                Some(Err(why)) => out = Some(Err(why)),
                None => {
                    clock.next_stream();
                    if let Some((id, _)) = heard.pop_front() {
                        w.open.ended(&id);
                        if w.current.as_ref().is_some_and(|c| c.stream.id == id) {
                            // Ended before its text did (the connection closed it).
                            w.current = None;
                        }
                    }
                    // Text that waited for a stream goes to one now.
                    if w.flow(&mut heard, !writing) && writing {
                        gap = Some(Instant::now() + gap_of);
                    }
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::provider::{tests::Fixed, KeyringKey};
    use base64::Engine as _;
    use futures_util::{SinkExt, StreamExt};
    use tokio::net::TcpListener;
    use tokio_tungstenite::tungstenite::{handshake::server, Message};

    /// What the fake Soniox saw: connections, their keys, messages, closes.
    #[derive(Default)]
    struct Seen {
        connections: usize,
        keys: Vec<String>,
        messages: Vec<serde_json::Value>,
        closed: usize,
    }

    impl Seen {
        /// The streams opened, in order.
        fn configs(&self) -> Vec<&serde_json::Value> {
            self.messages.iter().filter(|m| m.get("model").is_some()).collect()
        }
    }

    type Log = Arc<Mutex<Seen>>;

    /// A fake Soniox on localhost: each text piece is "read" at once (its
    /// bytes, base64, as audio), `text_end` ends the stream with
    /// `audio_end` and `terminated`. A text with «ошибка» is refused with
    /// 401; one with «молчу» gets no audio; `cancel` terminates the stream.
    async fn soniox() -> (String, Log) {
        soniox_with(false).await
    }

    /// The fake; with `silent_first` its first connection goes silent once
    /// open, as a half-open TCP after a network change: it reads nothing,
    /// answers nothing (not even a ping), and stays open.
    async fn soniox_with(silent_first: bool) -> (String, Log) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/tts-websocket", listener.local_addr().unwrap());
        let log: Log = Arc::default();
        let seen = log.clone();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let seen = seen.clone();
                tokio::spawn(async move {
                    let key = Arc::new(Mutex::new(String::new()));
                    let got = key.clone();
                    #[allow(clippy::result_large_err)] // the callback's error type is tungstenite's
                    let check = move |req: &server::Request, resp: server::Response| {
                        *got.lock().unwrap() = req.headers().get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
                        Ok(resp)
                    };
                    let Ok(mut ws) = tokio_tungstenite::accept_hdr_async(tcp, check).await else { return };
                    let first = {
                        let mut s = seen.lock().unwrap();
                        s.connections += 1;
                        s.keys.push(key.lock().unwrap().clone());
                        s.connections == 1
                    };
                    if silent_first && first {
                        let _held = ws;
                        return std::future::pending().await;
                    }
                    // Streams asked to say where each character sounds, and how many each said.
                    let mut stamped = std::collections::HashMap::new();
                    while let Some(Ok(message)) = ws.next().await {
                        let Message::Text(text) = message else {
                            if let Message::Close(_) = message {
                                seen.lock().unwrap().closed += 1;
                            }
                            continue;
                        };
                        let m: serde_json::Value = serde_json::from_str(text.as_str()).unwrap();
                        seen.lock().unwrap().messages.push(m.clone());
                        let stream = m["stream_id"].as_str().unwrap_or("").to_string();
                        let say = |v: serde_json::Value| Message::text(v.to_string());
                        if m["return_timestamps"] == true {
                            stamped.insert(stream.clone(), 0usize);
                        }
                        if m["cancel"] == true {
                            let _ = ws.send(say(serde_json::json!({"terminated": true, "stream_id": stream}))).await;
                            continue;
                        }
                        let Some(piece) = m["text"].as_str() else { continue };
                        if piece.contains("ошибка") {
                            let _ = ws.send(say(serde_json::json!({"stream_id": stream, "error_code": 401, "error_type": "unauthenticated", "error_message": "secret"}))).await;
                            let _ = ws.send(say(serde_json::json!({"terminated": true, "stream_id": stream}))).await;
                            continue;
                        }
                        if !piece.is_empty() && !piece.contains("молчу") {
                            let audio = base64::engine::general_purpose::STANDARD.encode(piece.as_bytes());
                            let mut reply = serde_json::json!({"audio": audio, "audio_end": false, "stream_id": stream});
                            // Asked where each character sounds: its own bytes of the "audio", from the stream's start.
                            if let Some(said) = stamped.get_mut(&stream) {
                                let characters: Vec<String> = piece.chars().map(String::from).collect();
                                let at = |bytes: usize| bytes as f64 / (2 * frame::RATE) as f64;
                                let (mut starts, mut ends) = (Vec::new(), Vec::new());
                                for c in &characters {
                                    starts.push(at(*said));
                                    *said += c.len();
                                    ends.push(at(*said));
                                }
                                reply["timestamps"] =
                                    serde_json::json!({"characters": characters, "character_start_times_seconds": starts, "character_end_times_seconds": ends});
                            }
                            let _ = ws.send(say(reply)).await;
                        }
                        if m["text_end"] == true {
                            let _ = ws.send(say(serde_json::json!({"audio": "", "audio_end": true, "stream_id": stream}))).await;
                            let _ = ws.send(say(serde_json::json!({"terminated": true, "stream_id": stream}))).await;
                        }
                    }
                    seen.lock().unwrap().closed += 1;
                });
            }
        });
        (url, log)
    }

    fn adapter(url: &str, key: Option<&'static str>, idle: Duration, gap: Duration) -> Soniox {
        with_dial(dial(url, key, idle), gap)
    }

    fn dial(url: &str, key: Option<&'static str>, idle: Duration) -> conn::Dial {
        conn::Dial { url: url.into(), key: Arc::new(Fixed(key)), idle, quiet: conn::QUIET, answer: conn::ANSWER }
    }

    fn with_dial(dial: conn::Dial, gap: Duration) -> Soniox {
        let rest = clone::Rest::new(dial.key.clone(), "http://127.0.0.1:1/v1");
        Soniox::with(dial, gap, rest)
    }

    fn voice() -> Voice {
        Voice { voice: "Kirill".into(), language: "ru".into(), ..Default::default() }
    }

    /// The whole audio of a speech, or why it failed.
    async fn hear(mut audio: Audio) -> Result<String, String> {
        let mut bytes = Vec::new();
        while let Some(chunk) = audio.chunks.recv().await {
            bytes.extend(chunk?);
        }
        Ok(String::from_utf8(bytes).unwrap())
    }

    async fn settle(log: &Log, what: impl Fn(&Seen) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !what(&log.lock().unwrap()) {
            assert!(Instant::now() < deadline, "timed out");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    #[tokio::test]
    async fn a_speech_is_framed_as_soniox_wants_and_its_audio_decoded() {
        let (url, log) = soniox().await;
        let soniox = adapter(&url, Some("k-1"), IDLE, GAP);
        assert_eq!(hear(soniox.open("Привет, мир.", &voice())).await.unwrap(), "Привет, мир.");
        let seen = log.lock().unwrap();
        assert_eq!((seen.connections, seen.keys[0].as_str()), (1, "Bearer k-1"));
        let config = &seen.messages[0];
        let stream = config["stream_id"].as_str().unwrap();
        assert_eq!((config["model"].as_str(), config["voice"].as_str(), config["language"].as_str()), (Some(frame::MODEL), Some("Kirill"), Some("ru")));
        assert_eq!((config["audio_format"].as_str(), config["sample_rate"].as_u64()), (Some("pcm_s16le"), Some(24_000)));
        assert_eq!(seen.messages[1], serde_json::json!({"stream_id": stream, "text": "Привет, мир.", "text_end": false}));
        assert_eq!(seen.messages[2], serde_json::json!({"stream_id": stream, "text": "", "text_end": true}));
    }

    #[tokio::test]
    async fn text_written_later_is_heard_as_it_comes() {
        let (url, log) = soniox().await;
        let soniox = adapter(&url, Some("k"), IDLE, GAP);
        let (feed, mut audio) = soniox.stream(&voice()).unwrap();
        feed.send("Раз,".into()).unwrap();
        // The first words are heard before the rest is written.
        let first = audio.chunks.recv().await.unwrap().unwrap();
        assert_eq!(first, "Раз,".as_bytes());
        feed.send(" два.".into()).unwrap();
        drop(feed);
        assert_eq!(hear(audio).await.unwrap(), " два.");
        let seen = log.lock().unwrap();
        assert_eq!(seen.messages.iter().filter(|m| m.get("model").is_some()).count(), 1, "one stream");
        assert_eq!(seen.messages.last().unwrap()["text_end"], true);
    }

    #[tokio::test]
    async fn a_pause_in_the_text_ends_the_stream_and_the_next_text_opens_another() {
        let (url, log) = soniox().await;
        let soniox = adapter(&url, Some("k"), IDLE, Duration::from_millis(80));
        let (feed, audio) = soniox.stream(&voice()).unwrap();
        feed.send("Раз.".into()).unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        feed.send("Два.".into()).unwrap();
        drop(feed);
        assert_eq!(hear(audio).await.unwrap(), "Раз.Два.", "back to back, in order");
        let seen = log.lock().unwrap();
        let configs: Vec<&str> = seen.messages.iter().filter(|m| m.get("model").is_some()).map(|m| m["stream_id"].as_str().unwrap()).collect();
        assert_eq!(configs.len(), 2);
        assert_ne!(configs[0], configs[1]);
        let end_of_first = seen.messages.iter().position(|m| m["stream_id"] == configs[0] && m["text_end"] == true).unwrap();
        let second = seen.messages.iter().position(|m| m["stream_id"] == configs[1]).unwrap();
        assert!(end_of_first < second, "the first stream ended before the second opened");
        assert_eq!(seen.connections, 1, "one connection");
    }

    #[tokio::test]
    async fn refusals_and_a_missing_key_end_the_speech_with_why() {
        let (url, log) = soniox().await;
        let err = hear(adapter(&url, Some("k"), IDLE, GAP).open("ошибка", &voice())).await.unwrap_err();
        assert!(err.contains("ключ") && !err.contains("secret"), "{err}");
        let err = hear(adapter(&url, None, IDLE, GAP).open("Привет", &voice())).await.unwrap_err();
        assert_eq!(err, crate::speech::provider::no_key(Provider::Soniox.caps()));
        assert_eq!(log.lock().unwrap().connections, 1, "no key, no connection");
        let err = hear(adapter("ws://127.0.0.1:1/tts-websocket", Some("k"), IDLE, GAP).open("Привет", &voice())).await.unwrap_err();
        assert!(err.contains("Soniox"), "{err}");
    }

    #[tokio::test]
    async fn speeches_share_a_connection_that_closes_when_idle_and_opens_again() {
        let (url, log) = soniox().await;
        let soniox = adapter(&url, Some("k"), Duration::from_millis(150), GAP);
        // Two at once, and one right after: one connection.
        let (a, b) = tokio::join!(hear(soniox.open("Первая.", &voice())), hear(soniox.open("Вторая.", &voice())));
        assert_eq!((a.unwrap().as_str(), b.unwrap().as_str()), ("Первая.", "Вторая."));
        assert_eq!(hear(soniox.open("Третья.", &voice())).await.unwrap(), "Третья.");
        assert_eq!(log.lock().unwrap().connections, 1);
        // Nothing to say: the connection is closed, nothing keeps it alive.
        settle(&log, |s| s.closed >= 1).await;
        let before = log.lock().unwrap().messages.len();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(log.lock().unwrap().messages.len(), before, "no keepalive while idle");
        // The next speech connects again.
        assert_eq!(hear(soniox.open("Снова.", &voice())).await.unwrap(), "Снова.");
        assert_eq!(log.lock().unwrap().connections, 2);
    }

    #[tokio::test]
    async fn a_dropped_speech_cancels_its_stream() {
        let (url, log) = soniox().await;
        let soniox = adapter(&url, Some("k"), IDLE, GAP);
        let (feed, audio) = soniox.stream(&voice()).unwrap();
        feed.send("молчу".into()).unwrap();
        settle(&log, |s| s.messages.iter().any(|m| m["text"] == "молчу")).await;
        drop(audio);
        settle(&log, |s| s.messages.iter().any(|m| m["cancel"] == true)).await;
        let seen = log.lock().unwrap();
        let config = seen.messages.iter().find(|m| m.get("model").is_some()).unwrap();
        let cancel = seen.messages.iter().find(|m| m["cancel"] == true).unwrap();
        assert_eq!(cancel["stream_id"], config["stream_id"]);
    }

    /// The real Soniox with the key in the keyring: a short Russian phrase,
    /// written in two pieces, into the WAV at `$NOVA_SONIOX_WAV` (never
    /// played), and the real list of voices. `cargo test -p nova-voxd --
    /// --ignored speaks_with_the_real_soniox --nocapture`
    #[tokio::test]
    #[ignore = "needs the network and a Soniox key in the keyring"]
    async fn speaks_with_the_real_soniox() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let soniox = Soniox::new(Arc::new(KeyringKey(nova_voice::KeyOf::Soniox)), URL, API);
        let voice = Voice { language: "ru".into(), ..Default::default() };
        // A whole phrase on a cold connection (keyring, TLS, Soniox).
        let started = Instant::now();
        let mut whole = soniox.open("Готово.", &voice);
        whole.chunks.recv().await.expect("audio").expect("no error");
        println!("whole phrase, cold: first audio after {:?}", started.elapsed());
        while whole.chunks.recv().await.is_some() {}
        // Text written in pieces, on the warm connection.
        let started = Instant::now();
        let (feed, mut audio) = soniox.stream(&voice).unwrap();
        feed.send("Привет! Это голос".into()).unwrap();
        let first = audio.chunks.recv().await.expect("audio").expect("no error");
        let first_at = started.elapsed();
        feed.send(" NovaOS.".into()).unwrap();
        drop(feed);
        let mut pcm = first;
        while let Some(chunk) = audio.chunks.recv().await {
            pcm.extend(chunk.expect("no error"));
        }
        let seconds = pcm.len() as f64 / (2.0 * f64::from(frame::RATE));
        println!("first audio after {first_at:?}; {} bytes of s16le {} Hz mono = {seconds:.2} s in {:?}", pcm.len(), frame::RATE, started.elapsed());
        assert!(seconds > 0.5 && seconds < 10.0);
        if let Some(path) = std::env::var_os("NOVA_SONIOX_WAV") {
            let mut wav = crate::speech::wav::wav_header(PCM, false);
            let len = pcm.len() as u32;
            wav[4..8].copy_from_slice(&(36 + len).to_le_bytes());
            wav[40..44].copy_from_slice(&len.to_le_bytes());
            wav.extend(&pcm);
            std::fs::write(&path, wav).unwrap();
            println!("written to {}", std::path::Path::new(&path).display());
        }
        let voices = soniox.voices(&Voice::default()).await.unwrap();
        let russian: Vec<&str> = voices.iter().filter(|v| v.languages.iter().any(|l| l == "ru")).map(|v| v.id.as_str()).collect();
        println!("{} voices; Russian: {russian:?}", voices.len());
        assert!(voices.iter().any(|v| v.id == "Andrei"));
    }

    /// A speech whose audio nobody reads yet (a piece made ahead while
    /// another plays) still sends Soniox all its text and its end: Soniox
    /// would time the stream out otherwise, and the speech would fail.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn unread_audio_never_holds_back_the_text() {
        let (url, log) = soniox().await;
        let soniox = adapter(&url, Some("k"), IDLE, Duration::from_millis(200));
        let (feed, audio) = soniox.stream(&voice()).unwrap();
        // More pieces, each answered with a chunk, than the audio channel holds.
        let mut said = String::new();
        for i in 0..100 {
            let piece = format!("слово{i} ");
            said.push_str(&piece);
            feed.send(piece).unwrap();
            tokio::time::sleep(Duration::from_millis(2)).await; // not a wait: the writer's pace, Soniox's answers come between
        }
        drop(feed);
        settle(&log, |s| s.messages.iter().any(|m| m["text_end"] == true)).await;
        assert_eq!(hear(audio).await.unwrap(), said, "all of it, in order");
    }

    /// An error for a stream that already ended (a cancel that crossed its
    /// end) does not bring it back: the idle connection still closes.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_error_after_a_stream_ended_does_not_keep_the_connection() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/tts-websocket", listener.local_addr().unwrap());
        let (on_close, closed) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            let mut ended = std::collections::HashSet::new();
            while let Some(Ok(message)) = ws.next().await {
                let Message::Text(text) = message else { continue };
                let m: serde_json::Value = serde_json::from_str(text.as_str()).unwrap();
                let stream = m["stream_id"].as_str().unwrap_or("").to_string();
                let say = |v: serde_json::Value| Message::text(v.to_string());
                if m["cancel"] == true {
                    if ended.contains(&stream) {
                        // An unknown (finished) stream: an error and nothing after it.
                        let _ = ws.send(say(serde_json::json!({"stream_id": stream, "error_code": 400, "error_type": "invalid_request"}))).await;
                    }
                    continue;
                }
                if m["text_end"] == true {
                    let _ = ws.send(say(serde_json::json!({"audio": "AAAA", "audio_end": true, "stream_id": stream}))).await;
                    let _ = ws.send(say(serde_json::json!({"terminated": true, "stream_id": stream}))).await;
                    ended.insert(stream);
                }
            }
            let _ = on_close.send(());
        });
        let to = conn::spawn(dial(&url, Some("k"), Duration::from_millis(150)));
        let (audio, mut heard) = mpsc::unbounded_channel();
        to.send(conn::Order::Open { stream: "s1".into(), config: frame::config("s1", &voice(), "x"), audio }).unwrap();
        to.send(conn::Order::Say { stream: "s1".into(), line: frame::text("s1", "Раз.", true) }).unwrap();
        // A hush crossing the end: the cancel goes out before `terminated` is read.
        to.send(conn::Order::Cancel { stream: "s1".into() }).unwrap();
        while heard.recv().await.is_some() {}
        // Idle is 150 ms; five seconds is only a guard against a hang.
        tokio::time::timeout(Duration::from_secs(5), closed).await.expect("the idle connection was held open").unwrap();
    }

    /// A connection that goes silent (a half-open TCP after a Wi‑Fi drop or
    /// roam) is pinged, given up when no answer comes, and its speech fails
    /// with why; the next speech connects anew instead of hanging on it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_silent_connection_is_given_up_and_the_next_speech_connects_anew() {
        let (url, log) = soniox_with(true).await;
        let quick = conn::Dial { quiet: Duration::from_millis(200), answer: Duration::from_millis(200), ..dial(&url, Some("k"), IDLE) };
        let soniox = with_dial(quick, GAP);
        let first = tokio::time::timeout(Duration::from_secs(5), hear(soniox.open("Раз.", &voice()))).await;
        assert_eq!(first.expect("the speech does not hang"), Err(conn::DEAD.to_string()));
        let second = tokio::time::timeout(Duration::from_secs(5), hear(soniox.open("Два.", &voice()))).await;
        assert_eq!(second.expect("the next does not hang").unwrap(), "Два.");
        assert_eq!(log.lock().unwrap().connections, 2);
    }

    /// A live Soniox that is slow to answer is pinged, answers the ping,
    /// and the speech goes on; with no speech nothing is pinged.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_slow_but_live_soniox_answers_the_ping_and_the_speech_goes_on() {
        let (url, log) = soniox().await;
        let quick = conn::Dial { quiet: Duration::from_millis(100), answer: Duration::from_millis(300), ..dial(&url, Some("k"), IDLE) };
        let soniox = with_dial(quick, Duration::from_secs(5));
        // «молчу» gets no audio: Soniox stays quiet while the text waits (gap 5 s).
        let (feed, mut audio) = soniox.stream(&voice()).unwrap();
        feed.send("молчу".into()).unwrap();
        tokio::time::sleep(Duration::from_millis(1200)).await; // not a wait: the writer pauses, Soniox is quiet past `quiet`
        feed.send(" Да.".into()).unwrap();
        drop(feed);
        let mut all = Vec::new();
        while let Some(chunk) = audio.chunks.recv().await {
            all.extend(chunk.expect("not given up: the pings were answered"));
        }
        assert_eq!(String::from_utf8(all).unwrap(), " Да.");
        assert_eq!(log.lock().unwrap().connections, 1);
    }

    /// An order that comes as the idle connection closes is not lost: the
    /// task stays and connects again for it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_connection_task_outlives_its_idle_close() {
        let (url, log) = soniox().await;
        let to = conn::spawn(dial(&url, Some("k"), Duration::from_millis(100)));
        for (n, id) in ["a", "b"].into_iter().enumerate() {
            let (audio, mut heard) = mpsc::unbounded_channel();
            to.send(conn::Order::Open { stream: id.into(), config: frame::config(id, &voice(), "x"), audio }).expect("the task takes it");
            to.send(conn::Order::Say { stream: id.into(), line: frame::text(id, "Раз.", true) }).unwrap();
            assert_eq!(heard.recv().await.unwrap().unwrap().0, "Раз.".as_bytes());
            while heard.recv().await.is_some() {}
            settle(&log, |s| s.closed > n).await;
        }
        assert_eq!(log.lock().unwrap().connections, 2);
    }

    fn long_text() -> String {
        (0..300).map(|i| format!("Предложение номер {i} о файлах. ")).collect()
    }

    /// A long text (beyond the old 4 KiB cut) is read whole, in streams of
    /// at most [`ROTATE`] characters cut at sentences' ends.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_long_text_is_read_whole_in_streams_cut_at_sentences() {
        let (url, log) = soniox().await;
        let providers = crate::speech::Providers::all(Arc::new(adapter(&url, Some("k"), IDLE, GAP)));
        let text = long_text();
        assert!(text.len() > 10 << 10);
        assert_eq!(hear(providers.open(&text, &voice())).await.unwrap(), text, "every byte, in order");
        let seen = log.lock().unwrap();
        let configs = seen.configs();
        assert!(configs.len() >= 7, "{}", configs.len());
        for config in configs {
            let id = &config["stream_id"];
            let said: String = seen.messages.iter().filter(|m| &m["stream_id"] == id).filter_map(|m| m["text"].as_str()).collect();
            let n = said.chars().count();
            assert!(n <= ROTATE && said.trim_end().ends_with('.'), "{n} chars: …{}", said.chars().skip(n.saturating_sub(20)).collect::<String>());
        }
    }

    /// Soniox counts each stream's characters from that stream's start; a
    /// speech of several streams says each character's place in the whole
    /// of its sound, so what was heard of it is known past the first stream.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_marks_of_a_speech_in_several_streams_are_timed_from_its_start() {
        let (url, _log) = soniox().await;
        let providers = crate::speech::Providers::all(Arc::new(adapter(&url, Some("k"), IDLE, GAP)));
        let text = long_text();
        let mut audio = providers.open(&text, &voice());
        let mut marked = audio.marks.take().expect("Soniox's own model says where each character sounds");
        let (mut bytes, mut marks) = (Vec::new(), Vec::new());
        // The marks of a chunk are there by the time the chunk is.
        let mut ends_with_their_sound = true;
        while let Some(chunk) = audio.chunks.recv().await {
            bytes.extend(chunk.unwrap());
            while let Ok(more) = marked.try_recv() {
                marks.extend(more);
            }
            ends_with_their_sound &= marks.len() >= String::from_utf8_lossy(&bytes).chars().count();
        }
        assert!(ends_with_their_sound, "a mark came later than its sound");
        assert_eq!(marks.iter().map(|m| m.ch).collect::<String>(), text, "every character, in order");
        assert!(marks.is_sorted_by(|a, b| a.end <= b.end), "one clock through all the streams");
        // The first stream took the sentences that fit in ROTATE characters; the next begins after its sound.
        let first: String = sentences::parts(&text, ROTATE)[0].to_string();
        let (chars, sound) = (first.chars().count(), first.len() as f32 / (2 * frame::RATE) as f32);
        assert!((marks[chars - 1].end - sound).abs() < 1e-5, "the first stream's last character ends with its sound");
        // The second stream's first character: Soniox says it starts at 0, the speech's clock at the first stream's end.
        assert!((marks[chars].start - sound).abs() < 1e-5, "{} after {sound} s of the first stream", marks[chars].start);
        let heard = crate::speech::heard::chars(&text, &marks, Duration::from_secs_f32(marks[chars + 9].end + 1e-5));
        assert_eq!(heard, (chars + 10, true), "ten characters into the second stream");
    }

    /// Of a long text no more than [`STREAMS`] streams are made at once: the
    /// rest waits in the speech, not at Soniox, until one of them is over.
    #[tokio::test]
    async fn a_long_text_opens_its_streams_as_the_ones_before_end() {
        let (to, mut orders) = mpsc::unbounded_channel();
        let line = Line { dial: dial("ws://127.0.0.1:1", Some("k"), IDLE), gap: GAP, orders: Mutex::new(Some(to)), next: AtomicU64::new(1) };
        let mut w = Text { line: Arc::new(line), voice: voice(), open: Open::default(), current: None, parts: VecDeque::new() };
        let mut heard = VecDeque::new();
        let opened = |orders: &mut mpsc::UnboundedReceiver<conn::Order>| {
            std::iter::from_fn(|| orders.try_recv().ok()).filter(|o| matches!(o, conn::Order::Open { .. })).count()
        };
        w.push(&long_text());
        assert!(w.flow(&mut heard, true));
        assert_eq!((opened(&mut orders), heard.len()), (STREAMS, STREAMS));
        assert!(!w.parts.is_empty(), "the rest waits");
        // The first stream is over: the next one opens.
        heard.pop_front();
        assert!(w.flow(&mut heard, true));
        assert_eq!(opened(&mut orders), 1);
    }

    /// A listener that takes no more audio (its tape is full, #1558) holds
    /// the speech back at Soniox: no stream after the [`STREAMS`] made opens
    /// until it reads on, so no more text goes to Soniox and no more sound is
    /// made. Both of those streams still get all their text and their end:
    /// the one made ahead is not stopped. Read on, it is all heard, in order.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_listener_that_reads_no_more_holds_back_the_next_stream() {
        let (url, log) = soniox().await;
        let soniox = adapter(&url, Some("k"), IDLE, Duration::from_millis(100));
        let (feed, audio) = soniox.stream(&voice()).unwrap();
        // 300 sentences a stream (ROTATE characters), each its own chunk: more than the audio channel holds.
        let said = "Раз. ".repeat(1000);
        for _ in 0..1000 {
            feed.send("Раз. ".into()).unwrap();
        }
        let ended = |s: &Seen| s.messages.iter().filter(|m| m["text_end"] == true).count();
        settle(&log, |s| ended(s) == STREAMS).await;
        tokio::time::sleep(Duration::from_millis(300)).await; // not a wait: time for a third stream to open, which must not happen
        assert_eq!(log.lock().unwrap().configs().len(), STREAMS, "held back at Soniox");
        drop(feed);
        assert_eq!(hear(audio).await.unwrap(), said, "all of it, in order");
        assert_eq!(log.lock().unwrap().configs().len(), 4);
    }

    #[tokio::test]
    async fn a_long_speech_moves_to_a_new_stream() {
        let (url, log) = soniox().await;
        let soniox = adapter(&url, Some("k"), IDLE, GAP);
        let (feed, audio) = soniox.stream(&voice()).unwrap();
        let sentence = "а".repeat(ROTATE);
        feed.send(sentence.clone()).unwrap();
        feed.send("Конец.".into()).unwrap();
        drop(feed);
        assert_eq!(hear(audio).await.unwrap(), format!("{sentence}Конец."));
        let seen = log.lock().unwrap();
        assert_eq!(seen.messages.iter().filter(|m| m.get("model").is_some()).count(), 2);
    }
}
