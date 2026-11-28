// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The network of the speech providers' REST APIs: an HTTP/1.1 client
//! ([`http`]), a multipart body for uploads ([`multipart`]), and what a
//! failure means for the user, in plain Russian ([`Fail::words`],
//! [`refusal`]). The WebSocket of Soniox's realtime voice is
//! `speech::soniox::conn`'s own.

pub mod http;
pub mod multipart;

/// Why a request did not go through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fail {
    /// Not an address this client takes.
    Address(String),
    /// No connection: no network, or the host does not answer.
    NoLink,
    /// The TLS handshake failed.
    Tls,
    /// The connection broke midway.
    Lost,
    /// The server stopped answering.
    Silent,
    /// Not HTTP, or a broken body.
    Broken,
    /// An answer too big to keep.
    TooBig,
    /// A status other than 2xx, and the start of its body (the
    /// provider's words: read, never logged).
    Status(u16, Vec<u8>),
}

impl Fail {
    /// What it means for the user, `who` being the provider («OpenAI»).
    pub fn words(&self, who: &str) -> String {
        match self {
            Fail::Address(address) => format!("Неверный адрес {who}: {address}"),
            Fail::NoLink => format!("Нет связи с {who}: проверьте сеть"),
            Fail::Tls => format!("Не удалось установить защищённое соединение с {who}: проверьте сеть и время"),
            Fail::Lost => format!("Связь с {who} прервалась: попробуйте ещё раз"),
            Fail::Silent => format!("{who} не ответил вовремя: попробуйте ещё раз"),
            Fail::Broken => format!("{who} прислал непонятный ответ"),
            Fail::TooBig => format!("{who} прислал слишком большой ответ"),
            Fail::Status(status, body) => refusal(who, *status, body),
        }
    }
}

/// What a refused request means, from its status and the provider's error
/// in the body (`error.type`/`error.code` of OpenAI, `error_type` of
/// Soniox): the key, the balance, the rate, the request itself.
pub fn refusal(who: &str, status: u16, body: &[u8]) -> String {
    let json: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    let field = |name: &str| json["error"][name].as_str().or(json[name].as_str()).unwrap_or("").to_string();
    let (kind, code) = (field("type"), field("code"));
    let soniox = json["error_type"].as_str().unwrap_or("");
    let quota = ["insufficient_quota", "credit_balance_exhausted", "organization_spend_limit_exceeded", "project_spend_limit_exceeded", "billing_hard_limit_reached"];
    match status {
        401 if code == "missing_scope" => format!("Ключ {who} не даёт доступа к речи: создайте ключ с правом на Audio"),
        401 | 403 => format!("{who} не принял ключ: проверьте, что он скопирован целиком и не отозван"),
        402 => format!("На счёте {who} закончились средства"),
        429 if quota.contains(&kind.as_str()) || quota.contains(&code.as_str()) => format!("Закончилась квота {who}: пополните счёт"),
        429 if soniox == "limit_exceeded" => format!("{who}: достигнут предел (голосов или запросов) — удалите лишнее или подождите"),
        429 => format!("{who} ограничил число запросов: попробуйте через минуту"),
        409 => "Голос с таким именем уже есть: выберите другое имя".to_string(),
        400 if soniox == "voice_audio_too_long" => format!("Запись длиннее, чем принимает {who}"),
        400 if soniox == "voice_invalid_audio" => format!("{who} не смог прочитать запись: нужен чистый голос одного человека"),
        400 | 422 => format!("{who} отклонил запрос: проверьте голос и модель"),
        404 => format!("{who} не нашёл голос или модель"),
        500..=599 => format!("{who} временно недоступен (HTTP {status}): попробуйте позже"),
        _ => format!("{who} ответил HTTP {status}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_say_what_is_wrong_in_plain_words() {
        assert!(refusal("OpenAI", 401, b"{}").contains("не принял ключ"));
        assert!(refusal("OpenAI", 401, br#"{"error":{"code":"missing_scope","type":"invalid_request_error"}}"#).contains("доступа к речи"));
        assert!(refusal("OpenAI", 429, br#"{"error":{"type":"insufficient_quota"}}"#).contains("квота"));
        assert!(refusal("OpenAI", 429, br#"{"error":{"code":"credit_balance_exhausted"}}"#).contains("квота"));
        assert!(refusal("OpenAI", 429, br#"{"error":{"type":"rate_limit_error","code":"slow_down"}}"#).contains("ограничил"));
        assert!(refusal("Soniox", 402, b"").contains("средства"));
        assert!(refusal("Soniox", 400, br#"{"error_type":"voice_audio_too_long"}"#).contains("длиннее"));
        assert!(refusal("Soniox", 400, br#"{"error_type":"voice_invalid_audio"}"#).contains("одного человека"));
        assert!(refusal("Soniox", 409, b"{}").contains("именем"));
        assert!(refusal("Grok", 503, b"").contains("503"));
        assert!(refusal("Grok", 418, b"").contains("418"));
        assert!(refusal("Grok", 401, b"secret words").contains("Grok") && !refusal("Grok", 401, b"secret words").contains("secret"), "the body is never shown");
    }

    #[test]
    fn failures_name_the_provider() {
        assert_eq!(Fail::NoLink.words("xAI"), "Нет связи с xAI: проверьте сеть");
        assert!(Fail::Status(401, Vec::new()).words("Soniox").starts_with("Soniox не принял ключ"));
        assert!(Fail::Silent.words("OpenAI").contains("не ответил"));
    }
}
