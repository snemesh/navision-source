// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The messages of Soniox's realtime speech WebSocket
//! (`wss://tts-rt.soniox.com/tts-websocket`, checked 2026-10-25 against
//! soniox.com/docs/api-reference/tts/websocket-api): a config opens a
//! stream, text comes in pieces with `text_end` on the last, `cancel` ends
//! one early; the server answers with base64 audio, `audio_end` on its last
//! chunk, then `terminated` (also after an error). Asked to
//! (`return_timestamps`, checked live 2026-11-14 on `tts-rt-v2`), an audio
//! message also says where the text's characters sound in the stream
//! (`timestamps`: the characters as written, in order, and the seconds each
//! starts and ends at from the stream's start). Up to five streams share
//! a connection, told apart by `stream_id`. The key goes in the upgrade's
//! `Authorization` header (the config's `api_key` is deprecated).

use super::super::{heard::Mark, language_of};
use base64::Engine as _;
use nova_voice::Voice;
use serde::Deserialize;

/// The model: `tts-rt-v1` is deprecated (and routed here after 2026-08-31).
pub const MODEL: &str = "tts-rt-v2";
/// Raw 16-bit audio at this rate: streams of one speech follow each other
/// without a header to tell apart.
pub const RATE: u32 = 24_000;
/// The longest text of one message.
pub const MAX_TEXT_CHARS: usize = 5000;
/// Soniox's own range of speeds.
const SPEED: (f64, f64) = (0.7, 1.3);

/// A voice to read `language` with when none is chosen: a native one for
/// Russian and Ukrainian, a clear neutral one otherwise (Soniox's voices
/// speak every language it has).
pub fn default_voice(language: &str) -> &'static str {
    nova_voice::Provider::Soniox.caps().default_voice(language)
}

/// The config that opens stream `stream` for `voice`; `first` is the
/// stream's first text, for its language when the voice names none.
pub fn config(stream: &str, voice: &Voice, first: &str) -> String {
    let language = match voice.language.trim() {
        "" => language_of(first).to_string(),
        chosen => chosen.to_string(),
    };
    let name = match voice.voice.trim() {
        "" => default_voice(&language).to_string(),
        chosen => chosen.to_string(),
    };
    let model = match voice.model.trim() {
        "" => MODEL,
        chosen => chosen,
    };
    let mut config = serde_json::json!({
        "stream_id": stream,
        "model": model,
        "language": language,
        "voice": name,
        "audio_format": "pcm_s16le",
        "sample_rate": RATE,
    });
    // Where each character sounds: how much of a speech cut off was heard
    // ([`crate::speech::heard`]). Only the model checked to take it.
    if model == MODEL {
        config["return_timestamps"] = serde_json::json!(true);
    }
    if voice.speed > 0 {
        config["speed"] = serde_json::json!((f64::from(voice.speed) / 100.0).clamp(SPEED.0, SPEED.1));
    }
    config.to_string()
}

/// A piece of stream `stream`'s text; `end` on the last.
pub fn text(stream: &str, text: &str, end: bool) -> String {
    serde_json::json!({ "stream_id": stream, "text": text, "text_end": end }).to_string()
}

/// Ends stream `stream` without more audio.
pub fn cancel(stream: &str) -> String {
    serde_json::json!({ "stream_id": stream, "cancel": true }).to_string()
}

/// `text` in pieces of at most [`MAX_TEXT_CHARS`] characters.
pub fn pieces(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest.char_indices().nth(MAX_TEXT_CHARS).map_or(rest.len(), |(at, _)| at);
        out.push(&rest[..end]);
        rest = &rest[end..];
    }
    out
}

/// What the server said of a stream.
#[derive(Debug, PartialEq)]
pub enum Heard {
    /// Audio, and the characters of the text whose sound it brought, each
    /// with the moments it starts and ends, seconds from the stream's start.
    Audio(Vec<u8>, Vec<Mark>),
    /// Why it failed, for the user; `terminated` still follows.
    Error(String),
    /// Closed: nothing more comes, its id may be used again.
    Terminated,
    /// Nothing worth telling (an empty last chunk).
    Nothing,
}

#[derive(Deserialize)]
struct Reply {
    #[serde(default)]
    stream_id: String,
    #[serde(default)]
    audio: Option<String>,
    #[serde(default)]
    timestamps: Option<Timestamps>,
    #[serde(default)]
    terminated: bool,
    #[serde(default)]
    error_code: Option<i64>,
    #[serde(default)]
    error_type: Option<String>,
}

/// Where characters of the text sound, as Soniox says it.
#[derive(Deserialize)]
struct Timestamps {
    #[serde(default)]
    characters: Vec<String>,
    #[serde(default)]
    character_start_times_seconds: Vec<f32>,
    #[serde(default)]
    character_end_times_seconds: Vec<f32>,
}

impl Timestamps {
    /// A mark a character; one Soniox gave as several is marked by its first.
    fn marks(self) -> Vec<Mark> {
        let (starts, ends) = (self.character_start_times_seconds, self.character_end_times_seconds);
        // A start that is missing is the end: the character is a moment.
        let times = ends.iter().enumerate().map(|(i, end)| (starts.get(i).copied().unwrap_or(*end).min(*end), *end));
        self.characters.iter().zip(times).filter_map(|(c, (start, end))| Some(Mark { ch: c.chars().next()?, start, end })).collect()
    }
}

/// A server message: whose stream, and what of it. Only the code and type
/// of an error are logged; its message is the provider's and stays out.
pub fn read(message: &str) -> Result<(String, Heard), String> {
    let reply: Reply = serde_json::from_str(message).map_err(|_| "Soniox прислал непонятный ответ".to_string())?;
    if reply.error_code.is_some() || reply.error_type.is_some() {
        let (code, kind) = (reply.error_code.unwrap_or(0), reply.error_type.unwrap_or_default());
        tracing::warn!(code, kind, "speech: Soniox refused a stream");
        return Ok((reply.stream_id, Heard::Error(error(code, &kind))));
    }
    let marks = reply.timestamps.map(Timestamps::marks).unwrap_or_default();
    let audio = reply.audio.filter(|a| !a.is_empty());
    if audio.is_some() || !marks.is_empty() {
        let audio = audio.unwrap_or_default();
        let bytes = base64::engine::general_purpose::STANDARD.decode(audio).map_err(|_| "Soniox прислал испорченный звук".to_string())?;
        return Ok((reply.stream_id, Heard::Audio(bytes, marks)));
    }
    Ok((reply.stream_id, if reply.terminated { Heard::Terminated } else { Heard::Nothing }))
}

/// What a refused stream means for the user.
pub fn error(code: i64, kind: &str) -> String {
    match (code, kind) {
        (_, "request_timeout") | (408, _) => "Soniox не дождался текста для голоса".into(),
        (_, "max_audio_duration_reached") | (413, _) => "Текст слишком длинный для одного чтения Soniox".into(),
        (_, "voice_not_found") => "Soniox не нашёл этот голос: выберите другой".into(),
        (_, "voice_not_ready" | "voice_not_prepared") => "Голос ещё обрабатывается: попробуйте через минуту".into(),
        (_, "voice_failed") => "Этот голос не удалось сделать: выберите другой".into(),
        (400, _) | (_, "invalid_request") => "Soniox отклонил запрос голоса: проверьте голос, язык и скорость".into(),
        (code, _) => crate::stt::soniox::provider_error(code).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(text: &str) -> serde_json::Value {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn a_config_names_everything_soniox_requires() {
        let voice = Voice { voice: "Kirill".into(), language: "ru".into(), speed: 110, ..Default::default() };
        let c = json(&config("s-1", &voice, "Hello"));
        assert_eq!(c["stream_id"], "s-1");
        assert_eq!(c["model"], MODEL);
        assert_eq!((c["language"].as_str(), c["voice"].as_str()), (Some("ru"), Some("Kirill")), "the choice wins over the text");
        assert_eq!((c["audio_format"].as_str(), c["sample_rate"].as_u64()), (Some("pcm_s16le"), Some(24_000)));
        assert!((c["speed"].as_f64().unwrap() - 1.1).abs() < 1e-9);
        assert!(c.get("api_key").is_none(), "the key goes in the header");
        assert_eq!(c["return_timestamps"], true, "where each character sounds");
        // Another model is not asked for what only this one was checked to take.
        let other = json(&config("s-4", &Voice { model: "tts-rt-v3-preview".into(), ..Default::default() }, "Hello"));
        assert!(other.get("return_timestamps").is_none(), "{other}");
        // Nothing chosen: the text's language and a voice for it, Soniox's own speed.
        let c = json(&config("s-2", &Voice::default(), "Привет, мир"));
        assert_eq!((c["language"].as_str(), c["voice"].as_str()), (Some("ru"), Some("Andrei")));
        assert!(c.get("speed").is_none());
        let c = json(&config("s-3", &Voice { speed: 250, ..Default::default() }, "Done"));
        assert_eq!((c["language"].as_str(), c["voice"].as_str(), c["speed"].as_f64()), (Some("en"), Some("Adrian"), Some(1.3)));
    }

    #[test]
    fn text_and_cancel_are_framed_per_stream() {
        assert_eq!(json(&text("s-1", "Привет,", false)), serde_json::json!({"stream_id":"s-1","text":"Привет,","text_end":false}));
        assert_eq!(json(&text("s-1", "", true)), serde_json::json!({"stream_id":"s-1","text":"","text_end":true}));
        assert_eq!(json(&cancel("s-1")), serde_json::json!({"stream_id":"s-1","cancel":true}));
        let long = "ё".repeat(MAX_TEXT_CHARS + 3);
        let p = pieces(&long);
        assert_eq!((p.len(), p[0].chars().count(), p[1].chars().count()), (2, MAX_TEXT_CHARS, 3));
        assert!(pieces("").is_empty());
    }

    #[test]
    fn audio_is_decoded_and_errors_say_what_to_do() {
        assert_eq!(read(r#"{"audio":"AAEC","audio_end":false,"stream_id":"s-1"}"#), Ok(("s-1".into(), Heard::Audio(vec![0, 1, 2], Vec::new()))));
        // As Soniox sent it 14.11: the characters whose sound this chunk brought, and when each ends.
        let stamped = r#"{"audio":"AAEC","stream_id":"s1","timestamps":{"character_end_times_seconds":[0.994,1.024],"character_start_times_seconds":[0.964,0.994],"characters":[" ","1"]}}"#;
        let marks = vec![Mark { ch: ' ', start: 0.964, end: 0.994 }, Mark { ch: '1', start: 0.994, end: 1.024 }];
        assert_eq!(read(stamped), Ok(("s1".into(), Heard::Audio(vec![0, 1, 2], marks))));
        // Marks alone are kept too.
        let alone = r#"{"audio":"","stream_id":"s1","timestamps":{"character_end_times_seconds":[8.278],"characters":["."]}}"#;
        assert_eq!(read(alone), Ok(("s1".into(), Heard::Audio(Vec::new(), vec![Mark { ch: '.', start: 8.278, end: 8.278 }]))));
        assert_eq!(read(r#"{"audio":"","audio_end":true,"stream_id":"s-1"}"#), Ok(("s-1".into(), Heard::Nothing)));
        assert_eq!(read(r#"{"terminated":true,"stream_id":"s-1"}"#), Ok(("s-1".into(), Heard::Terminated)));
        let (stream, heard) = read(r#"{"stream_id":"s-2","error_code":401,"error_type":"unauthenticated","error_message":"secret detail"}"#).unwrap();
        let Heard::Error(why) = heard else { panic!() };
        assert_eq!(stream, "s-2");
        assert!(why.contains("ключ") && !why.contains("secret"), "{why}");
        assert!(error(408, "request_timeout").contains("не дождался"));
        assert!(error(402, "").contains("средства"));
        assert!(error(400, "invalid_request").contains("голос"));
        assert!(error(400, "voice_not_ready").contains("обрабатывается") && error(404, "voice_not_found").contains("не нашёл"));
        // Arrays of different lengths (a broken message): a mark for each character that has an end; a start missing is the end.
        let ragged = r#"{"audio":"AAEC","stream_id":"s1","timestamps":{"characters":["а","б","в"],"character_start_times_seconds":[0.1],"character_end_times_seconds":[0.2,0.3]}}"#;
        let marks = vec![Mark { ch: 'а', start: 0.1, end: 0.2 }, Mark { ch: 'б', start: 0.3, end: 0.3 }];
        assert_eq!(read(ragged), Ok(("s1".into(), Heard::Audio(vec![0, 1, 2], marks))));
        // More ends than characters, an empty character, a start after its end: nothing made up.
        let odd = r#"{"audio":"AAEC","stream_id":"s1","timestamps":{"characters":["", "г"],"character_start_times_seconds":[0.5,0.9],"character_end_times_seconds":[0.6,0.7,0.8]}}"#;
        assert_eq!(read(odd), Ok(("s1".into(), Heard::Audio(vec![0, 1, 2], vec![Mark { ch: 'г', start: 0.7, end: 0.7 }]))));
        assert!(read("{nope").is_err());
        assert!(read(r#"{"audio":"!!!","stream_id":"s"}"#).is_err());
    }
}
