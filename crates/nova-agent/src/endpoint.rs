// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's own model server for a session (an LLM profile, [`crate::profiles`]):
//! its API, address, model and key, which the adapters turn into the
//! official CLI's environment and arguments. NovaOS still talks to no model
//! itself.
//!
//! The API decides the CLI: the adapter that serves it
//! ([`crate::providers::CliAdapter::api`]) — today an Anthropic-compatible
//! server runs under Claude Code, an OpenAI-compatible one under Codex. The
//! key only ever goes to the CLI's environment: never into arguments, logs
//! or `Debug` output ([`Secret`]).

use crate::words::labels as w;
use crate::Provider;
use serde::{Deserialize, Serialize};
use std::fmt;

/// The API a model server speaks.
// serde: closed — profiles.json of the user: an unknown kind fails the list loudly, and saving refuses rather than drop it
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiKind {
    /// Anthropic Messages API (LiteLLM, gateways, local servers): Claude Code.
    Anthropic,
    /// OpenAI Responses API (vLLM, Ollama, OpenRouter): Codex.
    #[serde(rename = "openai")]
    OpenAi,
}

impl ApiKind {
    pub const ALL: [ApiKind; 2] = [ApiKind::Anthropic, ApiKind::OpenAi];

    /// The CLI that runs a profile of this API ([`crate::providers::for_api`];
    /// the first adapter if none can).
    pub fn provider(self) -> Provider {
        crate::providers::for_api(self).unwrap_or_default()
    }

    pub fn label(self) -> &'static str {
        match self {
            ApiKind::Anthropic => w::anthropic(),
            ApiKind::OpenAi => w::openai(),
        }
    }

    /// The word for it on the command line (`nova-ctl … --kind`).
    pub fn word(self) -> &'static str {
        match self {
            ApiKind::Anthropic => "anthropic",
            ApiKind::OpenAi => "openai",
        }
    }

    pub fn from_word(word: &str) -> Option<ApiKind> {
        ApiKind::ALL.into_iter().find(|k| k.word() == word)
    }
}

/// A key that never shows: its `Debug` is dots, and it is not serialized.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(key: impl Into<String>) -> Self {
        Secret(key.into())
    }

    /// The key itself, for the CLI's environment only.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(•••)")
    }
}

/// Where a session's model lives instead of the CLI's subscription.
#[derive(Debug, Clone, PartialEq)]
pub struct Endpoint {
    pub kind: ApiKind,
    /// The server's address as the CLI wants it: Claude Code adds
    /// `/v1/messages` itself, Codex adds `/responses` (so its address
    /// usually ends in `/v1`).
    pub base_url: String,
    /// `None`: whatever the CLI asks for by default.
    pub model: Option<String>,
    pub key: Option<Secret>,
    /// The window its model holds as the user set it on the profile
    /// ([`crate::profiles::Profile::window`]); `None`: as the server says.
    pub window: Option<u64>,
}

/// The environment a CLI gets on top of its own: variables to set and
/// variables to take away.
#[derive(Debug, Default, PartialEq)]
pub struct Env {
    pub set: Vec<(String, String)>,
    pub remove: Vec<&'static str>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint(kind: ApiKind, key: Option<&str>) -> Endpoint {
        Endpoint { window: None, kind, base_url: "http://llm.local:4000".into(), model: Some("qwen3-coder".into()), key: key.map(Secret::new) }
    }

    #[test]
    fn the_key_never_shows_in_debug() {
        let text = format!("{:?}", endpoint(ApiKind::Anthropic, Some("sk-very-secret")));
        assert!(!text.contains("sk-very-secret") && text.contains("•••"), "{text}");
    }

    #[test]
    fn kinds_pick_the_cli_and_read_as_words() {
        assert_eq!((ApiKind::Anthropic.provider(), ApiKind::OpenAi.provider()), (Provider::CLAUDE, Provider::CODEX));
        assert_eq!(ApiKind::from_word("openai"), Some(ApiKind::OpenAi));
        assert_eq!(serde_json::to_string(&ApiKind::OpenAi).unwrap(), r#""openai""#);
        assert_eq!(ApiKind::from_word("gemini"), None);
    }
}
