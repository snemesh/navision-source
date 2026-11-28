// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The windows of models as they were told, kept for the next start and
//! for Settings: a CLI tells its model's window with a turn's tokens
//! (`Event::Context`), a model server what it holds ([`super::server`]).
//! The service writes them to `windows.json` beside the sessions (on its
//! writer thread), Settings reads them where it lists the models. A model
//! not in the file is not known: no table in the code stands in for it.

use super::{Model, Source};
use crate::Provider;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

/// The file in the sessions' folder.
pub const FILE: &str = "windows.json";
/// Models kept at most: a user has a few dozen; past this the oldest told go.
const MOST: usize = 200;

/// The models' windows by [`key`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Learned {
    #[serde(default)]
    models: BTreeMap<String, Kept>,
    /// The order they were last told in, for keeping at most [`MOST`].
    #[serde(default)]
    told: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    #[serde(flatten)]
    model: Model,
    #[serde(default)]
    at: u64,
}

/// Whose window: a CLI's model by the name the session runs it under (none:
/// the CLI's default), or a profile's model by the profile.
pub fn key(provider: Provider, model: Option<&str>, profile: Option<&str>) -> String {
    match profile {
        Some(p) => format!("profile:{p}"),
        None => format!("{}:{}", provider.as_str(), model.filter(|m| !m.is_empty()).unwrap_or("default")),
    }
}

impl Learned {
    /// The file at `path`; none or one that does not read is empty.
    pub fn read(path: &Path) -> Learned {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn get(&self, key: &str) -> Option<Model> {
        self.models.get(key).map(|k| k.model)
    }

    /// Keep `model` for `key`; whether anything changed (so the file is written).
    pub fn learn(&mut self, key: &str, model: Model) -> bool {
        if self.get(key) == Some(model) {
            return false;
        }
        self.told += 1;
        self.models.insert(key.to_string(), Kept { model, at: self.told });
        while self.models.len() > MOST {
            let Some(oldest) = self.models.iter().min_by_key(|(_, k)| k.at).map(|(k, _)| k.clone()) else { break };
            self.models.remove(&oldest);
        }
        true
    }

    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).unwrap_or_default()
    }
}

/// The window Codex's own list of models gives `model` (its
/// `models_cache.json`: `context_window` and the share of it Codex uses,
/// `effective_context_window_percent` — what its app-server tells as
/// `modelContextWindow`: 500 000 at 95 % is 475 000).
pub fn codex_listed(cache: &str, model: &str) -> Option<u64> {
    let v: serde_json::Value = serde_json::from_str(cache).ok()?;
    let models = v["models"].as_array()?;
    let m = models.iter().find(|m| m["slug"].as_str() == Some(model))?;
    let window = m["context_window"].as_u64().filter(|&w| w > 0)?;
    let percent = m["effective_context_window_percent"].as_u64().filter(|p| (1..=100).contains(p)).unwrap_or(100);
    Some(window * percent / 100)
}

/// A model's window Settings shows: what was told, else what its CLI lists.
pub fn shown(learned: &Learned, key: &str, listed: Option<u64>) -> Option<Model> {
    learned.get(key).or(listed.map(|tokens| Model { tokens, from: Source::Listed }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_told_is_kept_by_its_key_and_the_oldest_go_past_the_most() {
        let mut l = Learned::default();
        let k = key(Provider::CLAUDE, Some("opus[1m]"), None);
        assert_eq!(k, "claude:opus[1m]");
        assert_eq!(key(Provider::CODEX, None, None), "codex:default");
        assert_eq!(key(Provider::CODEX, Some("m"), Some("demo-ai")), "profile:demo-ai");
        let m = Model { tokens: 1_000_000, from: Source::Cli };
        assert!(l.learn(&k, m) && !l.learn(&k, m), "the same again writes nothing");
        let back: Learned = serde_json::from_slice(&l.to_json()).unwrap();
        assert_eq!(back.get(&k), Some(m));
        for i in 0..MOST + 5 {
            l.learn(&format!("codex:m{i}"), Model { tokens: 1, from: Source::Cli });
        }
        assert_eq!(l.models.len(), MOST);
        assert_eq!(l.get(&k), None, "the oldest told went first");
        assert_eq!(Learned::read(Path::new("/nonexistent/windows.json")), Learned::default());
    }

    #[test]
    fn codex_lists_its_models_window_as_its_app_server_tells_it() {
        let cache = r#"{"models":[{"slug":"gpt-6.1-sol","context_window":500000,"effective_context_window_percent":95},
            {"slug":"gpt-6-luna","context_window":272000}]}"#;
        assert_eq!(codex_listed(cache, "gpt-6.1-sol"), Some(475_000));
        assert_eq!(codex_listed(cache, "gpt-6-luna"), Some(272_000));
        assert_eq!(codex_listed(cache, "gpt-7"), None);
        assert_eq!(codex_listed("not json", "gpt-6-luna"), None);
        let l = Learned::default();
        assert_eq!(shown(&l, "codex:gpt-6-luna", Some(272_000)).map(|m| m.from), Some(Source::Listed));
    }
}
