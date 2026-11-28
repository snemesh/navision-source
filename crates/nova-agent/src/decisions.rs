// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The decisions that wait for the person now, as one list
//! ([`Request::Decisions`] → [`Message::Decisions`]): every open session
//! that waits for them, with where the wait comes from — a permission
//! card, a question card, or a turn that ended asking in words
//! ([`crate::asks`]).
//!
//! Why a list of its own: on 2026-11-14 chat 377 slept on «Влить его?» and
//! chat 374 on «Открыть PR?», and the dispatcher learned of both only when
//! the user asked and it read all 36 open chats one by one. What waits was
//! spread over each session's state; nothing told it as one answer.
//!
//! The service builds the list from its sessions (`nova-agentd`'s
//! `hub/decisions`), cut to what the asking door reaches. Nothing is kept
//! twice: a decision is there while its session waits, and gone when the
//! session is answered. One the user put off («Отложить») stays in the
//! list, marked with until when, and is not told again before then.
//!
//! [`Request::Decisions`]: crate::wire::Request::Decisions
//! [`Message::Decisions`]: crate::wire::Message::Decisions

use serde::{Deserialize, Serialize};

/// Where a wait comes from.
// serde: open — a newer service may name a source this build does not know
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// A card that asks to allow an action.
    Permission,
    /// A card with a question and its options (`AskUserQuestion`).
    Question,
    /// The turn ended asking in words; there is no card to answer.
    Words,
    #[serde(other)]
    Unknown,
}

/// One session that waits for the person.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Decision {
    /// The session that waits.
    pub id: u64,
    #[serde(default)]
    pub title: String,
    pub source: Source,
    /// What it asks: the question whole, or what the permission is for.
    #[serde(default)]
    pub text: String,
    /// The card's id, for the answer; `None` for a question in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<String>,
    /// Since when it waits (Unix ms).
    #[serde(default)]
    pub since: i64,
    /// The session above it, if it is a task or a subtask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u64>,
    /// Whether the one who asked for the list may pass the person's answer
    /// on (a dispatcher on its own task); `false`: only the person answers,
    /// in that chat.
    #[serde(default)]
    pub yours: bool,
    /// The person put it off until then (Unix ms): it is not told again
    /// before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deferred: Option<i64>,
    /// How many times the asking dispatcher's rounds told it since it
    /// waits; 0 for anyone else.
    #[serde(default)]
    pub told: u32,
    /// A dispatcher put it to the person, who did not hear it, and it is
    /// not answered yet: owed to the person (`nova-agentd` `hub/owed`).
    /// `false` from an older service.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unheard: bool,
    /// The session that waits is a dispatcher, on its own question to the
    /// person in its chat (a card of its CLI, or one its autopilot showed
    /// the person): only the person answers it, never a dispatcher —
    /// itself included. `false` from an older service, which did not list
    /// a dispatcher's own wait at all (B4, 2026-11-18).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dispatcher: bool,
}

impl Decision {
    /// Whether it is told now: not put off.
    pub fn active(&self) -> bool {
        self.deferred.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decision_goes_through_and_an_older_build_reads_a_newer_source() {
        let d = Decision {
            id: 377,
            title: "имена подписок".into(),
            source: Source::Words,
            text: "Влить его?".into(),
            approval: None,
            since: 1_794_628_856_742,
            parent: None,
            yours: false,
            deferred: None,
            told: 2,
            unheard: false,
            dispatcher: false,
        };
        let json = serde_json::to_string(&d).unwrap();
        assert!(json.contains(r#""source":"words""#) && !json.contains("deferred") && !json.contains("approval") && !json.contains("dispatcher"), "{json}");
        assert_eq!(serde_json::from_str::<Decision>(&json).unwrap(), d);
        let newer: Decision = serde_json::from_str(r#"{"id":1,"source":"elicitation","later":true}"#).unwrap();
        assert_eq!((newer.source, newer.active(), newer.told), (Source::Unknown, true, 0));
        assert!(!Decision { deferred: Some(1), ..d }.active(), "put off: kept, not told");
    }
}
