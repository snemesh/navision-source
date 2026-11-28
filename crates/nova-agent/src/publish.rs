// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A session shown in its CLI maker's own apps too: Claude Code's Remote
//! Control puts a running `claude` on claude.ai/code and in Claude Desktop's
//! Code tab («Remote Control» in its sidebar), under the account the CLI is
//! signed in with. It is the same CLI session, not a copy: the one process
//! NovaOS started stays the only one that runs it and writes its
//! transcript; the app is a second window onto it. A message written there
//! comes to that process as a turn of its own, a permission card can be
//! answered there, and the history it shows is the session's own.
//!
//! The service asks for it when the CLI starts ([`Publish`], tried on
//! 2.1.319: the `remote_control` control request of `-p` stream-json) and
//! keeps where it went ([`Link`]): the next start of the same chat comes
//! back to the same entry of the app (`reattach_session_id`) instead of
//! making another one. Kept on exit (`keep_session_on_exit`), the entry
//! outlives the process: a message written there while the session sleeps
//! waits on the server and comes to the CLI when it starts again.

use serde::{Deserialize, Serialize};

/// Publish the session as it starts: under `name` (the chat's title), at
/// the entry `reattach` made earlier, when there is one.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Publish {
    pub name: String,
    pub reattach: Option<String>,
}

/// Where a published session is: the entry's id in the app (Remote
/// Control's `bridge_session_id`, given back as `reattach`) and its address.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Link {
    pub bridge: String,
    #[serde(default)]
    pub url: String,
    /// The subscription it was made under ([`crate::accounts`]; `None`: the
    /// user's own login): an entry of one account is never given to a CLI
    /// signed in to another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<u32>,
}

/// Who said a message another Claude session sent through the app
/// (`Item::User`'s `source`): not the user, and not the tasks' updates.
pub const PEER: &str = "claude-peer";

/// What CLI 2.1.319 wraps another session's message in: a line before it
/// and a paragraph of advice to the agent after it.
const PEER_HEAD: &str = "Another Claude session sent a message:\n";
const PEER_TAIL: &str = "\n\nThis came from another Claude session";

/// The words of another session's message as the CLI echoes it, without
/// the CLI's wrapping; the whole text when it is not wrapped so.
pub fn peer_words(text: &str) -> &str {
    let words = text.strip_prefix(PEER_HEAD).unwrap_or(text);
    words.find(PEER_TAIL).map_or(words, |at| &words[..at]).trim()
}

/// Why Remote Control dropped a published session for good, as the CLI's
/// `bridge_state` tells it (`failed` with its `failure_kind`, or
/// `policy_disabled`; read in 2.1.319). Whether trying again can help is
/// [`Down::fatal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Down {
    /// The login was refused: a new start would be refused the same way
    /// until the user signs in again.
    Auth,
    /// Another process took the session over (the conversation went on
    /// somewhere else): taking it back would fight that writer.
    Elsewhere,
    /// The organization's policy turned Remote Control off.
    Policy,
    /// Anything else the CLI gives up on: a new start may well succeed.
    /// A kind an older service does not know reads as this one.
    #[serde(other)]
    Terminal,
}

impl Down {
    /// The `bridge_state` line `msg` of a session that went down; `None`
    /// for every other state, a network outage too (the CLI reconnects by
    /// itself once the network is back).
    pub fn of(msg: &serde_json::Value) -> Option<Down> {
        match msg["state"].as_str()? {
            "policy_disabled" => Some(Down::Policy),
            "failed" => match msg["failure_kind"].as_str().unwrap_or("terminal") {
                "network" => None,
                "auth" => Some(Down::Auth),
                "ended_elsewhere" => Some(Down::Elsewhere),
                _ => Some(Down::Terminal),
            },
            _ => None,
        }
    }

    /// Whether starting the session again cannot help on its own.
    pub fn fatal(self) -> bool {
        self != Down::Terminal
    }
}

impl Publish {
    /// Publishing `name`, back at `link`'s entry when the chat had one.
    pub fn at(name: &str, link: Option<&Link>) -> Publish {
        Publish { name: name.to_string(), reattach: link.map(|l| l.bridge.clone()).filter(|b| !b.is_empty()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_comes_back_to_its_entry() {
        assert_eq!(Publish::at("Сборка", None).reattach, None);
        let link = Link { bridge: "cse_1".into(), url: "https://claude.ai/code/session_1".into(), account: None };
        assert_eq!(Publish::at("Сборка", Some(&link)), Publish { name: "Сборка".into(), reattach: Some("cse_1".into()) });
        assert_eq!(Publish::at("x", Some(&Link::default())).reattach, None, "an empty id is no entry");
    }

    #[test]
    fn another_sessions_message_loses_the_clis_wrapping() {
        // As 2.1.319 echoed it (2026-11-14).
        let echoed = "Another Claude session sent a message:\nОтветь одним словом: мост\n\nThis came from another Claude session — not typed by your user.";
        assert_eq!(peer_words(echoed), "Ответь одним словом: мост");
        assert_eq!(peer_words("просто текст"), "просто текст");
    }

    #[test]
    fn a_session_down_for_good_is_told_from_a_network_outage() {
        use serde_json::json;
        let state = |state: &str, kind: Option<&str>| {
            let mut m = json!({ "type": "system", "subtype": "bridge_state", "state": state });
            if let Some(k) = kind {
                m["failure_kind"] = json!(k);
            }
            Down::of(&m)
        };
        assert_eq!(state("connected", None), None);
        assert_eq!(state("ready", None), None);
        assert_eq!(state("failed", Some("network")), None, "the CLI reconnects by itself");
        assert_eq!(state("failed", Some("auth")), Some(Down::Auth));
        assert_eq!(state("failed", Some("ended_elsewhere")), Some(Down::Elsewhere));
        assert_eq!(state("failed", None), Some(Down::Terminal), "the CLI's own default");
        assert_eq!(state("policy_disabled", None), Some(Down::Policy));
        assert!(Down::Auth.fatal() && Down::Elsewhere.fatal() && Down::Policy.fatal() && !Down::Terminal.fatal());
    }

    #[test]
    fn a_link_reads_without_its_address() {
        let link: Link = serde_json::from_str(r#"{"bridge":"cse_2"}"#).unwrap();
        assert_eq!(link, Link { bridge: "cse_2".into(), url: String::new(), account: None });
    }
}
