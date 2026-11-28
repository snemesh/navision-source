// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! OpenAI's realtime transcription as a [`Recognizer`], with the key of
//! OpenAI's voice: `wss://api.openai.com/v1/realtime?intent=transcription`,
//! a `session.update` of type `transcription` with `gpt-live-transcribe`
//! (deltas while the user speaks; the dictionary as `keywords`), then audio
//! as base64 PCM16 at 24 kHz ([`super::resample`]) in
//! `input_audio_buffer.append`. The model has no server VAD: the dictation's
//! pause is the turn — `finalize` and `finish` commit the buffer, and the
//! committed item's `completed` transcript is its words.
//!
//! The text of an item streams as `delta`s (the tail) until its
//! `completed` (committed words). Completions of different items may come
//! out of order, so items are kept in the order they appeared and
//! committed in that order. A commit says which item it closed
//! (`input_audio_buffer.committed`): the phrase ends, or the stream
//! finishes, when that item is committed. Facts as of 2026-10-26
//! (developers.openai.com, «Realtime transcription»).

use super::{resample::Resampler, ws, Heard, Hints, Recognizer, Stream, Word};
use crate::speech::provider::Pending;
use base64::Engine as _;
use futures_util::StreamExt;
use nova_voice::{SttCaps, SttEngine};
use serde::Deserialize;
use std::collections::VecDeque;
use tokio_tungstenite::{tungstenite::Message, WebSocketStream};

const WHO: &str = "OpenAI";
const MODEL: &str = "gpt-live-transcribe";
/// What the model takes.
const RATE: u32 = 24_000;
/// The shortest buffer a commit takes: 100 ms (shorter is refused).
const MIN_COMMIT: usize = RATE as usize / 10;

pub struct OpenAi {
    url: String,
}

impl OpenAi {
    pub fn live() -> Self {
        Self { url: "wss://api.openai.com/v1/realtime?intent=transcription".into() }
    }
}

impl Recognizer for OpenAi {
    fn caps(&self) -> &'static SttCaps {
        SttEngine::OpenAi.caps()
    }

    fn open<'a>(&'a self, key: Option<String>, hints: Hints) -> Pending<'a, Box<dyn Stream>> {
        Box::pin(async move {
            let key = key.unwrap_or_default();
            let socket = ws::dial(&self.url, &key, &[], WHO, |e| ws::handshake_error(e, WHO)).await?;
            Ok(Box::new(OpenAiStream::start(socket, &hints).await?) as Box<dyn Stream>)
        })
    }
}

/// The transcription session; the dictionary's words as keywords (one
/// line each, no angle brackets: the API refuses those).
fn session(hints: &Hints) -> String {
    let keywords: Vec<String> = hints.dictionary.words.iter().map(|w| w.word.replace(['<', '>', '\r', '\n'], " ").trim().to_string()).filter(|w| !w.is_empty()).collect();
    let mut transcription = serde_json::json!({"model": MODEL, "languages": ["ru", "en"], "delay": "low",
        "prompt": "Диктовка в текстовое поле, по-русски и по-английски."});
    if !keywords.is_empty() {
        transcription["keywords"] = keywords.into();
    }
    serde_json::json!({"type": "session.update", "session": {"type": "transcription", "audio": {"input": {
        "format": {"type": "audio/pcm", "rate": RATE}, "transcription": transcription, "turn_detection": null}}}})
    .to_string()
}

/// What a commit closes; a finish closes the phrase too, so it is the greater.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Close {
    Phrase,
    Finish,
}

/// An input item: its text so far, whether it is complete, what its commit closed.
struct Item {
    id: String,
    text: String,
    done: bool,
    closes: Option<Close>,
}

/// The items not committed outward yet, in the order they appeared.
#[derive(Default)]
struct Items {
    items: VecDeque<Item>,
    /// Commits sent and not yet answered, oldest first.
    wants: VecDeque<Close>,
    /// Closed with nothing in flight: said with the next [`Heard`].
    now: Option<Close>,
    /// Words went out already: the next item starts with a space.
    said: bool,
}

impl Items {
    fn item(&mut self, id: &str) -> &mut Item {
        if let Some(i) = self.items.iter().position(|i| i.id == id) {
            return &mut self.items[i];
        }
        self.items.push_back(Item { id: id.into(), text: String::new(), done: false, closes: None });
        self.items.back_mut().unwrap()
    }

    /// `close` takes effect once everything in flight is committed.
    fn close(&mut self, close: Close) {
        match self.items.back_mut() {
            Some(last) => last.closes = last.closes.max(Some(close)),
            None => self.now = Some(close),
        }
    }

    fn spaced(&self, text: &str, first: bool) -> String {
        let text = text.trim();
        if text.is_empty() { String::new() } else if first && !self.said { text.into() } else { format!(" {text}") }
    }

    /// The completed items at the front as words, the rest as the tail.
    fn heard(&mut self) -> Heard {
        let mut heard = Heard::default();
        let mut close = self.now.take();
        while self.items.front().is_some_and(|i| i.done) {
            let item = self.items.pop_front().unwrap();
            let text = self.spaced(&item.text, true);
            if !text.is_empty() {
                heard.words.push(Word::plain(text));
                self.said = true;
            }
            close = close.max(item.closes);
        }
        let tail: String = self.items.iter().enumerate().map(|(n, i)| self.spaced(&i.text, n == 0)).collect();
        if !tail.is_empty() {
            heard.tail.push(Word::plain(tail));
        }
        heard.phrase_end = close.is_some();
        heard.finished = close == Some(Close::Finish);
        heard
    }
}

#[derive(Deserialize)]
struct ServerEvent {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    item_id: String,
    #[serde(default)]
    delta: String,
    #[serde(default)]
    transcript: String,
    #[serde(default)]
    error: Option<ApiError>,
}

#[derive(Deserialize)]
struct ApiError {
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    code: Option<String>,
}

pub struct OpenAiStream<S> {
    socket: WebSocketStream<S>,
    up: Resampler,
    /// Samples (at [`RATE`]) appended since the last commit.
    pending: usize,
    items: Items,
}

impl<S> OpenAiStream<S>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send,
{
    /// Sends the session on a connected `socket`.
    pub async fn start(mut socket: WebSocketStream<S>, hints: &Hints) -> Result<Self, String> {
        ws::send(&mut socket, Message::Text(session(hints).into()), WHO).await?;
        Ok(Self { socket, up: Resampler::new(super::RATE, RATE), pending: 0, items: Items::default() })
    }

    async fn append(&mut self, pcm24: &[u8]) -> Result<(), String> {
        if pcm24.is_empty() {
            return Ok(());
        }
        let audio = base64::engine::general_purpose::STANDARD.encode(pcm24);
        let line = serde_json::json!({"type": "input_audio_buffer.append", "audio": audio}).to_string();
        ws::send(&mut self.socket, Message::Text(line.into()), WHO).await?;
        self.pending += pcm24.len() / 2;
        Ok(())
    }

    /// Commits what was said since the last commit (silence pads a short
    /// buffer up to what a commit takes); nothing said closes at once.
    async fn commit(&mut self, close: Close) -> Result<(), String> {
        if self.pending == 0 {
            self.items.close(close);
            return Ok(());
        }
        if self.pending < MIN_COMMIT {
            let silence = vec![0u8; (MIN_COMMIT - self.pending) * 2];
            self.append(&silence).await?;
        }
        ws::send(&mut self.socket, Message::Text(r#"{"type":"input_audio_buffer.commit"}"#.into()), WHO).await?;
        self.pending = 0;
        self.items.wants.push_back(close);
        Ok(())
    }

    /// One server event: words when it changes them.
    fn take(&mut self, event: ServerEvent) -> Result<Option<Heard>, String> {
        let items = &mut self.items;
        match event.kind.as_str() {
            "conversation.item.input_audio_transcription.delta" => items.item(&event.item_id).text.push_str(&event.delta),
            "conversation.item.input_audio_transcription.completed" => {
                let item = items.item(&event.item_id);
                (item.text, item.done) = (event.transcript, true);
            }
            "conversation.item.input_audio_transcription.failed" => {
                tracing::warn!("vox: OpenAI could not transcribe a phrase");
                items.item(&event.item_id).done = true;
            }
            "input_audio_buffer.committed" => {
                let close = items.wants.pop_front();
                let item = items.item(&event.item_id);
                item.closes = item.closes.max(close);
            }
            "error" => {
                let error = event.error.unwrap_or(ApiError { kind: String::new(), code: None });
                let code = error.code.unwrap_or_default();
                let empty = (code == "input_audio_buffer_commit_empty").then(|| items.wants.pop_front()).flatten();
                if let Some(close) = empty {
                    // Nothing to commit after all: close what is in flight.
                    items.close(close);
                } else {
                    tracing::warn!(kind = error.kind, code, "vox: OpenAI reported an error");
                    return Err(api_error(&error.kind, &code));
                }
            }
            _ => return Ok(None),
        }
        Ok(Some(items.heard()))
    }
}

/// An error event in words; the engine's message is never shown.
fn api_error(kind: &str, code: &str) -> String {
    let quota = ["insufficient_quota", "billing_hard_limit_reached"];
    if quota.contains(&kind) || quota.contains(&code) {
        format!("Закончилась квота {WHO}: пополните счёт")
    } else if kind == "invalid_request_error" {
        format!("{WHO} не принял запрос распознавания: обновите NovaOS или выберите Soniox")
    } else if code == "rate_limit_exceeded" {
        format!("{WHO} ограничил число запросов: попробуйте через минуту")
    } else {
        format!("Ошибка распознавания {WHO}: попробуйте ещё раз")
    }
}

impl<S> Stream for OpenAiStream<S>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send,
{
    fn audio<'a>(&'a mut self, pcm: &'a [u8]) -> Pending<'a, ()> {
        Box::pin(async move {
            let pcm24 = self.up.convert(pcm);
            self.append(&pcm24).await
        })
    }
    fn keepalive(&mut self) -> Pending<'_, ()> {
        // The audio itself keeps the session; there is no keepalive message.
        super::done()
    }
    fn finalize(&mut self) -> Pending<'_, ()> {
        Box::pin(self.commit(Close::Phrase))
    }
    fn finish(&mut self) -> Pending<'_, ()> {
        Box::pin(self.commit(Close::Finish))
    }
    fn next(&mut self) -> Pending<'_, Heard> {
        Box::pin(async move {
            // Closed with nothing in flight: no event will come for it.
            if self.items.now.is_some() && self.items.items.is_empty() {
                return Ok(self.items.heard());
            }
            // Cancel-safe: the only await is the socket's own `next`.
            loop {
                match self.socket.next().await {
                    Some(Ok(Message::Text(raw))) => {
                        let Ok(event) = serde_json::from_str::<ServerEvent>(&raw) else { return Err(format!("Некорректный ответ {WHO}")) };
                        if let Some(heard) = self.take(event)? {
                            return Ok(heard);
                        }
                    }
                    // Answered at once: after `finish` nothing else is written.
                    Some(Ok(Message::Ping(payload))) => ws::send(&mut self.socket, Message::Pong(payload), WHO).await?,
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return Err(format!("Соединение с {WHO} прервано")),
                    _ => {}
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::SinkExt;
    use nova_voice::Dictionary;

    fn text(words: &[Word]) -> String {
        words.iter().map(|w| w.text.as_str()).collect()
    }

    #[test]
    fn the_session_asks_for_live_transcription_with_the_dictionary() {
        let plain: serde_json::Value = serde_json::from_str(&session(&Hints::default())).unwrap();
        assert_eq!(plain["type"], "session.update");
        assert_eq!(plain["session"]["type"], "transcription");
        let input = &plain["session"]["audio"]["input"];
        assert_eq!(input["format"], serde_json::json!({"type": "audio/pcm", "rate": 24000}));
        assert_eq!(input["transcription"]["model"], MODEL);
        assert!(input["turn_detection"].is_null(), "the model has no server VAD");
        assert!(input["transcription"].get("keywords").is_none());
        let mut dictionary = Dictionary::default();
        dictionary.add("Novision", "на Vision");
        dictionary.add("<b>ad", "");
        let with: serde_json::Value = serde_json::from_str(&session(&Hints { dictionary, agent_text: false })).unwrap();
        assert_eq!(with["session"]["audio"]["input"]["transcription"]["keywords"], serde_json::json!(["Novision", "b ad"]));
    }

    #[test]
    fn items_commit_in_order_and_close_with_their_commit() {
        let mut items = Items::default();
        items.item("b1").text.push_str("Привет");
        let h = items.heard();
        assert_eq!((text(&h.words), text(&h.tail)), (String::new(), "Привет".into()));
        items.wants.push_back(Close::Phrase);
        items.item("b2").text.push_str("как");
        // The second completes first: it waits for the first.
        let second = items.item("b2");
        (second.text, second.done) = ("как дела?".into(), true);
        let h = items.heard();
        assert_eq!((text(&h.words), text(&h.tail)), (String::new(), "Привет как дела?".into()));
        let close = items.wants.pop_front();
        items.item("b2").closes = close;
        let first = items.item("b1");
        (first.text, first.done) = ("Привет,".into(), true);
        let h = items.heard();
        assert_eq!(text(&h.words), "Привет, как дела?");
        assert!(h.phrase_end && !h.finished);
        assert!(h.tail.is_empty());
        items.item("b3").text.push_str("Стоп");
        assert_eq!(text(&items.heard().tail), " Стоп", "later words follow with a space");
    }

    #[test]
    fn errors_are_words_and_never_the_engine_s() {
        assert!(api_error("insufficient_quota", "").contains("квота"));
        assert!(api_error("invalid_request_error", "unknown_parameter").contains("не принял"));
        assert!(api_error("server_error", "x").contains("ещё раз"));
    }

    async fn frame(server: &mut WebSocketStream<tokio::io::DuplexStream>) -> serde_json::Value {
        let raw = server.next().await.unwrap().unwrap().into_text().unwrap();
        serde_json::from_str(&raw).unwrap()
    }

    async fn event(server: &mut WebSocketStream<tokio::io::DuplexStream>, json: &str) {
        server.send(Message::Text(json.into())).await.unwrap();
    }

    /// The wire: the session, audio at 24 kHz in base64, a commit per phrase
    /// (padded to 100 ms), deltas as the tail, completions as words.
    #[tokio::test(flavor = "current_thread")]
    async fn the_stream_speaks_openai_s_protocol() {
        let (client, mut server) = ws::sockets().await;
        let mut stream = OpenAiStream::start(client, &Hints::default()).await.unwrap();
        assert_eq!(frame(&mut server).await["type"], "session.update");
        // 20 ms at 16 kHz: 30 ms at 24 kHz, then 70 ms of silence before the commit.
        stream.audio(&[0u8; 640]).await.unwrap();
        let appended = frame(&mut server).await;
        assert_eq!(appended["type"], "input_audio_buffer.append");
        let audio = base64::engine::general_purpose::STANDARD.decode(appended["audio"].as_str().unwrap()).unwrap();
        assert!((958..=960).contains(&audio.len()), "{}", audio.len());
        stream.keepalive().await.unwrap();
        stream.finalize().await.unwrap();
        let pad = frame(&mut server).await;
        let padded = base64::engine::general_purpose::STANDARD.decode(pad["audio"].as_str().unwrap()).unwrap();
        assert_eq!((audio.len() + padded.len()) / 2, MIN_COMMIT);
        assert_eq!(frame(&mut server).await["type"], "input_audio_buffer.commit");
        event(&mut server, r#"{"type":"session.updated","session":{}}"#).await;
        event(&mut server, r#"{"type":"conversation.item.input_audio_transcription.delta","item_id":"i1","content_index":0,"delta":"Привет"}"#).await;
        let h = stream.next().await.unwrap();
        assert_eq!((text(&h.words), text(&h.tail), h.phrase_end), (String::new(), "Привет".into(), false));
        event(&mut server, r#"{"type":"input_audio_buffer.committed","item_id":"i1","previous_item_id":null}"#).await;
        assert!(!stream.next().await.unwrap().phrase_end, "committed, not transcribed yet");
        event(&mut server, r#"{"type":"conversation.item.input_audio_transcription.completed","item_id":"i1","content_index":0,"transcript":"Привет."}"#).await;
        let h = stream.next().await.unwrap();
        assert_eq!(text(&h.words), "Привет.");
        assert!(h.phrase_end && !h.finished);
        // Nothing said since: finish closes at once, no commit goes out.
        stream.finish().await.unwrap();
        let h = stream.next().await.unwrap();
        assert!(h.finished && h.words.is_empty());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn an_empty_commit_still_finishes_and_other_errors_end_the_stream() {
        let (client, mut server) = ws::sockets().await;
        let mut stream = OpenAiStream::start(client, &Hints::default()).await.unwrap();
        frame(&mut server).await;
        stream.audio(&[0u8; 3200]).await.unwrap();
        stream.finish().await.unwrap();
        event(&mut server, r#"{"type":"error","error":{"type":"invalid_request_error","code":"input_audio_buffer_commit_empty","message":"secret"}}"#).await;
        assert!(stream.next().await.unwrap().finished);
        event(&mut server, r#"{"type":"error","error":{"type":"insufficient_quota","code":null,"message":"secret"}}"#).await;
        let err = stream.next().await.unwrap_err();
        assert!(err.contains("квота") && !err.contains("secret"));
    }
}
