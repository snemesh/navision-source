// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A message the user says while the agent works: it waits in the
//! session's queue until the turn is over ([`Follow::Queue`]), or goes into
//! the running turn as a steer ([`Follow::Steer`]), as T3 Code's «Queue» and
//! «Steer» (MIT, github.com/pingdotgg/t3code, `docs/user/composer.md`).
//!
//! The queue is the service's: it is kept in the session's description
//! ([`crate::wire::SessionInfo::queued`]), so it outlives the window and a
//! restart of the service, and every window shows the same one. A queued
//! message goes, one per turn, when a turn ends well; a turn stopped
//! («Стоп»), failed or cut short by the service's restart holds the queue
//! ([`crate::wire::SessionInfo::queue_held`]) until the user goes on.
//!
//! A steer is the CLI's own: Claude Code takes a user message with
//! `priority: "next"` at its next step (after the running tool) and Codex a
//! `turn/steer` ([`crate::Protocol::steer`]). A CLI that cannot
//! ([`crate::providers::CliAdapter::steers`]) gets the message queued.

use serde::{Deserialize, Serialize};

/// What becomes of a message said while the agent works. With the agent at
/// rest every message goes at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Follow {
    /// Into the session's queue: it goes once the turn is over.
    Queue,
    /// Into the running turn, where the CLI can take it; else queued.
    Steer,
    /// Straight to the CLI, which does with it what it does (an older
    /// window, `nova-ctl`, the dispatcher's tools; a word this build does
    /// not know reads as this).
    #[default]
    #[serde(other)]
    Direct,
}

impl Follow {
    pub fn is_direct(&self) -> bool {
        *self == Follow::Direct
    }
}

/// Server-owned identity of a phone delivery; never inferred from its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delivery {
    pub device_id: String,
    pub client_msg_id: String,
}

/// A message waiting in a session's queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queued {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery: Option<Delivery>,
    /// Its number in the session, for editing and removing it.
    pub n: u64,
    pub text: String,
    /// The service's copies of its files.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
    /// A side answer brought back with it ([`crate::aside`]): it goes with
    /// this message, whenever that is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aside: Option<crate::aside::Carried>,
    /// The reaction it is ([`crate::reaction`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reaction: Option<crate::reaction::Reaction>,
}

/// What the user does with a queued message ([`crate::wire::Request::Queued`]).
// serde: closed — a request: the service answers one it does not know with an error the window shows
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum QueueAction {
    /// Its text from now on; its files stay.
    Edit { text: String },
    Remove,
    /// Out of the queue now: into the running turn as a steer, or as the
    /// next message when the agent rests.
    Now,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_follow_is_direct_and_queued_reads_back() {
        assert_eq!(serde_json::from_str::<Follow>(r#""steer""#).unwrap(), Follow::Steer);
        assert_eq!(serde_json::from_str::<Follow>(r#""later_maybe""#).unwrap(), Follow::Direct);
        let q = Queued { delivery: None,
            n: 2, text: "и тесты".into(), attachments: vec![], aside: None, reaction: None };
        let line = serde_json::to_string(&q).unwrap();
        assert!(!line.contains("attachments"));
        assert_eq!(serde_json::from_str::<Queued>(&line).unwrap(), q);
        let edit = QueueAction::Edit { text: "x".into() };
        assert_eq!(serde_json::to_string(&edit).unwrap(), r#"{"do":"edit","text":"x"}"#);
        assert_eq!(serde_json::from_str::<QueueAction>(r#"{"do":"now"}"#).unwrap(), QueueAction::Now);
    }
}
