// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One event of an agent, taken in by its session: the session's state
//! first ([`Slot::take`]), then the journal and what it tells
//! ([`Slot::journal`]). The hub tells the rest ([`super::Hub::on_event`]).

use super::super::Slot;
use super::super::{limits::Login, updates::{Change, JournalEvent}};
use nova_agent::{
    wire::{Item, Notice, NoticeKind, State},
    Event, Limits, Progress,
};

/// What the session's state made of an event.
pub(in super::super) struct Took {
    /// The description changed in a way kept at once (the agent's own
    /// session id, a mode it chose).
    pub save_now: bool,
    /// The agent ended while at work, and not well: its exit code.
    pub crashed: Option<Option<i32>>,
    /// An account's limits, heard by a chat on it (not on a profile's server).
    pub heard: Option<(Login, Limits)>,
}

/// What the journal of an event tells.
pub(in super::super) struct Told {
    /// For the watchers: the session's notice of a turn's end, a failure, an ask.
    pub notice: Option<Notice>,
    /// For a task's dispatcher: its line of the task's news.
    pub news: Option<(u64, String, JournalEvent)>,
    /// A turn over or the agent gone: the description is kept and the
    /// session's server may take a waiting task.
    pub turn_over: bool,
    /// A task's turn whose end may ask the person: for the service model
    /// ([`super::super::asks`]).
    pub doubt: Option<super::super::asks::Doubt>,
}

impl Slot {
    /// Whether a dispatcher hears of its task's `event`: a turn's end, an
    /// approval, a step of the plan done. Asked before [`Slot::take`]
    /// moves the plan on.
    pub(in super::super) fn news(&self, event: &Event) -> Option<Change> {
        let done_before = self.info.plan.map_or(0, |p| p.done);
        match event {
            Event::TurnFinished { ok: true, .. } => Some(Change::Finished),
            Event::TurnFinished { ok: false, .. } => Some(Change::Failed),
            Event::Approval(_) => Some(Change::Card),
            Event::Plan { items } if Progress::of(items).done > done_before => Some(Change::Plan),
            _ => None,
        }
    }

    /// The session's state takes `event`. `None`: the event repeats what
    /// is known (Codex says its limits after every step) and goes no further.
    pub(in super::super) fn take(&mut self, event: &Event) -> Option<Took> {
        let mut took = Took { save_now: false, crashed: None, heard: None };
        match event {
            Event::Started { session, .. } => {
                self.info.agent_session = Some(session.clone());
                // The new CLI took the chat over ([`super::super::switch`]).
                if self.info.handing.as_ref().is_some_and(|h| h.after.is_some()) {
                    self.info.handing = None;
                }
                took.save_now = true;
            }
            Event::TurnStarted => self.turn_started(),
            Event::Commands { commands } => {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                commands.hash(&mut h);
                if self.commands.replace(h.finish()) == Some(h.finish()) {
                    return None;
                }
            }
            Event::Approval(a) => {
                if !a.id.starts_with(super::super::host::PREFIX) {
                    self.asked.asked(&a.id, &a.tool);
                }
                // An id comes again with another card (a CLI's counter starts anew): what it is now.
                self.persons.retain(|p| *p != a.id);
                if nova_agent::elicit::read(&a.tool).is_some() {
                    self.persons.push(a.id.clone());
                }
                self.asks(a.id.clone());
                // Kept at once: read back after a fall of the service, it still waits ([`super::super::decisions`]).
                took.save_now = true;
            }
            Event::TurnFinished { ok, error } => {
                self.cut_short(*ok, error.as_deref());
                self.turn_finished();
            }
            Event::Exited { code } => {
                if matches!(self.info.state, State::Working | State::Waiting) && *code != Some(0) {
                    took.crashed = Some(*code);
                }
                self.gone();
            }
            // The list shows how far the plan has got.
            Event::Plan { items } => self.info.plan = Some(Progress::of(items)),
            // The agent changed its mode itself (an accepted plan): kept for its next start.
            Event::Mode { mode } => {
                self.info.autonomy = *mode;
                took.save_now = true;
            }
            Event::Limits(l @ Limits { used_percent, window, .. }) => {
                // Codex repeats its limits after every step: keep changes only.
                let now = (used_percent.round() as i64, window.clone());
                if self.limits.as_ref() == Some(&now) {
                    return None;
                }
                self.limits = Some(now);
                // Its account's limits, for every chat of it.
                // (The login its CLI runs on: the chat may be set to another by now, [`super::super::login`].)
                if let Some(login) = self.heard_on() {
                    took.heard = Some((login, l.clone()));
                }
            }
            _ => {}
        }
        Some(took)
    }

    /// Journal `event` (and, after a crash, a line saying so), and read off
    /// the journal what it tells before the journal may be unloaded. A turn
    /// over takes the new settings waiting for it ([`super::super::Hub::tick`]).
    pub(in super::super) fn journal(&mut self, event: Event, crashed: Option<Option<i32>>, news: Option<Change>) -> Told {
        // What the watchers hear of it: a turn's end, a failure, an ask.
        let mut noticed = super::super::notices::kind_of(&event);
        let finished = matches!(event, Event::TurnFinished { .. });
        let finished_well = matches!(event, Event::TurnFinished { ok: true, .. });
        let refused = match &event {
            Event::TurnFinished { ok: false, error: Some(error) } => error.clone(),
            _ => String::new(),
        };
        let turn_over = finished || matches!(event, Event::Exited { .. });
        self.record(Item::Agent { event });
        if let Some(code) = crashed {
            let code = code.map_or(crate::words::chat::signal().to_string(), crate::words::chat::exit_code);
            let said = crate::words::chat::crashed(&code);
            self.record(Item::Agent { event: Event::Error(said) });
            noticed = Some(NoticeKind::Failed);
        }
        // A task's answer that ends asking the person waits for them, not «Готово» (#1280).
        use super::super::asks::End;
        let end = if finished_well && crashed.is_none() { self.read_asks() } else { End::Nothing };
        if noticed == Some(NoticeKind::Finished) && matches!(end, End::Asks) {
            noticed = Some(NoticeKind::Asks);
        }
        // A task's turn that said nothing («[молчу]», no words) is no news: what it
        // owes its parent is settled with no line, and no banner shows it ([`super::super::quiet`]).
        // Nor is one that left the question of the turn before waiting: that was told then.
        let quiet = finished_well && crashed.is_none() && (matches!(end, End::Kept) || self.ended_quietly());
        let doubt = match end {
            End::Doubt(doubt) => Some(doubt),
            _ => None,
        };
        if quiet {
            self.ending_told();
            noticed = None;
        }
        let notice = noticed.map(|kind| self.notice(kind));
        if finished {
            self.key_refused_restarts(&refused);
        }
        // New settings wait while work it left in the background (a command,
        // a subagent) would die with it: it takes them at the turn that
        // answers its end, or when it sleeps.
        if finished && self.reconfigure && self.may_stop() {
            self.stop();
        }
        let news = news.or(crashed.map(|_| Change::Failed)).filter(|_| !quiet);
        let news = self.info.parent.zip(news).map(|(parent, change)| {
            (parent, self.update_line(), JournalEvent { seq: self.journal.last_seq(), change })
        });
        Told { notice, news, turn_over, doubt }
    }
}
