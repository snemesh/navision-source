// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The phone's narrow operations on a project's Dispatcher mode and on its tasks (docs/phone/b2-manage.md): each one
//! checks that the session is of the project and of the right kind, then calls the consumer the desktop's own request
//! reaches — `configure` for the mode, the user's door for a task action. No request allowlist is opened: `Hub::phone`
//! still takes only what it took before.
use super::Hub;
use crate::server::Client;
use nova_agent::{at_work::Working, wire::{Message, Request, Role, SessionInfo, ARCHIVE_SHOWN}, Autonomy};
use std::{sync::mpsc::Sender, time::Instant};

/// Why the phone's switch of a Dispatcher's mode was not made. Nothing changed in any of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModeRefused {
    /// Not a Dispatcher session of that project.
    Scope,
    /// Its mode is not the one the phone switches from (changed since it was read).
    Stale,
    /// Its CLI does not offer that mode.
    Unoffered,
    /// The consumer refused it.
    Consumer(String),
}

/// A task action the phone may ask: the desktop task menu, less «Проверить и закрыть» and the review subtask (only the
/// user's windows ask those) and «Удалить навсегда» (a Dispatcher's tasks are archived, not erased).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskAct {
    /// «В архив» with everything under it (`Request::CloseTree`).
    Archive { with_work: bool },
    /// «Отложить» until a Unix ms, `None`: back now (`Request::Snooze`).
    Snooze { until: Option<i64> },
    /// «Стоп» (`Request::Interrupt`).
    Stop,
    /// «Переименовать» (`Request::Rename`).
    Rename { title: String },
}

impl TaskAct {
    fn request(self, id: u64) -> Request {
        match self {
            Self::Archive { with_work } => Request::CloseTree { id, with_work },
            Self::Snooze { until } => Request::Snooze { id, until },
            Self::Stop => Request::Interrupt { id },
            Self::Rename { title } => Request::Rename { id, title },
        }
    }
}

/// Whether `info` is a task the phone may act on: a chat (a Dispatcher's task, a subtask, the user's chat of the
/// project), never a Dispatcher or a voice.
fn task(info: &SessionInfo) -> bool { info.role == Role::Chat }

impl Hub {
    /// The mode of Dispatcher session `id` of `project` and the modes its CLI offers, in the window's menu order
    /// (`Autonomy::MENU`); `None`: no Dispatcher of that project has that id.
    pub fn phone_mode_of(&self, project: &str, id: u64) -> Option<(Autonomy, Vec<Autonomy>)> {
        let info = &self.sessions.get(&id)?.info;
        if info.role != Role::Dispatcher || self.project_of(info) != Some(project) { return None; }
        let offered = info.provider.adapter().map_or(&Autonomy::ALL[..], |a| a.modes());
        Some((info.autonomy, Autonomy::MENU.into_iter().filter(|m| offered.contains(m)).collect()))
    }

    /// Switches Dispatcher `id` of `project` from `from` to `to` as its window's mode chip does (`configure`): a switch
    /// across «Без вопросов» starts its agent again (`dispatch_access::restarts`), the rest the running CLI takes.
    pub fn phone_mode(&mut self, project: &str, id: u64, from: Autonomy, to: Autonomy) -> Result<(), ModeRefused> {
        let (now, offered) = self.phone_mode_of(project, id).ok_or(ModeRefused::Scope)?;
        if now != from { return Err(ModeRefused::Stale); }
        if !offered.contains(&to) { return Err(ModeRefused::Unoffered); }
        self.configure(id, None, Some(to)).map_err(ModeRefused::Consumer)?;
        tracing::info!(id, project, ?from, ?to, "phone: the dispatcher's mode switched");
        self.tell_watchers();
        Ok(())
    }

    /// Whether session `id` is an open task of `project`.
    pub fn phone_task_of(&self, project: &str, id: u64) -> bool {
        self.sessions.get(&id).is_some_and(|s| task(&s.info) && self.project_of(&s.info) == Some(project))
    }

    /// The voice of task `id` of `project` (`Request::Companion`, as the window asks it when the person talks in a chat),
    /// made now if it has none (docs/phone/b2-companion.md). `Forbidden`: no session of that project; `InvalidRequest`: a
    /// session with no voice of its own — a Dispatcher is talked to itself, a voice is one already.
    pub fn phone_companion(&mut self, project: &str, id: u64) -> Result<u64, nova_phone::ErrorCode> {
        use nova_phone::ErrorCode;
        if !self.phone_member(project, id) { return Err(ErrorCode::Forbidden); }
        if !self.phone_task_of(project, id) { return Err(ErrorCode::InvalidRequest); }
        let made = self.companion_of(id).is_none();
        let voice = self.companion(id).map_err(|why| { tracing::warn!(id, project, %why, "phone: no voice made for a task"); ErrorCode::Unavailable })?;
        if made {
            tracing::info!(id, voice, project, "phone: a task's voice made");
            self.tell_watchers();
        }
        Ok(voice)
    }

    /// Who works in session `id`'s tree, which an archive without the work would leave, and how many sessions go with
    /// it (it included); `None`: nothing works there.
    pub fn phone_at_work(&self, id: u64) -> Option<(usize, Vec<Working>)> {
        let working = self.working_in(id);
        (!working.is_empty()).then(|| (1 + self.under(id).len(), working))
    }

    /// `act` on task `id` of `project` by the user's door, as the window's task menu asks it; the answer goes to
    /// `reply` (`Message::AtWork` for an archive of work not `with_work`).
    pub fn phone_task(&mut self, client: &Client, project: &str, id: u64, act: TaskAct, reply: Sender<Message>, now: Instant) {
        if !self.phone_task_of(project, id) {
            let _ = reply.send(Message::Error { message: "phone project scope refused".into() });
            return;
        }
        self.handle(client, act.request(id), reply, now);
    }

    /// The tasks of `project` as `Tasks` lists them, each with its snooze (Unix ms).
    pub fn phone_rows(&self, client: &Client, project: &str) -> Result<Vec<(nova_phone::Task, Option<i64>)>, nova_phone::ErrorCode> {
        let nova_phone::Body::Tasks { tasks, .. } = self.phone_list(client, project, Request::List)? else { return Err(nova_phone::ErrorCode::Unknown) };
        Ok(tasks.into_iter().map(|t| { let snoozed = self.sessions.get(&t.session).and_then(|s| s.info.snoozed); (t, snoozed) }).collect())
    }

    /// The closed sessions, read on the store's thread after the writes before them, the latest archived first.
    pub fn phone_closed(&self, done: Sender<Vec<(SessionInfo, i64)>>) {
        self.store.closed(usize::MAX, move |closed| { let _ = done.send(closed); });
    }

    /// Closed session `id`'s description, read as [`Hub::phone_closed`] does (`None`: no such closed session).
    pub fn phone_closed_one(&self, id: u64, done: Sender<Option<SessionInfo>>) {
        self.store.closed_one(id, move |info| { let _ = done.send(info); });
    }

    /// Whether closed session `info` is an archived task of `project` the phone may bring back.
    pub fn phone_restorable(&self, project: &str, info: &SessionInfo) -> bool {
        task(info) && !self.sessions.contains_key(&info.id) && self.project_of(info) == Some(project)
    }

    /// The archived tasks of `project` among `closed` (as [`Hub::phone_closed`] read them), the latest first, a page a
    /// person reads (`ARCHIVE_SHOWN`).
    pub fn phone_archived(&self, project: &str, closed: Vec<(SessionInfo, i64)>) -> Vec<(SessionInfo, i64)> {
        closed.into_iter().filter(|(info, _)| self.phone_restorable(project, info)).take(ARCHIVE_SHOWN).collect()
    }

    /// Brings archived task `info` of `project` back by the user's door («Вернуть»), asleep; the answer goes to `reply`.
    pub fn phone_restore(&mut self, client: &Client, project: &str, info: &SessionInfo, reply: Sender<Message>, now: Instant) {
        if !self.phone_restorable(project, info) {
            let _ = reply.send(Message::Error { message: "phone project scope refused".into() });
            return;
        }
        self.handle(client, Request::Reopen { id: info.id, report: false }, reply, now);
    }
}

#[cfg(test)]
#[path = "phone_manage_tests.rs"]
mod tests;
