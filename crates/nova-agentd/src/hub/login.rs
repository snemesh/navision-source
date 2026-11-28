// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The login a session's running CLI was started on, held against the one
//! its chat is set to: a turn never goes to a CLI on another login.
//!
//! A CLI takes its subscription (or the user's own server) only as it
//! starts, and new settings wait for an agent that works or has commands
//! running under it ([`super::configure`]). So for a while the chat says one
//! subscription and its CLI is signed in to another. Left alone, that
//! stretch had no end (2026-11-14: chats moved off a used-up subscription
//! kept running on it, stopped by its limit again and again, waited for its
//! reset, and their limits were kept as the new subscription's):
//!
//! - the next message does not go to such a CLI: it is stopped first, its
//!   background commands with it (the chat says so), and the message starts
//!   one on the login the chat is set to ([`Slot::leave_old_login`]);
//! - limits it tells are its own login's ([`Slot::heard_on`]);
//! - its limit is not the chat's to wait for: a turn it stopped goes on at
//!   once on the chat's login ([`Hub::left_limit_behind`]), and so does a
//!   chat that waited for a reset when the user moves it to another
//!   subscription ([`Hub::who_set`]). The new subscription's own limit stops
//!   and plans it as any other.
//!
//! Nothing here chooses a login: only what the user (or the role) set.

use super::{limits::Login, Hub, Slot};
use nova_agent::{
    wire::{Item, Message, State, MOVED},
    Event, Provider,
};
use std::time::Instant;

/// Who does a chat: its CLI, and the server of the user's own or the
/// subscription of the CLI (`None`: the user's own login).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Who {
    provider: Provider,
    profile: Option<String>,
    account: Option<u32>,
}

/// What a session knows of the logins behind it.
#[derive(Debug, Default)]
pub(super) struct On {
    /// The one its running CLI was started on.
    started: Option<Who>,
    /// The one whose limit the planned resume waits for ([`super::resume`]);
    /// not kept over a restart of the service.
    limited: Option<Who>,
    /// Its turn was stopped by the limit of a login the chat has left.
    left_limit: bool,
}

impl Slot {
    /// Who the chat is set to.
    fn who(&self) -> Who {
        Who { provider: self.info.provider, profile: self.info.profile.clone(), account: self.info.account }
    }

    /// Its CLI has just started, on the login the chat is set to.
    pub(super) fn started_on(&mut self) {
        let who = self.who();
        let (id, own_server) = (self.info.id, who.profile.is_some());
        tracing::info!(id, provider = who.provider.as_str(), account = ?who.account, own_server, "an agent starts on the chat's login");
        self.on.started = Some(who);
        self.on.left_limit = false;
    }

    /// Its running CLI was started on another login than the chat is set to now.
    fn on_old_login(&self) -> bool {
        self.agent.is_some() && self.on.started.as_ref().is_some_and(|started| *started != self.who())
    }

    /// The login the limits its CLI tells are of; `None`: a server of the
    /// user's own, which has none.
    pub(super) fn heard_on(&self) -> Option<Login> {
        let on = self.on.started.clone().filter(|_| self.agent.is_some()).unwrap_or_else(|| self.who());
        on.profile.is_none().then_some((on.provider, on.account))
    }

    /// Before a new turn: a CLI at rest on a login the chat has left is
    /// stopped, so the turn starts one on the chat's login. What it left
    /// running in the background (commands, subagents) dies with it, and
    /// the chat is told how much.
    pub(super) fn leave_old_login(&mut self) {
        if self.info.state != State::Idle || !self.on_old_login() {
            return;
        }
        let commands = self.background();
        let (id, from, to) = (self.info.id, self.on.started.as_ref().map(|w| w.account), self.info.account);
        tracing::info!(id, commands, ?from, ?to, "the agent ran on a login the chat has left: stopped, the turn starts a new one");
        self.stop();
        if commands > 0 {
            self.record(Item::Agent { event: Event::Error(crate::words::chat::old_login_commands_stopped(commands)) });
        }
    }

    /// Its turn was stopped by the limit of a login it has left: it goes on when the turn is over.
    pub(super) fn left_its_limit(&self) -> bool {
        self.on.left_limit
    }

    /// The limit that stopped its turn (reset at `resets_at`) is of a login
    /// the chat has left: nothing to wait for, it goes on when the turn is over.
    pub(super) fn limited_elsewhere(&mut self, resets_at: Option<i64>) -> bool {
        if !self.on_old_login() {
            self.on.limited = self.on.started.clone();
            self.on.left_limit = false;
            return false;
        }
        let (id, from, to) = (self.info.id, self.on.started.as_ref().map(|w| w.account), self.info.account);
        tracing::info!(id, ?resets_at, ?from, ?to, "a turn stopped by the limit of a login the chat has left: its reset is not waited for");
        self.on.left_limit = true;
        true
    }
}

impl Hub {
    /// «Кто делает» of session `id` was set (to what it was, too): said in
    /// the log, and a chat that waits for the reset of another login's limit
    /// goes on now.
    pub(super) fn who_set(&mut self, id: u64, now: Instant) -> Message {
        let Some(slot) = self.sessions.get(&id) else { return Message::Ok };
        let (who, waits) = (slot.who(), slot.on_old_login());
        let planned = slot.info.resume_at;
        tracing::info!(
            id,
            provider = who.provider.as_str(),
            account = ?who.account,
            own_server = who.profile.is_some(),
            state = ?slot.info.state,
            commands = slot.commands(),
            cli_on_old_login = waits,
            ?planned,
            "who does the chat is set"
        );
        match (planned, &slot.on.limited) {
            (None, _) => {}
            (Some(_), Some(limited)) if *limited == who => {}
            (Some(_), Some(_)) => {
                let retry = slot.retry_secretary_request();
                self.go_on_moved(id, retry, now);
            }
            // The service restarted since: whose limit it waits for is not known. No wait
            // for a reset that may be another login's, and no turn that may be this one's
            // used-up: it goes on with the next message.
            (Some(_), None) => {
                tracing::info!(id, "the login whose reset the chat waited for is not known: the plan is dropped, nothing told");
                self.unresume(id);
            }
        }
        Message::Ok
    }

    /// Session `id`'s turn is over: one the limit of a login the chat has
    /// left stopped goes on, on the chat's login.
    pub(super) fn left_limit_behind(&mut self, id: u64, retry: Option<String>, now: Instant) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        // Not when it was moved back meanwhile: then the limit is its own again.
        if std::mem::take(&mut slot.on.left_limit) && slot.on.started.as_ref() != Some(&slot.who()) {
            self.go_on_moved(id, retry, now);
        }
    }

    /// The chat goes on by itself on the login it is set to, as it would
    /// after the reset ([`super::resume`]): not when the user turned that
    /// off, on a server of the user's own (the plan is dropped when due, as
    /// before), or while it works.
    fn go_on_moved(&mut self, id: u64, retry: Option<String>, now: Instant) {
        let Some(slot) = self.sessions.get(&id) else { return };
        if slot.info.profile.is_some() {
            return;
        }
        let busy = matches!(slot.info.state, State::Working | State::Waiting);
        // Whatever comes next, the left login's reset is not waited for.
        self.unresume(id);
        if busy || (self.models)().limit_resume_off {
            return;
        }
        tracing::info!(id, "the chat left the limited login: it goes on, on the one it is set to");
        // The limit held what the user queued; going on, it goes after this turn ([`super::resume`]).
        if let Some(slot) = self.sessions.get_mut(&id).filter(|s| s.info.queue_held) {
            slot.info.queue_held = false;
            self.store.save(&slot.info, false);
        }
        let (text, source) = retry.as_deref().map_or((crate::words::chat::go_on_moved(), MOVED), |t| (t, super::turn_input::RETRY));
        if let Err(err) = self.say_as(id, text, &[], Some(source), now) {
            tracing::warn!(id, %err, "could not go on, on the chat's new login");
            if let Some(slot) = self.sessions.get_mut(&id) {
                slot.record(Item::Agent { event: Event::Error(crate::words::chat::not_gone_on(&err)) });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        wire::{Item, Message, Request, State, MOVED},
        Event, Limits, Provider,
    };
    use std::{sync::Arc, time::Instant};

    /// Unix s of the old login's reset; the wall clock starts an hour before.
    const RESET: i64 = 1_800_000_000;

    fn world() -> World {
        let mut w = World::new(scratch());
        let start = w.now;
        w.hub.set_wall(Arc::new(move |t: Instant| (RESET - 3600) * 1000 + t.saturating_duration_since(start).as_millis() as i64));
        w.hub.on_accounts(vec![((Provider::CLAUDE, None), "own@x.org".into()), ((Provider::CLAUDE, Some(1)), "work@x.org".into())]);
        w
    }

    /// A chat on subscription 1 whose CLI runs, at rest after a turn.
    fn chat_on_one(w: &mut World) -> u64 {
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::UseAccount { id, account: Some(1) });
        w.ask(Request::say(id, "почини тесты"));
        w.agent(Event::Started { session: "s-1".into(), model: "m".into(), cwd: "/".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        id
    }

    fn limited(w: &mut World) {
        w.agent(Event::TurnStarted);
        w.agent(Event::Limited { resets_at: Some(RESET) });
        w.agent(Event::TurnFinished { ok: false, error: Some("You've hit your weekly limit".into()) });
    }

    fn started_on(w: &World) -> Vec<Option<u32>> {
        w.fakes.lock().unwrap().configs.iter().map(|c| c.account).collect()
    }

    fn said(w: &World) -> Vec<String> {
        w.fakes.lock().unwrap().said.clone()
    }

    /// As task 219 on 2026-11-14: its CLI, at rest with a command in the
    /// background, kept the old subscription and took «продолжай» itself.
    #[test]
    fn a_message_after_the_move_starts_a_cli_on_the_new_login_though_commands_ran_under_the_old_one() {
        let mut w = world();
        let id = chat_on_one(&mut w);
        w.fakes.lock().unwrap().commands = 1;
        assert_eq!(w.ask(Request::UseAccount { id, account: None }), Message::Ok);
        assert_eq!(started_on(&w), [Some(1)], "the commands' agent is not stopped for the settings alone");
        w.ask(Request::say(id, "продолжай"));
        assert_eq!(started_on(&w), [Some(1), None], "the turn's CLI starts on the login the chat is set to");
        assert_eq!(w.fakes.lock().unwrap().configs[1].resume.as_deref(), Some("s-1"), "the same conversation");
        let told = w.seen().into_iter().any(|e| matches!(&e.item, Item::Agent { event: Event::Error(t) } if t.contains("фоновые задачи (1)")));
        assert!(told, "the chat says its background work was stopped");
    }

    /// #1816: what its CLI on the old login ran in the background is told
    /// counted whole — a subagent runs inside the CLI, with no shell.
    #[test]
    fn the_work_stopped_with_the_old_logins_cli_counts_its_subagent() {
        let mut w = world();
        let id = chat_on_one(&mut w);
        w.fakes.lock().unwrap().commands = 1;
        w.agent(crate::hub::at_rest::tests::subagent(nova_agent::JobState::Running));
        w.ask(Request::UseAccount { id, account: None });
        w.ask(Request::say(id, "продолжай"));
        assert_eq!(started_on(&w), [Some(1), None]);
        let told = w.seen().into_iter().any(|e| matches!(&e.item, Item::Agent { event: Event::Error(t) } if t.contains("(2)")));
        assert!(told, "the command and the subagent: {:?}", w.seen().iter().rev().take(4).collect::<Vec<_>>());
    }

    #[test]
    fn a_chat_waiting_for_a_reset_goes_on_at_once_when_moved_and_waits_only_for_its_own_limit() {
        let mut w = world();
        let id = chat_on_one(&mut w);
        limited(&mut w);
        assert!(w.hub.list()[0].resume_at.is_some(), "it waits for subscription 1's reset");
        assert_eq!(w.ask(Request::UseAccount { id, account: Some(1) }), Message::Ok);
        assert!(w.hub.list()[0].resume_at.is_some() && said(&w).len() == 1, "the same subscription chosen again: it still waits");
        assert_eq!(w.ask(Request::UseAccount { id, account: None }), Message::Ok);
        let info = w.hub.list()[0].clone();
        assert_eq!((info.resume_at, info.state, info.account), (None, State::Working, None), "no wait for a limit that is not its own");
        assert_eq!(started_on(&w), [Some(1), None]);
        assert_eq!(said(&w)[1], crate::words::chat::go_on_moved());
        assert!(w.seen().iter().any(|e| matches!(&e.item, Item::User { source: Some(s), .. } if s == MOVED)), "the journal says who said it");
        // The new login's own limit is not gone round: it stops the chat and is waited for.
        limited(&mut w);
        assert!(w.hub.list()[0].resume_at.is_some());
        assert_eq!(said(&w).len(), 2, "nothing more said");
        // Moved back while its own limit stands: the wait is its own again, nothing goes on.
        w.ask(Request::UseAccount { id, account: None });
        assert!(w.hub.list()[0].resume_at.is_some() && said(&w).len() == 2);
    }

    #[test]
    fn after_the_services_restart_a_wait_for_a_reset_nobody_knows_whose_is_dropped_and_nothing_is_told() {
        let dir = scratch();
        let mut w = World::new(dir.clone());
        let id = chat_on_one(&mut w);
        limited(&mut w);
        assert!(w.hub.list()[0].resume_at.is_some());
        w.hub.store.sync();
        let mut again = World::new(dir);
        assert!(again.hub.list()[0].resume_at.is_some(), "the plan is read back");
        assert_eq!(again.ask(Request::UseAccount { id, account: None }), Message::Ok);
        assert_eq!((again.hub.list()[0].resume_at, said(&again).len()), (None, 0), "no wait for another login's reset, no turn by itself");
    }

    #[test]
    fn what_the_limit_held_in_the_queue_goes_after_the_moved_chats_turn() {
        let mut w = world();
        let id = chat_on_one(&mut w);
        limited(&mut w);
        w.hub.sessions.get_mut(&id).unwrap().info.queue_held = true;
        w.ask(Request::UseAccount { id, account: None });
        let info = w.hub.list()[0].clone();
        assert_eq!((info.queue_held, info.state), (false, State::Working), "going on, the queue is no longer held");
    }

    /// As task 392 on 2026-11-14: moved while it worked, its CLI went on on
    /// the old subscription, whose limit then stopped it «until its reset»
    /// and was kept as the new subscription's.
    #[test]
    fn a_turn_the_left_logins_limit_stopped_goes_on_on_the_chats_login_and_its_limits_stay_the_old_ones() {
        let mut w = world();
        let id = chat_on_one(&mut w);
        w.ask(Request::say(id, "дальше"));
        w.agent(Event::TurnStarted);
        assert_eq!(w.ask(Request::UseAccount { id, account: None }), Message::Ok);
        w.agent(Event::Limits(Limits { used_percent: 100.0, resets_at: Some(RESET), window: "seven_day".into() }));
        w.agent(Event::Limited { resets_at: Some(RESET) });
        assert_eq!(w.hub.list()[0].resume_at, None, "the left login's reset is not waited for");
        w.agent(Event::TurnFinished { ok: false, error: Some("You've hit your weekly limit".into()) });
        assert_eq!(started_on(&w), [Some(1), None], "it goes on, on the login the user chose");
        assert_eq!(said(&w).last().unwrap(), &crate::words::chat::go_on_moved());
        let Message::Sessions { limits, .. } = w.ask(Request::List) else { panic!() };
        let used: Vec<_> = limits.iter().map(|l| (l.account.as_str(), l.limits.used_percent)).collect();
        assert_eq!(used, [("work@x.org", 100.0)], "the limit is kept as its own login's, not the chat's new one");
    }

    #[test]
    fn with_going_on_after_the_limit_turned_off_a_moved_chat_waits_for_a_message() {
        let mut w = world();
        let id = chat_on_one(&mut w);
        limited(&mut w);
        w.models.lock().unwrap().limit_resume_off = true;
        w.ask(Request::UseAccount { id, account: None });
        assert_eq!((w.hub.list()[0].resume_at, said(&w).len()), (None, 1), "no plan left and nothing said");
        w.ask(Request::say(id, "продолжай"));
        assert_eq!(started_on(&w), [Some(1), None]);
    }
}
