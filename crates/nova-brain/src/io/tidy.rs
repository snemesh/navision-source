// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The service's answers to «Архивировать завершённые»
//! a read-only review subtask and «Проверить и закрыть» ([`crate::tidy`]): each request goes out on the
//! worker's thread and its answer, or why none came, back to the window.

use super::{Res, Worker};
use nova_agent::{
    wire::{Message, Request},
    Provider,
};

impl Worker {
    /// The project's finished sessions.
    pub(super) fn finished(&mut self, project: String, scan: u64) {
        let reply = self.request(Request::Finished { project }, false).and_then(|m| match m {
            Message::Finished { sessions, kept } => Ok(crate::tidy::Found { sessions, kept }),
            other => Err(super::answer(other)),
        });
        self.send(Res::Finished(scan, reply));
    }

    /// Each offered tree goes in one checked close, with the same grouping on restore.
    pub(super) fn archive_finished(&mut self, project: String, scan: u64, sessions: Vec<nova_agent::finished::Done>) {
        use crate::words::tidy as w;
        let total = sessions.len();
        let mut groups = std::collections::BTreeMap::new();
        for session in sessions {
            let root = session.root.unwrap_or(session.id);
            let (title, subtasks) = groups.entry(root).or_insert_with(|| (String::new(), Vec::new()));
            if root == session.id { *title = session.title; } else { subtasks.push(session.id); }
        }
        let mut archived = 0;
        let mut problems = Vec::new();
        for (id, (title, mut subtasks)) in groups {
            subtasks.sort_unstable();
            let count = 1 + subtasks.len();
            let req = Request::ArchiveFinished { project: project.clone(), id, subtasks };
            match self.request(req, false) {
                Ok(Message::Ok) => archived += count,
                Ok(Message::Kept { branch, why, .. }) => {
                    archived += count;
                    self.send(Res::Kept { branch, why });
                }
                reply => {
                    let why = match reply {
                        Ok(Message::DoneCheck { check }) => check.holds.join(", "),
                        Ok(other) => super::answer(other),
                        Err(err) => err,
                    };
                    problems.push(format!("{title} #{id} — {why}"));
                }
            }
        }
        let mut lines = vec![w::archived(&w::tasks(archived))];
        if !problems.is_empty() {
            lines.push(w::unconfirmed(&w::tasks(total - archived)));
            lines.extend(problems.into_iter().take(5));
        }
        self.send(Res::ArchivedFinished(scan, lines));
        self.list();
    }

    /// A subtask of chat `parent` on agent and model `on` (`None`: the
    /// parent's): a read-only review: its id.
    pub(super) fn review(&mut self, parent: u64, task: String, on: Option<(Provider, String)>) {
        let (provider, model) = on.map_or((None, None), |(p, m)| (Some(p), Some(m)));
        let ask = Request::Subtask { parent, task, provider, profile: None, model, cwd: None, plan: true, key: None, closes: false };
        let reply = self.request(ask, false).and_then(|m| match m {
            Message::Created { id } => Ok(id),
            other => Err(super::answer(other)),
        });
        self.send(Res::Review(reply));
        self.list();
    }

    /// «Проверить и закрыть» of chat `id`: the service looks itself, then
    /// archives it or starts one subtask for what is missing.
    pub(super) fn close_check(&mut self, id: u64) {
        let reply = self.request(Request::CloseCheck { id }, false).and_then(|m| match m {
            Message::CloseChecked { check } => Ok(check),
            other => Err(super::answer(other)),
        });
        self.send(Res::CloseChecked(reply));
        self.list();
    }
}
