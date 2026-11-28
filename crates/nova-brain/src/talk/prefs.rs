// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Разговор» remembers between windows: that its hint was seen. Kept in
//! `$XDG_CONFIG_HOME/nova/talk.json`; read once when the window starts,
//! written on a short thread of its own.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Prefs {
    /// The first-use hint was seen.
    pub hint_seen: bool,
}

/// Where they are kept.
pub fn prefs_path() -> PathBuf {
    nova_paths::xdg::nova_config("talk.json")
}

impl Prefs {
    /// As the file says; anything missing or unreadable is the default.
    pub fn parse(text: &str) -> Prefs {
        let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
        Prefs { hint_seen: v.get("hint_seen").and_then(Value::as_bool).unwrap_or(false) }
    }

    pub fn load(path: &Path) -> Prefs {
        std::fs::read_to_string(path).map(|t| Prefs::parse(&t)).unwrap_or_default()
    }

    pub fn text(&self) -> String {
        format!("{}\n", json!({ "hint_seen": self.hint_seen }))
    }

    /// Write them to `path` off the window's thread.
    pub fn store(&self, path: PathBuf) {
        let text = self.text();
        let spawned = std::thread::Builder::new().name("nova-brain-talk-prefs".into()).spawn(move || {
            if let Err(err) = nova_paths::file::write_atomic(&path, text.as_bytes()) {
                tracing::warn!(%err, path = %path.display(), "talk: cannot keep the choice");
            }
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "talk: cannot keep the choice");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hint_unseen_by_default_and_seen_kept() {
        assert_eq!(Prefs::parse(""), Prefs { hint_seen: false });
        // An older file's choice of whom to talk to is ignored.
        assert_eq!(Prefs::parse(r#"{"via":"chat","hint_seen":true,"later":1}"#), Prefs { hint_seen: true });
        let p = Prefs { hint_seen: true };
        assert_eq!(Prefs::parse(&p.text()), p);
        let dir = std::env::temp_dir().join(format!("nova-brain-talk-prefs-{}", std::process::id()));
        let path = dir.join("nova/talk.json");
        p.store(path.clone());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while Prefs::load(&path) != p {
            assert!(std::time::Instant::now() < deadline, "written");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
