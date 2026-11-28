// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a task that started subtasks hears of them
//! (`docs/system-brain/subtasks.md`): the same lines a dispatcher hears
//! ([`super::updates`]), but only what it can act on wakes it — a subtask
//! ended, failed or asks a question. A plan's step and a permission
//! (only the user gives one) wait for the next such news. It is never
//! interrupted: the lines go once its turn is over. Stopped by the user,
//! it is not woken until the user writes to it; a subtask stopped (by the
//! user or its parent) tells nothing of its stop. A dispatcher hears that
//! a subtask of its task waits for the user: it speaks to the user.
//!
//! A chat's voice companion has the chat as its parent, but it is no
//! subtask: its news is not the chat's to hear. Told as a task's, each of
//! its spoken answers woke the chat, the chat's answer went back to the
//! companion as the chat's news ([`Hub::tell_companion`]), and the two
//! spoke to each other for ever («Задача 229 … закончила: Ждём.»). The
//! chat's news still reaches the companion: that is the voice's update.

use super::{updates::{self, Attention, JournalEvent}, Hub, Slot};
use nova_agent::wire::{Role, State};

/// What session `id` hears of: the user stopped it, and nothing it was
/// told since.
#[derive(Default)]
pub(super) struct Heard {
    pub stopped: bool,
}

impl Hub {
    /// Queue task `task`'s `line` for its parent: a dispatcher hears it
    /// all, a task what wakes it ([`Self::wakes`]).
    pub(super) fn tell_parent(&mut self, parent: u64, task: u64, line: String) {
        self.queue_parent(parent, task, line, None);
    }

    pub(super) fn queue_parent(&mut self, parent: u64, task: u64, line: String, event: Option<JournalEvent>) {
        let Some(child) = self.sessions.get_mut(&task) else { return };
        // A line of its end settles what it owes ([`super::outcome`]); a stop, silently.
        child.ending_told();
        let Some(child) = self.sessions.get(&task) else { return };
        if child.heard.stopped {
            return;
        }
        if event.is_some_and(|e| e.change.attention() == Attention::WithNext) {
            // A checked plan step is already in the task's journal and progress.
            // Preserve its latest line without changing a round or asking anyone to work.
            if child.info.role != Role::Companion {
                if let Some(p) = self.sessions.get_mut(&parent).filter(|p| p.info.role != Role::Companion) {
                    p.updates.task_line(task, line, Attention::WithNext, event);
                }
            }
            return;
        }
        // A card, or a question in words (#1280): the dispatcher above hears it either way.
        // A close check's news is the user's, read in its chat: its task
        // hears it with its next turn, never woken by it — a turn of the task
        // would keep the tree at work and the check from archiving it.
        let (wakes, waits) = (self.wakes(child) && !child.sub.close_check, child.info.waits_for_user());
        let Some(p) = self.sessions.get(&parent) else { return };
        match p.info.role {
            Role::Dispatcher => return self.tell_dispatcher(parent, task, line, event),
            // A chat's news reaches its companion by [`Hub::tell_companion`].
            Role::Companion => return,
            // Its companion is no subtask of it: see the module's words.
            Role::Chat if self.sessions.get(&task).is_some_and(|c| c.info.role == Role::Companion) => return,
            Role::Chat => {
                let p = self.sessions.get_mut(&parent).expect("looked up above");
                let attention = if wakes { Attention::Wake } else { Attention::WithNext };
                if !p.updates.task_line(task, line.clone(), attention, event) { return; }
            }
        }
        self.tell_dispatcher_above(task, &line, waits);
    }

    /// Queue what the user said to task `task` themselves for its parent:
    /// a dispatcher hears it at once, a task with its next news.
    pub(super) fn tell_parent_said(&mut self, parent: u64, task: u64, line: String) {
        if self.sessions.get(&task).is_some_and(|s| s.info.role == Role::Companion) {
            return;
        }
        let Some(p) = self.sessions.get_mut(&parent) else { return };
        match p.info.role {
            Role::Dispatcher => {
                p.updates.heard(task, line);
                p.round.news();
            }
            Role::Chat => p.updates.heard_quiet(task, line),
            Role::Companion => {}
        }
    }

    /// Whether `child`'s news is worth a turn of its parent: its turn is
    /// over (well or not) or it asks a question; not a step of its plan or
    /// a permission, which only the user gives.
    fn wakes(&self, child: &Slot) -> bool {
        use super::task_door::Tree;
        match child.info.state {
            State::Working => false,
            State::Waiting => child.pending.iter().any(|a| self.asks(child.info.id, a)),
            State::Idle | State::Asleep | State::Unknown => true,
        }
    }

    /// A subtask (at any depth) of a dispatcher's task waits for the user,
    /// or its line the dispatcher holds changed: the dispatcher hears it,
    /// as «Задача 2 → …», for it speaks to the user.
    fn tell_dispatcher_above(&mut self, task: u64, line: &str, waits: bool) {
        use super::task_door::Tree;
        let Some(above) = self.above(task) else { return };
        let Some(at) = above.iter().position(|id| self.sessions.get(id).is_some_and(|s| s.info.role == Role::Dispatcher)) else { return };
        let (dispatcher, top) = (above[at], if at == 0 { return } else { above[at - 1] });
        let Some(head) = self.sessions.get(&top).map(|s| updates::head(top, &s.info.title)) else { return };
        let Some(d) = self.sessions.get_mut(&dispatcher) else { return };
        if waits || d.updates.has(task) {
            d.updates.note(task, format!("{head} → {line}"));
            d.round.news();
        }
    }

    /// Session `id` was stopped: it is not woken by its subtasks' news, nor
    /// tells its parent of the stop, until it is told something again.
    pub(super) fn stopped_by_user(&mut self, id: u64) {
        if let Some(slot) = self.sessions.get_mut(&id) {
            slot.heard.stopped = true;
            // A restart reconciles interrupted work, never a turn the user stopped.
            slot.round.handling_updates = false;
        }
    }
}

impl Slot {
    /// A task with its subtasks' news that may hear it now: something that
    /// wakes it is queued and the user did not stop it (its own turn being
    /// over is the caller's to see).
    pub(super) fn parent_may_hear(&self) -> bool {
        self.updates.wakes() && !self.heard.stopped
    }

    /// It is told something: the user's stop is over.
    pub(super) fn heard_again(&mut self) {
        self.heard.stopped = false;
    }
}
