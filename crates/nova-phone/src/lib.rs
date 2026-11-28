// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Version one text-only phone contract; transport and platform independent.
mod lists;
pub mod activity;
pub mod transport;
pub mod scope;
#[cfg(feature = "contract")]
pub mod app;
#[cfg(feature = "contract")]
mod sig;
#[cfg(feature = "contract")]
pub mod trust;
#[cfg(feature = "contract")]
mod wire;
pub use lists::{Question, Task, TaskStatus};
use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub request_id: String,
    #[serde(flatten)]
    pub operation: Operation,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Operation {
    Hello { protocol: u32 },
    Auth { device_id: String, capability: String },
    Overview,
    Tasks { project: String },
    Questions { project: String },
    Entries { project: String, session: u64, after: u64 },
    Watch { project: String, session: u64, after: u64 },
    Say { project: String, session: u64, text: String, client_msg_id: String },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub request_id: String,
    #[serde(flatten)]
    pub body: Body,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Body {
    Welcome { protocol: u32 },
    Authenticated,
    Overview { projects: Vec<Project> },
    Tasks { project: String, tasks: Vec<Task> },
    Questions { project: String, questions: Vec<Question> },
    Entries { project: String, session: u64, entries: Vec<Entry>, last_seq: u64 },
    Watching { project: String, session: u64, last_seq: u64 },
    Entry { project: String, session: u64, entry: Entry },
    Accepted { project: String, session: u64, client_msg_id: String },
    Error { code: ErrorCode },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub sessions: Vec<Session>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub id: u64,
    pub title: String,
    pub dispatcher: bool,
    pub state: String,
}

/// Entries replace earlier entries of the same seq (streamed text snapshots).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub seq: u64,
    pub at: i64,
    #[serde(flatten)]
    pub content: Content,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Content {
    User { text: String },
    Text { text: String },
    TurnStarted,
    TurnFinished { ok: bool },
    /// A journal item deliberately withheld by this text-only projection.
    Withheld,
    /// Activity (tags 6–11, docs/phone/b2-activity.md): only in answers to `Activity` and `WatchActivity`.
    /// A step the agent started: `call` names it for its end, `text` is what the computer's window calls it.
    Step { call: String, kind: activity::StepKind, text: String },
    /// The step `call` ended; its output stays on the computer.
    StepEnded { call: String, ok: bool },
    /// The turn waits for the person: `item` is asked at this entry (the card's item; the card's revision is this
    /// entry's seq). `open`: still waiting when the owner sent it; it ends with `Settled`, or with the turn.
    Asked { item: String, kind: activity::AskKind, text: String, open: bool },
    /// The asked `item` was settled: the turn no longer waits for it.
    Settled { item: String, how: activity::Settlement },
    /// What the service told the agent, as the window shows it.
    Note { kind: activity::NoteKind, text: String },
    /// The service sees no progress of the turn (the window's «Нет вестей от агента»), until its next step or words.
    Stalled,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Protocol, Unauthorized, Forbidden, Unsupported, InvalidRequest,
    Conflict, Uncertain, Unavailable,
    #[serde(other)]
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn samples_roundtrip_and_unknown_operations_close() {
        for line in include_str!("../samples/v1/requests.jsonl").lines() {
            let request: Request = serde_json::from_str(line).unwrap();
            assert_eq!(serde_json::to_value(request).unwrap(), serde_json::from_str::<serde_json::Value>(line).unwrap());
        }
        let request: Request = serde_json::from_str(r#"{"request_id":"x","op":"answer","authority":"full"}"#).unwrap();
        assert_eq!(request.operation, Operation::Unknown);
    }
}
