// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Допуск на стол пользователя ([`nova_agent::user_desk`]): a dispatcher
//! lends the user's own desktop to one of its tasks, when the user wrote
//! down beforehand that it may — on «Автопилот», or in a turn the user's
//! own words started (they asked for it in the conversation); the
//! compositor asks here whose lease the process asking for the desktop
//! works under.
//!
//! Who may do what, whichever door a request comes by:
//! - lend: the dispatcher's door only, by the dispatcher whose CLI the
//!   caller descends from as the kernel says (never «the only one»), with
//!   the user's consent on, on autopilot or in a turn of the person's own
//!   words ([`super::Slot::person_spoke`]), to its own task, with a reason
//!   and a bounded time;
//! - take back: that dispatcher, for its tasks; the user, from the task's
//!   card (the user's door, a caller no agent's process stands above);
//! - the consent: the user's door from Settings, no agent above the caller;
//! - whose lease a process works under: the user's door, no agent above
//!   the caller (the compositor); its ancestors are read here, never taken
//!   from the wire.
//!
//! A lease ends by itself: its time (one deadline, the nearest of them),
//! its task closed, its dispatcher's autopilot off or the dispatcher
//! closed, the consent taken back, the service started again. Every lend
//! and end goes to the service's log and to the record the user reads
//! ([`record`]).

mod record;

use super::{no_session, Hub};
use crate::{doors::Door, server::Client};
use nova_agent::{
    user_desk::{self as desk, Act, Event, Lease, LogEntry, State},
    wire::{Message, Role},
};
use std::{collections::HashMap, path::Path, time::Instant};

#[derive(Default)]
pub(super) struct Desk {
    kept: record::Kept,
    disk: record::Disk,
    /// When each lease alive ends, in hub time (the lease itself is the task's [`nova_agent::wire::SessionInfo::user_desk`]).
    due: HashMap<u64, Instant>,
}

/// Why `act` is refused by the dispatcher's door, if it is: the user's own
/// words and the compositor's question are not a dispatcher's. Its own
/// tasks are checked by the door ([`super::door`]).
pub(super) fn dispatcher_refusal(act: &Act) -> Option<&'static str> {
    match act {
        Act::Grant { .. } | Act::Revoke { .. } | Act::List => None,
        Act::Consent { .. } => Some("the consent to lend the user's desktop is the user's alone, in Settings"),
        Act::Lease { .. } => Some("whose lease a process works under is the compositor's question"),
    }
}

impl Hub {
    /// At start: the record kept beside the sessions; leases the sessions
    /// kept end, as the service that lent them is gone.
    pub fn set_user_desk_record(&mut self, state: &Path, now: Instant) {
        self.user_desk.disk = record::Disk::at(state.join(record::FILE));
        self.user_desk.kept = self.user_desk.disk.load();
        let kept: Vec<u64> = self.sessions.values().filter(|s| s.info.user_desk.is_some()).map(|s| s.info.id).collect();
        for task in kept {
            self.end_lease(task, Event::Restarted, now);
        }
    }

    /// A request about the user's desktop.
    pub(super) fn user_desk(&mut self, client: &Client, act: Act, now: Instant) -> Result<Message, String> {
        match act {
            Act::Grant { task, why, minutes } => self.lend_desk(client, task, &why, minutes, now)?,
            Act::Revoke { task } => self.take_lease_back(client, task, now)?,
            Act::List => {}
            Act::Consent { on } => self.desk_consent(client, on, now)?,
            Act::Lease { pid, chain } => return self.lease_of(client, pid, &chain, now),
        }
        Ok(self.desk_state(client))
    }

    fn lend_desk(&mut self, client: &Client, task: u64, why: &str, minutes: Option<u32>, now: Instant) -> Result<(), String> {
        if client.door != Door::Dispatcher {
            return Err("the user's desktop is lent by a dispatcher, through its own tools".into());
        }
        // Its own CLI's descendant, never «the only dispatcher there is»: a task with full access could reach this door.
        let me = self.dispatcher_by_chain(client).ok_or("only a dispatcher's own tools lend the user's desktop")?;
        if !self.user_desk.kept.consent.on {
            return Err("the user has not allowed lending their desktop (Настройки → Диспетчер → «Допуск на мой стол»): \
                        desk_use(\"user\") in the task asks the user in a window instead"
                .into());
        }
        // Off autopilot only the person's own words in this turn ask for it: not the service's news, a task's
        // word or the dispatcher's own idea. Which words they were is the dispatcher's to read (`docs/shell/agent-desk.md`).
        let asked = self.sessions.get(&me).is_some_and(|s| s.info.autopilot || s.person_spoke());
        if !asked {
            return Err("the user's desktop is lent only when the user asked for it in this conversation, in a turn their own words \
                        started (or on autopilot): otherwise the task's desk_use(\"user\") asks the user in a window"
                .into());
        }
        let slot = self.sessions.get(&task).ok_or_else(|| no_session(task))?;
        if task == me || !self.is_task_of(task, me) || slot.info.role != Role::Chat {
            return Err(format!("session {task} is not this dispatcher's task"));
        }
        let why = desk::reason(why);
        if why.is_empty() {
            return Err("why is required: what the task will do on the user's desktop and what for".into());
        }
        let minutes = desk::minutes(minutes)?;
        let wall = self.wall(now);
        let until = wall + i64::from(minutes) * 60_000;
        if self.sessions.get(&task).and_then(|s| s.info.user_desk.as_ref()).is_some() {
            // Lent again: the old lease ends in the record, the new one begins.
            self.end_lease(task, Event::Revoked, now);
        }
        let lease = Lease { task, by: me, why, until, since: wall };
        let autopilot = self.sessions.get(&me).is_some_and(|s| s.info.autopilot);
        tracing::info!(task, dispatcher = me, until, autopilot, why = lease.why, "user desk: lent to a task");
        self.note_lease(&lease, Event::Granted, wall);
        let at = self.due_at(until, now);
        self.user_desk.due.insert(task, at);
        if let Some(slot) = self.sessions.get_mut(&task) {
            slot.info.user_desk = Some(lease);
            self.store.save(&slot.info, false);
        }
        Ok(())
    }

    fn take_lease_back(&mut self, client: &Client, task: u64, now: Instant) -> Result<(), String> {
        let event = match client.door {
            Door::Dispatcher => {
                let me = self.dispatcher_by_chain(client).ok_or("only a dispatcher's own tools take a lease back")?;
                if !self.is_task_of(task, me) {
                    return Err(format!("session {task} is not this dispatcher's task"));
                }
                Event::Revoked
            }
            Door::Full => {
                self.not_by_an_agent(client, "take the user's desktop back")?;
                Event::RevokedByUser
            }
            Door::Task => return Err("a task does not lend or take back the user's desktop".into()),
        };
        self.sessions.get(&task).ok_or_else(|| no_session(task))?;
        self.end_lease(task, event, now);
        Ok(())
    }

    fn desk_consent(&mut self, client: &Client, on: bool, now: Instant) -> Result<(), String> {
        if client.door != Door::Full {
            return Err("the consent to lend the user's desktop is the user's alone, in Settings".into());
        }
        self.not_by_an_agent(client, "change the consent to lend the user's desktop")?;
        if self.user_desk.kept.consent.on == on {
            return Ok(());
        }
        let wall = self.wall(now);
        tracing::info!(on, "user desk: the user's consent to lend their desktop changed");
        self.user_desk.kept.consent = desk::Consent { on, since: on.then_some(wall) };
        if !on {
            self.end_leases(|_| true, Event::ConsentOff, now);
        }
        self.user_desk.disk.save(&self.user_desk.kept);
        Ok(())
    }

    /// Whose lease process `pid` (its ancestors `chain`) works under: the
    /// task whose CLI it descends from, while its lease is alive.
    fn lease_of(&mut self, client: &Client, pid: u32, chain: &[u32], now: Instant) -> Result<Message, String> {
        if client.door != Door::Full {
            return Err("whose lease a process works under is the compositor's question".into());
        }
        self.not_by_an_agent(client, "ask whose lease a process works under")?;
        // The time first: a lease whose deadline has not fired yet is no lease.
        self.expire_leases(now);
        let wall = self.wall(now);
        let of = |s: &&super::Slot| s.agent.as_ref().and_then(|a| a.pid()).is_some_and(|p| chain.contains(&p));
        let lease = self.sessions.values().filter(of).find_map(|s| s.info.user_desk.clone()).filter(|l| l.until > wall);
        tracing::info!(pid, task = lease.as_ref().map(|l| l.task), "user desk: the compositor asked whose lease a process works under");
        let state = State { consent: self.user_desk.kept.consent.clone(), leases: lease.into_iter().collect(), log: Vec::new() };
        Ok(Message::UserDesk { state: Box::new(state) })
    }

    /// The consent, the leases and the record as `client` may see them: all by
    /// the user's door; by the dispatcher's its own tasks' and lends.
    fn desk_state(&self, client: &Client) -> Message {
        let me = (client.door == Door::Dispatcher).then(|| self.dispatcher_by_chain(client));
        let mine = |by: u64| me.is_none_or(|me| me == Some(by));
        let leases = self.sessions.values().filter_map(|s| s.info.user_desk.clone()).filter(|l| mine(l.by)).collect();
        let log = match client.door {
            Door::Task => Vec::new(),
            _ => self.user_desk.kept.log.iter().filter(|e| mine(e.by)).cloned().collect(),
        };
        Message::UserDesk { state: Box::new(State { consent: self.user_desk.kept.consent.clone(), leases, log }) }
    }

    /// Refused when an agent's process (or the service's) stands above the caller.
    fn not_by_an_agent(&self, client: &Client, what: &str) -> Result<(), String> {
        match self.agent_above(client) {
            Some(agent) => {
                tracing::warn!(agent, what, "user desk: asked by an agent's own process, refused");
                Err(format!("only the user may {what}, from their own windows"))
            }
            None => Ok(()),
        }
    }

    /// The dispatcher whose CLI `client` descends from.
    fn dispatcher_by_chain(&self, client: &Client) -> Option<u64> {
        let of = |s: &&super::Slot| s.info.role == Role::Dispatcher && s.agent.as_ref().and_then(|a| a.pid()).is_some_and(|p| client.chain.contains(&p));
        self.sessions.values().find(of).map(|s| s.info.id)
    }

    /// Task `task`'s lease ends for `event` (nothing when it has none).
    pub(super) fn end_lease(&mut self, task: u64, event: Event, now: Instant) {
        self.user_desk.due.remove(&task);
        let Some(slot) = self.sessions.get_mut(&task) else { return };
        let Some(lease) = slot.info.user_desk.take() else { return };
        self.store.save(&slot.info, false);
        tracing::info!(task, dispatcher = lease.by, event = event.words(), "user desk: a lease ended");
        let wall = self.wall(now);
        self.note_lease(&lease, event, wall);
    }

    /// Every lease `which` picks ends for `event`.
    pub(super) fn end_leases(&mut self, which: impl Fn(&Lease) -> bool, event: Event, now: Instant) {
        let ending: Vec<u64> = self.sessions.values().filter(|s| s.info.user_desk.as_ref().is_some_and(&which)).map(|s| s.info.id).collect();
        for task in ending {
            self.end_lease(task, event, now);
        }
    }

    /// A session closes: its own lease ends, and so do the leases it lent as a dispatcher.
    pub(super) fn user_desk_closing(&mut self, id: u64, now: Instant) {
        self.end_lease(id, Event::TaskEnded, now);
        self.end_leases(|l| l.by == id, Event::AutopilotOff, now);
    }

    /// Dispatcher `id`'s autopilot went off: what it lent ends.
    pub(super) fn user_desk_autopilot_off(&mut self, id: u64, now: Instant) {
        self.end_leases(|l| l.by == id, Event::AutopilotOff, now);
    }

    /// The wall clock jumped: the leases' ends are worked out anew from their wall time.
    pub(super) fn plan_leases(&mut self, now: Instant) {
        let kept: Vec<(u64, i64)> = self.sessions.values().filter_map(|s| s.info.user_desk.as_ref().map(|l| (s.info.id, l.until))).collect();
        for (task, until) in kept {
            let at = self.due_at(until, now);
            self.user_desk.due.insert(task, at);
        }
        self.expire_leases(now);
    }

    pub(super) fn user_desk_deadline(&self) -> Option<Instant> {
        self.user_desk.due.values().min().copied()
    }

    /// The leases whose time came end.
    pub(super) fn expire_leases(&mut self, now: Instant) {
        let due: Vec<u64> = self.user_desk.due.iter().filter(|(_, at)| **at <= now).map(|(id, _)| *id).collect();
        for task in due {
            self.end_lease(task, Event::Expired, now);
        }
    }

    /// How many tasks the user's desktop is lent to now (the top bar's mark).
    pub(super) fn leases_alive(&self) -> usize {
        self.sessions.values().filter(|s| s.info.user_desk.is_some()).count()
    }

    fn note_lease(&mut self, lease: &Lease, event: Event, at: i64) {
        let title = self.sessions.get(&lease.task).map(|s| s.info.title.clone()).unwrap_or_default();
        let entry = LogEntry { at, event, task: lease.task, title, by: lease.by, why: lease.why.clone(), until: lease.until };
        self.user_desk.kept.note(entry);
        self.user_desk.disk.save(&self.user_desk.kept);
    }
}

#[cfg(test)]
mod tests;
