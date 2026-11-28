// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Автопилот» of a dispatcher: the user hands it their own decisions
//! about its tasks' work until they take them back.
//!
//! Off (as made), a dispatcher puts a task's permission or question to the
//! user and passes on their word. On ([`crate::wire::SessionInfo::autopilot`],
//! [`crate::wire::Request::Autopilot`]), it decides itself: it answers its
//! tasks' cards — a command out of the sandbox too — and their questions in
//! words, changes how freely a task acts (never beyond its own mode), stops
//! and schedules the work it reaches and archives what it asked to. Only the
//! user turns it on or off: the service refuses the switch to every agent's
//! door and to any caller that descends from an agent's process.
//!
//! Whatever the dispatcher did by that leave is written down ([`Note`]) in
//! its own journal and in the journal of the session it decided for, so the
//! user reads afterwards what was decided in their name; so is every turn
//! of the switch. Here: what such a note says, for the service that writes
//! it and the windows that show it.

use crate::{Autonomy, Decision};
use serde::{Deserialize, Serialize};

/// Set (`1`) for a dispatcher's agent started while its autopilot is on:
/// its tools (`nova-dispatch`) describe themselves as its own decisions.
pub const VAR: &str = "NOVA_DISPATCHER_AUTOPILOT";

/// The most characters of what a decision was about kept in a note.
pub const ABOUT_CHARS: usize = 300;

/// One line of the autopilot's record.
// serde: closed — inside a journal entry: a reader that does not know a note skips the entry
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "note", rename_all = "snake_case")]
pub enum Note {
    /// The user turned the autopilot of this dispatcher on or off.
    Turned { on: bool },
    /// The dispatcher decided in the user's name.
    Did(Did),
}

/// A decision a dispatcher made for the user.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Did {
    /// The dispatcher that decided.
    pub dispatcher: u64,
    /// The session it decided for (the dispatcher itself for its own ask to archive).
    pub session: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    pub act: Act,
    /// What it was about: the card's words, the question, the tasks
    /// archived; cut to [`ABOUT_CHARS`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub about: String,
}

/// What the dispatcher did.
// serde: closed — inside a journal entry: a reader that does not know an act skips the entry
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Act {
    /// A permission card answered; `host`: a command out of the sandbox.
    Permission {
        decision: Decision,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        host: bool,
    },
    /// A question with options answered.
    Answered { answers: Vec<String> },
    /// A question the session asked in words answered with a message.
    Told { text: String },
    /// How freely the session acts from now on.
    Mode { mode: Autonomy },
    /// Its turn or a background command stopped.
    Stopped,
    /// Its schedule set, changed, run at once or its wait for the limit dropped.
    Scheduled,
    /// The dispatcher's own ask to archive answered.
    Archive { decision: Decision },
}

impl Did {
    pub fn new(dispatcher: u64, session: u64, title: &str, act: Act, about: &str) -> Self {
        Self { dispatcher, session, title: title.into(), act, about: crate::cut(about.trim(), ABOUT_CHARS) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_is_kept_as_json_and_read_back() {
        let did = Did::new(1, 5, "тесты", Act::Permission { decision: Decision::Allow, host: true }, "  $ systemctl restart x  ");
        assert_eq!(did.about, "$ systemctl restart x");
        for note in [Note::Did(did), Note::Turned { on: true }] {
            let text = serde_json::to_string(&note).unwrap();
            assert_eq!(serde_json::from_str::<Note>(&text).unwrap(), note, "{text}");
        }
        let long = Did::new(1, 5, "", Act::Stopped, &"я".repeat(1000));
        assert!(long.about.chars().count() <= ABOUT_CHARS + 1, "cut");
    }
}
