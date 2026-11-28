// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The context window a chat works in (`docs/system-brain/compaction.md`,
//! «Предел контекста»): the least of its model's own window — as its CLI
//! told it, its CLI's metadata or the model server said ([`known`],
//! [`server`]) — and the user's limit in Settings ([`Prefs`]). The limit
//! never widens a model: a window nobody told is «как у модели» for a
//! subscription, and a cautious [`UNTOLD_SERVER`] for the user's own
//! server, whose model may hold far less than any limit.
//!
//! Pure: the service and Settings read the sources around it.

pub mod known;
pub mod server;

use serde::{Deserialize, Serialize};

/// The limits Settings offers besides «как у модели».
pub const PRESETS: [u64; 4] = [200_000, 400_000, 600_000, 800_000];

/// The windows Settings offers to set by hand for a model server that told
/// none: what local servers commonly run with.
pub const SERVER_PRESETS: [u64; 5] = [32_768, 65_536, 131_072, 200_000, 262_144];

/// The window of a model on the user's own server that told none, and the
/// user set none for it. Why this much: an agent's CLI does not run in
/// less at all (its instructions and tools alone are 15–25 thousand
/// tokens), and it is what Ollama gives a model by default on a 24–48 GB
/// card (4 096 below that, which no agent works in). A bigger guess
/// overflows a server that holds less: it cuts the start of the
/// conversation without a word. Guessing small costs only an earlier
/// compaction of the CLI's own, and the user can set the real window for
/// the profile.
pub const UNTOLD_SERVER: u64 = 32_768;

/// What Settings → Роли chose of the context ([`crate::roles::RoleModels::context`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// The most of a context a chat may fill, in tokens; `None`: as its
    /// model holds (the dispatcher's caps of [`crate::compact::policy`] decide).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    /// «Автосжатие» turned off for chats and tasks: only the dispatcher's
    /// conversations are compacted, as before. On by default, as an older
    /// file reads.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub auto_off: bool,
    /// The window of a profile's model as the user set it, by the profile's
    /// name: for a server that tells none, or to hold less than it says.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub servers: std::collections::BTreeMap<String, u64>,
}

impl Prefs {
    pub fn is_default(&self) -> bool {
        *self == Prefs::default()
    }
}

/// Where a model's window is known from.
// serde: closed — only in windows.json, the service's own file: one a newer build wrote that does not read is read as empty
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Its CLI told it with a turn's tokens (`Event::Context`).
    Cli,
    /// Its CLI's own list of models (Codex's metadata, Claude's `[1m]`).
    Listed,
    /// The model server said what it holds (`/props`, `/api/ps`, …).
    Server,
    /// The user set it for the profile.
    User,
}

/// A model's own window and where it is known from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    pub tokens: u64,
    pub from: Source,
}

/// The window a chat works in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub tokens: u64,
    /// The user's limit made it smaller than its model holds.
    pub limited: bool,
    /// The model's window is a guess ([`UNTOLD_SERVER`]).
    pub guessed: bool,
}

/// What a chat's CLI is told of its window ([`crate::Config::context`]);
/// each adapter turns it into its CLI's own settings, so that the CLI
/// compacts by itself within it if NovaOS has not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Told {
    /// The window it works in, when known ([`effective`]).
    pub window: Option<Window>,
    /// The user's limit.
    pub limit: Option<u64>,
    /// The model is on the user's own server: its window is the server's
    /// (or guessed), and the CLI does not know it by itself.
    pub own: bool,
}

impl Told {
    /// Whether the CLI is told a window other than its model's own: then
    /// what it tells back is not its model's (Codex tells the window it
    /// was given), and is not learned as the model's.
    pub fn overrides(&self) -> bool {
        self.own || self.window.is_some_and(|w| w.limited)
    }
}

/// The window a chat works in: the least of its `model`'s and the user's
/// `limit`. `own_server`: the model is on the user's own server, so a
/// window not known is [`UNTOLD_SERVER`], not the limit. `None`: a
/// subscription's model whose window is not known yet — «как у модели».
pub fn effective(model: Option<u64>, limit: Option<u64>, own_server: bool) -> Option<Window> {
    let (tokens, guessed) = match (model.filter(|&t| t > 0), own_server) {
        (Some(t), _) => (t, false),
        (None, true) => (UNTOLD_SERVER, true),
        (None, false) => return None,
    };
    let limit = limit.filter(|&l| l > 0);
    Some(match limit {
        Some(l) if l < tokens => Window { tokens: l, limited: true, guessed },
        _ => Window { tokens, limited: false, guessed },
    })
}

/// The window of a profile's model: what its server holds (`served`) and
/// what the user set for it (`set`), the least of them; `None`: neither.
pub fn of_server(served: Option<u64>, set: Option<u64>) -> Option<Model> {
    match (served.filter(|&t| t > 0), set.filter(|&t| t > 0)) {
        (Some(s), Some(u)) if u < s => Some(Model { tokens: u, from: Source::User }),
        (Some(s), _) => Some(Model { tokens: s, from: Source::Server }),
        (None, Some(u)) => Some(Model { tokens: u, from: Source::User }),
        (None, None) => None,
    }
}

/// Whether a preset `limit` is more than a model of `model` tokens holds:
/// Settings shows it as the model's, not as chosen.
pub fn beyond(limit: u64, model: Option<u64>) -> bool {
    model.is_some_and(|m| limit > m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_never_widens_a_model_and_a_model_of_two_hundred_keeps_its_own() {
        assert_eq!(effective(Some(1_000_000), Some(600_000), false), Some(Window { tokens: 600_000, limited: true, guessed: false }));
        assert_eq!(effective(Some(200_000), Some(600_000), false), Some(Window { tokens: 200_000, limited: false, guessed: false }));
        assert_eq!(effective(Some(1_000_000), None, false), Some(Window { tokens: 1_000_000, limited: false, guessed: false }));
        assert_eq!(effective(None, Some(600_000), false), None, "a subscription's model not told yet is as the model holds");
    }

    #[test]
    fn a_local_model_of_128k_with_a_limit_of_800k_works_in_128k() {
        let w = effective(Some(131_072), Some(800_000), true).unwrap();
        assert_eq!((w.tokens, w.limited, w.guessed), (131_072, false, false));
    }

    #[test]
    fn a_servers_window_is_the_least_of_what_it_holds_and_what_the_user_set() {
        assert_eq!(of_server(Some(131_072), None), Some(Model { tokens: 131_072, from: Source::Server }));
        assert_eq!(of_server(Some(131_072), Some(65_536)), Some(Model { tokens: 65_536, from: Source::User }));
        assert_eq!(of_server(Some(8_192), Some(65_536)).map(|m| m.tokens), Some(8_192), "what the server really holds");
        assert_eq!(of_server(None, Some(65_536)).map(|m| m.from), Some(Source::User));
        assert_eq!(of_server(None, None), None);
    }

    #[test]
    fn a_server_that_told_no_window_gets_the_cautious_one_not_the_limit() {
        let w = effective(None, Some(800_000), true).unwrap();
        assert_eq!((w.tokens, w.guessed), (UNTOLD_SERVER, true));
        assert_eq!(effective(None, Some(16_000), true).unwrap().tokens, 16_000, "a limit below the guess still holds");
    }

    #[test]
    fn a_cli_is_told_another_window_only_when_the_limit_or_a_server_decides() {
        let told = |window, own| Told { window, limit: Some(600_000), own };
        assert!(told(effective(Some(1_000_000), Some(600_000), false), false).overrides());
        assert!(!told(effective(Some(200_000), Some(600_000), false), false).overrides());
        assert!(told(effective(None, Some(600_000), true), true).overrides());
    }

    #[test]
    fn presets_beyond_the_model_are_known() {
        assert!(beyond(400_000, Some(200_000)) && !beyond(200_000, Some(200_000)) && !beyond(800_000, None));
    }

    #[test]
    fn prefs_read_from_an_older_file_and_write_only_what_was_chosen() {
        let bare: Prefs = serde_json::from_str("{}").unwrap();
        assert!(bare.is_default() && !bare.auto_off);
        let p = Prefs { limit: Some(600_000), ..Prefs::default() };
        assert_eq!(serde_json::to_string(&p).unwrap(), r#"{"limit":600000}"#);
    }
}
