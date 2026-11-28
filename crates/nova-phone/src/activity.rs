// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the computer's window shows of a conversation besides its words, as the phone's activity carries it
//! (docs/phone/b2-activity.md): the agent's steps in words, the questions and approvals at the point they were asked
//! and how they were settled, the service's notes to the Dispatcher, and the turn that has no news. Values and their
//! bounds only; the owner sends them only in answers to `Activity` and `WatchActivity` (tags 30, 31), never to a phone
//! that asked for the text-only `Entries` or `Watch`.
use serde::{Deserialize, Serialize};

/// Most bytes of one line of activity (a step, a question): a line, never an output.
pub const MAX_LINE: usize = 512;
/// Most bytes of a note of the service (the tasks' progress told to the Dispatcher).
pub const MAX_NOTE: usize = 4096;
/// Most bytes of a call's or an item's id (the bound of a card's item).
pub const MAX_ID: usize = 256;

/// What kind of step it is, for its glyph; the words are the step's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    /// A shell command: its first line as typed, secrets hidden.
    Command,
    Read,
    Edit,
    /// Searching files by name or content.
    Search,
    /// Searching or fetching the web.
    Web,
    /// A tool of the Dispatcher or of a task's subtasks: starting, telling, stopping, archiving a task.
    Tasks,
    /// An action in NovaOS (a screenshot, a click, an app opened).
    NovaOs,
    /// A subagent the agent started: what it was asked to do, in a few words.
    Subagent,
    /// Any other tool, by its name.
    Other,
}

/// What is asked: the numbering of the card's kind (`app::CardKind`), so the phone joins the two.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskKind {
    /// A tool call waiting for «allow» or «deny».
    Approval,
    /// One question with options or the person's own words.
    Question,
    /// The Dispatcher's ask to archive tasks.
    ArchiveAsk,
    /// Several questions at once.
    Questions,
}

/// How an asked item ended, as the journal recorded it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Settlement {
    /// Allowed once; a question answered (its replies went to the agent as the answer).
    Allowed,
    /// Allowed with everything like it until the session ends.
    AllowedForSession,
    Denied,
    /// The agent took it back, or it was answered in another place the computer publishes to.
    Withdrawn,
}

/// What the service told the Dispatcher, as the window shows it under the conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteKind {
    /// The tasks' progress, a pull request handed back by the train, another session's message: the window's
    /// compact note with its head and lines.
    Updates,
}
