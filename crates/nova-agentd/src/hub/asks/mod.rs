// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A task's question to the person, seen as one (#1280).
//!
//! Task 219 wrote «По #1209 жду вашего решения» at the end of its answer
//! and ended its turn; to the service that was «закончила», and the user
//! learned of the question a day later. Two layers keep it from happening:
//!
//! 1. The channel. A task or subtask is told to ask with a question card
//!    (`AskUserQuestion`, [`nova_agent::asks::TOLD`], given in
//!    `dispatch::configure`): the card is an approval, the session waits
//!    ([`State::Waiting`]) and every window, banner and dispatcher sees it.
//! 2. The net. A turn that ends well anyway is read here once, at its end
//!    ([`Slot::read_asks`], [`read`]): words that wait for the person mark
//!    the session [`SessionInfo::asks`](nova_agent::wire::SessionInfo::asks),
//!    and its notice is [`NoticeKind::Asks`], not «Готово». A doubt (a
//!    bare question, an offer) goes to the service model on a thread of its
//!    own ([`Hub::judge_asks`]), and its yes marks the session when it comes
//!    back, if nothing happened meanwhile ([`Hub::on_judged`]).
//!
//! Every chat is read, the user's own too (2026-11-14: chats 377 and 374,
//! started by the user and left to work, slept on «Влить его?» and
//! «Открыть PR?»): that the user may be reading it does not make the
//! question answered. A dispatcher and a chat's voice speak to the person
//! as they go and are not read.
//!
//! The mark goes with an answer (`turn.rs`, [`Slot::answered`]): a
//! person's message — the user's, or a dispatcher's or task's passing
//! their word on — or a card. A turn the agent begins by itself (a
//! background job ended) or the service's own word wakes (its subtasks'
//! news, a repeat's run, a returned pull request) answers nothing: the
//! question is kept through it — silently when the turn says nothing
//! ([`End::Kept`]), told again with what it said otherwise — and only a
//! new question takes its place. Nothing here runs but at a turn's end; nothing waits
//! on a timer. What waits is listed and told again by [`super::decisions`].

mod judge;
mod none;
pub(in crate::hub) mod words;
pub(super) mod read;

use super::{Hub, Slot};
use crate::actor::Msg;
use nova_agent::{
    wire::{NoticeKind, Role, State},
    Provider,
};
use read::Reading;

/// Whether a dispatcher's words put something to the person: a question,
/// or words that wait for their answer as the end of a task's answer is
/// read ([`read`]). One reading for both ends of a question owed
/// ([`super::owed`]): words like these, said and heard, close it; and of an
/// answer the person heard the start of, only an unheard rest like these
/// opens it ([`unheard_put`]).
pub(in super::super) fn put(text: &str) -> bool {
    text.contains('?') || matches!(read::read(text), Reading::Asks(_))
}

/// Whether the unheard part `text` of a dispatcher's answer may have put a
/// waiting task's question to the person. Heard none of it (`cut` false),
/// it did, whatever its words: the turn was about a task that waits for
/// them ([`super::owed`] looks which), and they know nothing of what it
/// said — no list of ways to say «ждёт вас» decides that. Only when they
/// heard its start may the question have been in what they heard: then the
/// rest is read ([`put`]).
pub(in super::super) fn unheard_put(text: &str, cut: bool) -> bool {
    !cut || put(text)
}

/// A turn's end that may ask the person: for the service model.
pub(in super::super) struct Doubt {
    /// The journal's last entry at that end: the model's word is taken
    /// only while nothing came after it.
    seq: u64,
    answer: String,
    /// The sentence that may ask.
    asked: String,
}

/// What the end of a turn that ended well says to the person.
pub(in super::super) enum End {
    /// Nothing: a report.
    Nothing,
    /// It asks them: the session is marked.
    Asks,
    /// It said nothing, and the question of a turn before still waits:
    /// no news, that was told then.
    Kept,
    /// It may ask them: the service model decides.
    Doubt(Doubt),
}

impl Slot {
    /// Its turn ended well: read the end of its answer. One that asks the
    /// person marks the session; one that may ask is a doubt for the
    /// service model; one that says nothing keeps the question the turn
    /// before left.
    pub(in super::super) fn read_asks(&mut self) -> End {
        if self.info.role != Role::Chat || self.info.state != State::Idle {
            return End::Nothing;
        }
        let answer = self.brief_cut(nova_agent::ANSWER_TEXT).text;
        // Still there, nobody answered it: this turn was the agent's own, or
        // the service's word woke it ([`Slot::answered`]).
        if let Some(kept) = self.info.asks.take() {
            let said = self.turn_said();
            if said.trim().is_empty() || nova_agent::wire::is_silent(&said) {
                self.info.asks = Some(kept);
                return End::Kept;
            }
            // It said something new: a new question takes the old one's place, and
            // anything else leaves the old one waiting — only an answer ends a wait.
            self.info.asks = Some(match read::read(&answer) {
                Reading::Asks(question) => question,
                _ => kept,
            });
            return End::Asks;
        }
        match read::read(&answer) {
            Reading::Asks(question) => {
                tracing::info!(id = self.info.id, "a turn ended asking the user in words: the session waits for their answer");
                self.info.asks = Some(question);
                End::Asks
            }
            Reading::Maybe(asked, _) => End::Doubt(Doubt { seq: self.journal.last_seq(), answer, asked }),
            Reading::No => End::Nothing,
        }
    }

    /// What its agent said in the turn that just ended, every piece of it:
    /// the text since the turn before ended (or since it was last told
    /// something). A brief's answer is the latest one said, also by an
    /// earlier turn, so a turn that said nothing would read as the one before.
    pub(in super::super) fn turn_said(&self) -> String {
        use nova_agent::{wire::Item, Event};
        let entries = self.journal.entries();
        let end = entries.iter().rposition(|e| matches!(e.item, Item::Agent { event: Event::TurnFinished { .. } })).unwrap_or(entries.len());
        let before = &entries[..end];
        let from = before.iter().rposition(|e| matches!(e.item, Item::User { .. } | Item::Agent { event: Event::TurnFinished { .. } })).map_or(0, |at| at + 1);
        let texts = before[from..].iter().filter_map(|e| match &e.item {
            Item::Agent { event: Event::Text { delta, .. } } => Some(delta.as_str()),
            _ => None,
        });
        texts.collect()
    }
}

impl Hub {
    /// Ask the service model whether session `id`'s turn waits for the
    /// person; its word comes back as [`Msg::Judged`]. Without a CLI that
    /// answers quick questions the doubt stays a finished turn.
    pub(in super::super) fn judge_asks(&mut self, id: u64, doubt: Doubt) {
        let Some(slot) = self.sessions.get(&id) else { return };
        let namer = |provider| self.naming.namer(provider).map(|namer| (provider, namer));
        let Some((provider, namer)) = namer(slot.info.provider).or_else(|| namer(Provider::CLAUDE)) else { return };
        let models = (self.models)();
        let key = (provider, self.side_account(&slot.info, provider, &models));
        let (model, _) = super::summary::service_model(provider, &models);
        if !self.side_available(id, "request judge", key, model.as_deref()) {
            return;
        }
        let Ok(login) = self.side_login(key).inspect_err(|err| tracing::info!(id, %err, "request judge: no login")) else { return };
        let inbox = self.inbox.clone();
        let spawned = std::thread::Builder::new().name("nova-agentd-asks".into()).spawn(move || {
            let asks = namer.judge(&judge::question(&doubt.answer), login.as_ref()).and_then(|said| judge::verdict(&said, &doubt.asked));
            let _ = inbox.send(Msg::Judged(id, doubt.seq, asks));
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, id, "cannot ask the service model whether a task asks the user");
        }
    }

    /// The service model's word on session `id`'s turn that ended at
    /// journal entry `seq`: `Some(question)` marks it as waiting for the
    /// person, if it still rests from that very turn.
    pub fn on_judged(&mut self, id: u64, seq: u64, asks: Option<String>, now: std::time::Instant) {
        let Some(question) = asks else { return };
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        let resting = matches!(slot.info.state, State::Idle | State::Asleep);
        if slot.journal.last_seq() != seq || !resting || slot.info.asks.is_some() {
            return;
        }
        tracing::info!(id, "the service model read a task's answer as a question to the user: it waits for their answer");
        slot.info.asks = Some(question);
        self.store.save(&slot.info, false);
        let (notice, parent, line) = (slot.notice(NoticeKind::Asks), slot.info.parent, slot.update_line());
        if let Some(parent) = parent {
            self.tell_parent(parent, id, line);
        }
        if self.heard_while_snoozed(id, NoticeKind::Asks) {
            self.tell_notice(notice);
        }
        self.waits_unseen(id, now);
        self.tell_watchers();
    }
}

#[cfg(test)]
mod tests;
