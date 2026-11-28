// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a connector's program says while the person connects, and what the
//! window answers — for Telegram, `tg connect --json` of demo-knowledge
//! (`telegram/src/tg/connect.py`): JSON lines both ways. Pure, so the
//! steps are tested without the program; unknown events and fields are
//! skipped (a newer `tg` must not break an older window).
//!
//! Secrets the window sends (the app key, a login code, the cloud
//! password) are written only on the program's stdin: [`Answer`]'s `Debug`
//! hides them, so no log or panic message carries one.

use serde_json::{json, Value};

/// Where the person is in connecting, as the program says it.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// This computer has no app key yet: the program gets its own from its
    /// server once the person signs in there in the browser (`url`, which
    /// the program opened; `at`: the server's name).
    SignIn { url: String, at: String },
    /// The server gave no app key: Telegram's api_id and api_hash by hand.
    AppKeys,
    /// A QR code to scan with the phone; a new one replaces the one before.
    Qr { url: String, modules: Vec<Vec<bool>> },
    Phone,
    Code { phone: String },
    /// The account's cloud password, with its hint.
    Password { hint: String },
    /// What was given is wrong (`field`): said, and the same step asked again.
    Wrong { field: String, message: String },
    Done(Account),
    /// It ended without connecting: why.
    Failed(String),
}

pub use nova_agent::telegram::{status, Account, Status};


/// A line of the program; `None` for one this window does not know.
pub fn read(line: &str) -> Option<Step> {
    let v: Value = serde_json::from_str(line).ok()?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    Some(match v.get("event")?.as_str()? {
        "sign_in" => Step::SignIn { url: s("url"), at: s("where") },
        "need_app_keys" => Step::AppKeys,
        "qr" => Step::Qr { url: s("url"), modules: modules(v.get("rows")?)? },
        "need_phone" => Step::Phone,
        "need_code" => Step::Code { phone: s("phone") },
        "need_password" => Step::Password { hint: s("hint") },
        "wrong" => Step::Wrong { field: s("field"), message: s("message") },
        "done" => Step::Done(serde_json::from_value(v.clone()).ok()?),
        "error" => Step::Failed(s("message")),
        _ => return None,
    })
}

/// The QR code's rows of "0" and "1" as dark modules; `None` unless square.
fn modules(rows: &Value) -> Option<Vec<Vec<bool>>> {
    let rows: Vec<Vec<bool>> = rows.as_array()?.iter().map(|r| r.as_str().map(|r| r.chars().map(|c| c == '1').collect())).collect::<Option<_>>()?;
    (!rows.is_empty() && rows.iter().all(|r| r.len() == rows.len())).then_some(rows)
}

/// A way to sign in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Qr,
    Phone,
    /// The app key typed by hand, instead of the sign-in to the program's server.
    Manual,
}

/// What the window answers.
#[derive(Clone, PartialEq, Eq)]
pub enum Answer {
    AppKeys { api_id: String, api_hash: String },
    Use(Way),
    Phone(String),
    Code(String),
    Password(String),
    Cancel,
}

impl Answer {
    /// The line for the program's stdin.
    pub fn line(&self) -> String {
        let v = match self {
            Answer::AppKeys { api_id, api_hash } => json!({ "app_keys": { "api_id": api_id.trim(), "api_hash": api_hash.trim() } }),
            Answer::Use(Way::Qr) => json!({ "use": "qr" }),
            Answer::Use(Way::Phone) => json!({ "use": "phone" }),
            Answer::Use(Way::Manual) => json!({ "use": "manual" }),
            Answer::Phone(p) => json!({ "phone": p.trim() }),
            Answer::Code(c) => json!({ "code": c.trim() }),
            Answer::Password(p) => json!({ "password": p }),
            Answer::Cancel => json!({ "cancel": true }),
        };
        format!("{v}\n")
    }
}

impl std::fmt::Debug for Answer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Answer::AppKeys { .. } => "AppKeys(…)",
            Answer::Use(Way::Qr) => "Use(Qr)",
            Answer::Use(Way::Phone) => "Use(Phone)",
            Answer::Use(Way::Manual) => "Use(Manual)",
            Answer::Phone(_) => "Phone(…)",
            Answer::Code(_) => "Code(…)",
            Answer::Password(_) => "Password(…)",
            Answer::Cancel => "Cancel",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_programs_lines_are_steps() {
        assert_eq!(read(r#"{"event":"need_app_keys"}"#), Some(Step::AppKeys));
        let sign = read(r#"{"event":"sign_in","url":"https://admin.example.org/oauth/authorize?x=1","where":"kb.example.org"}"#);
        assert_eq!(sign, Some(Step::SignIn { url: "https://admin.example.org/oauth/authorize?x=1".into(), at: "kb.example.org".into() }));
        assert_eq!(Answer::Use(Way::Manual).line(), "{\"use\":\"manual\"}\n");
        let qr = read(r#"{"event":"qr","url":"tg://login?token=x","rows":["101","010","111"],"expires":1}"#).unwrap();
        assert_eq!(qr, Step::Qr { url: "tg://login?token=x".into(), modules: vec![vec![true, false, true], vec![false, true, false], vec![true; 3]] });
        assert_eq!(read(r#"{"event":"qr","url":"u","rows":["10","1"]}"#), None, "not square: not drawn");
        assert_eq!(read(r#"{"event":"need_password","hint":"кот"}"#), Some(Step::Password { hint: "кот".into() }));
        assert_eq!(read(r#"{"event":"wrong","field":"password","message":"неверный пароль"}"#), Some(Step::Wrong { field: "password".into(), message: "неверный пароль".into() }));
        let done = read(r#"{"event":"done","name":"владелец","username":"demo","device":"demo-telegram · build-node","new":1}"#).unwrap();
        assert_eq!(done, Step::Done(Account { name: "владелец".into(), username: "demo".into(), device: "demo-telegram · build-node".into() }));
        assert_eq!(read(r#"{"event":"error","message":"нет secret-tool"}"#), Some(Step::Failed("нет secret-tool".into())));
        assert_eq!(read(r#"{"event":"later_kind"}"#), None, "a newer event is skipped");
        assert_eq!(read("not json"), None);
    }

    #[test]
    fn answers_are_lines_and_their_secrets_never_debug_print() {
        let keys = Answer::AppKeys { api_id: " 123 ".into(), api_hash: "ab".repeat(16) };
        let v: Value = serde_json::from_str(keys.line().trim()).unwrap();
        assert_eq!(v, json!({ "app_keys": { "api_id": "123", "api_hash": "ab".repeat(16) } }));
        assert!(keys.line().ends_with('\n'));
        let pw = Answer::Password(" with spaces ".into());
        assert_eq!(serde_json::from_str::<Value>(pw.line().trim()).unwrap()["password"], " with spaces ", "a password is sent as typed");
        for a in [keys, pw, Answer::Code("12345".into()), Answer::Phone("+420777".into())] {
            let shown = format!("{a:?}");
            assert!(!shown.contains("abab") && !shown.contains("spaces") && !shown.contains("123") && !shown.contains("777"), "{shown}");
        }
        assert_eq!(Answer::Use(Way::Phone).line(), "{\"use\":\"phone\"}\n");
    }
}
