// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The archive: closed sessions as the windows show them
//! ([`Request::Archive`]), and bringing one back ([`Request::Reopen`]).
//! A session closed by the dispatcher (`close_task`, `tidy_project`) or by
//! the user leaves the list, not the disk; the archive is where a person
//! finds it again instead of guessing. Both read the session descriptions
//! on the journal writer's thread, after the writes before them (a session
//! closed a moment ago is there), so the actor never waits for the disk.
//!
//! The dispatcher reaches the archive too (`archived_tasks`,
//! `reopen_task`), so that what it archived by mistake comes back: the
//! closed sessions it could have archived — its tasks and their subtasks,
//! for a project's dispatcher every session of its project
//! ([`super::scope`]), for the system's every chat and task (it archives
//! the user's chats once their work is done, [`super::close_done`]) — and
//! nothing else. Whose a closed session is shows
//! only once it is read, so the door lets the requests in and the check is
//! here ([`Hub::out_of_reach`]). A task whose dispatcher is gone comes back
//! as the task of the dispatcher that brought it back.
//!
//! A session goes to the archive with everything under it and comes back
//! with all that went with it ([`tree`]); work in it is not archived
//! without the user's word ([`at_work`]).
//!
//! [`Request::Archive`]: nova_agent::wire::Request::Archive
//! [`Request::Reopen`]: nova_agent::wire::Request::Reopen

use super::{door::seen_by, no_session, Hub, Slot};
use crate::{actor::Msg, doors::Door, server::Client};
use nova_agent::wire::{ClosedAt, Message, Role, SessionInfo, State, ARCHIVE_SHOWN};
use std::{sync::mpsc::Sender, time::Instant};

pub(super) mod at_work;
mod tree;

/// A [`nova_agent::wire::Request::Reopen`] waiting for its session to be read.
pub struct Reopening {
    pub id: u64,
    /// The answer waits for its worktree and says what became of it.
    pub report: bool,
    /// The dispatcher asking by its door; `None`: the user.
    pub by: Option<u64>,
    pub reply: Sender<Message>,
}

impl Hub {
    /// Request::Archive: the closed sessions go to `reply` once read; by the
    /// dispatcher's door, those in its reach ([`Hub::on_archived`]).
    pub(super) fn archive(&self, client: &Client, reply: Sender<Message>) -> Result<Option<Message>, String> {
        if client.door == Door::Dispatcher {
            let by = self.asking_dispatcher(client).ok_or("there is no dispatcher")?;
            let inbox = self.inbox.clone();
            // All of them: its own are found among the user's, then cut to a page.
            self.store.closed(usize::MAX, move |closed| {
                let _ = inbox.send(Msg::Archived(by, closed, reply));
            });
        } else {
            self.store.closed(ARCHIVE_SHOWN, move |closed| {
                let _ = reply.send(archive_of(closed));
            });
        }
        Ok(None)
    }

    /// The closed sessions were read for dispatcher `by`: those in its
    /// reach, as it sees them ([`seen_by`]: a title stays on its model server).
    pub fn on_archived(&self, by: u64, closed: Vec<(SessionInfo, i64)>, reply: Sender<Message>) {
        let Some(me) = self.sessions.get(&by).map(|s| &s.info) else {
            let _ = reply.send(Message::Error { message: no_session(by) });
            return;
        };
        let mine = closed
            .into_iter()
            .filter(|(info, _)| self.out_of_reach(by, info).is_none())
            .filter_map(|(info, at)| {
                let own = self.was_task_of(&info, by);
                seen_by(info, me, own).map(|info| (info, at))
            })
            .take(ARCHIVE_SHOWN)
            .collect();
        let _ = reply.send(archive_of(mine));
    }

    /// Request::Reopen: closed session `id` is read, then taken back
    /// ([`Hub::on_reopened`]); an open one is answered at once.
    pub(super) fn reopen(&self, client: &Client, id: u64, report: bool, reply: Sender<Message>) -> Result<Option<Message>, String> {
        let by = match client.door {
            Door::Dispatcher => Some(self.asking_dispatcher(client).ok_or("there is no dispatcher")?),
            _ => None,
        };
        if self.sessions.contains_key(&id) {
            return Ok(Some(Message::Ok));
        }
        if self.erasing(id) {
            return Err(crate::words::reclaim::being_erased().into());
        }
        let inbox = self.inbox.clone();
        let asked = Box::new(Reopening { id, report, by, reply });
        self.store.closed_one(id, move |info| {
            let _ = inbox.send(Msg::Reopened(asked, info.map(Box::new)));
        });
        Ok(None)
    }

    /// Closed session `r.id` was read (`None`: there is no such closed
    /// session): it is open again, asleep, its journal on disk; its CLI
    /// session leaves the history, and a repeating one is planned again.
    pub fn on_reopened(&mut self, r: Reopening, info: Option<SessionInfo>, now: Instant) {
        let Reopening { id, report, by, reply } = r;
        let answer = match info {
            // Reopened twice at once: the first one did it.
            _ if self.sessions.contains_key(&id) => Some(Message::Ok),
            // «Удалить навсегда» came first: read before it, it is gone now.
            _ if self.erasing(id) => Some(Message::Error { message: crate::words::reclaim::being_erased().into() }),
            None => Some(Message::Error { message: no_session(id) }),
            Some(info) => match by.and_then(|by| self.out_of_reach(by, &info)) {
                Some(why) => Some(Message::Error { message: format!("{}: {why}", super::door::REFUSED) }),
                None => {
                    self.take_back(info, by, report.then(|| reply.clone()), now);
                    self.bring_back_with(id, by);
                    // With `report`, the answer comes once its worktree is looked at.
                    (!report).then_some(Message::Ok)
                }
            },
        };
        if let Some(answer) = answer {
            let _ = reply.send(answer);
        }
        self.tell_watchers();
    }

    /// Closed session `info` is open again; `by`: the dispatcher bringing
    /// it back; `report`: who waits for what became of its worktree.
    /// Everything the archive took from it comes back here: its journal,
    /// its worktree (stopping the archive's tidy of it), its project, its
    /// schedule, its leave to delegate.
    fn take_back(&mut self, mut info: SessionInfo, by: Option<u64>, report: Option<Sender<Message>>, now: Instant) {
        let id = info.id;
        info.state = State::Asleep;
        // A talk was with it before it was closed: no window talks with it now (as at a start, `Hub::new`).
        info.talk = false;
        super::follow_up::held_when_back(&mut info);
        // A task whose dispatcher is gone is the user's chat now, or the
        // task of the dispatcher that brought it back.
        if info.parent.is_some_and(|p| !self.sessions.contains_key(&p)) {
            info.parent = by;
        }
        self.store.save(&info, false);
        // Its command on archive may still run: its card goes on in the chat.
        let journal = self.settling.take(id).unwrap_or_else(|| self.store.journal(id));
        let repeats = info.repeat.is_some();
        let cwd = info.cwd.clone();
        // Its project as the catalog has it now (#1123): instructions, roles,
        // a project's dispatcher's reach.
        let project = info.project.as_deref().and_then(|p| self.catalog.iter().find(|c| c.id == p)).cloned();
        let mut slot = Slot::new(info, journal);
        slot.project = project;
        self.phone_scope_changing(id);
        self.sessions.insert(id, slot);
        self.reopen_observations(id);
        let delegates = self.may_delegate(id);
        if let Some(slot) = self.sessions.get_mut(&id) {
            slot.delegates = delegates;
        }
        // The archive may have removed its worktree: it is made again.
        self.restore_tree(id, &cwd, report);
        self.board_session_back(id);
        tracing::info!(id, ?by, "session reopened from the archive");
        if repeats {
            self.repeat_back(id, now);
        }
        self.tell_history();
    }

    /// Why closed session `info` is out of dispatcher `by`'s reach, or
    /// `None` when it may see it in the archive and bring it back: what it
    /// may archive — its task or a subtask of one, for a project's
    /// dispatcher a session of its project, for the system's any chat.
    fn out_of_reach(&self, by: u64, info: &SessionInfo) -> Option<String> {
        let id = info.id;
        if matches!(info.role, Role::Dispatcher | Role::Companion) {
            return Some(format!("session {id} is no task: dispatchers and voices come back by the user"));
        }
        if self.was_task_of(info, by) {
            return None;
        }
        let system = self.sessions.get(&by).is_some_and(|s| s.info.role == Role::Dispatcher && s.info.project.is_none());
        match self.project_of_dispatcher(by) {
            Some(project) if self.project_of(info) == Some(project) => None,
            Some(_) => Some(format!("session {id} is neither the dispatcher's task nor of its project")),
            // The system's dispatcher archives the user's chats once done (`close_done`): it brings them back too.
            None if system => None,
            None => Some(format!("session {id} is not the dispatcher's task")),
        }
    }

    /// Whether closed session `info` was a task of dispatcher `by`, or a
    /// subtask of one that is open.
    fn was_task_of(&self, info: &SessionInfo, by: u64) -> bool {
        info.parent.is_some_and(|p| p == by || self.is_task_of(p, by))
    }
}

/// The answer to [`nova_agent::wire::Request::Archive`].
fn archive_of(closed: Vec<(SessionInfo, i64)>) -> Message {
    let closed_at = closed.iter().map(|(info, at)| ClosedAt { id: info.id, at: *at }).collect();
    Message::Archive { sessions: closed.into_iter().map(|(info, _)| info).collect(), closed_at }
}

#[cfg(test)]
mod tests;
