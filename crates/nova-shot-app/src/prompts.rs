// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the AI arrow asks with, and whom. The prompt chosen and the
//! user's own are the editor's (`ai-arrow.json` next to the compositor's
//! settings); the subscription and model are Settings → Помощник's
//! (`settings.json`, only read here).

use nova_agent::Provider;
use nova_shot::ai::{OWN, PRESETS};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The prompt chosen: an index into [`PRESETS`], or past them the user's own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prompts {
    pub preset: usize,
    pub own: String,
}

impl Default for Prompts {
    fn default() -> Self {
        Self { preset: 0, own: PRESETS[0].prompt.to_owned() }
    }
}

impl Prompts {
    pub fn path() -> PathBuf {
        nova_app::look::settings_path().with_file_name("ai-arrow.json")
    }

    pub fn load_from(path: &Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save_to(&self, path: &Path) {
        let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(path, serde_json::to_string_pretty(self).unwrap_or_default()));
        if let Err(err) = written {
            tracing::warn!(%err, path = %path.display(), "cannot save the AI arrow's prompt");
        }
    }

    /// The user's own prompt is the one chosen.
    pub fn own_chosen(&self) -> bool {
        self.preset >= PRESETS.len()
    }

    pub fn name(&self) -> &str {
        PRESETS.get(self.preset).map_or(OWN, |p| p.name)
    }

    /// The text to ask with; an empty own prompt falls back to the first.
    pub fn prompt(&self) -> &str {
        match PRESETS.get(self.preset) {
            Some(p) => p.prompt,
            None if self.own.trim().is_empty() => PRESETS[0].prompt,
            None => &self.own,
        }
    }

    /// Choose prompt `i` (past the presets: the own one); whether that is
    /// another one than before.
    pub fn choose(&mut self, i: usize) -> bool {
        let i = i.min(PRESETS.len());
        let other = self.preset.min(PRESETS.len()) != i;
        self.preset = i;
        other
    }
}

/// Whom the AI arrow asks: the subscription and model of new chats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agent {
    pub provider: Provider,
    pub model: Option<String>,
    /// The CLI to run instead of the one found (tests).
    pub program: Option<PathBuf>,
}

/// From the compositor's `settings.json` text, as Помощник reads it.
pub fn agent(settings: &str) -> Agent {
    let nova_agent::roles::Choice { provider, model } = nova_agent::roles::Choice::parse(settings);
    Agent { provider, model, program: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompts_are_chosen_and_kept() {
        let mut p = Prompts::default();
        assert_eq!(p.prompt(), PRESETS[0].prompt);
        assert!(p.choose(1));
        assert_eq!(p.name(), PRESETS[1].name);
        assert!(!p.choose(1), "the same one again");
        assert!(p.choose(99));
        assert!(p.own_chosen() && p.name() == OWN);
        p.own = "  ".into();
        assert_eq!(p.prompt(), PRESETS[0].prompt, "an empty own prompt is not sent");
        p.own = "Найди опечатки".into();
        assert_eq!(p.prompt(), "Найди опечатки");
        p.choose(0);
        assert_eq!(p.preset, 0);
        let path = std::env::temp_dir().join(format!("nova-ai-arrow-{}.json", std::process::id()));
        p.save_to(&path);
        assert_eq!(Prompts::load_from(&path), p);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(Prompts::load_from(Path::new("/nonexistent/x.json")), Prompts::default());
    }

    #[test]
    fn the_agent_is_settings_choice() {
        assert_eq!(agent(""), Agent { provider: Provider::CLAUDE, model: None, program: None });
        assert_eq!(agent(r#"{"assistant":1,"codex_model":"gpt-5","claude_model":"opus"}"#), Agent { provider: Provider::CODEX, model: Some("gpt-5".into()), program: None });
        assert_eq!(agent(r#"{"assistant":0,"claude_model":""}"#).model, None);
    }
}
