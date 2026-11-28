// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How each model server is doing, for the «Серверы моделей» page: the
//! length of its key in the keyring (the key itself is never shown) and
//! what «Проверить подключение» found ([`nova_agent::probe`]). A saved
//! server is looked at when the page opens; the form is checked with what
//! is typed in it, before it is saved. Runs on the page's job thread:
//! `secret-tool` and the server may both take a while.

use nova_agent::{
    probe::{self, Fetch, Probe},
    profiles::{tidy_key, Profile, Profiles},
    Endpoint, Secret,
};

/// How a server is doing, as last looked at.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Health {
    #[default]
    Unknown,
    Checking,
    Checked(Probe),
    /// It could not be asked (no such profile, the keyring did not answer).
    Failed(String),
}

impl Health {
    /// A short word for the list: works, or what is wrong.
    pub fn word(&self) -> (Option<bool>, String) {
        match self {
            Health::Unknown => (None, String::new()),
            Health::Checking => (None, crate::words::forms::checking().into()),
            Health::Checked(p) => (Some(p.ok()), p.word().into()),
            Health::Failed(_) => (Some(false), crate::words::forms::unchecked().into()),
        }
    }
}

/// A saved server as the page shows it: how long its key is and how it is doing.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Look {
    /// `None`: no key in the keyring; `Some(Err)`: the keyring did not say.
    pub key_len: Option<Result<Option<usize>, String>>,
    pub health: Health,
}

/// Look at saved servers `names`, one after another (a server may answer
/// one request at a time).
pub(super) fn look(profiles: &Profiles, names: &[String], fetch: &dyn Fetch) -> Vec<(String, Look)> {
    names
        .iter()
        .map(|name| {
            let key_len = Some(profiles.key_len(name));
            let health = match probe::saved(profiles, name, fetch) {
                Ok(p) => Health::Checked(p),
                Err(err) => Health::Failed(err),
            };
            (name.clone(), Look { key_len, health })
        })
        .collect()
}

/// Check the form's server: with the key typed in it, else the one saved
/// for `stored` (the profile being edited).
pub(super) fn check(profiles: &Profiles, profile: &Profile, key: Option<&str>, stored: Option<&str>, fetch: &dyn Fetch) -> Health {
    let key = match key.map(tidy_key).filter(|k| !k.is_empty()) {
        Some(k) => Some(k.to_string()),
        None => match stored {
            Some(name) => match profiles.endpoint(name) {
                Ok(e) => e.key.map(|k| k.expose().to_string()),
                Err(_) => None,
            },
            None => None,
        },
    };
    Health::Checked(probe::probe(&endpoint_of(profile, key), fetch))
}

fn endpoint_of(p: &Profile, key: Option<String>) -> Endpoint {
    Endpoint { window: p.window, kind: p.kind, base_url: p.base_url.clone(), model: p.model.clone(), key: key.map(Secret::new) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::{
        probe::Reply,
        profiles::{MemoryKeyring, Runner},
        ApiKind,
    };
    use std::{sync::Arc, time::Duration};

    /// A server that takes the key «good».
    struct Server;

    impl Fetch for Server {
        fn get(&self, _: &str, _: ApiKind, key: Option<&str>) -> Reply {
            let (status, body) = if key == Some("good") { (200, r#"{"data":[{"id":"m"}]}"#) } else { (401, "wrong key") };
            Reply { status: Some(status), body: body.into(), error: None, took: Duration::from_millis(3) }
        }
    }

    fn store(name: &str) -> (Profiles, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("nova-brain-check-{name}-{}", std::process::id()));
        (Profiles::new(dir.join("p.json"), Arc::new(MemoryKeyring::default())), dir)
    }

    fn profile(name: &str) -> Profile {
        Profile { aliases: Vec::new(), window: None, name: name.into(), kind: ApiKind::Anthropic, base_url: "http://lan:8080".into(), model: Some("m".into()), runner: Runner::default() }
    }

    #[test]
    fn saved_servers_say_how_long_their_key_is_and_whether_it_is_taken() {
        let (p, dir) = store("look");
        p.save(profile("ok"), Some("good"), None).unwrap();
        p.save(profile("short"), Some("test"), None).unwrap();
        let looks = look(&p, &["ok".into(), "short".into()], &Server);
        assert_eq!(looks[0].1.key_len, Some(Ok(Some(4))));
        assert_eq!(looks[0].1.health.word(), (Some(true), "Работает".into()));
        assert_eq!(looks[1].1.health.word(), (Some(false), "Ключ не принят".into()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_form_is_checked_with_the_key_typed_or_the_one_saved() {
        let (p, dir) = store("form");
        p.save(profile("a"), Some("good"), None).unwrap();
        let typed = check(&p, &profile("a"), Some("Bearer wrong"), Some("a"), &Server);
        assert_eq!(typed.word().1, "Ключ не принят");
        let kept = check(&p, &profile("a"), Some(" "), Some("a"), &Server);
        assert_eq!(kept.word().0, Some(true), "an empty field keeps the saved key");
        let pasted = check(&p, &profile("new"), Some("Bearer good\n"), None, &Server);
        assert_eq!(pasted.word().0, Some(true), "a key is tidied as it is when saved");
        let _ = std::fs::remove_dir_all(dir);
    }
}
