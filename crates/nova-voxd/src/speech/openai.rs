// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! OpenAI's voice: `POST {URL}/audio/speech` with the model, the voice,
//! the speed and — for `gpt-4o-mini-tts` — how to speak («Манера речи»);
//! `pcm` back (raw s16le 24 kHz mono), played while it streams in. A whole
//! text is one request when it fits one ([`INPUT`]), else it goes sentence
//! by sentence, as text still being written does ([`super::sentences`]). The key is an API key from the keyring: a
//! ChatGPT sign-in (Codex) is refused by the speech API (`missing_scope`,
//! checked 2026-10-25), so it is not offered. Its voices are fixed
//! ([`nova_voice::Caps::voices`]): 13 for `gpt-4o-mini-tts`, 9 of them for
//! `tts-1` and `tts-1-hd`.

use super::{
    provider::{fixed_voices, needed_key, KeySource, Pending, VoiceProvider},
    sentences, Audio, Feed, Speaker, OPENAI_PCM,
};
use crate::net::http::{self, Url};
use nova_voice::{Caps, Provider, Voice, VoiceInfo};
use std::sync::Arc;

pub const URL: &str = "https://api.openai.com/v1";
/// The longest `input` of one request, in characters (OpenAI's API reference).
pub const INPUT: usize = 4096;

pub struct OpenAi {
    keys: Arc<dyn KeySource>,
    base: String,
}

impl OpenAi {
    pub fn new(keys: Arc<dyn KeySource>, base: &str) -> Self {
        Self { keys, base: base.into() }
    }

    fn caps() -> &'static Caps {
        Provider::OpenAi.caps()
    }

    /// One request's audio, streamed.
    fn piece(keys: Arc<dyn KeySource>, base: String, voice: Voice) -> sentences::Piece {
        Arc::new(move |text: &str| {
            let body = body(text, &voice);
            let (keys, base) = (keys.clone(), base.clone());
            Audio::spawn(OPENAI_PCM, move |tx| async move {
                let result = async {
                    let key = needed_key(&*keys, Self::caps()).await?;
                    let url = Url::parse(&base).map_err(|f| f.words("OpenAI"))?.join("/audio/speech");
                    http::stream(&http::Request::json(&url, Some(&key), &body), &tx).await.map_err(|f| f.words("OpenAI"))
                }
                .await;
                if let Err(reason) = result {
                    tracing::warn!(reason, "speech: OpenAI did not read");
                    let _ = tx.send(Err(reason)).await;
                }
            })
        })
    }
}

/// A whole text: one request when it fits, else sentence by sentence.
fn read(text: &str, piece: sentences::Piece) -> Audio {
    if text.chars().count() <= INPUT {
        piece(text)
    } else {
        sentences::whole(text, piece, OPENAI_PCM)
    }
}

/// What is asked of `/audio/speech` for `text` in `voice`.
pub fn body(text: &str, voice: &Voice) -> String {
    let caps = OpenAi::caps();
    let model = if voice.model.trim().is_empty() { caps.default_model() } else { voice.model.trim() };
    let mut body = serde_json::json!({
        "model": model,
        "voice": if voice.voice.trim().is_empty() { caps.default_voice("") } else { voice.voice.trim() },
        "input": text,
        "response_format": "pcm",
    });
    if voice.speed > 0 && voice.speed != 100 {
        body["speed"] = serde_json::json!(f64::from(caps.clamp_speed(voice.speed)) / 100.0);
    }
    if caps.takes_instructions(model) && !voice.instructions.trim().is_empty() {
        body["instructions"] = serde_json::json!(voice.instructions.trim());
    }
    body.to_string()
}

impl Speaker for OpenAi {
    fn open(&self, text: &str, voice: &Voice) -> Audio {
        read(text, Self::piece(self.keys.clone(), self.base.clone(), voice.clone()))
    }

    fn stream(&self, voice: &Voice) -> Option<(Feed, Audio)> {
        Some(sentences::stream(Self::piece(self.keys.clone(), self.base.clone(), voice.clone()), OPENAI_PCM))
    }
}

impl VoiceProvider for OpenAi {
    fn caps(&self) -> &'static Caps {
        Self::caps()
    }

    fn voices<'a>(&'a self, voice: &'a Voice) -> Pending<'a, Vec<VoiceInfo>> {
        let model = voice.model.clone();
        Box::pin(async move { Ok(fixed_voices(Self::caps()).into_iter().filter(|v| v.reads_with(&model)).collect()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::http::tests::{chunked, server, whole};
    use crate::speech::provider::tests::Fixed;

    fn read_all(speaker: &OpenAi, voice: &Voice, stream: bool) -> Result<Vec<u8>, String> {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let mut audio = if stream {
                let (feed, audio) = speaker.stream(voice).unwrap();
                feed.send("Привет, мир.".into()).unwrap();
                audio
            } else {
                speaker.open("Привет, мир.", voice)
            };
            let mut all = Vec::new();
            while let Some(chunk) = audio.chunks.recv().await {
                all.extend(chunk?);
            }
            Ok(all)
        })
    }

    #[test]
    fn requests_say_what_to_read_and_only_what_the_model_takes() {
        let styled = Voice { provider: Provider::OpenAi, voice: "cedar".into(), speed: 125, instructions: " Тепло и спокойно ".into(), ..Default::default() };
        let b: serde_json::Value = serde_json::from_str(&body("Да.", &styled)).unwrap();
        assert_eq!(b, serde_json::json!({"model":"gpt-4o-mini-tts","voice":"cedar","input":"Да.","response_format":"pcm","speed":1.25,"instructions":"Тепло и спокойно"}));
        let old = Voice { model: "tts-1".into(), voice: "alloy".into(), instructions: "Тепло".into(), speed: 900, ..styled };
        let b: serde_json::Value = serde_json::from_str(&body("Да.", &old)).unwrap();
        assert_eq!(b, serde_json::json!({"model":"tts-1","voice":"alloy","input":"Да.","response_format":"pcm","speed":2.0}), "tts-1 takes no instructions; speed held in range");
        let plain: serde_json::Value = serde_json::from_str(&body("Да.", &Voice { provider: Provider::OpenAi, speed: 100, ..Default::default() })).unwrap();
        assert_eq!((plain["voice"].as_str(), plain.get("speed")), (Some("marin"), None), "its own speed travels as none");
    }

    #[test]
    fn pcm_streams_in_with_the_key_and_refusals_are_in_words() {
        let pcm: Vec<u8> = (0..2400u16).flat_map(|s| s.to_le_bytes()).collect();
        let (base, done) = server(chunked("200 OK", "audio/pcm", &pcm, 333));
        let speaker = OpenAi::new(Arc::new(Fixed(Some("sk-test"))), &format!("{base}/v1"));
        let voice = Voice { provider: Provider::OpenAi, voice: "marin".into(), ..Default::default() };
        assert_eq!(read_all(&speaker, &voice, false).unwrap(), pcm);
        let (head, sent) = done.join().unwrap();
        assert!(head.starts_with("POST /v1/audio/speech HTTP/1.1") && head.contains("Authorization: Bearer sk-test"), "{head}");
        let sent: serde_json::Value = serde_json::from_slice(&sent).unwrap();
        assert_eq!((sent["input"].as_str(), sent["response_format"].as_str()), (Some("Привет, мир."), Some("pcm")));

        // Streamed text goes sentence by sentence through the same request.
        let (base, done) = server(chunked("200 OK", "audio/pcm", &pcm, 1000));
        let speaker = OpenAi::new(Arc::new(Fixed(Some("sk-test"))), &format!("{base}/v1"));
        assert_eq!(read_all(&speaker, &voice, true).unwrap(), pcm);
        assert!(done.join().unwrap().0.contains("/v1/audio/speech"));

        let (base, _) = server(whole("429 Too Many Requests", "application/json", r#"{"error":{"message":"You exceeded…","type":"insufficient_quota","code":"insufficient_quota"}}"#.as_bytes()));
        let speaker = OpenAi::new(Arc::new(Fixed(Some("sk"))), &format!("{base}/v1"));
        let err = read_all(&speaker, &voice, false).unwrap_err();
        assert!(err.contains("квота") && !err.contains("exceeded"), "{err}");
        let (base, _) = server(whole("401 Unauthorized", "application/json", br#"{"error":{"code":"invalid_api_key"}}"#));
        let speaker = OpenAi::new(Arc::new(Fixed(Some("sk"))), &format!("{base}/v1"));
        assert!(read_all(&speaker, &voice, false).unwrap_err().contains("не принял ключ"));
        let none = OpenAi::new(Arc::new(Fixed(None)), "http://127.0.0.1:1/v1");
        assert!(read_all(&none, &voice, false).unwrap_err().contains("Добавьте ключ OpenAI"));
        let offline = OpenAi::new(Arc::new(Fixed(Some("sk"))), "http://127.0.0.1:1/v1");
        assert!(read_all(&offline, &voice, false).unwrap_err().contains("Нет связи с OpenAI"));
    }

    /// A text longer than one request takes is read whole, in requests that
    /// fit; a short one is one request, as before.
    #[test]
    fn a_text_longer_than_a_request_goes_in_pieces_that_fit() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let asked = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen = asked.clone();
        let piece: sentences::Piece = Arc::new(move |text: &str| {
            seen.lock().unwrap().push(text.to_string());
            let bytes = text.as_bytes().to_vec();
            Audio::spawn(OPENAI_PCM, move |tx| async move {
                let _ = tx.send(Ok(bytes)).await;
            })
        });
        let long = "Это одно длинное предложение про файлы и папки. ".repeat(120);
        let heard = rt.block_on(async {
            let mut audio = read(&long, piece.clone());
            let mut all = Vec::new();
            while let Some(chunk) = audio.chunks.recv().await {
                all.extend(chunk.unwrap());
            }
            all
        });
        let pieces = std::mem::take(&mut *asked.lock().unwrap());
        assert!(pieces.len() > 1 && pieces.iter().all(|a| a.chars().count() <= INPUT), "{}", pieces.len());
        let words = |t: &str| t.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        assert_eq!(words(&pieces.concat().replace('.', ". ")), words(&long.replace('.', ". ")), "every word asked, in order");
        assert_eq!(heard.len(), pieces.iter().map(String::len).sum::<usize>());
        rt.block_on(async {
            let mut audio = read("Коротко. Ещё.", piece);
            while audio.chunks.recv().await.is_some() {}
        });
        assert_eq!(asked.lock().unwrap().as_slice(), ["Коротко. Ещё."], "one request");
    }

    #[test]
    fn its_voices_follow_the_model_and_a_check_reads_one_word() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let speaker = OpenAi::new(Arc::new(Fixed(Some("sk"))), "http://127.0.0.1:1/v1");
        let all = rt.block_on(speaker.voices(&Voice::default())).unwrap();
        let old = rt.block_on(speaker.voices(&Voice { model: "tts-1-hd".into(), ..Default::default() })).unwrap();
        assert_eq!((all.len(), old.len()), (13, 9));
        let pcm = vec![1u8, 0, 2, 0];
        let (base, done) = server(whole("200 OK", "audio/pcm", &pcm));
        let speaker = OpenAi::new(Arc::new(Fixed(Some("sk"))), &format!("{base}/v1"));
        assert_eq!(rt.block_on(speaker.verify(&Voice { provider: Provider::OpenAi, ..Default::default() })), Ok(()));
        let sent: serde_json::Value = serde_json::from_slice(&done.join().unwrap().1).unwrap();
        assert_eq!(sent["input"].as_str(), Some(crate::speech::provider::VERIFY_WORD));
    }
}
