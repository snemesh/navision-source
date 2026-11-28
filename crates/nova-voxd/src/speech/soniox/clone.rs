// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Soniox's REST API with dictation's key: the built-in voices of a model
//! (`GET /v1/tts-models`) and voice cloning (checked 2026-10-25 against
//! soniox.com/docs/openapi.yaml and «Voice cloning»): `POST /v1/voices`
//! takes a name and the recording (multipart, one speaker, clean audio; up
//! to 2 minutes and 35 MB — the page records at most 20 s), the voice is
//! then processed per model (`processing` → `ready` or `failed`, usually
//! seconds), `GET /v1/voices[/{id}]` tells where it is, `DELETE` removes
//! it. Voices belong to the key's project (20 per organization); a ready
//! one reads with its id as the WebSocket config's `voice`.

use super::voices;
use crate::net::{
    http::{self, Url},
    multipart::{self, Form},
};
use crate::speech::provider::{needed_key, Cloner, KeySource, Pending};
use nova_voice::{ClonedVoice, Provider, VoiceInfo};
use std::{path::Path, sync::Arc};

const WHO: &str = "Soniox";
/// The largest recording Soniox takes.
const MAX_FILE: u64 = 35 << 20;

/// The REST side of the adapter.
pub struct Rest {
    keys: Arc<dyn KeySource>,
    base: String,
}

impl Rest {
    pub fn new(keys: Arc<dyn KeySource>, base: &str) -> Self {
        Self { keys, base: base.into() }
    }

    fn url(&self, path: &str) -> Result<Url, String> {
        Ok(Url::parse(&self.base).map_err(|f| f.words(WHO))?.join(path))
    }

    /// A request with the key; a refusal in words.
    async fn ask(&self, method: &str, path: &str, content_type: &str, body: &[u8]) -> Result<Vec<u8>, String> {
        let key = needed_key(&*self.keys, Provider::Soniox.caps()).await?;
        let url = self.url(path)?;
        let answer = http::call(&http::Request { method, url: &url, key: Some(&key), content_type, body }).await.map_err(|f| f.words(WHO))?;
        if !answer.ok() {
            tracing::warn!(status = answer.status, method, path, "speech: Soniox refused");
            return Err(crate::net::refusal(WHO, answer.status, &answer.body));
        }
        Ok(answer.body)
    }

    /// The built-in voices of `model`.
    pub async fn voices(&self, model: &str) -> Result<Vec<VoiceInfo>, String> {
        voices::builtin(&self.ask("GET", "/tts-models", "", b"").await?, model)
    }
}

impl Cloner for Rest {
    fn list(&self) -> Pending<'_, Vec<ClonedVoice>> {
        Box::pin(async move { voices::cloned_list(&self.ask("GET", "/voices?limit=1000", "", b"").await?) })
    }

    fn create<'a>(&'a self, name: &'a str, path: &'a Path) -> Pending<'a, ClonedVoice> {
        Box::pin(async move {
            let size = std::fs::metadata(path).map_err(|_| "Не удалось открыть запись".to_string())?.len();
            if size > MAX_FILE {
                return Err("Файл больше 35 МБ: Soniox его не примет".into());
            }
            let data = std::fs::read(path).map_err(|_| "Не удалось прочитать запись".to_string())?;
            let filename = path.file_name().map_or("sample.wav".into(), |n| n.to_string_lossy().into_owned());
            let (content_type, body) = Form::new(&data).text("name", name.trim()).file("file", &filename, multipart::audio_type(path), &data).finish();
            voices::cloned(&self.ask("POST", "/voices", &content_type, &body).await?)
        })
    }

    fn status<'a>(&'a self, id: &'a str) -> Pending<'a, ClonedVoice> {
        Box::pin(async move { voices::cloned(&self.ask("GET", &format!("/voices/{}", segment(id)), "", b"").await?) })
    }

    fn delete<'a>(&'a self, id: &'a str) -> Pending<'a, ()> {
        Box::pin(async move { self.ask("DELETE", &format!("/voices/{}", segment(id)), "", b"").await.map(drop) })
    }
}

/// An id as one path segment: nothing but letters, digits and dashes.
fn segment(id: &str) -> String {
    id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::http::tests::{server, whole};
    use crate::speech::provider::tests::Fixed;
    use nova_voice::CloneStatus;

    fn rest(base: &str) -> Rest {
        Rest::new(Arc::new(Fixed(Some("sx-key"))), &format!("{base}/v1"))
    }

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
    }

    const READY: &[u8] = r#"{"id":"5b1e0000-0000-4000-8000-000000000001","name":"Мой голос","models":[{"model":"tts-rt-v2","status":"ready"}]}"#.as_bytes();

    #[test]
    fn a_recording_is_uploaded_as_a_named_voice() {
        let dir = std::env::temp_dir().join(format!("nova-voxd-clone-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sample = dir.join("sample.wav");
        let mut wav = crate::speech::wav::wav_header(crate::speech::Pcm { rate: 48_000, channels: 1 }, false);
        wav.extend_from_slice(&[7u8; 64]);
        std::fs::write(&sample, &wav).unwrap();
        let created = r#"{"id":"5b1e0000-0000-4000-8000-000000000001","name":"Мой голос","filename":"sample.wav","models":[{"model":"tts-rt-v2","status":"processing"}]}"#.as_bytes();
        let (base, done) = server(whole("201 Created", "application/json", created));
        let voice = rt().block_on(rest(&base).create("Мой голос", &sample)).unwrap();
        assert_eq!((voice.name.as_str(), voice.status), ("Мой голос", CloneStatus::Processing));
        let (head, body) = done.join().unwrap();
        assert!(head.starts_with("POST /v1/voices HTTP/1.1") && head.contains("Authorization: Bearer sx-key") && head.contains("Content-Type: multipart/form-data; boundary="), "{head}");
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("name=\"name\"\r\n\r\nМой голос\r\n") && text.contains("filename=\"sample.wav\"\r\nContent-Type: audio/wav"), "{text}");
        assert!(body.windows(wav.len()).any(|w| w == wav.as_slice()), "the recording as it is");
        let _ = std::fs::remove_dir_all(dir);
        assert!(rt().block_on(rest("http://127.0.0.1:1").create("x", &crate::missing::path("sample.wav"))).unwrap_err().contains("открыть"));
    }

    #[test]
    fn voices_are_listed_asked_about_and_deleted() {
        let (base, done) = server(whole("200 OK", "application/json", &[br#"{"voices":["#.as_slice(), READY, b"]}"].concat()));
        let list = rt().block_on(rest(&base).list()).unwrap();
        assert_eq!((list.len(), list[0].status), (1, CloneStatus::Ready));
        assert!(done.join().unwrap().0.starts_with("GET /v1/voices?limit=1000 HTTP/1.1"));

        let (base, done) = server(whole("200 OK", "application/json", READY));
        let one = rt().block_on(rest(&base).status("5b1e0000-0000-4000-8000-000000000001/../x")).unwrap();
        assert_eq!(one.status, CloneStatus::Ready);
        assert!(done.join().unwrap().0.starts_with("GET /v1/voices/5b1e0000-0000-4000-8000-000000000001x HTTP/1.1"), "an id stays one segment");

        let (base, done) = server(vec![b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n".to_vec()]);
        assert_eq!(rt().block_on(rest(&base).delete("v-1")), Ok(()));
        assert!(done.join().unwrap().0.starts_with("DELETE /v1/voices/v-1 HTTP/1.1"));

        let (base, _) = server(whole("409 Conflict", "application/json", br#"{"status_code":409,"error_type":"conflict","message":"Voice exists"}"#));
        let err = rt().block_on(rest(&base).list()).unwrap_err();
        assert!(err.contains("именем") && !err.contains("exists"), "{err}");
        let none = Rest::new(Arc::new(Fixed(None)), "http://127.0.0.1:1/v1");
        assert!(rt().block_on(none.list()).unwrap_err().contains("Добавьте ключ Soniox"));
    }

    #[test]
    fn built_in_voices_come_from_the_models() {
        let (base, done) = server(whole("200 OK", "application/json", br#"{"models":[{"id":"tts-rt-v2","voices":[{"id":"Kirill","gender":"male","description":"Calm Russian"}]}]}"#));
        let voices = rt().block_on(rest(&base).voices("")).unwrap();
        assert_eq!((voices[0].id.as_str(), voices[0].languages.clone()), ("Kirill", vec!["ru".to_string()]));
        assert!(done.join().unwrap().0.starts_with("GET /v1/tts-models HTTP/1.1"));
    }
}
