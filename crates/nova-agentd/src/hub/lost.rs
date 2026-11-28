// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A conversation its CLI no longer has: `--resume` of the chat's session
//! finds no transcript (never written — a subscription's folder linked to
//! itself, #1089 — or removed) and the CLI ends at once ([`Event::Lost`]).
//! Resuming it again would fail the same way at every message, so the chat
//! goes on in a new session of the same CLI: it hears the chat's journal
//! as a handoff ([`super::handoff`], [`Handing::lost`]) and then the
//! messages the lost session never heard, said again. The journal keeps no
//! failure, only the handoff's mark, which says what happened.
//!
//! The messages said to an agent are kept until it shows it heard them
//! (its session started, a turn began or ended): only those can be the
//! ones a lost session never took, and a turn bounds them.

use super::{say::Said, Hub, Slot};
use nova_agent::{handoff::Handing, wire::Item, Event};
use std::{io, time::Instant};

/// What was said to the running agent that it has not shown it heard.
#[derive(Default)]
pub(super) struct Unheard(Vec<Said>);

impl Slot {
    /// Say `said` to the running agent, kept until it shows it heard.
    pub(super) fn say_now(&mut self, said: &Said) -> io::Result<()> {
        let agent = self.agent.as_ref().ok_or_else(|| io::Error::other("the agent did not start"))?;
        agent.say(&said.text, &said.pictures)?;
        self.unheard.0.push(said.clone());
        Ok(())
    }

    /// A new agent starts: nothing was said to it yet.
    pub(super) fn heard_nothing(&mut self) {
        self.unheard.0.clear();
    }

    /// Whether `event` is its CLI saying the session is lost; the agent
    /// showing it heard what was said forgets it.
    pub(super) fn is_lost(&mut self, event: &Event) -> bool {
        match event {
            // A chat with no session cannot lose one: a failure as any other.
            Event::Lost { .. } => self.info.agent_session.is_some(),
            Event::Started { .. } | Event::TurnStarted | Event::TurnFinished { .. } => {
                self.unheard.0.clear();
                false
            }
            _ => false,
        }
    }

    /// The seq of the first of the last `n` user messages in the journal's
    /// window: where what is said again starts.
    fn said_again_from(&self, n: usize) -> Option<u64> {
        let last = n.checked_sub(1)?;
        self.journal.entries().iter().rev().filter(|e| matches!(e.item, Item::User { .. })).nth(last).map(|e| e.seq)
    }
}

/// What a chat hears when its CLI says it lost a session the chat never
/// had (it was forgotten meanwhile): the turn fails with that, and the
/// agent is stopped, so the next message starts the CLI afresh instead of
/// waiting on one that ends nothing.
pub(super) fn nothing_to_lose(session: &str) -> Event {
    Event::TurnFinished { ok: false, error: Some(nova_agent::words::agents::session_gone(session)) }
}

impl Hub {
    /// Session `id`'s CLI has no conversation `session`: its agent is
    /// stopped (what it still writes is ignored), and the chat goes on in a
    /// new session that hears the journal before what was said again.
    pub(super) fn on_lost(&mut self, id: u64, session: &str, now: Instant) {
        let tasks = self.digest_tasks(id);
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        tracing::warn!(id, session, provider = %slot.info.provider, "the CLI has no conversation to resume: going on in a new session");
        let unheard = std::mem::take(&mut slot.unheard.0);
        let until = slot.said_again_from(unheard.len());
        slot.stop();
        slot.info.agent_session = None;
        slot.info.handing = Some(Handing { after: Some(0), lost: true, until, ..Handing::from(slot.info.provider) });
        for said in unheard {
            slot.hand_over(said, tasks.clone(), &self.store, &self.inbox);
        }
        if slot.handing_wait.is_some() {
            slot.works(now);
        }
        self.store.save(&slot.info, false);
        self.tell_watchers();
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use crate::hub::agents::IDLE_SLEEP;
    use nova_agent::{
        wire::{Item, Request, SessionInfo, State},
        Event,
    };

    fn info(w: &World, id: u64) -> SessionInfo {
        w.hub.list().into_iter().find(|i| i.id == id).unwrap()
    }

    fn lost(w: &mut World, session: &str) {
        w.agent(Event::Lost { session: session.into() });
        // The CLI's stderr and exit come after: the stopped agent's, ignored.
        w.agent(Event::Error("No conversation found with session ID: s1".into()));
        w.agent(Event::Exited { code: Some(1) });
    }

    #[test]
    fn a_lost_conversation_goes_on_in_a_new_session_with_the_chat() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "разбери баг"));
        w.agent(Event::Started { session: "s1".into(), model: "m".into(), cwd: "/".into() });
        w.agent(Event::Text { id: "t1".into(), delta: "вот разбор".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        // The agent sleeps; its transcript is gone meanwhile.
        w.later(IDLE_SLEEP);
        w.agent(Event::Exited { code: None });
        w.ask(Request::say(id, "чини"));
        assert_eq!(w.fakes.lock().unwrap().configs.last().unwrap().resume.as_deref(), Some("s1"), "it resumes first");
        lost(&mut w, "s1");
        // The handoff is made on the writer thread, then the new agent starts.
        w.next();
        let fakes = w.fakes.lock().unwrap();
        let config = fakes.configs.last().unwrap();
        assert_eq!(config.resume, None, "a new session, not the lost one again");
        let said = fakes.said.last().unwrap().clone();
        drop(fakes);
        assert!(said.starts_with("You (Claude) carried on this chat in an earlier session"), "{said}");
        assert!(said.contains("разбери баг") && said.contains("вот разбор"), "the chat is told: {said}");
        assert!(said.ends_with("The user's message:\nчини"), "what it never heard comes last: {said}");
        assert_eq!(said.matches("чини").count(), 1, "the message is not told twice: {said}");
        let seen = w.seen();
        let failures = seen.iter().filter(|e| matches!(&e.item, Item::Agent { event: Event::Error(_) | Event::TurnFinished { ok: false, .. } | Event::Exited { .. } })).count();
        assert_eq!(failures, 0, "no raw failure in the chat: {seen:?}");
        let mark = seen.iter().find_map(|e| match &e.item {
            Item::Handoff { handed } => Some(handed.clone()),
            _ => None,
        });
        assert!(mark.as_ref().is_some_and(|h| h.lost && h.kept == h.total), "the chat says what happened: {mark:?} {seen:?}");
        assert_eq!((info(&w, id).agent_session, info(&w, id).state), (None, State::Working));
        // The new session takes the chat on: the switch is over.
        w.agent(Event::Started { session: "s2".into(), model: "m".into(), cwd: "/".into() });
        assert_eq!((info(&w, id).agent_session.as_deref(), info(&w, id).handing.is_none()), (Some("s2"), true));
    }

    #[test]
    fn a_failure_without_a_session_to_resume_is_a_failure() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "hi"));
        w.agent(Event::Lost { session: "x".into() });
        assert!(info(&w, id).handing.is_none(), "nothing to lose: no new session is made");
        // It was left «working» for good: the event was dropped.
        assert_eq!(info(&w, id).state, State::Asleep, "the turn ends, the agent with it");
        let seen = w.seen();
        let failed = seen.iter().any(|e| matches!(&e.item, Item::Agent { event: Event::TurnFinished { ok: false, error: Some(_) } }));
        assert!(failed, "the chat says why: {seen:?}");
        // The next message starts the CLI afresh.
        let started = w.fakes.lock().unwrap().configs.len();
        w.ask(Request::say(id, "again"));
        assert_eq!(w.fakes.lock().unwrap().configs.len(), started + 1, "a new agent, not the one that lost it");
    }
}
