// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shared, read-only project snapshot. Stable work, note and session IDs identify replacements
//! and removals. A version belongs to one reader and project; a full response replaces its previous view.

use crate::{board::{stand::Stand, Kind}, ledger::{Note as Judgment, Status}, wire::State};
use serde::{Deserialize, Serialize};

mod command;
pub use command::{last_command, Evidence};
mod baseline;
pub use baseline::Baseline;
mod render;

/// Facts as of one actor turn. In a delta, collections contain changed rows and removals only.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectSummary {
    pub dispatcher: u64,
    pub project: Option<String>,
    pub name: String,
    pub as_of: i64,
    pub version: String,
    pub full: bool,
    /// None in a delta when the board header did not change; the system dispatcher has no board.
    pub board: Option<Header>,
    pub works: Vec<Work>,
    pub notes: Vec<Note>,
    pub tasks: Vec<Task>,
    pub removed_works: Vec<String>,
    pub removed_notes: Vec<u64>,
    pub removed_tasks: Vec<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Header {
    pub revision: u64,
    pub goal: String,
    pub hidden: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Work {
    pub id: String,
    pub title: String,
    pub goal: String,
    pub done_when: String,
    pub after: Vec<String>,
    pub owns: Vec<String>,
    pub stand: Stand,
    pub judgment: Option<Judgment>,
    pub session: Option<u64>,
    pub at: i64,
    pub hidden: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    pub id: u64,
    pub kind: Kind,
    pub text: String,
    pub for_items: Vec<String>,
    pub at: i64,
    pub hidden: bool,
}

/// An open chat, whether started through the board or independently. Each observation describes only
/// what its source actually confirmed: finishing a turn or command is separate from accepting a goal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Task {
    pub id: u64,
    pub parent: Option<u64>,
    pub state: State,
    pub title: String,
    pub branch: String,
    pub updated: i64,
    pub journal_seq: u64,
    pub goal: String,
    pub done_when: String,
    pub status: Option<Status>,
    pub judgment: Option<Judgment>,
    pub waits: bool,
    pub ask: Option<String>,
    pub pending: usize,
    pub next: String,
    pub turn: Option<Evidence>,
    pub command: Option<Evidence>,
    pub diff: Option<Evidence>,
    pub hidden: bool,
}

impl Default for Task {
    fn default() -> Self {
        Self { id: 0, parent: None, state: State::Unknown, title: String::new(), branch: String::new(), updated: 0,
            journal_seq: 0, goal: String::new(), done_when: String::new(), status: None, judgment: None, waits: false,
            ask: None, pending: 0, next: String::new(), turn: None, command: None, diff: None, hidden: false }
    }
}
