// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the service says of a board by itself, by events and never a
//! timer: the digest ahead of a session's first word, a note told to the
//! project's dispatcher and to the work it is written for, the user's
//! change of the plan, and a planned work that may start now.
//!
//! The lines go by the updates every session has ([`super::super::updates`]):
//! told once each, kept over a restart, a session never cut into in the
//! middle of its turn. A contract or a finding wakes the work it is for
//! once that work's turn is over; a decision goes with its next news. Words
//! written on another model server are not told ([`Reader::reads`]).

use super::super::{updates, Hub};
use crate::words::board as say;
use nova_agent::{
    board::digest::{digest, Reader},
    wire::Role,
};

impl Hub {
    /// The digest of its project's board, ahead of session `id`'s first
    /// word (`source`: the service's own word is none): the task hears who
    /// works beside it before it starts. Its journal keeps the message as
    /// it was said. A session whose first word waits for its model server
    /// is named then ([`super::super::queue`]) and misses the digest: its
    /// `project` tool tells it the same.
    pub(in crate::hub) fn board_ahead(&self, id: u64, source: Option<&str>) -> Option<String> {
        let info = &self.sessions.get(&id).filter(|_| source.is_none())?.info;
        if info.role != Role::Chat || !info.title.is_empty() {
            return None;
        }
        let project = self.project_of(info)?;
        let board = self.boards.held.get(project)?;
        if board.goal.is_empty() && board.items.is_empty() && board.standing().next().is_none() {
            return None;
        }
        let name = self.catalog.iter().find(|p| p.id == project).map_or("", |p| p.name.as_str());
        let me = Reader { session: Some(id), profile: info.profile.as_deref() };
        Some(digest(board, name, me, &|s| self.board_facts(s), &|s| self.board_place(s)))
    }

    /// The dispatcher of project `project`, if it has one now.
    fn board_dispatcher(&self, project: &str) -> Option<u64> {
        self.sessions.values().find(|s| s.info.role == Role::Dispatcher && s.info.project.as_deref() == Some(project)).map(|s| s.info.id)
    }

    /// Note `id` of project `project`'s board was written: its dispatcher
    /// and the sessions of the open works it is for hear of it — never its
    /// author.
    pub(super) fn board_note_told(&mut self, project: &str, id: u64) {
        let Some(board) = self.boards.held.get(project) else { return };
        let Some(note) = board.notes.iter().find(|n| n.id == id).cloned() else { return };
        let revision = board.revision;
        let works = note.for_items.iter().filter_map(|id| board.item(id))
            .filter(|item| board.stand(item, &|s| self.board_facts(s)).open())
            .filter_map(|item| item.session);
        let mut to: Vec<u64> = self.board_dispatcher(project).into_iter().chain(works).filter(|s| Some(*s) != note.author.session).collect();
        to.dedup();
        let title = note.author.session.and_then(|id| self.sessions.get(&id)).filter(|s| s.info.profile == note.author.profile)
            .map(|s| s.info.title.clone()).unwrap_or_default();
        for session in to {
            // A work's task not yet told its first word reads the note in its digest ([`Hub::board_ahead`]).
            let Some(slot) = self.sessions.get_mut(&session).filter(|s| s.info.role == Role::Dispatcher || !s.info.title.is_empty()) else { continue };
            let reads = Reader { session: Some(session), profile: slot.info.profile.as_deref() }.reads(&note.author);
            let source = updates::BoardNote::new(project, &note, revision, reads);
            let line = source.line(&title, reads.then_some(note.text.as_str()));
            // Kept while its hearer is open: the note stands on the board though its author is archived.
            let wakes = slot.updates.board_note(session, line, source);
            if wakes && slot.info.role == Role::Dispatcher {
                slot.round.news();
            }
        }
    }

    /// The user changed project `project`'s plan: the goal written now,
    /// work `planned` (`true`: a new one), work `dropped` and why. The
    /// project's dispatcher hears it as news; the task doing a changed work
    /// hears it with its next news, and one whose work was dropped at once.
    pub(super) fn board_plan_told(&mut self, project: &str, goal: Option<&str>, planned: Option<(&str, bool)>, dropped: Option<(&str, &str)>) {
        let Some(board) = self.boards.held.get(project) else { return };
        let named = |id: &str| board.item(id).map_or_else(|| id.to_string(), |item| format!("{} «{}»", item.id, item.title));
        // A changed work is open (an ended one is never changed), a dropped one has just ended.
        let session = |id: &str| board.item(id).and_then(|item| item.session);
        let mut parts = Vec::new();
        let mut tasks = Vec::new();
        if let Some(goal) = goal {
            parts.push(say::goal_set(goal));
        }
        if let Some((id, new)) = planned {
            parts.push(if new { say::work_added(&named(id)) } else { say::work_changed(&named(id)) });
            tasks.extend(session(id).map(|s| (s, false)));
        }
        if let Some((id, why)) = dropped {
            parts.push(say::work_dropped(&named(id), why));
            tasks.extend(session(id).map(|s| (s, true)));
        }
        if parts.is_empty() {
            return;
        }
        let line = say::user_planned(&parts.join("; "));
        if let Some(d) = self.board_dispatcher(project) {
            if let Some(slot) = self.sessions.get_mut(&d) {
                slot.updates.warn(d, line.clone());
                slot.round.news();
            }
        }
        for (task, wakes) in tasks {
            // A task not yet told its first word reads the plan in its digest ([`Hub::board_ahead`]).
            let Some(slot) = self.sessions.get_mut(&task).filter(|s| s.info.role != Role::Dispatcher && !s.info.title.is_empty()) else { continue };
            match wakes {
                true => slot.updates.warn(task, line.clone()),
                false => slot.updates.warn_quiet(task, line.clone()),
            }
        }
    }

    /// Which planned works of project `project` may start is looked at
    /// again; `tell`: one that may start now and could not before is told
    /// to the project's dispatcher. What may start as the boards are read
    /// at the service's start is remembered then: what was free before is
    /// no news, and the first change after the start is news like any other.
    pub(super) fn board_ready_told(&mut self, project: &str, tell: bool) {
        let Some(board) = self.boards.held.get(project) else { return };
        let now: Vec<(String, String)> = board.ready(&|s| self.board_facts(s)).iter().map(|i| (i.id.clone(), i.title.clone())).collect();
        let before = self.boards.ready.insert(project.to_string(), now.iter().map(|(id, _)| id.clone()).collect());
        let (true, Some(before), Some(dispatcher)) = (tell, before, self.board_dispatcher(project)) else { return };
        let Some(slot) = self.sessions.get_mut(&dispatcher) else { return };
        for (id, title) in now.iter().filter(|(id, _)| !before.contains(id)) {
            slot.updates.warn(dispatcher, say::ready(&format!("{id} «{title}»")));
            slot.round.news();
        }
    }

    /// Session `task` went to the archive while its work `work` («w3 «…»»)
    /// had its goal open: the project's dispatcher decides, and is woken
    /// for it — nothing else would start the work again or drop it, and the
    /// works after it wait for that.
    pub(super) fn board_unsettled_told(&mut self, project: &str, work: &str, task: u64) {
        let Some(dispatcher) = self.board_dispatcher(project) else { return };
        let Some(slot) = self.sessions.get_mut(&dispatcher) else { return };
        slot.updates.warn(dispatcher, say::unsettled(work, task));
        slot.round.news();
    }

    /// Session `session`'s goal was written: a work after its own may be free now.
    pub(in crate::hub) fn board_goal_moved(&mut self, session: u64) {
        let Some(project) = self.sessions.get(&session).and_then(|s| self.project_of(&s.info)).map(String::from) else { return };
        self.board_ready_told(&project, true);
    }
}
