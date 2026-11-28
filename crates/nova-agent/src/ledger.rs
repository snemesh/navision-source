// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A dispatcher's ledger of work («журнал работ»): for every piece of work
//! it looks after — its own tasks, and a project's dispatcher also the
//! user's own chats in the project — the goal in the dispatcher's own
//! words (what the work is for), what shows that the goal is reached, where
//! it stands and the dispatcher's notes on it: what it checked, what it
//! decided and why.
//!
//! Why: on 2026-11-14 the NovaOS project's dispatcher kept a task going for
//! two days («проверить надёжность и качество») with 38 messages, most of
//! them its own «доведи до установки и всех проверок»; a week's limit of
//! the subscription went in a day. Nothing said what the work was for, so
//! nothing said when it was over: every finding was one more round. A goal
//! written down at the start is what a manager judges the result by — the
//! goal reached, the work is accepted; a finding outside it is new work
//! with a goal of its own, not a longer task.
//!
//! The entry is kept with its session ([`SessionInfo::goal`]): the service
//! keeps it over restarts, compactions of the dispatcher's conversation and
//! a change of its model or CLI, and archives and brings it back with the
//! session. The dispatcher writes it ([`Request::Goal`], its tool
//! `note_goal`) and reads its whole ledger ([`Request::Ledger`] →
//! [`Message::Ledger`]); the service only tells it what has no goal yet and
//! what moved since it last judged (`nova-agentd`'s `hub/ledger`).
//!
//! [`SessionInfo::goal`]: crate::wire::SessionInfo::goal
//! [`Request::Goal`]: crate::wire::Request::Goal
//! [`Request::Ledger`]: crate::wire::Request::Ledger
//! [`Message::Ledger`]: crate::wire::Message::Ledger

use crate::wire::State;
use serde::{Deserialize, Serialize};

/// A goal and what shows it reached are kept up to this many characters.
///
/// - Why: an entry is the dispatcher's own short words, kept with the
///   session and told in its lines; the task's whole brief stays in the
///   task's own conversation.
/// - What it cuts: the end of a longer text, between words, marked «…».
/// - Who sees it: the dispatcher, reading its ledger back.
pub const GOAL_CHARS: usize = 800;

/// A note is kept up to this many characters (cut as [`GOAL_CHARS`]).
pub const NOTE_CHARS: usize = 600;

/// The latest notes an entry keeps.
///
/// - Why: an entry lives as long as its session, which may be weeks of
///   work; its notes must not grow with that.
/// - What it cuts: the oldest notes; the dispatcher's own conversation
///   keeps every call it made.
/// - Who sees it: the dispatcher, as «N earlier notes» in its ledger.
pub const NOTES: usize = 16;

/// Where an entry stands, as the dispatcher judged it.
// serde: open — a newer service may name a status this build does not know: [`Status::Unknown`], judged as open
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// The work goes on toward its goal.
    #[default]
    Open,
    /// What the work is for is not clear: the dispatcher asked the user.
    Unclear,
    /// The goal is reached: the work is accepted.
    Reached,
    /// Not needed any more (the user changed their mind, another task holds it).
    Dropped,
    /// A status a newer service named: still to judge, as open.
    #[serde(other)]
    Unknown,
}

impl Status {
    /// Whether the work still needs the dispatcher's judgment.
    pub fn open(self) -> bool {
        matches!(self, Status::Open | Status::Unclear | Status::Unknown)
    }

    /// The word for it in the dispatcher's tools.
    pub fn word(self) -> &'static str {
        match self {
            Status::Open | Status::Unknown => "open",
            Status::Unclear => "unclear",
            Status::Reached => "reached",
            Status::Dropped => "dropped",
        }
    }

    /// The status named `word` by the dispatcher's tools.
    pub fn named(word: &str) -> Option<Status> {
        [Status::Open, Status::Unclear, Status::Reached, Status::Dropped].into_iter().find(|s| s.word().eq_ignore_ascii_case(word.trim()))
    }
}

/// A note of the dispatcher's on an entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// When it was written (Unix ms).
    #[serde(default)]
    pub at: i64,
    pub text: String,
}

/// A previous acceptance, retained when a settled chat receives a new goal.
/// The latest sixteen are held here; earlier decisions remain in the chat's
/// journal rather than making session metadata grow without bound.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Judgment {
    pub goal: String,
    pub done_when: String,
    pub status: Status,
    pub notes: Vec<Note>,
    pub at: i64,
}

/// An entry of the ledger: the goal of one piece of work.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Goal {
    /// What the work is for, in the dispatcher's words; empty: not written yet.
    #[serde(default)]
    pub goal: String,
    /// What shows the goal is reached.
    #[serde(default)]
    pub done_when: String,
    #[serde(default)]
    pub status: Status,
    /// The dispatcher's notes, oldest first, the latest [`NOTES`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
    /// Notes dropped over [`NOTES`].
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dropped: u32,
    /// When the goal was first written (Unix ms).
    #[serde(default)]
    pub set: i64,
    /// Where the session's journal stood (its last entry's number) when the
    /// dispatcher last wrote the entry: the work moved since when the
    /// journal went on. A number, not a time: two steps in one millisecond
    /// are still two.
    #[serde(default)]
    pub seen: i64,
    /// Latest user input that may introduce work after acceptance. A plain
    /// acknowledgment leaves it unchanged. It is a journal sequence, not a timer.
    #[serde(default)]
    pub input: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<Judgment>,
    /// Earlier acceptances omitted from the bounded metadata history.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub earlier_goals: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// What the dispatcher writes on an entry: what it names changes, the rest stays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done_when: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
    /// A note added to the entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Change {
    /// Whether it writes nothing.
    pub fn is_empty(&self) -> bool {
        let blank = |t: &Option<String>| t.as_deref().is_none_or(|t| t.trim().is_empty());
        blank(&self.goal) && blank(&self.done_when) && self.status.is_none() && blank(&self.note)
    }
}

impl Goal {
    /// A new piece of work given to the session whose entry is `entry`
    /// (a project's work started on it): the entry before, settled or
    /// still open, goes to the history with its notes, and the new one is
    /// open, with its own goal and what shows it reached, written at `now`
    /// on a journal standing `at`.
    pub fn assigned(entry: Option<Goal>, goal: &str, done_when: &str, now: i64, at: i64) -> Goal {
        let mut entry = entry.unwrap_or(Goal { set: now, ..Goal::default() });
        if !entry.goal.is_empty() {
            entry.history.push(Judgment {
                goal: std::mem::take(&mut entry.goal), done_when: std::mem::take(&mut entry.done_when), status: entry.status,
                notes: std::mem::take(&mut entry.notes), at: now,
            });
            if entry.history.len() > NOTES {
                entry.history.remove(0);
                entry.earlier_goals += 1;
            }
        }
        entry.goal = crate::cut(goal.trim(), GOAL_CHARS);
        entry.done_when = crate::cut(done_when.trim(), GOAL_CHARS);
        entry.status = Status::Open;
        entry.dropped = 0;
        entry.set = now;
        entry.seen = at;
        entry
    }

    /// The entry after `change`, written at `now` (Unix ms) on a session
    /// whose journal stands `at` then ([`Goal::seen`]). A goal is written
    /// before anything else.
    pub fn changed(entry: Option<Goal>, change: Change, now: i64, at: i64) -> Result<Goal, String> {
        if change.is_empty() {
            return Err("nothing to write: name the goal, what shows it reached, a status or a note".into());
        }
        let mut entry = entry.unwrap_or(Goal { set: now, ..Goal::default() });
        let text = |t: Option<String>, max| t.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).map(|t| crate::cut(&t, max));
        let replacing = change.goal.as_deref().is_some_and(|g| !g.trim().is_empty() && g.trim() != entry.goal);
        let defines_work = change.goal.as_ref().is_some_and(|s| !s.trim().is_empty())
            || change.done_when.as_ref().is_some_and(|s| !s.trim().is_empty());
        let reopening = change.status.is_some_and(Status::open) || entry.input > entry.seen && defines_work;
        if !entry.status.open() && (replacing || reopening) {
            entry.history.push(Judgment {
                goal: entry.goal.clone(), done_when: entry.done_when.clone(), status: entry.status,
                notes: std::mem::take(&mut entry.notes), at: now,
            });
            if entry.history.len() > NOTES {
                entry.history.remove(0);
                entry.earlier_goals += 1;
            }
            entry.status = Status::Open;
            entry.set = now;
            if replacing {
                entry.done_when.clear();
            }
        }
        if let Some(goal) = text(change.goal, GOAL_CHARS) {
            entry.goal = goal;
        }
        if let Some(done_when) = text(change.done_when, GOAL_CHARS) {
            entry.done_when = done_when;
        }
        if entry.goal.is_empty() && change.status != Some(Status::Unclear) {
            return Err("this work has no goal in your ledger yet: write its goal first (or status unclear, when you asked the user what it is for)".into());
        }
        if let Some(status) = change.status {
            entry.status = status;
        }
        if let Some(note) = text(change.note, NOTE_CHARS) {
            entry.notes.push(Note { at: now, text: note });
            if entry.notes.len() > NOTES {
                entry.notes.remove(0);
                entry.dropped += 1;
            }
        }
        entry.seen = at;
        Ok(entry)
    }

    /// Whether the work moved since the dispatcher last wrote the entry of
    /// a session whose journal stands `at` now.
    pub fn moved(&self, at: i64) -> bool {
        at > self.seen
    }

    /// Open work is judged after progress; settled work only after new user
    /// input, never merely because an agent replied to an acknowledgment.
    pub fn needs_review(&self, at: i64) -> bool {
        self.moved(at) && (self.status.open() || self.input > self.seen)
    }
}

/// One piece of work in a dispatcher's ledger, as [`Message::Ledger`] tells it.
///
/// [`Message::Ledger`]: crate::wire::Message::Ledger
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    #[serde(default)]
    pub title: String,
    pub state: State,
    /// It waits for the user (a card, or a question in words).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waits: bool,
    /// The dispatcher's own task; `false`: the user's own chat in the project.
    #[serde(default)]
    pub yours: bool,
    /// Its words belong to a different model server. An absent goal here
    /// means hidden, not missing; do not try to reconstruct or rewrite it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub words_hidden: bool,
    /// Its entry; `None`: no goal written yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<Goal>,
    /// It moved (a turn, a message) since the dispatcher last wrote its
    /// entry, or it has none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub moved: bool,
    /// When the work began and last moved (Unix ms).
    #[serde(default)]
    pub created: i64,
    #[serde(default)]
    pub updated: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn goal(goal: &str) -> Change {
        Change { goal: Some(goal.into()), done_when: Some("PR влит, ошибка не повторяется".into()), ..Change::default() }
    }

    #[test]
    fn a_goal_is_written_first_and_then_judged() {
        let entry = Goal::changed(None, goal("Чтобы голос не обрывался"), 100, 90).unwrap();
        assert_eq!((entry.goal.as_str(), entry.status, entry.set, entry.seen), ("Чтобы голос не обрывался", Status::Open, 100, 90));
        assert!(!entry.moved(90) && entry.moved(91), "moved once its session changed since");
        let note = Change { status: Some(Status::Reached), note: Some("diff прочитан, тест падает без починки".into()), ..Change::default() };
        let judged = Goal::changed(Some(entry), note, 200, 150).unwrap();
        assert_eq!((judged.status, judged.set, judged.seen, judged.notes.len()), (Status::Reached, 100, 150, 1), "the goal stays, the judgment is added");
        assert!(!judged.status.open());
    }

    #[test]
    fn nothing_is_judged_before_the_goal_but_an_unclear_one() {
        let bare = Change { status: Some(Status::Reached), ..Change::default() };
        assert!(Goal::changed(None, bare, 1, 1).unwrap_err().contains("no goal"));
        assert!(Goal::changed(None, Change::default(), 1, 1).unwrap_err().contains("nothing to write"));
        let asked = Change { status: Some(Status::Unclear), note: Some("спросил человека, зачем".into()), ..Change::default() };
        assert_eq!(Goal::changed(None, asked, 1, 1).unwrap().status, Status::Unclear, "it asked the user what the work is for");
    }

    #[test]
    fn long_words_are_cut_and_old_notes_go() {
        let long = "слово ".repeat(400);
        let entry = Goal::changed(None, goal(&long), 1, 1).unwrap();
        assert!(entry.goal.chars().count() <= GOAL_CHARS + 1 && entry.goal.ends_with('…'), "{}", entry.goal);
        let mut entry = Some(entry);
        for n in 0..NOTES + 3 {
            let note = Change { note: Some(format!("заметка {n}")), ..Change::default() };
            entry = Some(Goal::changed(entry, note, n as i64, 1).unwrap());
        }
        let entry = entry.unwrap();
        assert_eq!((entry.notes.len(), entry.dropped, entry.notes[0].text.as_str()), (NOTES, 3, "заметка 3"));
    }

    #[test]
    fn a_status_this_build_does_not_know_reads_as_open() {
        let entry: Goal = serde_json::from_str(r#"{"goal":"x","status":"parked","future":1}"#).unwrap();
        assert!(entry.status == Status::Unknown && entry.status.open() && entry.status.word() == "open");
        assert_eq!(Status::named(" Reached "), Some(Status::Reached));
        assert_eq!(Status::named("done"), None);
        let old: Goal = serde_json::from_str("{}").unwrap();
        assert_eq!(old, Goal::default(), "every field has its default");
    }

    #[test]
    fn settled_work_only_needs_review_after_new_input_and_keeps_bounded_history() {
        let mut entry = Goal::changed(None, goal("first"), 1, 1).unwrap();
        for n in 0..NOTES + 2 {
            let seq = 10 + n as i64 * 10;
            entry = Goal::changed(Some(entry), Change { status: Some(Status::Reached), ..Change::default() }, 2, seq).unwrap();
            assert!(!entry.needs_review(seq + 1), "an agent's reply alone does not reopen accepted work");
            entry.input = seq + 2;
            assert!(entry.needs_review(seq + 2));
            entry = Goal::changed(Some(entry), goal(&format!("next {n}")), 3, seq + 2).unwrap();
            assert_eq!(entry.status, Status::Open);
            assert!(!entry.needs_review(seq + 2));
            assert_eq!(entry.history.last().unwrap().status, Status::Reached);
        }
        assert_eq!((entry.history.len(), entry.earlier_goals), (NOTES, 2));
        let roundtrip: Goal = serde_json::from_str(&serde_json::to_string(&entry).unwrap()).unwrap();
        assert_eq!(roundtrip, entry);
    }

    #[test]
    fn reopening_the_same_goal_preserves_its_previous_acceptance() {
        let open = Goal::changed(None, goal("Search works"), 1, 1).unwrap();
        let accepted = Goal::changed(Some(open), Change { status: Some(Status::Reached), ..Change::default() }, 2, 2).unwrap();
        let manual = Goal::changed(Some(accepted.clone()), Change {
            status: Some(Status::Open), note: Some("Search regressed".into()), ..Change::default()
        }, 3, 3).unwrap();
        assert_eq!(manual.history[0].status, Status::Reached);
        assert_eq!(manual.status, Status::Open);
        let incoming = Goal { input: 3, ..accepted };
        let same = Goal::changed(Some(incoming), goal("Search works"), 4, 4).unwrap();
        assert_eq!(same.status, Status::Open);
        assert_eq!(same.history[0].goal, same.goal);
    }
}
