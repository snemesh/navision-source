// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Soniox's answers about voices, read: its models with their built-in
//! voices (`GET /v1/tts-models`) and the voices cloned in the key's
//! project (`GET /v1/voices`), checked 2026-10-25 against
//! soniox.com/docs/openapi.yaml. Each built-in voice speaks every language
//! of the model; the one it sounds native in is named in its description.

use nova_voice::{CloneStatus, ClonedVoice, VoiceInfo};
use serde::Deserialize;

#[derive(Deserialize)]
struct Models {
    #[serde(default)]
    models: Vec<Model>,
}

#[derive(Deserialize)]
struct Model {
    id: String,
    #[serde(default)]
    voices: Vec<Builtin>,
}

#[derive(Deserialize)]
struct Builtin {
    id: String,
    #[serde(default)]
    gender: String,
    #[serde(default)]
    description: String,
}

/// The built-in voices of `model` (its current one when empty).
pub fn builtin(body: &[u8], model: &str) -> Result<Vec<VoiceInfo>, String> {
    let models: Models = serde_json::from_slice(body).map_err(|_| "Soniox прислал непонятный список голосов".to_string())?;
    let wanted = if model.is_empty() { super::frame::MODEL } else { model };
    let model = models.models.iter().find(|m| m.id == wanted).or(models.models.first()).ok_or("Soniox не прислал ни одного голоса")?;
    Ok(model
        .voices
        .iter()
        .map(|v| VoiceInfo { id: v.id.clone(), gender: v.gender.clone(), languages: languages_of(&v.description), description: v.description.clone(), ..Default::default() })
        .collect())
}

/// The languages a voice's description names it native in.
pub fn languages_of(description: &str) -> Vec<String> {
    const NAMES: [(&str, &str); 22] = [
        ("Russian", "ru"),
        ("Ukrainian", "uk"),
        ("British", "en"),
        ("American", "en"),
        ("Australian", "en"),
        ("English", "en"),
        ("German", "de"),
        ("French", "fr"),
        ("Spanish", "es"),
        ("Italian", "it"),
        ("Portuguese", "pt"),
        ("Brazilian", "pt"),
        ("Polish", "pl"),
        ("Japanese", "ja"),
        ("Korean", "ko"),
        ("Chinese", "zh"),
        ("Mandarin", "zh"),
        ("Hindi", "hi"),
        ("Arabic", "ar"),
        ("Bulgarian", "bg"),
        ("Indonesian", "id"),
        ("Vietnamese", "vi"),
    ];
    let mut out: Vec<String> = Vec::new();
    for (name, code) in NAMES {
        if description.contains(name) && !out.iter().any(|c| c == code) {
            out.push(code.to_string());
        }
    }
    out
}

/// A cloned voice as Soniox has it.
#[derive(Deserialize)]
pub struct Cloned {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    models: Vec<PerModel>,
}

#[derive(Deserialize)]
struct PerModel {
    model: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    error_type: Option<String>,
}

#[derive(Deserialize)]
struct Listed {
    #[serde(default)]
    voices: Vec<Cloned>,
}

impl Cloned {
    /// As the page shows it: its state for the model NovaOS reads with.
    pub fn voice(&self) -> ClonedVoice {
        let ours = self.models.iter().find(|m| m.model == super::frame::MODEL).or(self.models.first());
        let (status, error) = match ours.map(|m| (m.status.as_str(), m.error_type.as_deref().unwrap_or(""))) {
            Some(("ready", _)) => (CloneStatus::Ready, String::new()),
            Some(("failed", kind)) => (CloneStatus::Failed, clone_error(kind)),
            _ => (CloneStatus::Processing, String::new()),
        };
        ClonedVoice { id: self.id.clone(), name: if self.name.is_empty() { self.id.clone() } else { self.name.clone() }, status, error }
    }
}

/// One cloned voice (`GET /v1/voices/{id}`, `POST /v1/voices`).
pub fn cloned(body: &[u8]) -> Result<ClonedVoice, String> {
    serde_json::from_slice::<Cloned>(body).map(|c| c.voice()).map_err(|_| "Soniox прислал непонятный ответ о голосе".to_string())
}

/// The project's cloned voices (`GET /v1/voices`).
pub fn cloned_list(body: &[u8]) -> Result<Vec<ClonedVoice>, String> {
    serde_json::from_slice::<Listed>(body).map(|l| l.voices.iter().map(Cloned::voice).collect()).map_err(|_| "Soniox прислал непонятный список голосов".to_string())
}

/// Why a cloned voice failed, for the user.
fn clone_error(kind: &str) -> String {
    match kind {
        "voice_audio_too_long" => "Запись слишком длинная".into(),
        "voice_invalid_audio" => "Soniox не смог прочитать запись: нужен чистый голос одного человека".into(),
        _ => "Soniox не смог сделать голос из этой записи".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_voices_of_the_model_come_with_their_languages() {
        let body = br#"{"models":[
            {"id":"tts-rt-v2","name":"TTS RT v2","languages":[{"code":"ru","name":"Russian"}],"supports_voice_cloning":true,"voices":[
                {"id":"Andrei","gender":"male","description":"A neutral Russian male voice."},
                {"id":"Emma","gender":"female","description":"Offhand British delivery."}]},
            {"id":"tts-rt-v1","voices":[{"id":"Old","gender":"male","description":""}]}]}"#;
        let voices = builtin(body, "").unwrap();
        assert_eq!(voices.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["Andrei", "Emma"]);
        assert_eq!((voices[0].gender.as_str(), voices[0].languages.clone()), ("male", vec!["ru".to_string()]));
        assert_eq!(voices[1].languages, ["en"]);
        assert_eq!(builtin(body, "tts-rt-v1").unwrap()[0].id, "Old");
        assert!(builtin(b"{}", "").is_err() && builtin(b"nope", "").is_err());
        assert_eq!(languages_of("Young English with a light Spanish colour"), ["en", "es"]);
    }

    #[test]
    fn cloned_voices_say_where_they_are_for_the_model_in_use() {
        let list = r#"{"voices":[
            {"id":"5b1e0000-0000-4000-8000-000000000001","name":"Мой голос","filename":"s.wav","created_at":"2026-10-25T10:00:00Z",
             "models":[{"model":"tts-rt-v2","status":"ready","error_type":null,"error_message":null}]},
            {"id":"5b1e0000-0000-4000-8000-000000000002","name":"Второй","models":[{"model":"tts-rt-v2","status":"processing"}]},
            {"id":"5b1e0000-0000-4000-8000-000000000003","name":"Плохой","models":[{"model":"tts-rt-v2","status":"failed","error_type":"voice_invalid_audio","error_message":"Bad audio"}]},
            {"id":"5b1e0000-0000-4000-8000-000000000004","name":"","models":[]}],"next_page_cursor":null}"#.as_bytes();
        let voices = cloned_list(list).unwrap();
        assert_eq!(voices.iter().map(|v| v.status).collect::<Vec<_>>(), [CloneStatus::Ready, CloneStatus::Processing, CloneStatus::Failed, CloneStatus::Processing]);
        assert!(voices[2].error.contains("одного человека") && !voices[2].error.contains("Bad"), "the provider's own words stay out");
        assert_eq!(voices[3].name, voices[3].id, "a voice without a name shows its id");
        let one = cloned(br#"{"id":"v","name":"n","models":[{"model":"tts-rt-v2","status":"not_computed"}]}"#).unwrap();
        assert_eq!(one.status, CloneStatus::Processing);
        assert!(cloned(b"[]").is_err() && cloned_list(b"{\"voices\":3}").is_err());
    }
}
