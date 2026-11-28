// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The decisions that wait for the person, kept in sight until answered
//! or put off ([`nova_agent::decisions`]).
//!
//! 2026-11-14: chat 377 ended its turn with «Влить его?» and chat 374 with
//! «Открыть PR?»; both slept unseen until the user asked the dispatcher,
//! which then read all 36 open chats one by one. What failed, each a hole
//! of the service and not of anyone's instructions:
//!
//! - a chat the user started themselves was never read for a question
//!   ([`super::asks`] read tasks only), though nobody watched it;
//! - nobody was told of it: news goes to a session's parent, and such a
//!   chat has none, though a dispatcher looks after it;
//! - a question in words was told once and never again: rounds went over
//!   tasks at work or waiting on a card only;
//! - a turn the agent began by itself (a background job ended) dropped
//!   the question, and a card went with its agent;
//! - nothing listed what waits: the dispatcher had to read every chat.
//!
//! 2026-11-18 (acceptance B4): a dispatcher's own question to the person
//! («опубликовать сборку в TestFlight от вашего имени?») waited and held
//! its news, yet the list showed only a task's card: it took chats alone.
//! The list now takes a dispatcher too, marked `dispatcher`, never
//! `yours` by the dispatcher's door; reach and answering stay the door's.
//!
//! So: one list ([`Hub::decisions`], `Request::Decisions`) built from the
//! sessions as they are, never a second copy to fall out of step; the
//! dispatcher that looks after a session ([`Hub::overseer`]) hears when it
//! starts to wait, also a chat of the user's ([`Hub::waits_unseen`]), and
//! is not told of a wait answered meanwhile (`Updates::drop_waits`); a
//! wait is told again in rounds a bounded number of times ([`repeat`]),
//! then stays in the list, the window and the banner without waking
//! anyone; put off by the user («Отложить», [`super::snooze`]) it is told
//! again when its time comes ([`Hub::waits_again`]). The wait itself ends
//! only with an answer: a message to the session, or its card answered.
//!
//! Nothing here runs on a timer of its own: it is asked at a turn's end,
//! at a round, at a snooze's end and by `Request::Decisions`.

pub(super) mod repeat;

use super::{task_door::Tree, Hub, Slot};
use crate::{doors::Door, server::Client, words::decisions as say};
use nova_agent::{
    archive_ask,
    decisions::{Decision, Source},
    wire::{NoticeKind, Role, State},
};
use std::time::Instant;

/// Whether a lost CLI card should leave a visible wait for the person.
pub(super) fn keeps_lost_card(info: &nova_agent::wire::SessionInfo) -> bool {
    info.role == Role::Chat || (info.role == Role::Dispatcher && info.autopilot)
}

impl Slot {
    /// Its card goes with its agent, unanswered: what it asked is kept as
    /// a question in words, so the session still waits for the person. Not
    /// when the user stopped it themselves. On autopilot a dispatcher
    /// must still wait even when more task news arrives.
    pub(super) fn keep_card(&mut self) {
        if !keeps_lost_card(&self.info) || self.heard.stopped {
            return;
        }
        let brief = self.brief();
        let Some(card) = brief.pending.iter().find(|w| !archive_ask::is(&w.id)) else { return };
        let what = if card.asked.is_empty() { &card.what } else { &card.asked };
        tracing::info!(id = self.info.id, "a card went with its agent unanswered: what it asked still waits for the user");
        self.info.asks = Some(nova_agent::cut(&say::card_lost(what.trim()), super::asks::read::QUESTION_CHARS));
    }

    /// What it waits for the person with, if it does: where the wait comes
    /// from, its words and its card's id.
    pub(super) fn wait(&self) -> Option<(Source, String, Option<String>)> {
        if !self.info.waits_for_user() {
            return None;
        }
        let brief = self.brief();
        match brief.pending.iter().find(|w| !archive_ask::is(&w.id)) {
            Some(card) if card.asked.is_empty() => Some((Source::Permission, card.what.clone(), Some(card.id.clone()))),
            Some(card) => Some((Source::Question, card.asked.clone(), Some(card.id.clone()))),
            None => self.info.asks.clone().map(|q| (Source::Words, q, None)),
        }
    }
}

impl Hub {
    /// The dispatcher that looks after session `id`: the one above it, else
    /// its project's, else the system's. `None`: there is none, or `id` is
    /// a dispatcher or a chat's voice.
    pub(super) fn overseer(&self, id: u64) -> Option<u64> {
        let slot = self.sessions.get(&id).filter(|s| s.info.role == Role::Chat)?;
        let dispatcher = |d: &u64| self.sessions.get(d).is_some_and(|s| s.info.role == Role::Dispatcher);
        if let Some(above) = self.above(id)?.into_iter().find(dispatcher) {
            return Some(above);
        }
        let project = self.project_of(&slot.info);
        let of = |p: Option<&str>| self.sessions.values().find(|s| s.info.role == Role::Dispatcher && s.info.project.as_deref() == p).map(|s| s.info.id);
        project.and_then(|p| of(Some(p))).or_else(|| of(None))
    }

    /// The sessions dispatcher `d` looks after that wait for the person
    /// now and are not put off.
    pub(super) fn waiting_under(&self, d: u64) -> Vec<u64> {
        let waits = |s: &&Slot| s.info.role == Role::Chat && s.info.waits_for_user() && s.info.snoozed.is_none();
        self.sessions.values().filter(waits).map(|s| s.info.id).filter(|id| self.overseer(*id) == Some(d)).collect()
    }

    /// Session `slot`'s line for dispatcher `d`: a chat of the user's own
    /// that waits says so; one on another model server than the
    /// dispatcher's keeps its words there ([`super::door::seen_by`]) — only
    /// that it waits is told.
    pub(super) fn line_for(&self, d: u64, slot: &Slot) -> String {
        self.line_with_facts(d, slot, false)
    }

    /// A new wait or review may include journal evidence where its reader can see it.
    pub(super) fn line_with_facts(&self, d: u64, slot: &Slot, facts: bool) -> String {
        let line = self.line_for_bare(d, slot);
        // What its ledger says of it ([`super::ledger`]); not of a chat whose words stay on its own server.
        if self.sessions.get(&d).is_none_or(|me| !super::door::words_allowed(&slot.info, &me.info, self.is_task_of(slot.info.id, d))) {
            return line;
        }
        let line = self.with_goal(d, slot.info.id, line);
        if facts { self.with_update_facts(d, slot.info.id, line) } else { line }
    }

    /// The words of a chat outside the reader's task tree travel only to
    /// their model server, even when a queued round is retried much later.
    pub(super) fn update_author(&self, reader: u64, slot: &Slot) -> Option<nova_agent::board::Author> {
        let reader_profile = self.sessions.get(&reader)?.info.profile.as_deref();
        (slot.info.profile.as_deref() == reader_profile && !self.is_task_of(slot.info.id, reader) && slot.info.id != reader).then(|| nova_agent::board::Author {
            session: Some(slot.info.id), profile: slot.info.profile.clone(),
        })
    }

    fn line_for_bare(&self, d: u64, slot: &Slot) -> String {
        let own = slot.info.parent.is_none() && slot.info.waits_for_user();
        let elsewhere = self.sessions.get(&d).is_none_or(|me| !super::door::words_allowed(&slot.info, &me.info, self.is_task_of(slot.info.id, d)));
        // On autopilot the user handed it their decisions, in their own chats too ([`super::autopilot`]).
        match (elsewhere, own) {
            (true, _) => format!("{}: {}", super::updates::head(slot.info.id, ""), say::waits_elsewhere()),
            (false, true) if self.autopilot_handles_wait(slot.info.id) => {
                format!("{} ({})", slot.update_line(), crate::words::autopilot::users_chat())
            }
            (false, true) => format!("{} ({})", slot.update_line(), say::users_chat()),
            (false, false) => slot.update_line(),
        }
    }

    /// Session `id` began to wait for the person and has no parent to tell
    /// (the user's own chat): the dispatcher that looks after it hears of
    /// a question in words at once, as of a task's. Of a permission card,
    /// and of anything while the user has the chat open, it hears only at
    /// its next round, if the chat still waits then: the user is likely
    /// at it, and a dispatcher's turn per card would only talk over them.
    pub(super) fn waits_unseen(&mut self, id: u64, now: Instant) {
        let Some(slot) = self.sessions.get(&id).filter(|s| s.info.parent.is_none() && s.info.waits_for_user()) else { return };
        let Some(d) = self.overseer(id) else { return };
        let delegated = self.autopilot_handles_wait(id);
        let at_it = !delegated && (!slot.subscribers.is_empty() || slot.info.state == State::Waiting);
        match at_it {
            true => self.round_for_waits(d, now),
            false => {
                let line = self.line_with_facts(d, slot, true);
                let author = self.update_author(d, slot);
                if let Some(dispatcher) = self.sessions.get_mut(&d) {
                    dispatcher.updates.note_wait(id, line, author);
                    dispatcher.round.for_wait(now);
                }
            }
        }
    }

    /// Session `id`, put off while it waited, is back in the lists and
    /// waits still: whoever heard of it first hears again, and its banner
    /// is shown again.
    pub(super) fn waits_again(&mut self, id: u64) {
        let Some(slot) = self.sessions.get(&id).filter(|s| s.info.waits_for_user()) else { return };
        let kind = if slot.info.state == State::Waiting { NoticeKind::Approval } else { NoticeKind::Asks };
        let (notice, parent) = (slot.notice(kind), slot.info.parent);
        tracing::info!(id, "a decision put off is due again: told anew");
        match parent {
            Some(parent) => {
                let line = format!("{}, {}", slot.update_line(), say::back_from_later());
                self.tell_parent(parent, id, line);
            }
            None => {
                if let Some(d) = self.overseer(id) {
                    let line = format!("{}, {}", self.line_with_facts(d, slot, true), say::back_from_later());
                    let author = self.update_author(d, slot);
                    if let Some(dispatcher) = self.sessions.get_mut(&d) {
                        dispatcher.updates.note_wait(id, line, author);
                    }
                }
            }
        }
        self.tell_notice(notice);
    }

    /// Session `id` was put off: what its dispatcher has not told of it
    /// yet waits with it.
    pub(super) fn put_off(&mut self, id: u64) {
        if let Some(d) = self.overseer(id).and_then(|d| self.sessions.get_mut(&d)) {
            d.updates.forget(id);
        }
    }

    /// What waits for the person among the sessions `client` reaches, the
    /// longest wait first.
    pub(super) fn decisions(&self, client: &Client) -> Vec<Decision> {
        let me = match client.door {
            Door::Dispatcher => self.asking_dispatcher(client),
            _ => None,
        };
        let mut list: Vec<Decision> = self
            .list_for(client)
            .into_iter()
            .filter_map(|seen| {
                // A dispatcher's own question too (B4, 2026-11-18): the list is the person's whole
                // picture. The door decides who sees it ([`super::door::seen_by`]: no dispatcher
                // sees another's) and who answers it (the dispatcher's door refuses its own id).
                let slot = self.sessions.get(&seen.id).filter(|s| matches!(s.info.role, Role::Chat | Role::Dispatcher))?;
                let (source, text, approval) = slot.wait()?;
                let dispatcher = slot.info.role == Role::Dispatcher;
                // A chat on another model server than the asking dispatcher's keeps its words there ([`super::door::seen_by`]).
                let mine = me.is_some_and(|me| self.is_task_of(seen.id, me));
                let elsewhere = me.and_then(|me| self.sessions.get(&me)).is_some_and(|d| d.info.profile != slot.info.profile) && !mine;
                Some(Decision {
                    id: seen.id,
                    title: seen.title,
                    source,
                    text: if elsewhere { String::new() } else { text },
                    approval,
                    since: slot.info.updated,
                    parent: slot.info.parent,
                    yours: match (client.door, me) {
                        (Door::Full, _) => true,
                        // Its own question is the person's to answer, on autopilot too.
                        (Door::Dispatcher, Some(_)) => mine && !dispatcher,
                        _ => false,
                    },
                    deferred: slot.info.snoozed,
                    told: me.and_then(|me| self.sessions.get(&me)).zip(slot.wait_key()).map_or(0, |(d, what)| d.round.told(seen.id, &what)),
                    unheard: self.sessions.values().any(|d| d.info.role == Role::Dispatcher && self.owes(d.info.id, seen.id)),
                    dispatcher,
                })
            })
            .collect();
        list.sort_by_key(|d| (d.since, d.id));
        list
    }

    /// The service stops: a card that waits goes with its agent, and what
    /// it asked is kept with the session ([`Slot::keep_card`]).
    pub(super) fn keep_cards(&mut self) {
        for slot in self.sessions.values_mut().filter(|s| s.info.state == State::Waiting) {
            slot.keep_card();
            if slot.info.asks.is_some() {
                self.store.save(&slot.info, false);
            }
        }
    }
}

#[cfg(test)]
mod tests;
