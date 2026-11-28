// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! xAI's (Grok's) voice: `POST {URL}/tts` with the text, the voice, the
//! language and `output_format` raw PCM 24 kHz (checked 2026-10-25 against
//! docs.x.ai, «Text to speech»). Its REST answer is the whole audio of the
//! text, so text is read sentence by sentence ([`super::sentences`]): the
//! first is heard while the next is made. The answer is raw bytes, or — as
//! the API reference has it — JSON with the audio in base64; both are read.
//! Voices come from `GET {URL}/tts/voices`, the descriptor's five until then.

use super::{
    provider::{fixed_voices, needed_key, KeySource, Pending, VoiceProvider},
    sentences, wav, Audio, Feed, Speaker, OPENAI_PCM,
};
use crate::net::http::{self, Url};
use base64::Engine as _;
use nova_voice::{Caps, Provider, Voice, VoiceInfo};
use serde::Deserialize;
use std::sync::Arc;

pub const URL: &str = "https://api.x.ai/v1";
const WHO: &str = "Grok";

pub struct Xai {
    keys: Arc<dyn KeySource>,
    base: String,
}

impl Xai {
    pub fn new(keys: Arc<dyn KeySource>, base: &str) -> Self {
        Self { keys, base: base.into() }
    }

    fn caps() -> &'static Caps {
        Provider::Xai.caps()
    }

    fn url(base: &str, path: &str) -> Result<Url, String> {
        Ok(Url::parse(base).map_err(|f| f.words(WHO))?.join(path))
    }

    /// One sentence's audio: asked for whole, sent on as raw PCM.
    fn piece(keys: Arc<dyn KeySource>, base: String, voice: Voice) -> sentences::Piece {
        Arc::new(move |text: &str| {
            let body = body(text, &voice);
            let (keys, base) = (keys.clone(), base.clone());
            Audio::spawn(OPENAI_PCM, move |tx| async move {
                let result = async {
                    let key = needed_key(&*keys, Self::caps()).await?;
                    let url = Self::url(&base, "/tts")?;
                    let answer = http::call(&http::Request::json(&url, Some(&key), &body)).await.map_err(|f| f.words(WHO))?;
                    if !answer.ok() {
                        tracing::warn!(status = answer.status, "speech: xAI refused");
                        return Err(crate::net::refusal(WHO, answer.status, &answer.body));
                    }
                    raw(&answer.content_type, answer.body)
                }
                .await;
                let _ = tx.send(result).await;
            })
        })
    }
}

/// What is asked of `/tts` for `text` in `voice`.
pub fn body(text: &str, voice: &Voice) -> String {
    let caps = Xai::caps();
    let language = match voice.language.trim() {
        "" => "auto",
        chosen => chosen,
    };
    let mut body = serde_json::json!({
        "text": text,
        "voice_id": if voice.voice.trim().is_empty() { caps.default_voice("") } else { voice.voice.trim() },
        "language": language,
        "output_format": {"codec": "pcm", "sample_rate": OPENAI_PCM.rate},
    });
    if voice.speed > 0 && voice.speed != 100 {
        body["speed"] = serde_json::json!(f64::from(caps.clamp_speed(voice.speed)) / 100.0);
    }
    body.to_string()
}

/// The answer's audio as raw PCM: raw already, a WAV (header dropped), or
/// JSON with `audio` in base64.
fn raw(content_type: &str, body: Vec<u8>) -> Result<Vec<u8>, String> {
    let bytes = if content_type.contains("json") || body.first() == Some(&b'{') {
        #[derive(Deserialize)]
        struct Encoded {
            audio: String,
        }
        let encoded: Encoded = serde_json::from_slice(&body).map_err(|_| format!("{WHO} прислал непонятный ответ"))?;
        base64::engine::general_purpose::STANDARD.decode(encoded.audio.trim()).map_err(|_| format!("{WHO} прислал испорченный звук"))?
    } else {
        body
    };
    if bytes.starts_with(b"RIFF") {
        let mut decoder = wav::Decoder::new(OPENAI_PCM);
        let mut samples = decoder.feed(&bytes)?;
        samples.extend(decoder.feed(&[])?);
        if decoder.format() != Some(OPENAI_PCM) {
            return Err(format!("{WHO} прислал звук не в том формате"));
        }
        return Ok(samples);
    }
    Ok(bytes)
}

impl Speaker for Xai {
    fn open(&self, text: &str, voice: &Voice) -> Audio {
        sentences::whole(text, Self::piece(self.keys.clone(), self.base.clone(), voice.clone()), OPENAI_PCM)
    }

    fn stream(&self, voice: &Voice) -> Option<(Feed, Audio)> {
        Some(sentences::stream(Self::piece(self.keys.clone(), self.base.clone(), voice.clone()), OPENAI_PCM))
    }
}

#[derive(Deserialize)]
struct Voices {
    #[serde(default)]
    voices: Vec<Listed>,
}

#[derive(Deserialize)]
struct Listed {
    voice_id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    language: String,
}

/// `/tts/voices`, as voices to pick from; the descriptor's first.
fn listed(body: &[u8]) -> Result<Vec<VoiceInfo>, String> {
    let voices: Voices = serde_json::from_slice(body).map_err(|_| format!("{WHO} прислал непонятный список голосов"))?;
    let known = fixed_voices(Xai::caps());
    let mut out: Vec<VoiceInfo> = known.iter().filter(|k| voices.voices.iter().any(|v| v.voice_id.eq_ignore_ascii_case(&k.id))).cloned().collect();
    for v in voices.voices.iter().filter(|v| !known.iter().any(|k| k.id.eq_ignore_ascii_case(&v.voice_id))) {
        let language = v.language.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
        out.push(VoiceInfo { id: v.voice_id.clone(), name: v.name.clone(), languages: Some(language).filter(|l| !l.is_empty()).into_iter().collect(), ..Default::default() });
    }
    if out.is_empty() {
        return Err(format!("{WHO} не прислал ни одного голоса"));
    }
    Ok(out)
}

impl VoiceProvider for Xai {
    fn caps(&self) -> &'static Caps {
        Self::caps()
    }

    fn voices<'a>(&'a self, _voice: &'a Voice) -> Pending<'a, Vec<VoiceInfo>> {
        Box::pin(async move {
            let key = needed_key(&*self.keys, Self::caps()).await?;
            let url = Self::url(&self.base, "/tts/voices")?;
            let answer = http::call(&http::Request::get(&url, Some(&key))).await.map_err(|f| f.words(WHO))?;
            if !answer.ok() {
                return Err(crate::net::refusal(WHO, answer.status, &answer.body));
            }
            listed(&answer.body)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::http::tests::{server, whole};
    use crate::speech::provider::tests::Fixed;

    fn read_all(speaker: &Xai, text: &str, voice: &Voice) -> Result<Vec<u8>, String> {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let mut audio = speaker.open(text, voice);
            let mut all = Vec::new();
            while let Some(chunk) = audio.chunks.recv().await {
                all.extend(chunk?);
            }
            Ok(all)
        })
    }

    #[test]
    fn requests_name_the_voice_language_and_raw_pcm() {
        let voice = Voice { provider: Provider::Xai, voice: "rex".into(), language: "ru".into(), speed: 140, ..Default::default() };
        let b: serde_json::Value = serde_json::from_str(&body("Привет.", &voice)).unwrap();
        assert_eq!(b, serde_json::json!({"text":"Привет.","voice_id":"rex","language":"ru","output_format":{"codec":"pcm","sample_rate":24000},"speed":1.4}));
        let b: serde_json::Value = serde_json::from_str(&body("Hi.", &Voice { provider: Provider::Xai, ..Default::default() })).unwrap();
        assert_eq!((b["voice_id"].as_str(), b["language"].as_str(), b.get("speed")), (Some("eve"), Some("auto"), None));
    }

    #[test]
    fn answers_raw_wav_or_base64_all_become_raw_pcm() {
        let pcm: Vec<u8> = (0..100u16).flat_map(|s| s.to_le_bytes()).collect();
        assert_eq!(raw("audio/pcm", pcm.clone()).unwrap(), pcm);
        let mut file = wav::wav_header(OPENAI_PCM, false);
        file.extend_from_slice(&pcm);
        assert_eq!(raw("audio/wav", file).unwrap(), pcm);
        let json = serde_json::json!({"audio": base64::engine::general_purpose::STANDARD.encode(&pcm), "content_type": "audio/pcm", "duration": 0.1});
        assert_eq!(raw("application/json", json.to_string().into_bytes()).unwrap(), pcm);
        assert!(raw("application/json", b"{\"nope\":1}".to_vec()).is_err());
        let other = wav::wav_header(crate::speech::Pcm { rate: 8000, channels: 1 }, false);
        assert!(raw("audio/wav", other).is_err(), "another rate would play at the wrong pitch");
    }

    #[test]
    fn a_fake_xai_reads_and_lists_and_refusals_are_in_words() {
        let pcm: Vec<u8> = (0..480u16).flat_map(|s| s.to_le_bytes()).collect();
        let (base, done) = server(whole("200 OK", "audio/pcm", &pcm));
        let speaker = Xai::new(Arc::new(Fixed(Some("xai-k"))), &format!("{base}/v1"));
        let voice = Voice { provider: Provider::Xai, voice: "ara".into(), language: "ru".into(), ..Default::default() };
        assert_eq!(read_all(&speaker, "Привет.", &voice).unwrap(), pcm);
        let (head, sent) = done.join().unwrap();
        assert!(head.starts_with("POST /v1/tts HTTP/1.1") && head.contains("Authorization: Bearer xai-k"), "{head}");
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&sent).unwrap()["voice_id"], "ara");

        let list = br#"{"voices":[{"voice_id":"eve","name":"Eve","language":"en"},{"voice_id":"luna","name":"Luna","language":"en-US"},{"voice_id":"rex","name":"Rex","language":"en"}]}"#;
        let (base, done) = server(whole("200 OK", "application/json", list));
        let speaker = Xai::new(Arc::new(Fixed(Some("xai-k"))), &format!("{base}/v1"));
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let voices = rt.block_on(speaker.voices(&voice)).unwrap();
        assert_eq!(voices.iter().map(|v| v.shown()).collect::<Vec<_>>(), ["Eve", "Rex", "Luna"], "the descriptor's first, then the rest");
        assert_eq!(voices[2].languages, ["en"]);
        assert!(done.join().unwrap().0.starts_with("GET /v1/tts/voices HTTP/1.1"));

        let (base, _) = server(whole("401 Unauthorized", "application/json", br#"{"error":"Incorrect API key"}"#));
        let speaker = Xai::new(Arc::new(Fixed(Some("bad"))), &format!("{base}/v1"));
        let err = read_all(&speaker, "Привет.", &voice).unwrap_err();
        assert!(err.contains("Grok не принял ключ") && !err.contains("Incorrect"), "{err}");
        let none = Xai::new(Arc::new(Fixed(None)), "http://127.0.0.1:1/v1");
        assert!(rt.block_on(none.voices(&voice)).unwrap_err().contains("Добавьте ключ Grok"));
    }
}
