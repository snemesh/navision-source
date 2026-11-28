// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Допуск на стол пользователя: a dispatcher lends the user's own desktop to
//! one of its tasks for a while, without the consent window on each lend,
//! because the user wrote down beforehand that it may ([`Consent`],
//! Настройки → Диспетчер) — on «Автопилот», or off it in a turn the user's
//! own words started (they asked for it in the conversation). Without that
//! record, or off autopilot in any other turn, nothing is lent and the
//! window asks as before (`docs/shell/agent-desk.md`, «Допуск по согласию»).
//!
//! The lease is kept by `nova-agentd` only ([`Lease`]); a task's tools never
//! hold it or show it to anyone: the compositor asks the service who the
//! process asking for the desktop is ([`Act::Lease`], by its pid, as the
//! kernel says) and lends the desktop only for a lease alive there. Every
//! lend and its end is written down ([`LogEntry`]), the user reads them in
//! Settings and takes a lease back from the task's chat.
//!
//! Here: the words of the protocol, shared by the service, the compositor's
//! side, the dispatcher's tools and the windows.

use serde::{Deserialize, Serialize};

/// How long a lease lasts when the dispatcher names no time, in minutes.
///
/// - Why: a lease is for one piece of work (look at a window, close a
///   dialog, check what the user asked about), not for the whole evening.
/// - What it cuts: the task is back on its testing desktop at the end; the
///   dispatcher lends again, with a reason, if the work goes on.
pub const DEFAULT_MINUTES: u32 = 30;

/// The longest lease, in minutes: past this the dispatcher lends again.
///
/// - Why: the user may be away for hours, and a lease forgotten by a
///   dispatcher would leave a task on their desktop all that time.
/// - Who sees it: the dispatcher, as a refusal that names this limit.
pub const MAX_MINUTES: u32 = 240;

/// The most characters of a reason kept: a sentence or two, not a page.
pub const WHY_CHARS: usize = 300;

/// Lines of the record kept (and shown in Settings): the oldest go first.
///
/// - Why: the record is read by the user, not mined; a few hundred lends
///   and ends cover weeks of work, and memory and the file stay small
///   (CLAUDE.md §2: caches are bounded).
pub const LOG_KEPT: usize = 200;

/// What is asked about the user's desktop ([`crate::wire::Request::UserDesk`]).
// serde: closed — the service reads it: one it does not know is answered with an error
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "snake_case")]
pub enum Act {
    /// The dispatcher's door: lend the user's desktop to task `task` for
    /// `minutes` ([`DEFAULT_MINUTES`] when none, at most [`MAX_MINUTES`])
    /// for `why` → [`crate::wire::Message::UserDesk`].
    Grant {
        task: u64,
        why: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        minutes: Option<u32>,
    },
    /// Take the lease of task `task` back (the dispatcher's door for its
    /// tasks, the user's from the task's card) → the state.
    Revoke { task: u64 },
    /// The consent, the leases alive and the record → the state.
    List,
    /// The user's door, from Settings: the user allows the leases (or no
    /// more: every lease alive ends) → the state.
    Consent { on: bool },
    /// The compositor: whose lease the process `pid` works under, if any →
    /// the state with that lease alone in [`State::leases`]. The service
    /// reads the process's ancestors itself (`chain`, never from the wire).
    Lease {
        pid: u32,
        #[serde(skip)]
        chain: Vec<u32>,
    },
}

/// The user's consent, kept by the service.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Consent {
    pub on: bool,
    /// When it was turned on (Unix ms); `None` while off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
}

/// One lease alive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lease {
    pub task: u64,
    /// The dispatcher that lent it.
    pub by: u64,
    pub why: String,
    /// Unix ms when it ends by itself.
    pub until: i64,
    /// Unix ms when it was lent.
    #[serde(default)]
    pub since: i64,
}

/// How a lease ended, or that it began.
// serde: closed — inside the record: a reader that does not know one skips the line
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    Granted,
    /// The dispatcher took it back.
    Revoked,
    /// The user took it back (the task's card).
    RevokedByUser,
    /// Its time came.
    Expired,
    /// The task was closed or archived.
    TaskEnded,
    /// The dispatcher's autopilot was turned off, or the dispatcher closed.
    AutopilotOff,
    /// The user took the consent back.
    ConsentOff,
    /// The service started again: leases do not outlive it.
    Restarted,
}

impl Event {
    /// The record's words for it.
    pub fn words(self) -> &'static str {
        match self {
            Event::Granted => "выдан",
            Event::Revoked => "забран Диспетчером",
            Event::RevokedByUser => "забран вами",
            Event::Expired => "истёк срок",
            Event::TaskEnded => "задача закрыта",
            Event::AutopilotOff => "автопилот выключен",
            Event::ConsentOff => "согласие отозвано",
            Event::Restarted => "служба перезапущена",
        }
    }
}

/// A line of the record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    /// Unix ms.
    pub at: i64,
    pub event: Event,
    pub task: u64,
    /// The task's title then.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// The dispatcher that lent it.
    pub by: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// When it was to end (Unix ms).
    #[serde(default)]
    pub until: i64,
}

/// What the service says of the user's desktop ([`crate::wire::Message::UserDesk`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub consent: Consent,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leases: Vec<Lease>,
    /// The record, the latest last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub log: Vec<LogEntry>,
}

/// `why` as a lease keeps it: one line, at most [`WHY_CHARS`]; empty when none.
pub fn reason(why: &str) -> String {
    crate::cut(&why.split_whitespace().collect::<Vec<_>>().join(" "), WHY_CHARS)
}

/// The minutes a lease lasts: the default when none, refused above the limit or at zero.
pub fn minutes(asked: Option<u32>) -> Result<u32, String> {
    match asked.unwrap_or(DEFAULT_MINUTES) {
        0 => Err("ttl must be at least one minute".into()),
        m if m > MAX_MINUTES => Err(format!("ttl is at most {MAX_MINUTES} minutes: lend again when the work goes on")),
        m => Ok(m),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pid_is_the_only_word_the_wire_gives_of_the_caller() {
        let read: Act = serde_json::from_str(r#"{"act":"lease","pid":42,"chain":[1,2,3]}"#).unwrap();
        assert_eq!(read, Act::Lease { pid: 42, chain: Vec::new() }, "a chain sent on the wire is never taken");
        let text = serde_json::to_string(&Act::Lease { pid: 7, chain: vec![7, 1] }).unwrap();
        assert!(!text.contains("chain"), "{text}");
    }

    #[test]
    fn time_and_reason_are_bounded() {
        assert_eq!(minutes(None), Ok(DEFAULT_MINUTES));
        assert_eq!(minutes(Some(15)), Ok(15));
        assert!(minutes(Some(0)).is_err());
        assert!(minutes(Some(MAX_MINUTES + 1)).unwrap_err().contains("at most"));
        assert_eq!(reason("  закрыть \n окно  "), "закрыть окно");
        assert!(reason(&"я".repeat(1000)).chars().count() <= WHY_CHARS + 1);
    }

    #[test]
    fn the_state_goes_and_comes_back_whole() {
        let state = State {
            consent: Consent { on: true, since: Some(5) },
            leases: vec![Lease { task: 3, by: 1, why: "w".into(), until: 9, since: 2 }],
            log: vec![LogEntry { at: 2, event: Event::Granted, task: 3, title: "t".into(), by: 1, why: "w".into(), until: 9 }],
        };
        let text = serde_json::to_string(&state).unwrap();
        assert_eq!(serde_json::from_str::<State>(&text).unwrap(), state);
        assert_eq!(serde_json::from_str::<State>("{}").unwrap(), State::default(), "an older service says nothing");
    }
}
