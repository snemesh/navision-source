// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Отложить до…», as T3 Code's «Snooze until later»: a session leaves the
//! window's lists (the sidebar, «Задачи») until a time the user chose, then
//! comes back by itself ([`SessionInfo::snoozed`] cleared, which the
//! followers hear as any change of the list). Its agent works on meanwhile.
//! It comes back sooner when it needs the user — an approval or a question,
//! a turn that failed — or when the user says something to it; a turn that
//! simply ends does not bring it back, and no banner tells of it: that is
//! what the user put it away for.
//!
//! A session that waits for the user when it is put away is a decision put
//! off ([`super::decisions`]): it stays away with its question until the
//! time, is not told again meanwhile, and is told anew when it comes back.
//! A dispatcher may put such a wait off at the user's word («позже»), and
//! nothing else: its door refuses any other session.
//!
//! Nothing polls: the hub's deadline is the earliest wake due, worked out
//! from the wall clock when a snooze is set or the service starts. The time
//! is kept with the session (Unix ms), so a snooze outlives a restart of
//! the service; one that came due meanwhile ends at start. The hub's clock
//! stands still while the machine sleeps: on waking the wakes are worked out
//! anew ([`Hub::on_clock`]).
//!
//! [`SessionInfo::snoozed`]: nova_agent::wire::SessionInfo::snoozed

use super::{no_session, Hub};
use nova_agent::wire::{NoticeKind, Role};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// The wall clock (Unix ms) at hub time `now` (tests give their own).
pub type Clock = Arc<dyn Fn(Instant) -> i64 + Send + Sync>;

fn system_clock() -> Clock {
    Arc::new(|_| SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or_default())
}

/// The farthest a session may be put away: past this a snooze is a
/// mistake of the clock or of the field, not a plan.
const FARTHEST: Duration = Duration::from_secs(366 * 24 * 3600);

pub(super) struct Snoozes {
    /// When each snoozed session comes back, in hub time.
    due: HashMap<u64, Instant>,
    clock: Clock,
}

impl Default for Snoozes {
    fn default() -> Self {
        Snoozes { due: HashMap::new(), clock: system_clock() }
    }
}

impl Hub {
    /// Tests: the wall clock snoozes are kept in.
    #[cfg(test)]
    pub fn set_snooze_clock(&mut self, clock: Clock) {
        self.snoozes.clock = clock;
    }

    /// The wall clock (Unix ms) at hub time `now`.
    pub(super) fn wall(&self, now: Instant) -> i64 {
        (self.snoozes.clock)(now)
    }

    /// Hub time of wall time `until` (Unix ms), as of `now`.
    pub(super) fn due_at(&self, until: i64, now: Instant) -> Instant {
        let ahead = until - (self.snoozes.clock)(now);
        now + Duration::from_millis(ahead.max(0) as u64)
    }

    /// At start: the snoozes kept with the sessions are due again; one past
    /// its time ends now.
    pub(super) fn load_snoozes(&mut self, now: Instant) {
        let kept: Vec<(u64, i64)> = self.sessions.values().filter_map(|s| s.info.snoozed.map(|at| (s.info.id, at))).collect();
        for (id, until) in kept {
            let at = self.due_at(until, now);
            self.snoozes.due.insert(id, at);
        }
        self.wake_snoozed(now);
    }

    /// The wall clock jumped (the machine slept, the time was set): what
    /// is kept in wall time (snoozes, repeats, leases, the dispatchers'
    /// rounds) is due anew, and what came due meanwhile goes now. Going on after the limit follows the wall clock at every tick
    /// ([`Hub::run_resumes`]), which comes right after this.
    pub fn on_clock(&mut self, now: Instant) {
        tracing::info!("the wall clock jumped: snoozes and repeats are planned anew");
        self.load_snoozes(now);
        self.plan_repeats(now);
        self.plan_leases(now);
        // A dispatcher's round is kept in wall time too ([`super::rounds::Round::revive`]): one that came due
        // while the machine slept is due now, not its minutes of time awake later.
        let wall = super::now_ms();
        for slot in self.sessions.values_mut() {
            slot.round.revive(now, wall);
        }
    }

    /// «Отложить»: session `id` is away until `until` (Unix ms), or back
    /// now (`None`).
    pub(super) fn snooze(&mut self, id: u64, until: Option<i64>, now: Instant) -> Result<(), String> {
        let wall = (self.snoozes.clock)(now);
        let slot = self.sessions.get(&id).ok_or_else(|| no_session(id))?;
        if slot.info.role == Role::Dispatcher {
            return Err(crate::words::chat::dispatcher_snoozed().into());
        }
        let Some(until) = until else {
            self.unsnooze(id);
            return Ok(());
        };
        if until <= wall || until - wall > FARTHEST.as_millis() as i64 {
            return Err(crate::words::chat::snooze_when().into());
        }
        let at = self.due_at(until, now);
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        slot.info.snoozed = Some(until);
        self.store.save(&slot.info, false);
        self.snoozes.due.insert(id, at);
        // A decision put off: what its dispatcher has not told of it waits too ([`super::decisions`]).
        self.put_off(id);
        Ok(())
    }

    /// Session `id` is back in the lists (nothing if it was not away).
    pub(super) fn unsnooze(&mut self, id: u64) {
        self.snoozes.due.remove(&id);
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        if slot.info.snoozed.take().is_some() {
            self.store.save(&slot.info, false);
        }
    }

    pub(super) fn snoozes_deadline(&self) -> Option<Instant> {
        self.snoozes.due.values().min().copied()
    }

    /// The snoozes due at `now` end.
    pub(super) fn wake_snoozed(&mut self, now: Instant) {
        let due: Vec<u64> = self.snoozes.due.iter().filter(|(_, at)| **at <= now).map(|(id, _)| *id).collect();
        for id in due {
            tracing::info!(id, "a snoozed session is back");
            self.unsnooze(id);
            // Put off while it waited for the user, it waits still: told anew.
            self.waits_again(id);
        }
    }

    /// Session `id` is worth a notice of `kind`: one that needs the user
    /// brings it back first; a turn that ended in it while away is told to
    /// nobody (false).
    pub(super) fn heard_while_snoozed(&mut self, id: u64, kind: NoticeKind) -> bool {
        if !self.sessions.get(&id).is_some_and(|s| s.info.snoozed.is_some()) {
            return true;
        }
        match kind {
            NoticeKind::Approval | NoticeKind::Asks | NoticeKind::Failed => {
                tracing::info!(id, ?kind, "a snoozed session needs the user: it is back");
                self.unsnooze(id);
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::world::{approval, World};
    use crate::journal::tests::scratch;
    use nova_agent::{
        wire::{Message, Request},
        Event,
    };

    const HOUR: i64 = 3600 * 1000;
    /// The wall clock of the tests' worlds: this moment at their start.
    const T0: i64 = 1_800_000_000_000;

    fn world() -> World {
        let mut w = World::new(scratch());
        let start = w.now;
        w.hub.set_snooze_clock(Arc::new(move |now| T0 + now.duration_since(start).as_millis() as i64));
        w
    }

    fn snoozed(w: &World, id: u64) -> Option<i64> {
        w.hub.list().iter().find(|s| s.id == id).and_then(|s| s.snoozed)
    }

    #[test]
    fn a_snoozed_chat_comes_back_by_itself_in_time_and_the_hub_sleeps_until_then() {
        let mut w = world();
        let id = w.create();
        assert!(matches!(w.ask(Request::Snooze { id, until: Some(T0 - 1) }), Message::Error { .. }), "a time gone by is refused");
        assert_eq!(w.ask(Request::Snooze { id, until: Some(T0 + 3 * HOUR) }), Message::Ok);
        assert_eq!(snoozed(&w, id), Some(T0 + 3 * HOUR));
        assert_eq!(w.hub.next_deadline(), Some(w.now + Duration::from_secs(3 * 3600)), "one timer, on that moment");
        w.later(Duration::from_secs(3 * 3600 - 1));
        assert_eq!(snoozed(&w, id), Some(T0 + 3 * HOUR), "not yet");
        w.later(Duration::from_secs(1));
        assert_eq!((snoozed(&w, id), w.hub.next_deadline()), (None, None), "back, and nothing is due any more");
    }

    #[test]
    fn it_comes_back_sooner_when_it_needs_the_user_or_the_user_speaks_to_it() {
        let mut w = world();
        let id = w.create();
        assert_eq!(w.ask(Request::say(id, "почисти диск")), Message::Ok);
        w.agent(Event::Started { session: "s1".into(), model: "opus".into(), cwd: "/p".into() });
        w.ask(Request::Snooze { id, until: Some(T0 + 10 * HOUR) });
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert!(snoozed(&w, id).is_some(), "a turn that ends well does not bring it back");
        assert_eq!(w.ask(Request::say(id, "и кэш тоже")), Message::Ok);
        assert_eq!(snoozed(&w, id), None, "the user spoke to it");
        w.ask(Request::Snooze { id, until: Some(T0 + 10 * HOUR) });
        w.agent(approval("a1"));
        assert_eq!(snoozed(&w, id), None, "it asks for a permission");
        assert_eq!(w.hub.next_deadline().filter(|at| *at > w.now + Duration::from_secs(3600)), None, "its timer went with it");
        w.ask(Request::Snooze { id, until: Some(T0 + 10 * HOUR) });
        w.agent(Event::TurnFinished { ok: false, error: Some("529 overloaded".into()) });
        assert_eq!(snoozed(&w, id), None, "it failed");
        w.ask(Request::Snooze { id, until: Some(T0 + HOUR) });
        assert_eq!(w.ask(Request::Snooze { id, until: None }), Message::Ok);
        assert_eq!(snoozed(&w, id), None, "«Вернуть сейчас»");
    }

    #[test]
    fn a_snooze_due_while_the_machine_slept_ends_when_the_clock_is_heard() {
        let mut w = World::new(scratch());
        let (start, slept) = (w.now, Arc::new(std::sync::atomic::AtomicI64::new(0)));
        let ahead = slept.clone();
        w.hub.set_snooze_clock(Arc::new(move |now| T0 + ahead.load(std::sync::atomic::Ordering::Relaxed) + now.duration_since(start).as_millis() as i64));
        let (a, b) = (w.create(), w.create());
        w.ask(Request::Snooze { id: a, until: Some(T0 + HOUR) });
        w.ask(Request::Snooze { id: b, until: Some(T0 + 10 * HOUR) });
        // Eight hours of sleep: the hub's clock stood still.
        slept.store(8 * HOUR, std::sync::atomic::Ordering::Relaxed);
        w.hub.on_clock(w.now);
        assert_eq!((snoozed(&w, a), snoozed(&w, b)), (None, Some(T0 + 10 * HOUR)));
        assert_eq!(w.hub.snoozes_deadline(), Some(w.now + Duration::from_secs(2 * 3600)), "the other one is two hours away, not ten");
    }

    #[test]
    fn a_snooze_outlives_a_restart_and_one_due_meanwhile_ends_at_start() {
        let dir = scratch();
        let mut w = World::new(dir.clone());
        let start = w.now;
        w.hub.set_snooze_clock(Arc::new(move |now| T0 + now.duration_since(start).as_millis() as i64));
        let (a, b) = (w.create(), w.create());
        w.ask(Request::Snooze { id: a, until: Some(T0 + HOUR) });
        w.ask(Request::Snooze { id: b, until: Some(T0 + 5 * HOUR) });
        w.hub.store.sync();
        drop(w);
        let mut again = World::new(dir);
        let start = again.now;
        // Two hours later.
        again.hub.set_snooze_clock(Arc::new(move |now| T0 + 2 * HOUR + now.duration_since(start).as_millis() as i64));
        again.hub.load_snoozes(again.now);
        assert_eq!((snoozed(&again, a), snoozed(&again, b)), (None, Some(T0 + 5 * HOUR)));
        assert_eq!(again.hub.snoozes_deadline(), Some(again.now + Duration::from_secs(3 * 3600)));
    }
}
