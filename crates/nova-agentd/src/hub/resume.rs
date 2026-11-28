// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Going on after the subscription's limit: a turn the limit stopped
//! ([`Event::Limited`]) whose reset is known is told «продолжай» by the
//! service itself once the limit starts over, in the same chat, a chat or
//! a dispatcher's task alike. Settings → Помощник «Продолжать после лимита»
//! turns it off ([`RoleModels::limit_resume_off`]).
//!
//! When is kept in the session's description ([`SessionInfo::resume_at`],
//! wall-clock unix ms), so a restart of the service keeps it: one due while
//! the service was down goes as soon as it is up. A message to the chat
//! (anyone's: the user's, the dispatcher's, a repeat's run), «Стоп»,
//! closing it or «Отменить» ([`Request::CancelResume`]) drop it; the
//! setting turned off meanwhile drops it when due. A chat on the user's own
//! server has no subscription and is never planned.
//!
//! Nothing polls: the hub's deadline is the earliest one planned, worked
//! out from the wall clock when it is planned or read at start, and it goes
//! once the wall clock says so too. The hub's clock stands still while the
//! machine sleeps, so a deadline a suspend pushed late goes at whatever
//! wakes the hub first after it by the wall clock: the wake itself
//! ([`crate::clock`]), else a window's request or an agent's word. One a
//! suspend cut short is only looked at again.
//!
//! The same behaviour as T3 Code's «Resume at reset» (MIT,
//! `UsageLimitRecoveryWorker.ts`), written anew here.
//!
//! [`Event::Limited`]: nova_agent::Event::Limited
//! [`RoleModels::limit_resume_off`]: nova_agent::roles::RoleModels::limit_resume_off
//! [`SessionInfo::resume_at`]: nova_agent::wire::SessionInfo::resume_at
//! [`Request::CancelResume`]: nova_agent::wire::Request::CancelResume

use super::{no_session, Hub};
use nova_agent::wire::{Item, Role, State, RESUMED};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// How long after the stated reset the service goes on.
///
/// - Why: the stated second is the server's; the machine's clock may be a
///   little ahead, and a turn sent before the window turned over is
///   stopped again, this time with a reset already past, which plans
///   nothing more.
/// - What it costs: the chat goes on a minute after the limit is back.
pub const MARGIN: Duration = Duration::from_secs(60);

/// The wall clock at hub time `now`, as unix ms (tests give their own).
pub type Wall = Arc<dyn Fn(Instant) -> i64 + Send + Sync>;

fn real_wall() -> Wall {
    Arc::new(|_| SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64))
}

pub(super) struct Resumes {
    /// When each planned session is due, by the hub's clock.
    due: HashMap<u64, Instant>,
    wall: Wall,
}

impl Default for Resumes {
    fn default() -> Self {
        Resumes { due: HashMap::new(), wall: real_wall() }
    }
}

impl Hub {
    /// Tests: the wall clock.
    #[cfg(test)]
    pub fn set_wall(&mut self, wall: Wall) {
        self.resumes.wall = wall;
    }

    /// At start: every session planned to go on is due by its description.
    pub(super) fn load_resumes(&mut self, now: Instant) {
        let planned: Vec<(u64, i64)> = self.sessions.values().filter_map(|s| Some((s.info.id, s.info.resume_at?))).collect();
        for (id, at) in planned {
            self.plan_resume(id, at, now);
        }
    }

    fn plan_resume(&mut self, id: u64, at: i64, now: Instant) {
        let wait = u64::try_from(at - (self.resumes.wall)(now)).unwrap_or(0);
        self.resumes.due.insert(id, now + Duration::from_millis(wait));
    }

    /// Session `id`'s turn was stopped by its subscription's limit, which
    /// starts over at `resets_at` (unix s): it goes on then, unless the
    /// user turned that off, it runs on a server of the user's own, or
    /// the reset is not known or already past.
    pub(super) fn limited(&mut self, id: u64, resets_at: Option<i64>, now: Instant) {
        let wall = (self.resumes.wall)(now);
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        // The limit of a login the chat has left is not its to wait for ([`super::login`]).
        if slot.limited_elsewhere(resets_at) {
            return;
        }
        let Some(at) = resets_at.map(|s| s.saturating_mul(1000)).filter(|&at| at > wall) else {
            tracing::info!(id, ?resets_at, "a turn stopped by the limit; its reset is not known or past: not planned");
            return;
        };
        // A voice's talk is live: told «продолжай» days later, it answers what nobody waits for ([`super::voice_down`]).
        if slot.info.role == Role::Companion {
            tracing::info!(id, "a voice stopped by the limit does not go on after its reset: its talk is live");
            return;
        }
        if slot.info.profile.is_some() || (self.models)().limit_resume_off {
            return;
        }
        let at = at + MARGIN.as_millis() as i64;
        slot.info.resume_at = Some(at);
        self.store.save(&slot.info, false);
        tracing::info!(id, at, "a turn stopped by the limit goes on after its reset");
        self.plan_resume(id, at, now);
    }

    /// Session `id` does not go on by itself (a message, «Стоп», closing
    /// it, «Отменить»). False when nothing was planned.
    pub(super) fn unresume(&mut self, id: u64) -> bool {
        self.resumes.due.remove(&id);
        let Some(slot) = self.sessions.get_mut(&id).filter(|s| s.info.resume_at.is_some()) else { return false };
        slot.info.resume_at = None;
        self.store.save(&slot.info, false);
        true
    }

    /// «Отменить» ([`nova_agent::wire::Request::CancelResume`]).
    pub(super) fn cancel_resume(&mut self, id: u64) -> Result<(), String> {
        self.sessions.get(&id).ok_or_else(|| no_session(id))?;
        if self.unresume(id) {
            tracing::info!(id, "going on after the limit cancelled");
        }
        Ok(())
    }

    /// The earliest session due to go on.
    pub(super) fn resumes_deadline(&self) -> Option<Instant> {
        self.resumes.due.values().min().copied()
    }

    /// Sessions due at `now` (by the wall clock too) go on: they are told
    /// to, as the service ([`RESUMED`]). One that works already, or whose
    /// setting was turned off meanwhile, is only dropped.
    pub(super) fn run_resumes(&mut self, now: Instant) {
        let wall = (self.resumes.wall)(now);
        let overdue = |id: &u64| self.sessions.get(id).and_then(|s| s.info.resume_at).is_some_and(|at| at <= wall);
        let due: Vec<u64> = self.resumes.due.iter().filter(|(id, &at)| at <= now || overdue(id)).map(|(&id, _)| id).collect();
        for id in due {
            let Some(at) = self.sessions.get(&id).and_then(|s| s.info.resume_at) else {
                self.resumes.due.remove(&id);
                continue;
            };
            if at > wall {
                // The machine slept: the monotonic deadline came early.
                self.plan_resume(id, at, now);
                continue;
            }
            let busy = self.sessions.get(&id).is_some_and(|s| matches!(s.info.state, State::Working | State::Waiting));
            // Switched to a server of the user's own meanwhile: no subscription to wait for.
            let own_server = self.sessions.get(&id).is_some_and(|s| s.info.profile.is_some());
            // Planned by a service before #2535: a voice never goes on days later.
            let voice = self.sessions.get(&id).is_some_and(|s| s.info.role == Role::Companion);
            if busy || own_server || voice || (self.models)().limit_resume_off {
                tracing::info!(id, busy, own_server, voice, "the planned resume after the limit is dropped, nothing told");
                self.unresume(id);
                continue;
            }
            tracing::info!(id, "the limit has reset: the chat goes on");
            // The limit held what the user queued; going on, it goes after this turn as planned.
            if let Some(slot) = self.sessions.get_mut(&id).filter(|s| s.info.queue_held) {
                slot.info.queue_held = false;
                self.store.save(&slot.info, false);
            }
            if let Err(err) = self.say_as(id, crate::words::chat::go_on(), &[], Some(RESUMED), now) {
                tracing::warn!(id, %err, "could not go on after the limit");
                self.unresume(id);
                if let Some(slot) = self.sessions.get_mut(&id) {
                    slot.record(Item::Agent { event: nova_agent::Event::Error(crate::words::chat::not_gone_on(&err)) });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        wire::{Message, Request},
        Event,
    };

    /// Unix s of the reset in these tests; the wall clock starts an hour before.
    const RESET: i64 = 1_800_000_000;

    fn world(dir: std::path::PathBuf) -> World {
        let mut w = World::new(dir);
        let start = w.now;
        w.hub.set_wall(Arc::new(move |t: Instant| (RESET - 3600) * 1000 + t.saturating_duration_since(start).as_millis() as i64));
        w
    }

    /// Session `id`'s turn is stopped by the limit.
    fn stopped(w: &mut World, id: u64, resets_at: Option<i64>) {
        w.ask(Request::say(id, "почини тесты"));
        w.agent(Event::TurnStarted);
        w.agent(Event::Limited { resets_at });
        w.agent(Event::TurnFinished { ok: false, error: Some("You've hit your limit · resets 3pm".into()) });
    }

    fn said(w: &World) -> Vec<String> {
        w.fakes.lock().unwrap().said.clone()
    }

    #[test]
    fn a_chat_stopped_by_the_limit_goes_on_after_its_reset() {
        let mut w = world(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        stopped(&mut w, id, Some(RESET));
        let at = RESET * 1000 + MARGIN.as_millis() as i64;
        assert_eq!(w.hub.list()[0].resume_at, Some(at), "kept in its description");
        let wait = Duration::from_secs(3600) + MARGIN;
        assert_eq!(w.hub.resumes_deadline(), Some(w.now + wait), "a timer on that moment, no poll");
        w.later(wait - Duration::from_secs(1));
        assert_eq!((said(&w).len(), w.hub.list()[0].state), (1, State::Asleep), "not yet; its idle agent stopped meanwhile");
        w.later(Duration::from_secs(1));
        assert_eq!(said(&w)[1], crate::words::chat::go_on());
        let info = &w.hub.list()[0];
        assert_eq!((info.resume_at, info.state), (None, State::Working));
        assert!(w.seen().iter().any(|e| matches!(&e.item, Item::User { source: Some(s), .. } if s == RESUMED)), "the journal says who said it");
        assert_eq!(w.hub.resumes_deadline(), None, "nothing more planned");
    }

    #[test]
    fn a_message_stop_cancel_or_close_drop_it() {
        let mut w = world(scratch());
        let id = w.create();
        stopped(&mut w, id, Some(RESET));
        w.ask(Request::say(id, "сделай иначе"));
        assert_eq!(w.hub.list()[0].resume_at, None, "a new message");
        w.agent(Event::Limited { resets_at: Some(RESET) });
        w.agent(Event::TurnFinished { ok: false, error: None });
        assert!(w.hub.list()[0].resume_at.is_some(), "stopped again: planned again");
        assert_eq!(w.ask(Request::CancelResume { id }), Message::Ok);
        assert_eq!(w.hub.list()[0].resume_at, None, "«Отменить»");
        stopped(&mut w, id, Some(RESET));
        assert_eq!(w.ask(Request::Interrupt { id }), Message::Ok);
        assert_eq!(w.hub.list()[0].resume_at, None, "«Стоп»");
        stopped(&mut w, id, Some(RESET));
        w.ask(Request::CloseTree { id, with_work: true });
        w.later(Duration::from_secs(2 * 3600));
        assert_eq!(said(&w).len(), 4, "closed: nothing is said to it");
        assert_eq!(w.hub.resumes_deadline(), None);
        assert!(matches!(w.ask(Request::CancelResume { id: 99 }), Message::Error { .. }));
    }

    #[test]
    fn nothing_is_planned_without_a_known_future_reset_on_a_server_or_when_turned_off() {
        let mut w = world(scratch());
        let id = w.create();
        stopped(&mut w, id, None);
        assert_eq!(w.hub.list()[0].resume_at, None, "the reset is not known");
        stopped(&mut w, id, Some(RESET - 7200));
        assert_eq!(w.hub.list()[0].resume_at, None, "already past: a turn sent then would only stop again");
        w.models.lock().unwrap().limit_resume_off = true;
        stopped(&mut w, id, Some(RESET));
        assert_eq!(w.hub.list()[0].resume_at, None, "turned off in Settings");
        w.models.lock().unwrap().limit_resume_off = false;
        stopped(&mut w, id, Some(RESET));
        w.models.lock().unwrap().limit_resume_off = true;
        w.later(Duration::from_secs(2 * 3600));
        assert_eq!((said(&w).len(), w.hub.list()[0].resume_at), (4, None), "turned off meanwhile: dropped when due");
        let on_server = w.create_on(nova_agent::Provider::CLAUDE, Some("Шлюз"));
        w.models.lock().unwrap().limit_resume_off = false;
        w.ask(Request::say(on_server, "x"));
        w.resolved();
        w.agent(Event::Limited { resets_at: Some(RESET) });
        assert_eq!(w.hub.list().iter().find(|s| s.id == on_server).unwrap().resume_at, None, "no subscription on the user's server");
    }

    #[test]
    fn a_planned_resume_outlives_the_service_and_goes_once_it_is_up_if_overdue() {
        let dir = scratch();
        let mut w = world(dir.clone());
        let id = w.create();
        stopped(&mut w, id, Some(RESET));
        w.hub.shutdown();
        // The service is back two hours later: overdue, it goes at once.
        let mut again = World::new(dir);
        let start = again.now;
        again.hub.set_wall(Arc::new(move |t: Instant| (RESET + 3600) * 1000 + t.saturating_duration_since(start).as_millis() as i64));
        again.hub.load_resumes(again.now);
        assert_eq!(again.hub.resumes_deadline(), Some(again.now));
        again.later(Duration::ZERO);
        assert_eq!(again.fakes.lock().unwrap().said, [crate::words::chat::go_on()]);
        assert_eq!(again.hub.list()[0].resume_at, None);
    }

    #[test]
    fn a_deadline_cut_short_by_a_suspend_waits_for_the_wall_clock() {
        let mut w = world(scratch());
        let id = w.create();
        stopped(&mut w, id, Some(RESET));
        // The wall clock is behind the hub's: the deadline comes, the moment not.
        let start = w.now;
        w.hub.set_wall(Arc::new(move |t: Instant| (RESET - 5400) * 1000 + t.saturating_duration_since(start).as_millis() as i64));
        w.later(Duration::from_secs(3600) + MARGIN);
        assert_eq!(said(&w).len(), 1, "not yet by the wall clock");
        assert!(w.hub.list()[0].resume_at.is_some());
        w.later(Duration::from_secs(1800));
        assert_eq!(said(&w).len(), 2);
    }

    #[test]
    fn a_deadline_a_suspend_pushed_late_goes_at_what_wakes_the_hub_first() {
        let mut w = world(scratch());
        let id = w.create();
        stopped(&mut w, id, Some(RESET));
        // The machine slept three hours: the wall clock is past the moment, the hub's not.
        let start = w.now;
        w.hub.set_wall(Arc::new(move |t: Instant| (RESET + 7200) * 1000 + t.saturating_duration_since(start).as_millis() as i64));
        w.later(Duration::from_secs(1));
        assert_eq!(said(&w).len(), 2, "gone on at the first tick after the wake");
    }

    #[test]
    fn what_the_user_queued_goes_after_the_turn_that_goes_on() {
        let mut w = world(scratch());
        let id = w.create();
        w.ask(Request::say(id, "почини тесты"));
        w.agent(Event::TurnStarted);
        let follow = nova_agent::follow::Follow::Queue;
        w.ask(Request::Say { id, text: "и прогони линтер".into(), attachments: vec![], follow, aside: None, reaction: None, heard: false });
        w.agent(Event::Limited { resets_at: Some(RESET) });
        w.agent(Event::TurnFinished { ok: false, error: Some("You've hit your limit".into()) });
        assert!(w.hub.list()[0].queue_held, "the limit held the queue");
        w.later(Duration::from_secs(3600) + MARGIN);
        assert_eq!(said(&w).len(), 2, "gone on");
        assert!(!w.hub.list()[0].queue_held, "going on lets the queue go after it");
        w.agent(Event::TurnStarted);
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(said(&w).last().map(String::as_str), Some("и прогони линтер"), "the queued message after the turn");
    }

    #[test]
    fn a_chat_switched_to_the_users_own_server_meanwhile_does_not_go_on() {
        let mut w = world(scratch());
        let id = w.create();
        stopped(&mut w, id, Some(RESET));
        w.hub.sessions.get_mut(&id).unwrap().info.profile = Some("Шлюз".into());
        w.later(Duration::from_secs(2 * 3600));
        assert_eq!((said(&w).len(), w.hub.list()[0].resume_at), (1, None), "no subscription to wait for: dropped");
    }
}
