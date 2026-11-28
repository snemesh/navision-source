// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A session's turn as one machine: every change of its state
//! ([`State`]) and of what goes with it is one of the steps here, so no
//! handler sets a part of it and forgets another.
//!
//! ```text
//! Asleep ──started──▶ Idle ──works / turn_started──▶ Working ──turn_finished──▶ Idle
//!                                                     │   ▲
//!                                               asks  ▼   │ unpend (the last one)
//!                                                   Waiting ──turn_finished──▶ Idle, or Waiting
//!                                                              while a command out of the cage waits
//! any ──gone──▶ Asleep
//! ```
//!
//! While a card of the CLI's waits, a message told to the session ([`Slot::works`]) leaves it `Waiting`.
//!
//! A dispatcher's ask to archive ([`super::archive_ask`]) is pending without
//! any of this: its agent does not wait on it, so it outlives the turn and
//! the agent, and the state never becomes `Waiting` for it.
//!
//! A message said while the agent only starts (its profile is read, a
//! handoff is made) puts the session to work before there is an agent:
//! [`Slot::works`] is that step too.

use super::Slot;
use nova_agent::{archive_ask, wire::State};
use std::time::Instant;

impl Slot {
    /// Its agent runs and waits for a message.
    pub(super) fn started(&mut self) {
        self.info.state = State::Idle;
    }

    /// It was told to work at `now`: the watchdog counts from here.
    ///
    /// Told while a card of its CLI's waits, it works on nothing: the CLI stands on the card and takes the message
    /// after the answer, so the session still waits. Shown as working, its card left every window (they draw the
    /// cards of sessions that wait) and the watchdog timed a turn nobody could move (#2846).
    pub(super) fn works(&mut self, now: Instant) {
        self.info.state = if self.waits_for_answer() { State::Waiting } else { State::Working };
        // Whether its question in words is answered is the caller's to know: a person's
        // message answers it ([`Slot::answered`]), the service's own word does not.
        self.begin_turn();
        self.quiet_since = now;
        self.warned = false;
        self.stop_asked = None;
    }

    /// A person spoke to it (the user, or a dispatcher or task passing
    /// their word on): its question in words is answered ([`super::asks`]).
    ///
    /// One event, whatever brought the word: [`Slot::record`] calls it for
    /// every word of a person journaled (the window, a voice talk, a steer
    /// into the turn, Claude's apps), so a new way in cannot forget it. Each
    /// way deciding for itself, a word written in Claude Desktop or steered
    /// into a turn left the question waiting after the answer (#1590). A
    /// stop journals no word and calls it itself, and a message that waits
    /// for its server or a handoff before it is journaled answers when sent
    /// ([`Hub::say_as`]). What the rounds counted of the wait ends with it
    /// ([`Hub::forget_ended_waits`]).
    ///
    /// [`Hub::say_as`]: super::Hub::say_as
    /// [`Hub::forget_ended_waits`]: super::Hub::forget_ended_waits
    pub(super) fn answered(&mut self) {
        self.info.asks = None;
        self.round.pressed = false;
        self.round.retry_question = None;
        self.updates.cancel_own_question();
    }

    /// Its agent began a turn by itself.
    pub(super) fn turn_started(&mut self) {
        self.info.state = State::Working;
        // Nobody answered: its question in words stays kept, and the end of
        // this turn reads the answer anew ([`super::asks`]).
        self.begin_turn();
    }

    /// Its turn runs from now: a new one counts, the same goes on.
    fn begin_turn(&mut self) {
        if !self.turn {
            self.turns += 1;
        }
        self.turn = true;
    }

    /// The person's own words reached its agent in the turn that runs now
    /// ([`super::brought::Brought::person`]): what they asked in it is theirs.
    pub(super) fn person_heard(&mut self) {
        self.person_turn = self.this_turn();
    }

    /// The turn that runs now carries the person's own words: their window or
    /// their microphone, no agent's process above the caller. A turn of the
    /// service's news, a task's word or a voice passing words on is not it.
    pub(super) fn person_spoke(&self) -> bool {
        self.this_turn().is_some_and(|t| self.person_turn == Some(t))
    }

    /// The turn that runs now, by its count; none between turns.
    pub(super) fn this_turn(&self) -> Option<u64> {
        self.turn.then_some(self.turns)
    }

    /// Its agent asks the user: `approval` waits for an answer.
    pub(super) fn asks(&mut self, approval: String) {
        self.pending.push(approval);
        self.info.state = State::Waiting;
        // A card asks now: it is the question.
        if !(self.info.role == nova_agent::wire::Role::Dispatcher && self.info.autopilot) {
            self.info.asks = None;
        }
    }

    /// Approval `approval` no longer waits; the agent works on when none
    /// does. False when it was not waiting.
    pub(super) fn unpend(&mut self, approval: &str) -> bool {
        let Some(at) = self.pending.iter().position(|a| a == approval) else { return false };
        self.pending.remove(at);
        if !self.waits_for_answer() && self.info.state == State::Waiting {
            self.info.state = if self.turn { State::Working } else { State::Idle };
        }
        true
    }

    /// Its agent's turn ended. The CLI's own questions end with it; a
    /// command out of the cage still waits for its answer ([`super::host`]).
    pub(super) fn turn_finished(&mut self) {
        self.pending.retain(|a| archive_ask::outlives_turn(a));
        self.asked.turn_over();
        self.turn = false;
        // «Стоп» is answered ([`super::interrupt`]).
        self.stop_asked = None;
        self.info.state = if self.waits_for_answer() { State::Waiting } else { State::Idle };
    }

    /// Whether its agent waits for the user's answer: a question of its
    /// CLI's or a command out of its cage. A dispatcher's ask to archive
    /// waits for the user too, but nothing of its agent waits on it
    /// ([`super::archive_ask`]).
    pub(super) fn waits_for_answer(&self) -> bool {
        self.pending.iter().any(|a| !archive_ask::is(a))
    }

    /// Its agent is no more (it exited, or was stopped): nothing of its
    /// turn is left, and what the user allowed it goes with it.
    pub(super) fn gone(&mut self) {
        // A card nobody answered goes with the agent; what it asked still waits ([`super::decisions`]).
        if self.info.state == State::Waiting {
            self.keep_card();
        }
        // Nothing streams any more: the text left open (a CLI killed
        // mid-message, no end told) would hold the next message of the user
        // out of the chat until the next agent said something.
        self.flush();
        self.agent = None;
        self.endpoint = None;
        self.turn = false;
        self.stop_asked = None;
        // A dispatcher's ask to archive is not its agent's: it stays answerable.
        self.pending.retain(|a| archive_ask::is(a));
        self.host_allowed.clear();
        self.asked.clear();
        self.info.state = State::Asleep;
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::world::{approval, World};
    use nova_agent::wire::{Message, Request, State};
    use nova_agent::{Decision, Event};

    fn state(w: &World, id: u64) -> State {
        w.hub.list().into_iter().find(|i| i.id == id).unwrap().state
    }

    #[test]
    fn a_text_left_open_by_a_gone_agent_does_not_hold_the_next_message() {
        let mut w = World::new(crate::journal::tests::scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "go"));
        w.agent(Event::Text { id: "m".into(), delta: "Сейчас".into() });
        let slot = w.hub.sessions.get_mut(&id).unwrap();
        slot.gone();
        slot.record(nova_agent::wire::Item::user("ещё"));
        let last = slot.journal.entries().last().map(|e| e.item.clone());
        assert_eq!(last, Some(nova_agent::wire::Item::user("ещё")), "in the chat at once");
    }

    /// #2846: a phrase said straight to the CLI (`Follow::Direct`: the window's phrases from before it knew the
    /// voice, `nova-ctl`, the tasks' tools) while a card waited put the session to work, and the card left the window.
    #[test]
    fn a_message_said_while_a_card_waits_leaves_the_session_waiting() {
        let mut w = World::new(crate::journal::tests::scratch());
        let id = w.create();
        assert_eq!(w.ask(Request::say(id, "Вот скриншот")), Message::Ok);
        w.agent(Event::TurnStarted);
        w.agent(approval("a1"));
        assert_eq!(state(&w, id), State::Waiting);
        assert_eq!(w.ask(Request::say(id, "Ты слышишь меня?")), Message::Ok);
        assert_eq!(state(&w, id), State::Waiting, "the card still waits: the CLI stands on it");
        assert_eq!(w.hub.sessions[&id].pending, ["a1"]);
        // Answered, it works on, with the message it was told.
        assert_eq!(w.ask(Request::Answer { id, approval: "a1".into(), decision: Decision::Deny }), Message::Ok);
        assert_eq!(state(&w, id), State::Working);
    }

    /// The machine's walk, as the handlers drive it.
    #[test]
    fn a_turn_goes_from_sleep_to_work_to_a_question_and_back_to_rest() {
        let mut w = World::new(crate::journal::tests::scratch());
        let id = w.create();
        assert_eq!(state(&w, id), State::Asleep);
        assert_eq!(w.ask(Request::say(id, "собери release")), Message::Ok);
        assert_eq!(state(&w, id), State::Working, "told to work");
        w.agent(approval("a1"));
        assert_eq!(state(&w, id), State::Waiting, "it asks");
        assert_eq!(w.ask(Request::Answer { id, approval: "a1".into(), decision: Decision::Allow }), Message::Ok);
        assert_eq!(state(&w, id), State::Working, "answered within its turn: back to work");
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(state(&w, id), State::Idle, "the turn is over");
        w.agent(Event::TurnStarted);
        assert_eq!(state(&w, id), State::Working, "a turn of its own");
        w.agent(approval("a2"));
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(state(&w, id), State::Idle, "its question ended with its turn");
        w.agent(Event::Exited { code: Some(0) });
        assert_eq!(state(&w, id), State::Asleep, "the agent is gone");
    }
}
