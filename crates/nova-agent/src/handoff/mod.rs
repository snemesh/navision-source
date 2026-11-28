// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A chat going on with another agent CLI (`docs/system-brain/switch-agent.md`):
//! the chat is the service's journal, and each CLI session in it covers a
//! stretch of that journal. When the next turn runs on another CLI, the
//! new agent is given a selection of the conversation it did not see
//! ([`Handed`] says how much), and the whole of it as a file.
//!
//! The pure core: journal entries → [`parts`] → a [`select`]ion within a
//! budget → the [`text`] the new agent reads. The service reads and writes
//! the files around it.

pub mod parts;
pub mod select;
pub mod text;

use crate::Provider;
use serde::{Deserialize, Serialize};

/// Bytes of the conversation a handoff gives when the new agent's window
/// is not known (a model on the user's own server may have a small one):
/// about 4 000 tokens, since a byte is a token at most.
pub const BUDGET: usize = 16_000;
/// The most it gives however large the window: the first turn after a
/// switch should not cost a whole window's input.
pub const BUDGET_MOST: usize = 64_000;

/// The budget for a model of `window` tokens: a quarter of it, between
/// [`BUDGET`] and [`BUDGET_MOST`].
pub fn budget(window: Option<u64>) -> usize {
    window.map_or(BUDGET, |w| usize::try_from(w / 4).unwrap_or(BUDGET_MOST).clamp(BUDGET, BUDGET_MOST))
}

/// A stretch of the chat that a CLI session other than the current one
/// had ([`crate::wire::SessionInfo::legs`]): coming back to that CLI goes
/// on with its session and tells it only what came after `seen`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leg {
    pub provider: Provider,
    /// Its CLI's session id (`--resume`, `thread/resume`).
    pub session: String,
    /// The last seq of the journal it knows.
    #[serde(default)]
    pub seen: u64,
}

/// A switch to another CLI under way ([`crate::wire::SessionInfo::handing`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handing {
    /// The CLI that had the chat.
    pub from: Provider,
    /// `None`: its agent may still be finishing a turn, its session is the
    /// current one. `Some(seq)`: the sessions are swapped, and the new
    /// agent is told what came after `seq` with its first message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// The same CLI, its session lost (the CLI had no conversation to
    /// resume, [`crate::Event::Lost`]): a new session hears the chat.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lost: bool,
    /// The first seq the new agent is not told of as background: the
    /// messages the lost session never heard, said to the new one again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
    /// The same CLI in a new session because NovaOS compacted the
    /// conversation ([`crate::compact`]): the digest it hears.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compacted: Option<u32>,
}

impl Handing {
    /// A switch from `from`, its agent maybe still at work.
    pub fn from(from: Provider) -> Handing {
        Handing { from, after: None, lost: false, until: None, compacted: None }
    }
}

/// The rules file a CLI reads by itself in the project's folder.
pub fn own_rules(provider: Provider) -> &'static str {
    if provider == Provider::CLAUDE { "CLAUDE.md" } else { "AGENTS.md" }
}

/// The rules files to look for when the project lacks `provider`'s own:
/// the other CLIs' ones.
pub fn foreign_rules(provider: Provider) -> &'static [&'static str] {
    if provider == Provider::CLAUDE { &["AGENTS.md"] } else { &["CLAUDE.md"] }
}

/// What the journal keeps of a handoff ([`crate::wire::Item::Handoff`]):
/// who had the chat, who has it now, and what of the conversation the new
/// agent was given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handed {
    /// The CLI that had the chat until now.
    pub from: Provider,
    /// The CLI that has it from here on.
    pub to: Provider,
    /// The LLM profile the new agent runs on; `None`: its subscription.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Parts of the conversation (messages, answers, commands) given whole.
    #[serde(default)]
    pub kept: u32,
    /// All parts it did not see.
    #[serde(default)]
    pub total: u32,
    /// The whole conversation it did not see, as a file it can read;
    /// `None`: none was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The same CLI in a new session: the old one was lost ([`Handing::lost`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lost: bool,
    /// The same CLI in a new session that hears digest N of the
    /// conversation NovaOS compacted ([`Handing::compacted`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compacted: Option<u32>,
}

impl Handed {
    /// Who has the chat now, for people: the profile's name, else the CLI's.
    pub fn to_name(&self) -> String {
        self.profile.clone().unwrap_or_else(|| self.to.label().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handoff_reads_back_and_names_who_has_the_chat() {
        let h = Handed { from: Provider::CLAUDE, to: Provider::CODEX, profile: None, kept: 14, total: 30, file: Some("/s/7/files/handoff-1.md".into()), lost: false, compacted: None };
        let line = serde_json::to_string(&h).unwrap();
        assert_eq!(serde_json::from_str::<Handed>(&line).unwrap(), h);
        assert_eq!(h.to_name(), "Codex");
        let on_server = Handed { profile: Some("Local agent".into()), ..h };
        assert_eq!(on_server.to_name(), "Local agent");
        let bare: Handed = serde_json::from_str(r#"{"from":"claude","to":"codex"}"#).unwrap();
        assert_eq!((bare.kept, bare.total, bare.file, bare.lost), (0, 0, None, false), "a short record from a newer service reads");
        assert!(!line.contains("lost"), "an older window reads it as before");
    }

    #[test]
    fn the_budget_is_a_quarter_of_the_window_within_its_bounds() {
        assert_eq!(budget(None), BUDGET);
        assert_eq!(budget(Some(8_000)), BUDGET, "a small window still gets the least");
        assert_eq!(budget(Some(200_000)), 50_000);
        assert_eq!(budget(Some(1_000_000)), BUDGET_MOST);
        assert_eq!((own_rules(Provider::CODEX), foreign_rules(Provider::CODEX)), ("AGENTS.md", ["CLAUDE.md"].as_slice()));
    }
}
