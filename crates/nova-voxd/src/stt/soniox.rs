// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Soniox's realtime recognition as a [`Recognizer`]: one WebSocket per
//! stream, a JSON config first (the dictionary as its `context`), then raw
//! s16le audio as binary frames; `keepalive` and `finalize` are text
//! messages, an empty text frame ends the audio. A conversation's stream
//! also takes the assistant's words as `agent_text` messages (v6's agent
//! text input: its echo is left out of the user's words). Soniox answers with
//! tokens: final ones are committed, the rest is the tail, `<fin>` closes
//! the finalized phrase, `finished` ends the stream.

use super::{ws, Heard, Hints, Recognizer, Stream, Word};
use crate::speech::provider::Pending;
use futures_util::StreamExt;
use nova_voice::{SttCaps, SttEngine};
use serde::Deserialize;
use tokio_tungstenite::{tungstenite::Message, WebSocketStream};

const WHO: &str = "Soniox";

pub struct Soniox {
    url: String,
}

impl Soniox {
    pub fn live() -> Self {
        Self { url: "wss://stt-rt.soniox.com/transcribe-websocket".into() }
    }
}

impl Recognizer for Soniox {
    fn caps(&self) -> &'static SttCaps {
        SttEngine::Soniox.caps()
    }

    fn open<'a>(&'a self, key: Option<String>, hints: Hints) -> Pending<'a, Box<dyn Stream>> {
        Box::pin(async move {
            let key = key.unwrap_or_default();
            let socket = ws::dial(&self.url, &key, &[], WHO, connect_error).await?;
            Ok(Box::new(SonioxStream::start(socket, &hints).await?) as Box<dyn Stream>)
        })
    }
}

/// Soniox's start message; the user's dictionary goes in as its context.
fn config(hints: &Hints) -> String {
    let caps = SttEngine::Soniox.caps();
    let mut config = serde_json::json!({"model":"stt-rt-v6", "audio_format":"s16le", "sample_rate":super::RATE,
        "num_channels":1, "language_hints":caps.languages, "language_hints_strict":false,
        "enable_endpoint_detection":false});
    if let Some(context) = hints.dictionary.context() {
        config["context"] = context;
    }
    if hints.agent_text {
        config["enable_agent_text_input"] = true.into();
    }
    config.to_string()
}

pub struct SonioxStream<S> {
    socket: WebSocketStream<S>,
    agent_text: bool,
}

impl<S> SonioxStream<S>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send,
{
    /// Sends the config on a connected `socket`.
    pub async fn start(mut socket: WebSocketStream<S>, hints: &Hints) -> Result<Self, String> {
        ws::send(&mut socket, Message::Text(config(hints).into()), WHO).await?;
        Ok(Self { socket, agent_text: hints.agent_text })
    }

    fn say(&mut self, message: Message) -> Pending<'_, ()> {
        Box::pin(ws::send(&mut self.socket, message, WHO))
    }
}

impl<S> Stream for SonioxStream<S>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send,
{
    fn audio<'a>(&'a mut self, pcm: &'a [u8]) -> Pending<'a, ()> {
        self.say(Message::Binary(pcm.to_vec().into()))
    }
    fn keepalive(&mut self) -> Pending<'_, ()> {
        self.say(Message::Text(r#"{"type":"keepalive"}"#.into()))
    }
    fn finalize(&mut self) -> Pending<'_, ()> {
        self.say(Message::Text(r#"{"type":"finalize"}"#.into()))
    }
    fn finish(&mut self) -> Pending<'_, ()> {
        self.say(Message::Text("".into()))
    }
    fn hears_agent(&self) -> bool {
        self.agent_text
    }
    fn agent_text<'a>(&'a mut self, text: &'a str, end: bool) -> Pending<'a, ()> {
        let message = serde_json::json!({"type":"agent_text", "text":text, "end_of_segment":end});
        self.say(Message::Text(message.to_string().into()))
    }
    fn next(&mut self) -> Pending<'_, Heard> {
        // Cancel-safe: the socket's `next` loses nothing; a pong cut short
        // is one ping unanswered, and the next one is answered.
        Box::pin(async move {
            loop {
                match self.socket.next().await {
                    Some(Ok(Message::Text(raw))) => {
                        let response: Response = serde_json::from_str(&raw).map_err(|_| "Некорректный ответ Soniox".to_string())?;
                        return heard(response);
                    }
                    // Answered at once: after `finish` nothing else is written
                    // that would carry a queued pong out.
                    Some(Ok(Message::Ping(payload))) => ws::send(&mut self.socket, Message::Pong(payload), WHO).await?,
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return Err("Соединение с Soniox прервано".into()),
                    _ => {}
                }
            }
        })
    }
}

#[derive(Default, Deserialize)]
struct Response {
    #[serde(default)]
    tokens: Vec<Token>,
    #[serde(default)]
    finished: bool,
    #[serde(default)]
    error_code: i64,
    #[serde(default)]
    error_type: String,
    #[serde(default)]
    error_message: String,
}

#[derive(Deserialize)]
struct Token {
    text: String,
    #[serde(default)]
    is_final: bool,
    #[serde(default)]
    start_ms: Option<u32>,
    #[serde(default)]
    end_ms: Option<u32>,
    #[serde(default)]
    confidence: Option<f32>,
}

/// A response as words; the markers (`<end>`, `<fin>`) are not text.
fn heard(response: Response) -> Result<Heard, String> {
    if response.error_code != 0 || !response.error_type.is_empty() || !response.error_message.is_empty() {
        tracing::warn!(code = response.error_code, "vox: Soniox reported an error");
        return Err(provider_error(response.error_code).into());
    }
    let mut heard = Heard { finished: response.finished, ..Heard::default() };
    for token in response.tokens {
        if token.text == "<end>" || token.text == "<fin>" {
            heard.phrase_end |= token.text == "<fin>";
            continue;
        }
        let word = Word { text: token.text, start_ms: token.start_ms, end_ms: token.end_ms, confidence: token.confidence };
        if token.is_final { heard.words.push(word) } else { heard.tail.push(word) }
    }
    Ok(heard)
}

/// What the user can do about a Soniox error: an HTTP status of the handshake
/// or `error_code` of a response share the same codes. Only the code is
/// logged; the provider's message is never shown or logged.
pub(crate) fn provider_error(code: i64) -> &'static str {
    match code {
        401 | 403 => "Soniox не принял ключ: проверьте его в настройках",
        402 => "На счёте Soniox закончились средства",
        408 => "Soniox не дождался звука: попробуйте ещё раз",
        429 => "Soniox ограничил число запросов: попробуйте позже",
        500..=599 => "Сервис Soniox временно недоступен: попробуйте позже",
        _ => "Ошибка Soniox: проверьте ключ, сеть и баланс",
    }
}

pub(crate) fn connect_error(error: &tokio_tungstenite::tungstenite::Error) -> String {
    use tokio_tungstenite::tungstenite::Error;
    match error {
        Error::Http(response) => provider_error(response.status().as_u16().into()).into(),
        _ => ws::handshake_error(error, WHO),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::SinkExt;
    use nova_voice::Dictionary;

    fn parse(raw: &str) -> Response {
        serde_json::from_str(raw).unwrap()
    }

    fn texts(words: &[Word]) -> String {
        words.iter().map(|w| w.text.as_str()).collect()
    }

    #[test]
    fn the_dictionary_goes_to_soniox_as_context() {
        let plain: serde_json::Value = serde_json::from_str(&config(&Hints::default())).unwrap();
        assert!(plain.get("context").is_none(), "no words, no context");
        assert_eq!((plain["model"].as_str(), plain["sample_rate"].as_u64(), plain["audio_format"].as_str()), (Some("stt-rt-v6"), Some(16000), Some("s16le")));
        assert_eq!(plain["language_hints"], serde_json::json!(["ru", "en"]));
        assert!(plain.get("api_key").is_none(), "the key goes in the header");
        let mut dictionary = Dictionary::default();
        dictionary.add("Novision", "на Vision");
        let with: serde_json::Value = serde_json::from_str(&config(&Hints { dictionary, agent_text: false })).unwrap();
        assert_eq!(with["context"]["terms"], serde_json::json!(["Novision"]));
        assert!(with["context"]["text"].as_str().unwrap().contains("на Vision"));
        assert!(plain.get("enable_agent_text_input").is_none(), "a dictation tells no agent text");
    }

    /// A conversation's stream takes the assistant's words (v6 agent text input).
    #[tokio::test(flavor = "current_thread")]
    async fn a_conversation_tells_soniox_what_the_speakers_say() {
        let (client, mut server) = ws::sockets().await;
        let mut stream = SonioxStream::start(client, &Hints { agent_text: true, ..Hints::default() }).await.unwrap();
        let first: serde_json::Value = serde_json::from_str(&server.next().await.unwrap().unwrap().into_text().unwrap()).unwrap();
        assert_eq!(first["enable_agent_text_input"], true);
        assert!(stream.hears_agent());
        stream.agent_text("Сейчас про", false).await.unwrap();
        stream.agent_text("", true).await.unwrap();
        let said = server.next().await.unwrap().unwrap().into_text().unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&said).unwrap(), serde_json::json!({"type":"agent_text","text":"Сейчас про","end_of_segment":false}));
        let end = server.next().await.unwrap().unwrap().into_text().unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&end).unwrap()["end_of_segment"], true);
    }

    #[test]
    fn final_tokens_are_words_the_rest_is_the_tail_and_markers_are_not_text() {
        let h = heard(parse(r#"{"tokens":[{"text":"Привет","is_final":true,"start_ms":120,"end_ms":480,"confidence":0.93},{"text":"<end>","is_final":true},{"text":" ми"},{"text":"р"}]}"#)).unwrap();
        assert_eq!((texts(&h.words), texts(&h.tail)), ("Привет".into(), " мир".into()));
        assert_eq!((h.words[0].start_ms, h.words[0].end_ms, h.words[0].confidence), (Some(120), Some(480), Some(0.93)));
        assert!(!h.phrase_end && !h.finished);
        let h = heard(parse(r#"{"tokens":[{"text":" час?","is_final":true},{"text":"<fin>","is_final":true}]}"#)).unwrap();
        assert!(h.phrase_end, "<fin> closes the finalized phrase");
        assert!(heard(parse(r#"{"tokens":[],"finished":true}"#)).unwrap().finished);
    }

    #[test]
    fn soniox_errors_name_their_cause_and_never_carry_its_words() {
        use tokio_tungstenite::tungstenite::{http, Error};
        let http = |status: u16| Error::Http(Box::new(http::Response::builder().status(status).body(None).unwrap()));
        assert!(connect_error(&http(401)).contains("ключ"));
        assert!(connect_error(&http(402)).contains("средства"));
        assert!(connect_error(&http(429)).contains("позже"));
        assert!(connect_error(&http(503)).contains("недоступен"));
        let refused = Error::Io(std::io::Error::from(std::io::ErrorKind::ConnectionRefused));
        assert!(connect_error(&refused).contains("сеть"));
        let err = heard(parse(r#"{"error_code":402,"error_message":"secret payload"}"#)).unwrap_err();
        assert_eq!(err, provider_error(402));
        assert!(!err.contains("secret"));
        assert_eq!(provider_error(418), "Ошибка Soniox: проверьте ключ, сеть и баланс");
    }

    /// The real Soniox takes the assistant's words beside the audio and
    /// ends the stream cleanly: `NOVA_SONIOX_KEY=… cargo test -p nova-voxd
    /// soniox_takes_agent_text -- --ignored` (needs the network and a key;
    /// the voice is alsa-utils' «Front center»).
    #[tokio::test(flavor = "current_thread")]
    #[ignore = "the real Soniox: a key and the network"]
    async fn soniox_takes_agent_text() {
        let key = std::env::var("NOVA_SONIOX_KEY").expect("NOVA_SONIOX_KEY");
        let _ = rustls::crypto::ring::default_provider().install_default();
        let wav = std::fs::read("/usr/share/sounds/alsa/Front_Center.wav").expect("alsa-utils");
        let data = wav.windows(4).position(|w| w == b"data").unwrap() + 8;
        let samples: Vec<i16> = wav[data..].as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s)).collect();
        let pcm: Vec<u8> = samples.as_chunks::<3>().0.iter().flat_map(|t| ((t.iter().map(|s| i32::from(*s)).sum::<i32>() / 3) as i16).to_le_bytes()).collect();
        let mut stream = Soniox::live().open(Some(key), Hints { agent_text: true, ..Hints::default() }).await.unwrap();
        assert!(stream.hears_agent());
        stream.agent_text("Сейчас проверю место на диске. ", false).await.unwrap();
        for chunk in pcm.chunks(3200) {
            stream.audio(chunk).await.unwrap();
        }
        stream.agent_text("Свободно сорок гигабайт.", true).await.unwrap();
        stream.audio(&vec![0u8; 32_000]).await.unwrap();
        stream.finish().await.unwrap();
        let mut words = String::new();
        loop {
            let h = tokio::time::timeout(std::time::Duration::from_secs(30), stream.next()).await.expect("Soniox answers").expect("no error from Soniox");
            words.push_str(&texts(&h.words));
            if h.finished {
                break;
            }
        }
        eprintln!("heard: {words:?}");
        assert!(words.to_lowercase().contains("front") || words.to_lowercase().contains("center"), "{words:?}");
    }

    /// The wire: config first, audio as binary, keepalive and finalize as
    /// JSON, an empty frame at the end; responses come back as [`Heard`].
    #[tokio::test(flavor = "current_thread")]
    async fn the_stream_speaks_soniox_s_protocol() {
        let (client, mut server) = ws::sockets().await;
        let mut stream = SonioxStream::start(client, &Hints::default()).await.unwrap();
        let first = server.next().await.unwrap().unwrap().into_text().unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&first).unwrap()["audio_format"], "s16le");
        stream.audio(&[1, 0, 2, 0]).await.unwrap();
        stream.keepalive().await.unwrap();
        stream.finalize().await.unwrap();
        stream.finish().await.unwrap();
        let mut frames = Vec::new();
        for _ in 0..4 {
            frames.push(server.next().await.unwrap().unwrap());
        }
        assert_eq!(frames[0], Message::Binary(vec![1u8, 0, 2, 0].into()));
        assert_eq!(frames[1], Message::Text(r#"{"type":"keepalive"}"#.into()));
        assert_eq!(frames[2], Message::Text(r#"{"type":"finalize"}"#.into()));
        assert_eq!(frames[3], Message::Text("".into()));
        server.send(Message::Text(r#"{"tokens":[{"text":"Да","is_final":true}],"finished":true}"#.into())).await.unwrap();
        let h = stream.next().await.unwrap();
        assert_eq!((texts(&h.words), h.finished), ("Да".into(), true));
        drop(server);
        assert_eq!(stream.next().await.unwrap_err(), "Соединение с Soniox прервано");
    }
}
