// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Задачи на других устройствах» ([`nova_agent::roles::RoleModels::remote_off`]): an
//! open Claude chat published in Claude's apps ([`super::published`]) that
//! waits for the person's answer keeps its CLI running while the switch is
//! on, so Claude Desktop, claude.ai/code and the phone reach it at any time
//! — the app reaches a session only through its running CLI
//! (code.claude.com/docs/en/remote-control, «Limitations»).
//!
//! - Kept is only what the person is wanted for now
//!   ([`SessionInfo::waits_for_user`]): a card or a question in words
//!   (#2142). A chat at work has its CLI anyway; one that rests otherwise —
//!   a task waiting for CI or the train, one whose goal is reached, a chat
//!   left a week ago — sleeps when idle like any other ([`IDLE_SLEEP`]) and
//!   its CLI, with all it holds (a language server of gigabytes, #2109),
//!   goes. It starts again at its first message (the user's, its
//!   dispatcher's) and is published at the same entry; until then the app
//!   shows the entry, offline. On 24.11 every published chat was kept: 44
//!   CLIs and their language servers, some 10 GB, most for tasks long done.
//! - An idle kept agent never sleeps: it waits on its pipe and costs memory
//!   only (about 250–350 MB, no tokens, no timers; [`Slot::deadline`]).
//! - A kept chat whose CLI is gone — the service started anew (an update),
//!   the CLI fell, Remote Control gave the session up — is started again
//!   without a message ([`Hub::keep_up`]), at once the first time and later
//!   after each start that did not stay up ([`BACKOFF`]); after
//!   [`BACKOFF`]'s last step it is left until something changes. Several
//!   due together start one after another, [`STAGGER`] apart (#2142).
//! - What starting again cannot mend ([`Down::fatal`]: a refused login, the
//!   session taken over elsewhere, the organization's policy) is not
//!   retried: the chat sleeps when idle like any other until it is
//!   published again (the user's next message, the switch, a new service).
//! - Archived and erased chats are not in the hub: nothing brings them back.
//! - Off: nothing is published from the next start, and the published
//!   agents stop now (a working one when its turn ends).
//!
//! The switch lives in the compositor's `settings.json`; the service hears
//! of it from [`crate::settings_watch`] and reads it as each CLI starts.
//!
//! [`SessionInfo::waits_for_user`]: nova_agent::wire::SessionInfo::waits_for_user
//! [`IDLE_SLEEP`]: super::agents::IDLE_SLEEP

use super::{Hub, Slot};
use nova_agent::{publish::Down, wire::State};
use std::time::{Duration, Instant};

/// How long after the previous start a kept CLI that did not stay up is
/// started again, by how many such starts came before it.
///
/// - Why: a CLI that cannot run (its folder gone, a broken install, the
///   provider refusing) would otherwise be started in a loop.
/// - What it cuts: nothing is waited on; a chat left after the last step
///   starts again with the user's next message, the switch or a service
///   restart.
/// - Load: five starts over about 73 minutes at worst per chat.
pub const BACKOFF: [Duration; 5] = [
    Duration::ZERO,
    Duration::from_secs(30),
    Duration::from_secs(2 * 60),
    Duration::from_secs(10 * 60),
    Duration::from_secs(60 * 60),
];

/// How far apart kept CLIs start: the first at once, each next one this
/// after the one before.
///
/// - Why: after a service start every kept chat wants its CLI at once — 44 on
///   24.11 (#2142), each a Node process of some 250 MB, all in the first
///   second, «memory is short» a second later — while the new service has to
///   answer the session's watcher and windows first.
/// - What it cuts: nothing is dropped; the n-th kept chat is reachable from
///   Claude's apps n × this after the start (about 90 s for 44). A user's
///   message to a chat starts its CLI at once, as ever.
/// - Load: one CLI start per step; a deadline only while a kept chat still
///   waits for its CLI, nothing once all are up.
pub const STAGGER: Duration = Duration::from_secs(2);

/// A kept CLI that ran this long went well: its next fall starts from
/// [`BACKOFF`]'s first step again. Long enough for a CLI that falls soon
/// after start (a resume that fails, a crash in its first turn) to count.
pub const HEALTHY: Duration = Duration::from_secs(10 * 60);

/// The switch as the hub knows it.
#[derive(Debug)]
pub(super) struct Remote {
    pub(super) on: bool,
    /// When the hub was made: «at once» for the deadlines here.
    born: Instant,
    /// When the last kept CLI was started (none yet: a step before the
    /// hub's start, so the first goes at once); the next waits [`STAGGER`].
    last: Instant,
}

impl Default for Remote {
    fn default() -> Self {
        let now = Instant::now();
        Remote { on: true, born: now, last: now.checked_sub(STAGGER).unwrap_or(now) }
    }
}

/// What keeping one chat knows.
#[derive(Debug, Default)]
pub(super) struct Keep {
    /// Starts in a row that did not stay up [`HEALTHY`].
    tries: usize,
    /// When the last of them was made.
    started: Option<Instant>,
    /// When its CLI was first seen gone after it: what counts the next
    /// pause, and how long the CLI ran.
    fell: Option<Instant>,
    /// Remote Control gave the session up and starting again cannot help.
    down: Option<Down>,
}

impl Slot {
    /// Whether the switch keeps this chat's CLI running: it is published,
    /// Remote Control has not given it up for good, and it waits for the
    /// person's answer, which may come from Claude's apps (#2142, #2109).
    pub(super) fn kept(&self) -> bool {
        super::published::reachable(&self.info) && self.keep.down.is_none() && self.info.waits_for_user()
    }

    /// When its CLI may be started again ([`BACKOFF`]); `None`: not any
    /// more. Never started by keeping: at once (`born`, the hub's start).
    fn keep_due(&self, born: Instant) -> Option<Instant> {
        let k = &self.keep;
        match k.started {
            None => Some(born),
            Some(at) => BACKOFF.get(k.tries).map(|d| k.fell.unwrap_or(at) + *d),
        }
    }

    /// Wanted running and not running: a kept chat at rest with no agent.
    fn wants_agent(&self) -> bool {
        let at_rest = matches!(self.info.state, State::Asleep | State::Idle);
        self.kept() && self.agent.is_none() && self.resolving.is_none() && self.handing_wait.is_none() && at_rest
    }
}

impl Slot {
    /// Start its agent again with what is set now: at once when it rests
    /// with no work in the background ([`Slot::may_stop`]), else when its
    /// turn ends ([`Slot::reconfigure`]).
    fn restart_as_set(&mut self, store: &crate::journal::Store) {
        if matches!(self.info.state, State::Working | State::Waiting) || !self.may_stop() {
            self.reconfigure = true;
            return;
        }
        self.flush();
        self.stop();
        store.save(&self.info, false);
        self.cool();
    }
}

impl Hub {
    /// The switch, as read at the start and whenever `settings.json`
    /// changes. On again: every chat is tried afresh.
    pub fn set_remote(&mut self, on: bool, now: Instant) {
        if self.remote.on == on {
            return;
        }
        self.remote.on = on;
        tracing::info!(on, "Claude chats kept for Claude's apps");
        for slot in self.sessions.values_mut() {
            slot.keep = Keep::default();
            // A running published agent starts again as the switch says:
            // unpublished when off, published (and kept) when on.
            if super::published::reachable(&slot.info) && slot.agent.is_some() {
                slot.restart_as_set(&self.store);
            }
        }
        self.tick(now);
    }

    /// Remote Control dropped session `id`'s publishing ([`nova_agent::Event::RemoteDown`]).
    pub(super) fn remote_down(&mut self, id: u64, down: Down) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        tracing::warn!(id, ?down, "Remote Control gave the chat up");
        if down.fatal() {
            slot.keep.down = Some(down);
        } else if self.remote.on {
            // A new start may well publish it again ([`Hub::keep_up`]).
            slot.restart_as_set(&self.store);
        }
    }

    /// Published again: what kept it from the apps is over.
    pub(super) fn remote_up(&mut self, id: u64) {
        if let Some(slot) = self.sessions.get_mut(&id) {
            slot.keep.down = None;
        }
    }

    /// When a kept chat's CLI is due to start again; `None`: none is.
    pub(super) fn keep_deadline(&self) -> Option<Instant> {
        if !self.remote.on {
            return None;
        }
        let born = self.remote.born;
        let due = self.sessions.values().filter(|s| s.wants_agent() && !self.erasing.contains(&s.info.id)).filter_map(|s| s.keep_due(born)).min();
        // One start a step ([`STAGGER`]), the next after the one before.
        due.map(|at| at.max(self.remote.last + STAGGER))
    }

    /// Start the CLIs the switch keeps that are due ([`BACKOFF`]).
    pub(super) fn keep_up(&mut self, now: Instant) {
        if !self.remote.on {
            return;
        }
        let mut started = 0;
        let settings = self.dispatcher_settings_store();
        let born = self.remote.born;
        // One start a step ([`STAGGER`]); the falls are still noted for all.
        let mut free = now >= self.remote.last + STAGGER;
        for slot in self.sessions.values_mut() {
            if !slot.wants_agent() || self.erasing.contains(&slot.info.id) {
                continue;
            }
            // Seen gone for the first time since its start: it fell now.
            let k = &mut slot.keep;
            if let (Some(started), None) = (k.started, k.fell) {
                k.fell = Some(now);
                // It ran well: this fall is a first one again.
                if now.saturating_duration_since(started) >= HEALTHY {
                    k.tries = 0;
                }
            }
            if !free || slot.keep_due(born).is_none_or(|at| at > now) {
                continue;
            }
            let k = &mut slot.keep;
            k.started = Some(now);
            k.fell = None;
            k.tries += 1;
            if k.tries == BACKOFF.len() {
                tracing::warn!(id = slot.info.id, tries = k.tries, "a kept chat's CLI does not stay up: the last try");
            }
            // A worktree removed since: nothing to start in, and no line in the chat for it.
            if !std::path::Path::new(&slot.info.cwd).is_dir() {
                slot.keep.tries = BACKOFF.len();
                continue;
            }
            match slot.wake(&self.models, &self.inbox, settings.clone(), &self.ready) {
                Ok(()) => {
                    started += 1;
                    free = false;
                    self.remote.last = now;
                }
                Err(err) => tracing::warn!(id = slot.info.id, %err, "a kept chat's CLI did not start"),
            }
        }
        if started > 0 {
            tracing::info!(started, "kept Claude chats started for Claude's apps");
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::{agents::IDLE_SLEEP, world::World};
    use crate::journal::tests::scratch;
    use nova_agent::{publish::Link, wire::Request, Event};

    const DAY: Duration = Duration::from_secs(24 * 3600);

    fn link() -> Link {
        Link { bridge: "cse_1".into(), url: "https://claude.ai/code/session_1".into(), account: None }
    }

    /// A question to the person at the end of a turn (#1280's words).
    const ASKS: &str = "Починил #1201, PR 1266 в поезде.\n\nПо #1209 жду вашего решения: чинить ли тест nova-remote-link здесь.";

    /// A Claude chat that answered once, is published and waits for the person.
    fn published(w: &mut World) -> u64 {
        published_saying(w, ASKS)
    }

    /// A published Claude chat whose turn ended with `answer`.
    fn published_saying(w: &mut World, answer: &str) -> u64 {
        let id = w.create();
        w.ask(Request::say(id, "начни"));
        w.agent(Event::Published(link()));
        w.agent(Event::TurnStarted);
        w.agent(Event::Text { id: "m".into(), delta: answer.into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        id
    }

    fn starts(w: &World) -> usize {
        w.fakes.lock().unwrap().configs.len()
    }

    fn running(w: &World, id: u64) -> bool {
        w.hub.sessions[&id].agent.is_some()
    }

    #[test]
    fn a_kept_chat_never_sleeps_and_nothing_wakes_for_it() {
        let mut w = World::new(scratch());
        let id = published(&mut w);
        assert_eq!(w.hub.next_deadline(), None, "nothing to wake for: no timer, no polling");
        w.later(IDLE_SLEEP * 4);
        w.later(DAY * 7);
        assert!(running(&w, id), "still reachable from the app a week later");
        assert_eq!(w.hub.sessions[&id].info.state, State::Idle);
        assert_eq!(starts(&w), 1, "the same CLI all along");
    }

    /// #2142, #2109: a chat that rests not waiting for the person — a task
    /// done, one waiting for the train — is not kept: its CLI sleeps when
    /// idle, and with it the language server it started.
    #[test]
    fn a_chat_that_does_not_wait_for_the_person_sleeps_when_idle() {
        let mut w = World::new(scratch());
        let id = published_saying(&mut w, "Готово: PR 2147 в поезде, тесты зелёные.");
        assert!(!w.hub.sessions[&id].info.waits_for_user());
        w.later(IDLE_SLEEP);
        assert!(!running(&w, id), "its CLI and what it holds go");
        w.later(DAY);
        assert_eq!(starts(&w), 1, "nothing starts it again by itself");
        assert_eq!(w.hub.next_deadline(), None, "and nothing wakes for it");
        // Its first message starts it, published at the same entry.
        w.ask(Request::say(id, "поезд прошёл"));
        assert!(running(&w, id));
        let config = w.fakes.lock().unwrap().configs.last().cloned().unwrap();
        assert_eq!(config.publish.and_then(|p| p.reattach).as_deref(), Some("cse_1"), "back at its entry");
    }

    /// #2142: on 24.11 a service start brought up 44 CLIs, 35 of them for
    /// tasks that waited for CI or had reached their goal days before.
    #[test]
    fn after_a_service_restart_only_chats_waiting_for_the_person_come_back() {
        let mut w = World::new(scratch());
        let asks = published(&mut w);
        let done = published_saying(&mut w, "Готово: всё влито и проверено.");
        let mut w = w.restart();
        w.later(Duration::ZERO);
        w.later(DAY);
        assert_eq!(starts(&w), 1, "one CLI, not one per published chat");
        assert!(running(&w, asks), "the one the person is asked in is reachable");
        assert!(!running(&w, done));
        assert_eq!(w.hub.next_deadline(), None);
    }

    /// Answered, the chat is not waited for any more: it sleeps when idle.
    #[test]
    fn a_kept_chat_answered_sleeps_after_its_turn() {
        let mut w = World::new(scratch());
        let id = published(&mut w);
        w.ask(Request::say(id, "чини здесь"));
        w.agent(Event::TurnStarted);
        w.agent(Event::Text { id: "n".into(), delta: "Починил, PR 1267 в поезде.".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert!(running(&w, id));
        w.later(IDLE_SLEEP);
        assert!(!running(&w, id), "kept only while it waited for the person");
    }

    #[test]
    fn after_a_service_restart_kept_chats_come_back_without_a_message() {
        let mut w = World::new(scratch());
        let id = published(&mut w);
        let mut w = w.restart();
        assert_eq!(w.hub.next_deadline().map(|at| at <= w.now), Some(true), "due at once");
        w.later(Duration::ZERO);
        assert!(running(&w, id));
        let config = w.fakes.lock().unwrap().configs.last().cloned().unwrap();
        assert_eq!(config.publish.and_then(|p| p.reattach).as_deref(), Some("cse_1"), "back at its entry");
        assert!(w.fakes.lock().unwrap().said.is_empty(), "no turn: nothing said to the model");
        // Ticks after it start no second CLI.
        w.later(Duration::from_secs(1));
        w.later(DAY);
        assert_eq!(starts(&w), 1, "one writer");
    }

    /// #2142: 44 kept CLIs started in the service's first second on
    /// 24.11, while the new service had to answer the session first.
    #[test]
    fn after_a_service_restart_kept_chats_start_one_at_a_time() {
        let mut w = World::new(scratch());
        for _ in 0..3 {
            published(&mut w);
        }
        let mut w = w.restart();
        w.later(Duration::ZERO);
        assert_eq!(starts(&w), 1, "the first at once, the rest not with it");
        let mut last = None;
        for n in 2..=3 {
            let due = w.hub.next_deadline().expect("the next kept start is due");
            assert!(due > w.now, "not at once");
            if let Some(last) = last {
                assert_eq!(due - last, STAGGER, "one {STAGGER:?} after the one before");
            }
            w.later(due - w.now);
            assert_eq!(starts(&w), n, "one more at {n}");
            last = Some(due);
        }
        w.later(DAY);
        assert_eq!(starts(&w), 3, "each once");
        assert_eq!(w.hub.next_deadline(), None, "all up: nothing wakes for them");
    }

    #[test]
    fn a_cli_that_falls_comes_back_with_growing_pauses_then_is_left() {
        let mut w = World::new(scratch());
        let id = published(&mut w);
        let mut w = w.restart();
        w.later(Duration::ZERO);
        assert_eq!(starts(&w), 1);
        for (n, pause) in BACKOFF.iter().enumerate().skip(1) {
            w.agent(Event::Exited { code: Some(1) });
            assert!(!running(&w, id));
            w.later(*pause - Duration::from_secs(1));
            assert_eq!(starts(&w), n, "not before its pause");
            w.later(Duration::from_secs(1));
            assert_eq!(starts(&w), n + 1, "started again after {pause:?}");
        }
        w.agent(Event::Exited { code: Some(1) });
        w.later(DAY);
        assert_eq!(starts(&w), BACKOFF.len(), "left after the last try");
        assert_eq!(w.hub.next_deadline(), None, "and nothing wakes for it");
        // The user's message starts it, and the switch keeps it again.
        w.ask(Request::say(id, "ещё"));
        assert!(running(&w, id));
    }

    #[test]
    fn a_cli_that_ran_well_comes_back_at_once() {
        let mut w = World::new(scratch());
        let id = published(&mut w);
        let mut w = w.restart();
        w.later(Duration::ZERO);
        w.agent(Event::Exited { code: Some(1) });
        w.later(BACKOFF[1]);
        assert_eq!(starts(&w), 2);
        w.later(HEALTHY);
        w.agent(Event::Exited { code: Some(1) });
        w.later(Duration::ZERO);
        assert_eq!(starts(&w), 3, "a fall after a good run is the first again");
        assert!(running(&w, id));
    }

    #[test]
    fn off_stops_publishing_and_on_brings_the_chats_back() {
        let mut w = World::new(scratch());
        let id = published(&mut w);
        w.models.lock().unwrap().remote_off = true;
        w.hub.set_remote(false, w.now);
        assert!(!running(&w, id), "the published CLI stops now");
        w.later(DAY);
        assert_eq!(starts(&w), 1, "nothing brings it back while off");
        w.ask(Request::say(id, "ещё"));
        assert_eq!(w.fakes.lock().unwrap().configs.last().unwrap().publish, None, "started unpublished");
        w.agent(Event::TurnStarted);
        w.agent(Event::Text { id: "n".into(), delta: ASKS.into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(IDLE_SLEEP);
        assert!(!running(&w, id), "sleeps when idle like any other");
        w.models.lock().unwrap().remote_off = false;
        w.hub.set_remote(true, w.now);
        w.later(Duration::ZERO);
        assert!(running(&w, id), "on: back at once");
        let publish: Vec<_> = w.fakes.lock().unwrap().configs.iter().map(|c| c.publish.is_some()).collect();
        assert_eq!(publish.last(), Some(&true), "{publish:?}");
    }

    /// #1816: the switch's restart of an idle kept chat waits for the
    /// subagent its CLI runs in the background, and its answer.
    #[test]
    fn an_idle_chat_with_a_subagent_is_switched_after_its_end() {
        use crate::hub::at_rest::tests::{subagent, subagent_ends};
        let mut w = World::new(scratch());
        let id = published(&mut w);
        w.agent(subagent(nova_agent::JobState::Running));
        w.models.lock().unwrap().remote_off = true;
        w.hub.set_remote(false, w.now);
        assert!(running(&w, id), "the subagent goes on");
        subagent_ends(&mut w);
        assert!(!running(&w, id), "stopped once it answered the subagent's end");
    }

    #[test]
    fn a_working_chat_is_switched_when_its_turn_ends() {
        let mut w = World::new(scratch());
        let id = published(&mut w);
        w.ask(Request::say(id, "долгая работа"));
        w.agent(Event::TurnStarted);
        w.models.lock().unwrap().remote_off = true;
        w.hub.set_remote(false, w.now);
        assert!(running(&w, id), "its turn is not cut");
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert!(!running(&w, id), "stopped at the turn's end");
    }

    #[test]
    fn what_starting_again_cannot_mend_is_not_retried() {
        for down in [Down::Auth, Down::Elsewhere, Down::Policy] {
            let mut w = World::new(scratch());
            let id = published(&mut w);
            w.agent(Event::RemoteDown(down));
            assert!(running(&w, id), "{down:?}: the CLI still serves NovaOS");
            w.later(IDLE_SLEEP);
            assert!(!running(&w, id), "{down:?}: not kept, sleeps like any other");
            w.later(DAY);
            assert_eq!(starts(&w), 1, "{down:?}: not started again");
            // Published again with the user's next message: kept again.
            w.ask(Request::say(id, "ещё"));
            w.agent(Event::Published(link()));
            w.agent(Event::TurnStarted);
            w.agent(Event::Text { id: "n".into(), delta: ASKS.into() });
            w.agent(Event::TurnFinished { ok: true, error: None });
            assert!(w.hub.sessions[&id].kept(), "{down:?}");
        }
    }

    #[test]
    fn a_session_given_up_for_now_is_published_again_by_a_new_cli() {
        let mut w = World::new(scratch());
        let id = published(&mut w);
        w.agent(Event::RemoteDown(Down::Terminal));
        assert_eq!(starts(&w), 2, "stopped and started again");
        assert!(running(&w, id));
        assert!(w.fakes.lock().unwrap().said.len() == 1, "no message for it");
    }

    #[test]
    fn archived_chats_are_never_brought_back() {
        let mut w = World::new(scratch());
        let id = published(&mut w);
        assert_eq!(w.ask(Request::Close { id }), nova_agent::wire::Message::Ok);
        let mut w = w.restart();
        w.later(DAY);
        assert_eq!(starts(&w), 0);
        assert_eq!(w.hub.next_deadline(), None);
    }

    #[test]
    fn a_stop_that_kills_the_cli_does_not_turn_the_access_off() {
        let mut w = World::new(scratch());
        let id = published(&mut w);
        w.ask(Request::say(id, "работай"));
        w.agent(Event::TurnStarted);
        w.fakes.lock().unwrap().stuck = true;
        w.ask(Request::Interrupt { id });
        w.fakes.lock().unwrap().stuck = false;
        let slot = &w.hub.sessions[&id];
        assert!(slot.keep.down.is_none() && slot.info.remote.is_some(), "still published, not given up");
        assert_eq!(w.fakes.lock().unwrap().said, ["начни", "работай"], "no turn of its own");
        // Its next question keeps it for Claude's apps again.
        w.ask(Request::say(id, "ещё"));
        w.agent(Event::TurnStarted);
        w.agent(Event::Text { id: "n".into(), delta: ASKS.into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert!(w.hub.sessions[&id].kept());
        assert_eq!(w.hub.next_deadline(), None, "kept: it does not sleep");
    }
}
