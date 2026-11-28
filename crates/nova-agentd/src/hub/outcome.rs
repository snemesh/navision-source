// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A task's parent hears how every piece of its work ended, once
//! (`docs/system-brain/subtasks.md` §7): a subtask's or a dispatcher's
//! task's turn is over, it failed, its agent fell or left mid-turn, its
//! profile was not read, the service restarted under it, the user archived
//! it at work. The parent ends its own turn after `start_task` and waits
//! for this line; an end that leaves none makes it wait for ever (#1124,
//! #1125).
//!
//! One invariant, kept here and not at each way to end: a task seen at
//! work owes its parent the line of its end ([`Owe`]), and the debt is
//! settled when a line of its end is queued for the parent. Most ends
//! queue it as they happen (the turn's end, [`super::agents`]); whatever
//! else ends work — a path that only writes the journal, or one added
//! later — is caught by [`Hub::settle_endings`] after every message the hub
//! takes in. The line is read while the journal is in memory
//! ([`Slot::read_ending`], before it is unloaded). The user's «Стоп» is
//! the user's: it settles the debt with no line ([`super::parents`]).
//!
//! A restart is an end too ([`Hub::cut_endings`]): the line is queued and
//! written down with the promises ([`super::promises`]) before the task is
//! kept asleep, so a fall between the two tells it again, never not at
//! all. A closed task's last line outlives it ([`Hub::closed_ending`]).

use super::{updates, Hub, Slot};
use crate::words::endings as say;
use nova_agent::wire::{Role, State};
use std::time::Instant;

/// What a task owes its parent ([`super::subtask::Sub`]).
#[derive(Default)]
pub(super) struct Owe {
    /// It was at work since its parent last had a line of its end.
    owed: bool,
    /// The line of its end, read while its journal was in memory.
    line: Option<String>,
}

impl Slot {
    /// Whether it works for its parent now: its agent works or waits for
    /// an answer, or its turn waits for its profile, its server or a handoff.
    /// Not its worktree being made: it was told nothing yet, and the one
    /// who asked hears whether it was made in the reply.
    fn at_work(&self) -> bool {
        matches!(self.info.state, State::Working | State::Waiting) || self.held || self.resolving.is_some() || self.handing_wait.is_some()
    }

    /// Its journal leaves memory: the line of an end it owes is read now,
    /// or it would say nothing of the turn's answer or error.
    pub(super) fn read_ending(&mut self) {
        // At work (asleep, waiting for its server or profile) it has no end
        // yet: such a wait ends by a stop, which tells nothing, or by the
        // archive, which says so itself ([`Hub::closed_ending`]).
        if self.info.parent.is_some() && self.sub.owe.owed && self.sub.owe.line.is_none() && !self.at_work() {
            self.sub.owe.line = Some(self.update_line());
        }
    }

    /// A line of it is queued for its parent: one of its end (it is not at
    /// work) settles what it owes.
    pub(super) fn ending_told(&mut self) {
        if !self.at_work() {
            self.sub.owe = Owe::default();
        }
    }
}

impl Hub {
    /// Every task that was at work and is no longer, with no line of its
    /// end queued, leaves its parent that line now; one at work owes it.
    /// After every message the hub takes in ([`Hub::tick`]), before the
    /// updates are told: it looks at the sessions in memory, nothing else.
    pub(super) fn settle_endings(&mut self) {
        let mut ended = Vec::new();
        for s in self.sessions.values_mut().filter(|s| s.info.parent.is_some()) {
            if s.at_work() {
                // A line read at an earlier end is stale: this work ends anew.
                s.sub.owe = Owe { owed: true, line: None };
            } else if s.sub.owe.owed {
                let line = s.sub.owe.line.take().unwrap_or_else(|| s.update_line());
                ended.push((s.info.parent.unwrap_or_default(), s.info.id, line));
            }
        }
        for (parent, id, line) in ended {
            tracing::info!(id, parent, "a task's work ended without its line: its parent is told now");
            self.tell_parent(parent, id, line);
        }
    }

    /// The service started again: `cut`, whose turns its restart cut, tell
    /// their parents so ([`crate::words::endings::cut_by_restart`]), and
    /// only then are they kept asleep on disk.
    pub(super) fn cut_endings(&mut self, cut: &[u64], now: Instant) {
        let mut told = false;
        for id in cut {
            let Some(s) = self.sessions.get_mut(id).filter(|s| s.info.parent.is_some()) else { continue };
            let mut brief = s.brief();
            brief.error = Some(say::cut_by_restart().into());
            s.sub.owe = Owe { owed: true, line: Some(updates::line(&brief)) };
            told = true;
        }
        self.settle_endings();
        // Written before the sessions say they sleep: one writer, in order.
        self.keep_promises();
        for id in cut {
            if let Some(s) = self.sessions.get(id) {
                self.store.save(&s.info, false);
            }
        }
        // Told at the first tick, as other promises read back; nothing else
        // may come to the hub for hours.
        if told {
            self.promises.wake_at(now);
        }
    }

    /// Session `slot` was closed (it is no longer in the hub). A task that
    /// started it waits on its result: archived at work, it hears that it
    /// will not end; its line not told yet stays, as its last word, over a
    /// restart too. A dispatcher speaks for the user, whose archive it is:
    /// a closed task's lines go, as before. Stopped by the user, it tells
    /// nothing, as a stop does.
    pub(super) fn closed_ending(&mut self, slot: &Slot) {
        let Some(parent) = slot.info.parent else { return };
        let id = slot.info.id;
        // A dispatcher above holds its line when it waited for the user ([`super::parents`]): stale now.
        if let Some(d) = self.dispatcher_over(parent) {
            d.updates.forget(id);
        }
        let Some(p) = self.sessions.get_mut(&parent) else { return };
        if slot.heard.stopped || p.info.role != Role::Chat {
            return p.updates.forget(id);
        }
        let line = match (slot.at_work(), slot.sub.owe.owed) {
            (true, _) => Some(format!("{}: {}", updates::head(id, &slot.info.title), say::archived_at_work())),
            (false, true) => Some(slot.sub.owe.line.clone().unwrap_or_else(|| slot.update_line())),
            (false, false) => None,
        };
        if let Some(line) = line {
            p.updates.note(id, line);
        }
        p.updates.closed(id);
    }
}

impl Hub {
    /// The dispatcher above chat `id` (a dispatcher's task, or any subtask
    /// under one), if any.
    fn dispatcher_over(&mut self, id: u64) -> Option<&mut Slot> {
        use super::task_door::Tree;
        let above = self.above(id)?;
        let d = above.into_iter().find(|a| self.sessions.get(a).is_some_and(|s| s.info.role == Role::Dispatcher))?;
        self.sessions.get_mut(&d)
    }
}

#[cfg(test)]
mod tests;
