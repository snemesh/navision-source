// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A dispatcher's ledger of work ([`nova_agent::ledger`]): whose ledger a
//! session is in, writing an entry, the list, and what the service tells
//! the dispatcher of it — new work with no goal yet, the goal to judge a
//! finished turn by, and in a round the work that moved since it last
//! judged. The entries themselves live with the sessions
//! ([`SessionInfo::goal`]); nothing here keeps a second copy.
//!
//! In a dispatcher's ledger: its own tasks; a project's dispatcher's also
//! the user's own chats in its project ([`Hub::overseer`]). A subtask is its
//! task's to judge, and the system's dispatcher reads the user's chats
//! outside projects without keeping them.
//!
//! What it tells is driven by events, as rounds are ([`super::rounds`]): a
//! chat's first message tells it new work; a turn's end of the user's chat
//! asks for a round within [`FALLBACK`] (none sooner is moved); a round
//! tells each entry once per move of its work (its journal went on, [`Round::judged`]), so work
//! the dispatcher leaves unjudged is not told round after round.
//!
//! [`SessionInfo::goal`]: nova_agent::wire::SessionInfo::goal
//! [`Round::judged`]: super::rounds::Round

use super::{no_session, now_ms, rounds::FALLBACK, updates, Hub, Slot};
use crate::{doors::Door, server::Client, words::ledger as w};
use nova_agent::{
    ledger::{Change, Entry, Goal, Status},
    wire::{Role, State},
};
use std::time::Instant;

mod ack;

/// The first message of new work is quoted up to this many characters:
/// enough to tell what it is about; the dispatcher reads it whole by
/// `chat_status`.
const FIRST: usize = 240;

impl Slot {
    pub(super) fn assign_board_goal(&mut self, goal: &str, done_when: &str) {
        self.info.goal = Some(Goal::assigned(self.info.goal.take(), goal, done_when, now_ms(), at(self)));
    }
}

impl Hub {
    /// The dispatcher whose ledger session `id` is in: the one above a
    /// task of its own; for the user's own chat, its project's dispatcher.
    pub(super) fn ledger_of(&self, id: u64) -> Option<u64> {
        let slot = self.sessions.get(&id).filter(|s| s.info.role == Role::Chat)?;
        match slot.info.parent {
            Some(p) => self.sessions.get(&p).filter(|d| d.info.role == Role::Dispatcher).map(|_| p),
            None => self.overseer(id).filter(|d| self.project_of_dispatcher(*d).is_some()),
        }
    }

    /// `client` writes `change` on session `id`'s entry: by the
    /// dispatcher's door only the dispatcher whose ledger it is in.
    pub(super) fn write_goal(&mut self, client: &Client, id: u64, change: Change) -> Result<(), String> {
        self.may_write_goal(client, id)?;
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        if slot.info.goal.as_ref().is_some_and(|g| !g.status.open())
            && change.status.is_some_and(Status::open)
            && change.note.as_deref().is_none_or(|note| note.trim().is_empty()) {
            return Err("Укажите причину возврата принятой цели в работу.".into());
        }
        let entry = Goal::changed(slot.info.goal.clone(), change, now_ms(), at(slot))?;
        slot.info.goal = Some(entry);
        self.store.save(&slot.info, false);
        Ok(())
    }

    /// A work of the board started on session `id` (`plan_start`): a new
    /// piece of work, whatever the session did before. Its entry before,
    /// settled or still open, goes to the history with its notes, and the
    /// work's goal starts open ([`Goal::assigned`]); a work planned with a
    /// title only has its title for a goal, so an old «reached» never
    /// stands for it.
    pub(super) fn assign_board_goal(&mut self, client: &Client, id: u64, goal: &str, done_when: &str) -> Result<(), String> {
        self.may_write_goal(client, id)?;
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        slot.assign_board_goal(goal, done_when);
        self.store.save(&slot.info, false);
        Ok(())
    }

    /// By the dispatcher's door only the dispatcher whose ledger session `id` is in writes its entry.
    fn may_write_goal(&self, client: &Client, id: u64) -> Result<(), String> {
        let owner = self.ledger_of(id);
        match client.door {
            Door::Full => {}
            Door::Task => return Err("the ledger is the dispatcher's".into()),
            Door::Dispatcher if owner.is_some() && owner == self.asking_dispatcher(client) => {}
            Door::Dispatcher => {
                return Err(format!(
                    "session {id} is not in your ledger: it holds your own tasks (and, for a project's dispatcher, the user's own chats in \
                     the project); a subtask is its task's to judge"
                ));
            }
        }
        Ok(())
    }

    /// The work in the ledger of the dispatcher asking by `client` (by the
    /// full door: in every dispatcher's): what to judge first, then what
    /// has no goal, then what is open, then what is settled; the latest
    /// moved first within each.
    pub(super) fn ledger(&self, client: &Client) -> Vec<Entry> {
        let me = match client.door {
            Door::Dispatcher => self.asking_dispatcher(client),
            Door::Task => return Vec::new(),
            Door::Full => None,
        };
        let mut list: Vec<Entry> = self
            .sessions
            .values()
            .filter_map(|s| {
                let owner = self.ledger_of(s.info.id)?;
                (client.door == Door::Full || Some(owner) == me).then(|| self.entry(owner, s, client.door == Door::Full))
            })
            .collect();
        let rank = |e: &Entry| match &e.goal {
            Some(g) if (g.status.open() || g.input > g.seen) && e.moved => 0,
            None => 1,
            Some(g) if g.status.open() => 2,
            Some(_) => 3,
        };
        list.sort_by_key(|e| (rank(e), std::cmp::Reverse(e.updated)));
        list
    }

    /// Session `slot` as dispatcher `d`'s ledger tells it; a chat on another
    /// model server than the dispatcher's keeps its title there ([`super::door::seen_by`]).
    fn entry(&self, d: u64, slot: &Slot, full: bool) -> Entry {
        let info = &slot.info;
        let yours = info.parent == Some(d);
        let elsewhere = !full && self.sessions.get(&d).is_none_or(|d| !super::door::words_allowed(info, &d.info, yours));
        Entry {
            id: info.id,
            title: if elsewhere { String::new() } else { info.title.clone() },
            state: info.state,
            waits: info.waits_for_user(),
            yours,
            words_hidden: elsewhere,
            goal: if elsewhere { None } else { info.goal.clone() },
            moved: info.goal.as_ref().is_none_or(|g| g.moved(at(slot))),
            created: info.created,
            updated: info.updated,
        }
    }

    /// A user's input after acceptance is remembered until judged. An exact
    /// standalone acknowledgment carries no new work. Files always do.
    pub(super) fn ledger_input(&mut self, id: u64, text: &str, has_files: bool) {
        if let Some(slot) = self.sessions.get_mut(&id).filter(|s| s.info.parent.is_none()) {
            if let Some(goal) = slot.info.goal.as_mut().filter(|g| !g.status.open()) {
                if has_files || !ack::only_ack(text) {
                    // A handoff may hold the user's record behind its mark.
                    // Keep a pending input even before that record gets a seq.
                    goal.input = (slot.journal.last_seq() as i64).max(goal.seen.saturating_add(1));
                    self.store.save(&slot.info, false);
                }
            }
        }
        self.new_work(id, text);
    }

    /// New work in a project's ledger with no goal yet is told once at input.
    fn new_work(&mut self, id: u64, text: &str) {
        let Some(slot) = self.sessions.get(&id).filter(|s| s.info.parent.is_none() && s.info.goal.is_none()) else { return };
        let Some(d) = self.ledger_of(id) else { return };
        // Its words stay on its own model server ([`super::door::seen_by`]): the round tells it without them.
        if self.sessions.get(&d).is_none_or(|d| !super::door::words_allowed(&slot.info, &d.info, false)) {
            return;
        }
        let line = w::new_work(&updates::head(id, &slot.info.title), &nova_agent::cut(text.trim(), FIRST));
        if let Some(dispatcher) = self.sessions.get_mut(&d) {
            dispatcher.updates.note(id, line);
            dispatcher.round.news();
        }
    }

    /// Session `id`'s `line` for dispatcher `d`, with what its ledger says
    /// once it rests ([`mark`]).
    pub(super) fn with_goal(&self, d: u64, id: u64, line: String) -> String {
        match self.sessions.get(&id).filter(|_| self.ledger_of(id) == Some(d)) {
            Some(slot) if self.sessions.get(&d).is_some_and(|d| {
                super::door::words_allowed(&slot.info, &d.info, slot.info.parent == Some(d.info.id))
            }) => mark(line, slot.info.state, slot.info.goal.as_ref()),
            _ => line,
        }
    }

    /// The work in dispatcher `d`'s ledger a round tells now: the user's own
    /// chats at rest, not waiting for the user (rounds tell waits their own
    /// way), open or with no goal, moved since `d` last wrote its entry and
    /// not told in a round since it moved. A task of its own is not: its end
    /// is told with its goal as its news, and a round over a finished task
    /// would only wake it again (#706).
    pub(super) fn to_judge(&self, d: u64) -> Vec<u64> {
        let Some(dispatcher) = self.sessions.get(&d) else { return Vec::new() };
        let mut ids: Vec<u64> = self
            .sessions
            .values()
            .filter(|s| s.info.parent.is_none() && matches!(s.info.state, State::Idle | State::Asleep))
            .filter(|s| !s.info.waits_for_user() && s.info.snoozed.is_none())
            .filter(|s| s.info.goal.as_ref().is_none_or(|g| g.needs_review(at(s))))
            .filter(|s| !dispatcher.round.judged(s.info.id, review_at(s)))
            // Its words and goal stay on its own model server: `d` cannot judge it (#1722).
            .filter(|s| super::door::words_allowed(&s.info, &dispatcher.info, false))
            .map(|s| s.info.id)
            .filter(|id| self.ledger_of(*id) == Some(d))
            .collect();
        ids.sort_unstable();
        ids
    }

    /// Work in dispatcher `d`'s ledger that rests with its goal still open:
    /// nothing works on it and nothing waits for the user, so nothing but
    /// `d` moves it on. Its own tasks too, unlike [`Self::to_judge`]: on
    /// 2026-11-16 tasks of the NovaOS project's dispatcher, merged but not
    /// applied or checked live, slept with open goals from one evening to
    /// the next morning — they were in no round, so the dispatcher, told
    /// «доведи все задачи до конца», never looked at them again. Rounds
    /// keep coming while such work is open ([`super::rounds`]), at the
    /// pace of rounds where nothing happened, up to a few a day.
    pub(super) fn unfinished(&self, d: u64) -> Vec<u64> {
        let mut ids: Vec<u64> = self
            .sessions
            .values()
            .filter(|s| matches!(s.info.state, State::Idle | State::Asleep))
            .filter(|s| !s.info.waits_for_user() && s.info.snoozed.is_none())
            .filter(|s| s.info.goal.as_ref().is_some_and(|g| g.status.open() && !g.goal.is_empty()))
            .map(|s| s.info.id)
            .filter(|id| self.ledger_of(*id) == Some(d))
            .collect();
        ids.sort_unstable();
        ids
    }

    /// A round of dispatcher `d` told `ids`: each is not told again until
    /// its work moves.
    pub(super) fn judging_told(&mut self, d: u64, ids: &[u64]) {
        let told: Vec<(u64, i64)> = ids.iter().filter_map(|id| Some((*id, review_at(self.sessions.get(id)?)))).collect();
        let live: Vec<u64> = self.sessions.keys().copied().collect();
        if let Some(dispatcher) = self.sessions.get_mut(&d) {
            dispatcher.round.told_judging(&told, |id| live.contains(&id));
        }
    }

    /// Session `id`'s turn is over: the user's own chat in a project's
    /// dispatcher's ledger is judged at a round within [`FALLBACK`], unless
    /// its goal is settled. A task of the dispatcher's tells its end itself.
    pub(super) fn judge_later(&mut self, id: u64, now: Instant) {
        let Some(slot) = self.sessions.get(&id).filter(|s| s.info.parent.is_none()) else { return };
        if slot.info.goal.as_ref().is_some_and(|g| !g.needs_review(at(slot))) {
            return;
        }
        let Some(d) = self.ledger_of(id) else { return };
        if self.sessions.get(&d).is_none_or(|d| !super::door::words_allowed(&slot.info, &d.info, false)) {
            return;
        }
        if self.sessions.get(&d).is_some_and(|d| d.round.judged(id, review_at(slot))) {
            return;
        }
        if let Some(dispatcher) = self.sessions.get_mut(&d) {
            dispatcher.round.due_within(FALLBACK, now);
        }
    }
}

/// A line of work in a ledger, in `state`, with what its entry `goal`
/// says once it rests: no goal yet, or the goal to judge its result by. At
/// work or on a card it is not to judge yet: the line stays as it was. The
/// eval's texts mark lines with it too (`crate::texts`).
pub(crate) fn mark(line: String, state: State, goal: Option<&Goal>) -> String {
    if !matches!(state, State::Idle | State::Asleep) {
        return line;
    }
    match goal {
        None => format!("{line}; {}", w::no_goal()),
        Some(g) if !g.status.open() && g.input > g.seen => format!("{line}; {}", w::after_acceptance(&g.goal)),
        Some(g) if g.goal.is_empty() || !g.status.open() => line,
        Some(g) if g.done_when.is_empty() => format!("{line}; {}", w::judge_by_goal(&g.goal)),
        Some(g) => format!("{line}; {}", w::judge_by(&g.goal, &g.done_when)),
    }
}

/// Where session `slot`'s work stands: its journal's last entry ([`Goal::seen`]).
fn at(slot: &Slot) -> i64 {
    slot.journal.last_seq() as i64
}

/// Once settled, only meaningful user input can move the review key. An
/// acknowledgment's reply must not re-notify an already reported request.
fn review_at(slot: &Slot) -> i64 {
    slot.info.goal.as_ref().filter(|g| !g.status.open()).map_or_else(|| at(slot), |g| g.input)
}

#[cfg(test)]
mod tests;
