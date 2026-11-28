// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a session's new state is owed, in one place for every way into it.
//!
//! [`super::turn`] says where the state goes; most steps come with the
//! agent's events, and [`Hub::on_event`] does what follows them. Some do
//! not: an approval answered, replied to or withdrawn after the user took
//! their time ([`Hub::unpended`]), a turn stopped by the hub. A handler
//! that changed the state by itself and did only part of what follows left
//! a session at work warned as silent right after an answer (#1127) and a
//! session at rest with its queue unsent and its server's waiting task held
//! (#1129). So every such step ends here ([`Hub::moved`]):
//!
//! - back to work: the watchdog counts from now; the time the user took to
//!   answer is not the agent's silence;
//! - at rest (`Idle`, `Asleep`): the idle sleep counts from now, and what
//!   waited for its rest goes ([`Hub::rested`]) — the companion's line, a
//!   task held for the session's server, the end of a repeat run, a name
//!   waiting for its server, the first queued message. A turn over that its
//!   agent tells comes to [`Hub::rested`] too.
//!
//! Every [`super::Slot::unpend`] goes through [`Hub::unpended`]; `scripts/hygiene.d`
//! keeps it so, and the test world checks after every step that no session
//! rests with what waits for its rest (`Hub::unsettled`).

use super::Hub;
use nova_agent::wire::State;
use std::time::Instant;

impl Hub {
    /// Approval `approval` of session `id` no longer waits (answered,
    /// replied to, withdrawn): the session goes on, and what its new state
    /// is owed follows. False when it was not waiting.
    pub(super) fn unpended(&mut self, id: u64, approval: &str, now: Instant) -> bool {
        let Some(slot) = self.sessions.get_mut(&id) else { return false };
        let before = slot.info.state;
        if !slot.unpend(approval) {
            return false;
        }
        self.moved(id, before, now);
        if !nova_agent::archive_ask::is(approval) && self.sessions.get(&id).is_some_and(|s| s.info.waits_for_user()) {
            self.refresh_wait_notice(id);
        }
        true
    }

    /// Session `id` went from `before` to its state now outside its
    /// agent's events: what the new state is owed.
    pub(super) fn moved(&mut self, id: u64, before: State, now: Instant) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        let to = slot.info.state;
        if to == before {
            return;
        }
        match to {
            State::Working => {
                slot.quiet_since = now;
                slot.warned = false;
                // The person answered after a stop (a card the stop left): their word goes on, not the stop.
                slot.stop_asked = None;
            }
            State::Idle | State::Asleep => {
                slot.quiet_since = now;
                self.rested(id, false, now);
            }
            State::Waiting | State::Unknown => {}
        }
    }

    /// Session `id` came to rest (`failed`: its turn was stopped or did not
    /// end well): what waited for it goes.
    pub(super) fn rested(&mut self, id: u64, failed: bool, now: Instant) {
        // An answer said aloud to it is over, its turn ended however it did ([`super::voiced_asks`]).
        self.voiced_rested(id);
        self.tell_companion(id);
        // What its secretary passed on to it is answered ([`super::secretary`]).
        self.tell_secretary(id);
        // Its server may have room for a task that waits.
        self.release_held(now);
        self.repeat_over(id, now);
        self.name_on_servers();
        self.turn_over_queue(id, failed, now);
        // The user's own chat in a project's ledger is judged at a round ([`super::ledger`]).
        self.judge_later(id, now);
        // A calm moment ahead may compact a dispatcher's conversation ([`super::compact`]).
        self.consider_compaction(id, now);
        self.tell_watchers();
    }

    /// What waits for a session's rest though the session rests: a queued
    /// message not held, a repeat run not over, a task held for a server
    /// with room. Empty when the hub settled
    /// after a step; the test world asks after every one.
    #[cfg(test)] // asked by the test world only
    pub(super) fn unsettled(&self) -> Vec<String> {
        let mut wrong = Vec::new();
        for slot in self.sessions.values() {
            let id = slot.info.id;
            let rests = matches!(slot.info.state, State::Idle | State::Asleep) && slot.resolving.is_none() && !slot.held && !self.waits_for_issues(id);
            if rests && slot.agent.is_some() && !slot.info.queued.is_empty() && !slot.info.queue_held {
                wrong.push(format!("session {id} rests with its queue not sent"));
            }
            if rests && self.repeats.runs(id) {
                wrong.push(format!("session {id} rests and its repeat run is not over"));
            }
        }
        for id in self.held.ids() {
            let profile = self.sessions.get(&id).and_then(|s| s.info.profile.as_deref());
            if profile.is_some_and(|p| !self.full(p)) {
                wrong.push(format!("a message to session {id} waits though its server has room"));
            }
        }
        wrong
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::agents::WATCHDOG;
    use crate::hub::host::{Ask, Reply};
    use crate::hub::world::{approval, World};
    use crate::journal::tests::scratch;
    use nova_agent::{
        follow::Follow,
        wire::{Item, Message, Request, State},
        Decision, Event,
    };

    fn state(w: &World, id: u64) -> State {
        w.hub.list().into_iter().find(|i| i.id == id).unwrap().state
    }

    /// The watchdog's words in what the client saw.
    fn warned(w: &World) -> bool {
        w.seen().iter().any(|e| matches!(&e.item, Item::Agent { event: Event::Stalled }))
    }

    fn queue(id: u64, text: &str) -> Request {
        Request::Say { id, text: text.into(), attachments: Vec::new(), follow: Follow::Queue, aside: None, reaction: None, heard: false }
    }

    /// A session at work whose agent runs as process 500, a command of
    /// its asking out of the cage, and the client's token of that ask.
    fn asking_out_of_the_cage(w: &mut World) -> u64 {
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        w.fakes.lock().unwrap().pid = Some(500);
        assert_eq!(w.ask(Request::say(id, "перезапусти службу")), Message::Ok);
        let reply: Reply = Box::new(|_| {});
        let ask = Ask { token: 7, chain: vec![501, 500, 1], line: "systemctl --user restart x".into(), cwd: "/".into(), change: true, reply };
        w.hub.on_host(ask, w.now);
        assert_eq!(state(w, id), State::Waiting);
        id
    }

    /// #1127: the watchdog counts from going back to work, not from before the question.
    #[test]
    fn an_answer_after_a_long_wait_does_not_wake_the_watchdog() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "собери release"));
        w.agent(approval("a1"));
        w.later(WATCHDOG * 2);
        assert_eq!(w.ask(Request::Answer { id, approval: "a1".into(), decision: Decision::Allow }), Message::Ok);
        assert_eq!(state(&w, id), State::Working);
        assert!(!warned(&w), "the user took their time, the agent did not");
        assert_eq!(w.hub.next_deadline(), Some(w.now + WATCHDOG), "the watchdog counts from the answer");
        w.later(WATCHDOG);
        assert!(warned(&w), "and still watches the turn");
    }

    /// #1129: a question out of the cage answered after the turn's end
    /// brings the session to rest, and what waited for its rest goes.
    #[test]
    fn a_queued_message_goes_when_the_last_question_is_answered_after_the_turn() {
        let mut w = World::new(scratch());
        let id = asking_out_of_the_cage(&mut w);
        assert_eq!(w.ask(queue(id, "и проверь логи")), Message::Ok);
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(state(&w, id), State::Waiting, "the command still waits");
        let approval = w.hub.sessions[&id].pending[0].clone();
        assert_eq!(w.ask(Request::Answer { id, approval, decision: Decision::Allow }), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().said.last().map(String::as_str), Some("и проверь логи"), "the queue went on");
        assert_eq!(state(&w, id), State::Working);
    }

    /// #1129, the other way to rest: the asking client went away.
    #[test]
    fn a_queued_message_goes_when_the_last_question_is_withdrawn_after_the_turn() {
        let mut w = World::new(scratch());
        let id = asking_out_of_the_cage(&mut w);
        assert_eq!(w.ask(queue(id, "и проверь логи")), Message::Ok);
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.hub.host_gone(7, w.now);
        w.later(std::time::Duration::ZERO);
        assert_eq!(w.fakes.lock().unwrap().said.last().map(String::as_str), Some("и проверь логи"));
    }
}
