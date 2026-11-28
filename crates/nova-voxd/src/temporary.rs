// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Temporary Soniox keys for a client that opens Soniox itself — the phone's direct talk
//! (docs/phone/b2-voice-direct.md): the stored key makes one single-use key with
//! `POST {API}/auth/temporary-api-key` (docs.soniox.com, «Create temporary API key»). The stored key never leaves
//! this process; neither key is logged, and Soniox's own words on a refusal are not either.
use crate::net::http::{self, Url};
use crate::speech::{provider::{KeySource, KeyringKey, KEY_WAIT}, soniox::API};
use nova_voice::{wire::{Secret, Usage}, Event, KeyOf};
use std::{sync::mpsc, time::{Duration, SystemTime, UNIX_EPOCH}};

/// One HTTP call to Soniox that should answer at once: a person waits for their phone to start listening or speaking,
/// and past this they are told and the phone may ask again. The keyring's own wait (a locked keyring asks for its
/// password) comes before and is bounded by [`KEY_WAIT`].
const WAIT: Duration = Duration::from_secs(20);
/// Soniox's bounds on the request.
const MAX_EXPIRES: u32 = 3600;
const MAX_SESSION: u32 = 18_000;
const MAX_REFERENCE: usize = 256;
const WHO: &str = "Soniox";

/// What the client asked for ([`nova_voice::wire::Request::TemporaryKey`]).
pub struct Ask { pub usage: Usage, pub expires_in: u32, pub max_session: u32, pub reference: String }

/// The request's body, within Soniox's bounds.
fn body(ask: &Ask) -> Result<String, &'static str> {
    if !(1..=MAX_EXPIRES).contains(&ask.expires_in) || !(1..=MAX_SESSION).contains(&ask.max_session) || ask.reference.len() > MAX_REFERENCE {
        return Err("Запрос временного ключа вне пределов Soniox");
    }
    let usage = match ask.usage { Usage::TranscribeWebsocket => "transcribe_websocket", Usage::TtsRt => "tts_rt" };
    Ok(serde_json::json!({"usage_type": usage, "expires_in_seconds": ask.expires_in, "max_session_duration_seconds": ask.max_session,
        "client_reference_id": ask.reference, "single_use": true}).to_string())
}

/// The key Soniox made, from its answer.
fn key_of(body: &[u8]) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    value.get("api_key")?.as_str().map(str::trim).filter(|k| !k.is_empty() && k.is_ascii()).map(String::from)
}

fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

/// Makes the key with `stored` at `base`: `temporary_key`, or why not. Its expiry is counted from before the call, so
/// it is never later than Soniox's own.
async fn make(base: &str, stored: Option<String>, ask: &Ask) -> Result<Event, String> {
    let body = body(ask)?;
    let stored = stored.ok_or("Добавьте ключ Soniox в Настройках → «Голосовой ввод»")?;
    let url = Url::parse(base).map_err(|f| f.words(WHO))?.join("/auth/temporary-api-key");
    let asked_at = now();
    let answer = tokio::time::timeout(WAIT, http::call(&http::Request::json(&url, Some(&stored), &body))).await
        .map_err(|_| format!("Soniox не выдал временный ключ за {} секунд", WAIT.as_secs()))?
        .map_err(|f| f.words(WHO))?;
    if !answer.ok() { return Err(format!("Soniox не выдал временный ключ (ответ {})", answer.status)); }
    let key = key_of(&answer.body).ok_or("Soniox ответил без временного ключа")?;
    Ok(Event::TemporaryKey { key: Secret(key), expires_at: asked_at + u64::from(ask.expires_in) })
}

/// A temporary key from the stored Soniox key: `temporary_key` or `failed`.
pub fn issue(ask: Ask, events: mpsc::Sender<Event>) { issue_from(ask, events, KeyringKey(KeyOf::Soniox), KEY_WAIT) }

/// [`issue`] with the key from `keys`, waited for `key_wait` at most: a keyring that never answers (an unlock
/// dialog nobody sees, a hung gnome-keyring) is told as silent, not left without an answer (#2811).
fn issue_from(ask: Ask, events: mpsc::Sender<Event>, keys: impl KeySource + 'static, key_wait: Duration) {
    let failed = events.clone();
    crate::rt::spawn_or_fail(&failed, async move {
        let stored = tokio::time::timeout(key_wait, keys.key()).await;
        let result = match stored {
            Ok(Ok(stored)) => make(API, stored, &ask).await,
            Ok(Err(why)) => Err(why),
            Err(_) => Err(format!("{} за {} секунд", crate::keyring::KEYRING_SILENT, key_wait.as_secs())),
        };
        if let Err(why) = &result { tracing::warn!(%why, "vox: no temporary key"); }
        let _ = events.send(result.unwrap_or_else(Event::Failed));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::http::tests::{server, whole};

    fn ask(usage: Usage) -> Ask { Ask { usage, expires_in: 30, max_session: 120, reference: "lease:ab".into() } }
    fn run<T>(f: impl std::future::Future<Output = T>) -> T { tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f) }

    #[test]
    fn a_single_use_key_is_asked_with_the_stored_key_and_never_shown() {
        let answer = br#"{"api_key":"temp:MADE","expires_at":"2026-11-18T12:00:30.000Z"}"#;
        let (base, done) = server(whole("201 Created", "application/json", answer));
        let before = now();
        let event = run(make(&base, Some("stored-SECRET".into()), &ask(Usage::TtsRt))).unwrap();
        let (head, body) = done.join().unwrap();
        assert!(head.starts_with("POST /auth/temporary-api-key HTTP/1.1") && head.contains("Authorization: Bearer stored-SECRET"), "{head}");
        let sent: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(sent, serde_json::json!({"usage_type": "tts_rt", "expires_in_seconds": 30, "max_session_duration_seconds": 120,
            "client_reference_id": "lease:ab", "single_use": true}));
        let Event::TemporaryKey { key, expires_at } = &event else { panic!("{event:?}") };
        assert_eq!(key.0, "temp:MADE");
        assert!((before + 30..=now() + 30).contains(expires_at));
        assert!(!format!("{event:?}").contains("MADE"), "the key is never in Debug");
    }

    /// A keyring that never answers.
    struct Silent;
    impl KeySource for Silent {
        fn key(&self) -> crate::speech::provider::Pending<'_, Option<String>> { Box::pin(std::future::pending()) }
    }

    #[test]
    fn a_silent_keyring_is_answered_with_why() {
        let (tx, rx) = mpsc::channel();
        issue_from(ask(Usage::TranscribeWebsocket), tx, Silent, Duration::from_millis(50));
        // A guard against a hang, not the behaviour's deadline: the wait above is 50 ms.
        let got = rx.recv_timeout(Duration::from_secs(30));
        assert!(matches!(&got, Ok(Event::Failed(why)) if why.starts_with(crate::keyring::KEYRING_SILENT)), "{got:?}");
    }

    #[test]
    fn a_refusal_a_missing_key_and_bad_bounds_say_why_without_the_providers_words() {
        let (base, done) = server(whole("401 Unauthorized", "application/json", br#"{"message":"secret detail"}"#));
        let why = run(make(&base, Some("k".into()), &ask(Usage::TranscribeWebsocket))).unwrap_err();
        done.join().unwrap();
        assert!(why.contains("401") && !why.contains("secret detail"), "{why}");
        assert!(run(make("http://127.0.0.1:9", None, &ask(Usage::TtsRt))).unwrap_err().contains("Добавьте ключ Soniox"));
        let mut long = ask(Usage::TtsRt);
        long.expires_in = MAX_EXPIRES + 1;
        assert!(body(&long).is_err());
        assert_eq!(key_of(br#"{"api_key":""}"#), None);
    }
}
