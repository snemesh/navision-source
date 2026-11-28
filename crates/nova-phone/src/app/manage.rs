// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The values of the Dispatcher's permission mode and of the task actions (tags 21–29, docs/phone/b2-manage.md): the
//! mode, a task row with its snooze, an archived task and who works in a tree. Values, encoding and their rules only;
//! which session may be switched or acted on is the owner's.
use super::{validate::target, Id, Result, Target};
use crate::wire::{record, Wire, R, W};

/// How freely the Dispatcher and the tasks it starts act: its permission mode (`nova_agent::Autonomy`), tags 1–5 in
/// that enum's order. The desktop names them «Спрашивать», «Автономно», «Принимать правки», «План», «Авто».
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mode {
    /// Asks before every change and every command that is not read-only. Wire value `ask`.
    Ask,
    /// Acts alone, asking nothing. Wire value `auto`.
    Auto,
    /// Edits go ahead, commands still ask. Wire value `accept_edits`.
    AcceptEdits,
    /// Only looks and plans. Wire value `plan`.
    Plan,
    /// A model reviews each action instead of the person. Wire value `reviewed`.
    Reviewed,
}

impl Mode {
    /// Every mode in tag order.
    pub const ALL: [Mode; 5] = [Mode::Ask, Mode::Auto, Mode::AcceptEdits, Mode::Plan, Mode::Reviewed];
    /// The owner's wire value of the mode (`nova_agent::Autonomy`'s serde name).
    pub fn name(self) -> &'static str {
        match self { Self::Ask => "ask", Self::Auto => "auto", Self::AcceptEdits => "accept_edits", Self::Plan => "plan", Self::Reviewed => "reviewed" }
    }
}

/// One task of a project as the task list shows it (`Intent::TaskList`): the row of `Intent::Tasks` and, when the
/// person put it off, until when (Unix ms; `None`: in the lists).
#[derive(Clone, Debug, PartialEq)]
pub struct TaskRow { pub task: crate::Task, pub snoozed: Option<u64> }

/// One archived task of a project (`Intent::Archived`): what `Intent::Restore` names, its title and when it was
/// archived (Unix ms). The incarnation is the owner's name of the closed session, as `Targets` names an open one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchivedTask { pub target: Target, pub title: String, pub closed_at: u64 }

/// Why a session of a tree is at work: an archive without `with_work` leaves it (`ResultBody::AtWork`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkReason {
    /// A turn, a start being resolved, a place in a queue.
    Turn,
    /// An approval or a question waits for the person.
    Waits,
    /// It repeats on a schedule or on events.
    Repeats,
    /// It goes on by itself after a subscription's limit.
    Resumes,
}

/// A session of the tree that works, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Working { pub session: u64, pub title: String, pub why: WorkReason }

/// Longest title of a task the phone may give (`Intent::Rename`) or be shown in these values.
pub const MAX_TITLE: usize = 1024;

record!(TaskRow { task, snoozed });
record!(ArchivedTask { target, title, closed_at });
record!(Working { session, title, why });

impl Wire for Mode {
    fn put(&self, w: &mut W) -> Result<()> {
        match self { Self::Ask => 1u8, Self::Auto => 2, Self::AcceptEdits => 3, Self::Plan => 4, Self::Reviewed => 5 }.put(w)
    }
    fn get(r: &mut R<'_>) -> Result<Self> {
        Ok(match u8::get(r)? { 1 => Self::Ask, 2 => Self::Auto, 3 => Self::AcceptEdits, 4 => Self::Plan, 5 => Self::Reviewed, _ => return Err("mode") })
    }
}

impl Wire for WorkReason {
    fn put(&self, w: &mut W) -> Result<()> { match self { Self::Turn => 1u8, Self::Waits => 2, Self::Repeats => 3, Self::Resumes => 4 }.put(w) }
    fn get(r: &mut R<'_>) -> Result<Self> {
        Ok(match u8::get(r)? { 1 => Self::Turn, 2 => Self::Waits, 3 => Self::Repeats, 4 => Self::Resumes, _ => return Err("work reason") })
    }
}

fn require(ok: bool) -> Result<()> { if ok { Ok(()) } else { Err("typed semantics") } }

/// A title as the person gives or sees it: not blank, bounded, no control characters.
pub(super) fn title(t: &str) -> Result<()> { require(!t.trim().is_empty() && t.len() <= MAX_TITLE && !t.chars().any(char::is_control)) }

/// The modes a session offers: at least one, each once.
pub(super) fn offered(modes: &[Mode]) -> Result<()> {
    require(!modes.is_empty() && modes.iter().enumerate().all(|(i, m)| !modes[..i].contains(m)))
}

pub(super) fn rows(project: &str, rows: &[TaskRow]) -> Result<()> {
    require(rows.len() <= 128 && rows.windows(2).all(|p| p[0].task.id < p[1].task.id))?;
    for r in rows { require(r.task.id > 0 && r.task.session > 0 && r.task.project == project && r.snoozed.is_none_or(|u| u > 0))?; }
    Ok(())
}

/// Archived tasks of `project`: the latest archived first, then by session; each once.
pub(super) fn archived(project: &str, tasks: &[ArchivedTask]) -> Result<()> {
    let key = |t: &ArchivedTask| (std::cmp::Reverse(t.closed_at), t.target.session);
    require(tasks.len() <= 128 && tasks.windows(2).all(|p| key(&p[0]) < key(&p[1])))?;
    for t in tasks { target(&t.target)?; require(t.target.project == project && t.closed_at > 0 && t.title.len() <= MAX_TITLE)?; }
    Ok(())
}

/// Who works in a tree of `going` sessions: at least one, each once, never more than the tree.
pub(super) fn at_work(going: u32, working: &[Working]) -> Result<()> {
    require(!working.is_empty() && working.len() <= 128 && working.len() as u64 <= u64::from(going))?;
    require(working.iter().enumerate().all(|(i, w)| w.session > 0 && w.title.len() <= MAX_TITLE && !working[..i].iter().any(|o| o.session == w.session)))
}

/// What the decision key signs for an approved intent (`Payload::ActionProof`): the intent itself, domain-separated.
pub(super) fn action(intent_bytes: &[u8]) -> Id {
    super::digest(&[b"NAVISION-CONNECT-ACTION\0".as_slice(), intent_bytes].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: u64, snoozed: Option<u64>) -> TaskRow {
        TaskRow { task: crate::Task { id, session: id, project: "p".into(), title: "t".into(), status: crate::TaskStatus::Idle }, snoozed }
    }
    fn closed(session: u64, at: u64) -> ArchivedTask {
        ArchivedTask { target: Target { project: "p".into(), session, incarnation: [1; 32] }, title: "t".into(), closed_at: at }
    }

    #[test]
    fn modes_keep_their_tags_and_names() {
        for (n, m) in Mode::ALL.iter().enumerate() {
            let mut w = W(vec![]);
            m.put(&mut w).unwrap();
            assert_eq!(w.0, [n as u8 + 1]);
            assert_eq!(Mode::get(&mut R { bytes: &w.0, at: 0 }).unwrap(), *m);
        }
        assert!(Mode::get(&mut R { bytes: &[6], at: 0 }).is_err() && Mode::get(&mut R { bytes: &[0], at: 0 }).is_err());
        assert_eq!(Mode::ALL.map(Mode::name), ["ask", "auto", "accept_edits", "plan", "reviewed"]);
    }

    #[test]
    fn rows_archived_tasks_and_work_follow_their_order_and_bounds() {
        assert!(rows("p", &[row(1, None), row(2, Some(9))]).is_ok());
        assert!(rows("p", &[row(2, None), row(1, None)]).is_err(), "ordered by task");
        assert!(rows("p", &[row(1, Some(0))]).is_err(), "a snooze is a time");
        assert!(rows("q", &[row(1, None)]).is_err(), "another project's task");
        assert!(archived("p", &[closed(3, 20), closed(2, 10), closed(1, 10)]).is_err(), "same time: by session");
        assert!(archived("p", &[closed(3, 20), closed(1, 10), closed(4, 10)]).is_ok());
        assert!(archived("p", &[closed(1, 10), closed(1, 10)]).is_err(), "each once");
        assert!(archived("p", &[closed(1, 10), closed(3, 20)]).is_err(), "the latest first");
        assert!(archived("p", &[closed(1, 0)]).is_err());
        let work = |s| Working { session: s, title: "t".into(), why: WorkReason::Turn };
        assert!(at_work(2, &[work(1), work(2)]).is_ok());
        assert!(at_work(1, &[work(1), work(2)]).is_err(), "more at work than the tree");
        assert!(at_work(2, &[work(1), work(1)]).is_err() && at_work(2, &[]).is_err());
        assert!(offered(&[Mode::Ask, Mode::Auto]).is_ok() && offered(&[]).is_err() && offered(&[Mode::Ask, Mode::Ask]).is_err());
        assert!(title(" ").is_err() && title("a\nb").is_err() && title("Сборка").is_ok() && title(&"x".repeat(MAX_TITLE + 1)).is_err());
    }
}
