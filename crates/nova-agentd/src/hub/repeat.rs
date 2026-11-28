// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Repeating tasks ([`nova_agent::repeat`]): a session whose
//! [`SessionInfo::repeat`] is set is told its task again on its schedule,
//! in the same chat, so the user reads every run in one conversation and
//! can step in between them. A run is the session's next turn: it waits
//! for its profile's server like any task ([`super::queue`]); one due
//! while the last still goes, or while the session works for someone else,
//! is skipped, and kept as skipped once: a deadline is one skip however
//! long the session stays busy, and the run is caught up when it is free.
//!
//! Nothing polls: the hub's deadline is the earliest run due, worked out
//! from the user's wall clock when the schedule or a run changes, and a run
//! is over when its turn ends, its agent stops or the user stops it. Runs
//! are kept in wall-clock time (local, as milliseconds, with the offset)
//! with the session, so a restart of the service neither repeats a daily
//! run nor loses one.
//!
//! The deadline is a monotonic [`Instant`]: the wait to it is the span of
//! real time between two moments, not the difference of what the clock
//! reads, so «09:00» is 09:00 on the day the clock changes too (#1748).
//! That clock stands still while the machine sleeps: the hub plans anew
//! when the wall clock jumps on waking ([`crate::clock`], [`Hub::on_clock`]),
//! and when the time zone changes ([`crate::clock_zone`], #1754).
//!
//! A task that runs by GitHub events ([`Every::Event`], [`super::trigger`])
//! is due when an event waits for it: a run takes the oldest. One that comes
//! while the task works waits (it is not skipped) for the turn to end.
//!
//! [`SessionInfo::repeat`]: nova_agent::wire::SessionInfo::repeat

use super::{no_session, Hub};
use jiff::Timestamp;
use nova_agent::{
    repeat::{zone, Every, Moment, Repeat, Zone, SOURCE},
    wire::State,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

/// The real moment at hub time `now` (tests give their own).
pub type Clock = Arc<dyn Fn(Instant) -> Timestamp + Send + Sync>;

fn local_clock() -> Clock {
    Arc::new(|_| Timestamp::now())
}

pub(super) struct Repeats {
    /// The next deadline to launch, or to record a skip during an active run.
    due: HashMap<u64, Instant>,
    /// Sessions whose run goes on.
    running: HashSet<u64>,
    /// Sessions whose deadline came while they worked for someone else (the
    /// user talks to the task, a card waits): the skip is written, and the
    /// run is caught up once they are free ([`Hub::catch_up`]). Not kept: a
    /// restart plans every schedule anew, and an overdue one runs then.
    missed: HashSet<u64>,
    clock: Clock,
    zone: Arc<dyn Zone>,
}

impl Default for Repeats {
    fn default() -> Self {
        Repeats { due: HashMap::new(), running: HashSet::new(), missed: HashSet::new(), clock: local_clock(), zone: Arc::new(zone::Local) }
    }
}

impl Repeats {
    /// Session `id`'s turn is a run (it waits for its server as a task does).
    pub(super) fn runs(&self, id: u64) -> bool {
        self.running.contains(&id)
    }

    /// Hub time `now` as the user's clock reads it.
    fn wall(&self, now: Instant) -> Moment {
        zone::at(&*self.zone, (self.clock)(now))
    }
}

impl Hub {
    /// Tests: the wall clock and its time zone.
    #[cfg(test)]
    pub fn set_clock(&mut self, clock: Clock, zone: Arc<dyn Zone>) {
        self.repeats.clock = clock;
        self.repeats.zone = zone;
    }

    /// At start: runs the service was stopped in are over, and every
    /// repeating session is due by its schedule.
    pub(super) fn load_repeats(&mut self, now: Instant) {
        let ids: Vec<u64> = self.sessions.iter().filter(|(_, s)| s.info.repeat.is_some()).map(|(id, _)| *id).collect();
        for id in ids {
            if let Some(slot) = self.sessions.get_mut(&id) {
                if run_cut(&mut slot.info, &self.repeats, now) {
                    self.store.save(&slot.info, false);
                }
            }
            self.plan_repeat(id, now);
        }
    }

    /// Session `info` leaves the hub (the archive): a run of it that goes
    /// on is over now, written so; a run left open would keep its schedule
    /// from ever planning the next once it is back (#1120).
    pub(super) fn repeat_leaves(&mut self, info: &mut nova_agent::wire::SessionInfo, now: Instant) {
        self.repeats.running.remove(&info.id);
        self.repeats.missed.remove(&info.id);
        self.repeats.due.remove(&info.id);
        run_cut(info, &self.repeats, now);
    }

    /// Session `info` is back (from the archive): a run cut by the archive
    /// or by a stop of the service is over, and the next is planned.
    pub(super) fn repeat_back(&mut self, id: u64, now: Instant) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        if run_cut(&mut slot.info, &self.repeats, now) {
            self.store.save(&slot.info, false);
        }
        self.plan_repeat(id, now);
    }

    /// Session `id` repeats on `repeat` from now (its runs kept), or no more.
    pub(super) fn set_repeat(&mut self, id: u64, repeat: Option<Repeat>, now: Instant) -> Result<(), String> {
        let at = self.repeats.wall(now);
        // A new schedule: what the old one missed is not its to catch up.
        self.repeats.missed.remove(&id);
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        let (runs, seen, waiting) = slot.info.repeat.take().map(|r| (r.runs, r.seen, r.waiting)).unwrap_or_default();
        // A task made to repeat while it does its work («каждый час», said as
        // it starts): that work is its first run, not a reason to skip one.
        // One by event runs by its events alone.
        let by_event = repeat.as_ref().is_some_and(|r| r.every == Every::Event);
        let first = runs.is_empty() && !by_event && matches!(slot.info.state, State::Working) && !self.repeats.running.contains(&id);
        slot.info.repeat = repeat.map(|mut r| {
            r.runs = runs;
            // What the service took and holds is its own, not the window's copy.
            r.seen = seen;
            r.waiting = if by_event { waiting } else { Vec::new() };
            if first {
                r.started(at);
            }
            r
        });
        if first && slot.info.repeat.is_some() {
            self.repeats.running.insert(id);
        }
        if slot.info.repeat.is_none() {
            self.repeats.running.remove(&id);
        }
        self.store.save(&slot.info, false);
        tracing::info!(id, on = slot.info.repeat.is_some(), "a task's repeat is set");
        self.plan_repeat(id, now);
        self.tell_watchers();
        Ok(())
    }

    /// A run of `id` now, unless one goes on.
    pub(super) fn run_now(&mut self, id: u64, now: Instant) -> Result<(), String> {
        let slot = self.sessions.get(&id).ok_or_else(|| no_session(id))?;
        if slot.info.repeat.is_none() {
            return Err(format!("session {id} does not repeat"));
        }
        if !self.repeats.running.contains(&id) {
            // Asked for now: not a minute after a skip ([`Hub::catch_up`]).
            self.repeats.missed.remove(&id);
            self.repeats.due.insert(id, now);
            self.run_repeats(now);
        }
        Ok(())
    }

    /// The next deadline for `id`, by its schedule and history.
    pub(super) fn plan_repeat(&mut self, id: u64, now: Instant) {
        self.repeats.due.remove(&id);
        let Some(repeat) = self.sessions.get(&id).and_then(|s| s.info.repeat.as_ref()) else { return };
        let zone = &*self.repeats.zone;
        let wall_now = self.repeats.wall(now);
        // While it cannot run, the deadline is the next one to record as skipped.
        let next = if self.repeats.runs(id) || self.repeats.missed.contains(&id) {
            repeat.next_skip(zone)
        } else {
            let last = repeat.last().map(|r| (r.start_at(zone), r.end_at(zone)));
            repeat.next(last, wall_now, zone)
        };
        if let Some(next) = next {
            // Real time between two moments, not what the clock reads (#1748).
            let wait = Duration::try_from(next - wall_now).unwrap_or(Duration::ZERO);
            self.repeats.due.insert(id, now + wait);
        }
    }

    /// Every repeating session is due by the wall clock as of `now`: the
    /// clock jumped ([`Hub::on_clock`]).
    pub(super) fn plan_repeats(&mut self, now: Instant) {
        let ids: Vec<u64> = self.sessions.iter().filter(|(_, s)| s.info.repeat.is_some()).map(|(id, _)| *id).collect();
        for id in ids {
            self.plan_repeat(id, now);
        }
    }

    /// The earliest run due.
    pub(super) fn repeats_deadline(&self) -> Option<Instant> {
        self.repeats.due.values().min().copied()
    }

    /// Start the runs due at `now`. One due while its session works for
    /// the user (or waits for an answer) is skipped, and kept as skipped.
    pub(super) fn run_repeats(&mut self, now: Instant) {
        self.wake_waiting(now);
        self.catch_up(now);
        let due: Vec<u64> = self.repeats.due.iter().filter(|(_, at)| **at <= now).map(|(id, _)| *id).collect();
        for id in due {
            self.repeats.due.remove(&id);
            let at = self.repeats.wall(now);
            let running = self.repeats.runs(id);
            let busy = running || self.busy(id);
            let Some(slot) = self.sessions.get_mut(&id) else { continue };
            let Some(repeat) = slot.info.repeat.as_mut() else { continue };
            let by_event = repeat.every == Every::Event;
            if busy && by_event {
                // Its events wait for the turn to end ([`Hub::repeat_over`]).
                continue;
            }
            if busy {
                // One skip a deadline: a plan made anew meanwhile (the clock
                // jumped, the schedule was set) must not write it twice.
                if repeat.runs.last().is_none_or(|r| !r.skipped) || repeat.next_skip(&*self.repeats.zone).is_some_and(|due| due <= at) {
                    repeat.skipped(at);
                    self.store.save(&slot.info, false);
                    tracing::info!(id, "a run is skipped: the task is busy");
                }
                // Busy for someone else: no timer asks whether it is free yet;
                // the step that frees it catches the run up ([`Hub::catch_up`]).
                if !running {
                    self.repeats.missed.insert(id);
                }
                self.plan_repeat(id, now);
                continue;
            }
            self.repeats.missed.remove(&id);
            let event = if by_event { repeat.next_event() } else { None };
            repeat.started_by(at, event.as_ref().map(|e| e.said()));
            let told = match &event {
                Some(event) => repeat.told_by(Some(event), &nova_agent::trigger::frame_id()),
                None => repeat.told(),
            };
            let prompt = repeat.prompt.clone();
            self.store.save(&slot.info, false);
            self.repeats.running.insert(id);
            self.plan_repeat(id, now);
            tracing::info!(id, by = event.as_ref().map(|e| e.key()), "a repeating task runs");
            // A bug hunt is told the known issues first ([`super::known`]).
            self.tell_run(id, told, &prompt, now);
        }
        self.tell_watchers();
    }

    /// Session `id` works for someone (or waits for an answer, its profile
    /// or its server): no run starts on top of that.
    fn busy(&self, id: u64) -> bool {
        self.held.has(id) || self.sessions.get(&id).is_some_and(|s| matches!(s.info.state, State::Working | State::Waiting) || s.resolving.is_some())
    }

    /// Tasks by event whose events wait and that are free again are due now.
    /// Whatever freed them — a turn over, a profile that never came, a stop
    /// before the agent started — this runs after it (`tick`), so an event
    /// that waited for a busy task is never left without a deadline.
    fn wake_waiting(&mut self, now: Instant) {
        let free: Vec<u64> = self
            .sessions
            .iter()
            .filter(|(id, s)| {
                s.info.repeat.as_ref().is_some_and(|r| r.every == Every::Event && !r.paused && !r.waiting.is_empty())
                    && !self.repeats.due.contains_key(id)
                    && !self.repeats.running.contains(id)
            })
            .map(|(id, _)| *id)
            .collect();
        let free: Vec<u64> = free.into_iter().filter(|id| !self.busy(*id)).collect();
        for id in free {
            self.repeats.due.insert(id, now);
        }
    }

    /// Tasks whose deadline came while they were busy for someone else and
    /// that are free again run by their schedule, at least a minute on: the
    /// user who just spoke to the task reads its answer first. Whatever
    /// freed them, this runs after it (`tick`), as [`Hub::wake_waiting`] does.
    fn catch_up(&mut self, now: Instant) {
        if self.repeats.missed.is_empty() {
            return;
        }
        let free: Vec<u64> = self.repeats.missed.iter().copied().filter(|id| !self.repeats.runs(*id) && !self.busy(*id)).collect();
        for id in free {
            self.repeats.missed.remove(&id);
            self.plan_after_skip(id, now);
        }
    }

    /// Run `id`'s turn, told `told`; one that cannot start is over.
    pub(super) fn start_run(&mut self, id: u64, told: &str, now: Instant) {
        if let Err(err) = self.say_as(id, told, &[], Some(SOURCE), now) {
            tracing::warn!(id, %err, "a run did not start");
            self.repeat_over(id, now);
        }
    }

    /// After a skipped run: the next by the schedule, at least a minute on.
    fn plan_after_skip(&mut self, id: u64, now: Instant) {
        self.plan_repeat(id, now);
        if let Some(at) = self.repeats.due.get_mut(&id) {
            *at = (*at).max(now + Duration::from_secs(60));
        }
    }

    /// Session `id`'s turn is over, its agent gone or the session closed:
    /// if it was a run, the run ends and the next is planned.
    pub(super) fn repeat_over(&mut self, id: u64, now: Instant) {
        if !self.repeats.running.contains(&id) {
            // An event that came while the user talked to the task runs by
            // [`Hub::wake_waiting`].
            return;
        }
        if self.busy(id) {
            return;
        }
        self.repeats.running.remove(&id);
        let at = self.repeats.wall(now);
        let zone = &*self.repeats.zone;
        if let Some(slot) = self.sessions.get_mut(&id) {
            if let Some(repeat) = slot.info.repeat.as_mut() {
                // The actor can handle the end of the turn before ticking a due deadline.
                if repeat.next_skip(zone).is_some_and(|due| due <= at) {
                    repeat.skipped(at);
                }
                repeat.ended(at);
                self.store.save(&slot.info, false);
            }
        }
        tracing::info!(id, "a run is over");
        self.plan_repeat(id, now);
    }
}

/// End `info`'s run that was never ended (its turn cut by the archive or
/// a stop of the service): true when there was one.
fn run_cut(info: &mut nova_agent::wire::SessionInfo, repeats: &Repeats, now: Instant) -> bool {
    let Some(repeat) = info.repeat.as_mut().filter(|r| r.last().is_some_and(|l| l.ended.is_none())) else { return false };
    repeat.ended(repeats.wall(now));
    true
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use jiff::{civil::DateTime as NaiveDateTime, tz::{AmbiguousOffset, Offset}, SignedDuration, Timestamp};
    use std::time::Instant;

    /// Wall time `s` as if it were UTC.
    fn utc_at(base: NaiveDateTime) -> Timestamp {
        Offset::UTC.to_timestamp(base).unwrap()
    }

    /// The real time from `start` to `now`.
    fn since(start: Instant, now: Instant) -> SignedDuration {
        SignedDuration::try_from(now.duration_since(start)).unwrap()
    }
    use nova_agent::{
        repeat::{Every, Repeat},
        wire::{Message, Request, State},
        Event,
    };
    use std::{sync::Arc, time::Duration};

    /// A world whose wall clock starts on Friday 2026-10-30 at 10:00.
    fn world() -> (World, u64) {
        let mut w = World::new(scratch());
        let start = w.now;
        let base = NaiveDateTime::strptime("%Y-%m-%d %H:%M", "2026-10-30 10:00").unwrap();
        w.hub.set_clock(Arc::new(move |now| utc_at(base) + since(start, now)), utc());
        let id = w.create();
        (w, id)
    }

    /// A clock that never changes: UTC.
    pub(crate) fn utc() -> Arc<dyn nova_agent::repeat::Zone> {
        Arc::new(Offset::UTC)
    }

    fn set(w: &mut World, id: u64, repeat: Option<Repeat>) -> Message {
        w.ask(Request::Repeat { id, repeat })
    }

    fn info(w: &World, id: u64) -> nova_agent::wire::SessionInfo {
        w.hub.list().into_iter().find(|i| i.id == id).unwrap()
    }

    fn said(w: &World) -> Vec<String> {
        w.fakes.lock().unwrap().said.clone()
    }

    #[test]
    fn an_hourly_task_runs_in_its_own_chat_again_an_hour_after_it_started() {
        let (mut w, id) = world();
        assert_eq!(set(&mut w, id, Some(Repeat::new(Every::Hour, "Сведи почту."))), Message::Ok);
        w.later(Duration::ZERO);
        assert_eq!(said(&w).len(), 1);
        assert!(said(&w)[0].starts_with("[повтор · запуск 1 · каждый час]\nСведи почту."), "{:?}", said(&w));
        assert_eq!(info(&w, id).state, State::Working);
        w.later(Duration::from_secs(20 * 60));
        w.agent(Event::TurnFinished { ok: true, error: None });
        let runs = info(&w, id).repeat.unwrap().runs;
        assert_eq!(runs.len(), 1);
        assert!(runs[0].ended.is_some());
        w.later(Duration::from_secs(39 * 60));
        assert_eq!(said(&w).len(), 1, "not yet: an hour from the start");
        w.later(Duration::from_secs(60));
        assert_eq!(said(&w).len(), 2);
        assert!(said(&w)[1].starts_with("[повтор · запуск 2"));
        assert_eq!(w.hub.list().len(), 1, "the same chat, no new one");
    }

    #[test]
    fn a_daily_run_due_while_the_machine_slept_starts_when_the_clock_is_heard() {
        let mut w = World::new(scratch());
        let (start, slept) = (w.now, Arc::new(std::sync::atomic::AtomicI64::new(0)));
        let ahead = slept.clone();
        let base = NaiveDateTime::strptime("%Y-%m-%d %H:%M", "2026-10-30 22:00").unwrap();
        let wall = move |now: std::time::Instant| {
            let slept = SignedDuration::from_millis(ahead.load(std::sync::atomic::Ordering::Relaxed));
            utc_at(base) + slept + since(start, now)
        };
        w.hub.set_clock(Arc::new(wall), utc());
        let id = w.create();
        set(&mut w, id, Some(Repeat::new(Every::Day { at: 3 * 60 }, "Сведи почту.")));
        // It has run before: a time of day missed is run once, a first one is not.
        assert_eq!(w.ask(Request::RunNow { id }), Message::Ok);
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(Duration::from_secs(60));
        assert_eq!(said(&w).len(), 1, "03:00 is five hours away");
        // Asleep from 22:01 to 07:01: the hub's clock stood still.
        slept.store(9 * 3600 * 1000, std::sync::atomic::Ordering::Relaxed);
        w.later(Duration::from_secs(60));
        assert_eq!(said(&w).len(), 1, "the hub's own deadline is still five hours away");
        w.hub.on_clock(w.now);
        w.later(Duration::ZERO);
        assert_eq!(said(&w).len(), 2, "the night's run goes on waking, not five hours later");
    }

    /// A zone a test moves, as `timedatectl set-timezone` does (#1754).
    struct Moved(Arc<std::sync::atomic::AtomicI32>);

    impl nova_agent::repeat::Zone for Moved {
        fn offset(&self, _: Timestamp) -> Offset {
            Offset::from_seconds(self.0.load(std::sync::atomic::Ordering::Relaxed)).unwrap()
        }
        fn offsets(&self, _: NaiveDateTime) -> AmbiguousOffset {
            AmbiguousOffset::Unambiguous { offset: Offset::from_seconds(self.0.load(std::sync::atomic::Ordering::Relaxed)).unwrap() }
        }
    }

    #[test]
    fn a_new_time_zone_moves_the_waiting_daily_run_when_it_is_heard() {
        let mut w = World::new(scratch());
        let start = w.now;
        let base = NaiveDateTime::strptime("%Y-%m-%d %H:%M", "2026-10-30 18:00").unwrap();
        w.hub.set_clock(Arc::new(move |now| utc_at(base) + since(start, now)), utc());
        // Moscow: 18:00 UTC is 21:00 there, 09:00 is twelve hours away.
        let offset = Arc::new(std::sync::atomic::AtomicI32::new(3 * 3600));
        let clock = w.hub.repeats.clock.clone();
        w.hub.set_clock(clock, Arc::new(Moved(offset.clone())));
        let id = w.create();
        set(&mut w, id, Some(Repeat::new(Every::Day { at: 9 * 60 }, "Сведи почту.")));
        assert_eq!(w.ask(Request::RunNow { id }), Message::Ok);
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(Duration::from_secs(60));
        assert_eq!(said(&w).len(), 1);
        // Tokyo: it is 03:01 there, 09:00 is six hours away, not twelve.
        offset.store(9 * 3600, std::sync::atomic::Ordering::Relaxed);
        w.hub.on_clock(w.now);
        w.later(Duration::from_secs(6 * 3600 - 2 * 60));
        assert_eq!(said(&w).len(), 1, "not yet");
        w.later(Duration::from_secs(2 * 60));
        assert_eq!(said(&w).len(), 2, "09:00 of the new zone");
    }

    /// A world in Central Europe whose clock starts at `utc`.
    fn world_in_europe(utc: &str) -> (World, u64) {
        let mut w = World::new(scratch());
        let start = w.now;
        let base = utc.parse::<Timestamp>().unwrap();
        let clock = move |now: std::time::Instant| base + since(start, now);
        w.hub.set_clock(Arc::new(clock), Arc::new(nova_agent::repeat::zone::CentralEurope));
        let id = w.create();
        (w, id)
    }

    #[test]
    fn a_daily_run_keeps_its_time_of_day_when_summer_time_ends() {
        // 24.10.2026 08:30 in Bratislava (summer time); clocks go back an hour at 03:00 on the 25th.
        let (mut w, id) = world_in_europe("2026-10-24T06:30:00Z");
        set(&mut w, id, Some(Repeat::new(Every::Day { at: 9 * 60 }, "Сведи почту.")));
        w.later(Duration::from_secs(30 * 60));
        assert_eq!(said(&w).len(), 1, "09:00 on the 24th");
        w.later(Duration::from_secs(60));
        w.agent(Event::TurnFinished { ok: true, error: None });
        // 09:00 on the 25th is 25 hours after 09:00 on the 24th.
        w.later(Duration::from_secs(24 * 3600 - 2 * 60));
        assert_eq!(said(&w).len(), 1, "07:59 on the 25th: not yet");
        w.later(Duration::from_secs(3600));
        assert_eq!(said(&w).len(), 1, "08:59: 24 hours on is 08:00 by the clock, not its time");
        w.later(Duration::from_secs(60));
        assert_eq!(said(&w).len(), 2, "09:00 on the 25th");
    }

    #[test]
    fn a_daily_run_in_the_repeated_hour_starts_once_per_date() {
        let (mut w, id) = world_in_europe("2026-10-25T00:58:00Z");
        set(&mut w, id, Some(Repeat::new(Every::Day { at: 2 * 60 + 59 }, "x")));
        assert!(said(&w).is_empty(), "first 02:59 is still a minute away");
        w.later(Duration::from_secs(60));
        assert_eq!(said(&w).len(), 1, "first 02:59 (+02:00)");
        assert_eq!(info(&w, id).repeat.unwrap().runs[0].off, Some(7200));
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(Duration::from_secs(3600));
        assert_eq!(said(&w).len(), 1, "second 02:59 (+01:00) must not start another run");

        let mut w = w.restart();
        let start = w.now;
        let base = "2026-10-25T01:59:00Z".parse::<Timestamp>().unwrap();
        let clock = move |now: std::time::Instant| base + since(start, now);
        w.hub.set_clock(Arc::new(clock), Arc::new(nova_agent::repeat::zone::CentralEurope));
        w.hub.on_clock(w.now);
        w.later(Duration::from_secs(24 * 3600 - 1));
        assert!(said(&w).is_empty(), "restart must wait for the next local date");
        w.later(Duration::from_secs(1));
        assert_eq!(said(&w).len(), 1, "02:59 on the next local date");
        assert_eq!(info(&w, id).repeat.unwrap().runs.len(), 2);
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(Duration::from_secs(24 * 3600));
        assert_eq!(said(&w).len(), 2, "02:59 on an ordinary day");
    }

    #[test]
    fn a_daily_run_keeps_its_time_of_day_when_summer_time_begins() {
        // 27.03.2027 08:30 in Bratislava (winter time); clocks go forward an hour at 02:00 on the 28th.
        let (mut w, id) = world_in_europe("2027-03-27T07:30:00Z");
        set(&mut w, id, Some(Repeat::new(Every::Day { at: 9 * 60 }, "Сведи почту.")));
        w.later(Duration::from_secs(30 * 60));
        assert_eq!(said(&w).len(), 1, "09:00 on the 27th");
        w.later(Duration::from_secs(60));
        w.agent(Event::TurnFinished { ok: true, error: None });
        // 09:00 on the 28th is 23 hours after 09:00 on the 27th.
        w.later(Duration::from_secs(23 * 3600 - 2 * 60));
        assert_eq!(said(&w).len(), 1, "08:59 on the 28th: not yet");
        w.later(Duration::from_secs(60));
        assert_eq!(said(&w).len(), 2, "09:00 on the 28th, not 10:00");
    }

    #[test]
    fn a_run_due_while_the_task_works_is_skipped_and_run_now_starts_one() {
        let (mut w, id) = world();
        set(&mut w, id, Some(Repeat::new(Every::Day { at: 3 * 60 }, "x")));
        w.later(Duration::from_secs(60));
        assert!(said(&w).is_empty(), "a daily task waits for its time");
        assert_eq!(w.ask(Request::RunNow { id }), Message::Ok);
        assert_eq!(said(&w).len(), 1);
        assert_eq!(w.ask(Request::RunNow { id }), Message::Ok);
        assert_eq!(said(&w).len(), 1, "one goes on: nothing more");
        w.agent(Event::TurnFinished { ok: true, error: None });
        // The user talks to it; the next day's 03:00 comes while it works.
        w.ask(Request::Say { id, text: "ещё".into(), attachments: vec![], follow: Default::default(), aside: None, reaction: None, heard: false });
        w.later(Duration::from_secs(17 * 3600));
        let runs = info(&w, id).repeat.unwrap().runs;
        assert!(runs.last().unwrap().skipped, "{runs:?}");
        assert_eq!(said(&w).len(), 2, "the user's message only");
    }

    #[test]
    fn a_daily_deadline_during_an_active_repeat_is_recorded_and_caught_up() {
        let (mut w, id) = world();
        set(&mut w, id, Some(Repeat::new(Every::Day { at: 10 * 60 + 1 }, "x")));
        w.later(Duration::from_secs(60));
        w.later(Duration::from_secs(24 * 3600));

        let runs = info(&w, id).repeat.unwrap().runs;
        assert_eq!(said(&w).len(), 1);
        assert_eq!(runs.len(), 2, "{runs:?}");
        assert!(runs[0].ended.is_none() && runs[1].skipped);

        w.hub.on_clock(w.now);
        w.later(Duration::from_secs(60));
        assert_eq!(info(&w, id).repeat.unwrap().runs.len(), 2, "no duplicate skip");
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(said(&w).len(), 2, "catch up as soon as the active turn ends");
        let runs = info(&w, id).repeat.unwrap().runs;
        assert_eq!(runs.len(), 3);
        assert!(runs[0].ended.is_some() && runs[1].skipped && !runs[2].skipped);
    }

    #[test]
    fn an_overdue_active_repeat_records_the_skip_if_the_turn_ends_before_the_tick() {
        let (mut w, id) = world();
        set(&mut w, id, Some(Repeat::new(Every::Hour, "x")));
        w.now += Duration::from_secs(3601);
        w.agent(Event::TurnFinished { ok: true, error: None });

        assert_eq!(said(&w).len(), 2, "catch up on the next tick");
        let runs = info(&w, id).repeat.unwrap().runs;
        assert_eq!(runs.len(), 3, "{runs:?}");
        assert!(runs[0].ended.is_some() && runs[1].skipped && !runs[2].skipped);
    }

    #[test]
    fn a_busy_conversation_retries_a_skipped_deadline_after_one_minute() {
        for every in [Every::Hour, Every::Day { at: 11 * 60 }] {
            let (mut w, id) = world();
            set(&mut w, id, Some(Repeat::new(every, "x")));
            assert_eq!(w.ask(Request::RunNow { id }), Message::Ok);
            w.agent(Event::TurnFinished { ok: true, error: None });
            w.ask(Request::Say { id, text: "busy".into(), attachments: vec![], follow: Default::default(), aside: None, reaction: None, heard: false });
            w.later(Duration::from_secs(3600));
            assert!(info(&w, id).repeat.unwrap().runs.last().unwrap().skipped);
            w.agent(Event::TurnFinished { ok: true, error: None });
            assert_eq!(w.hub.repeats_deadline(), Some(w.now + Duration::from_secs(60)), "{every:?}");
            w.later(Duration::from_secs(59));
            assert_eq!(said(&w).len(), 2);
            w.later(Duration::from_secs(1));
            assert_eq!(said(&w).len(), 3);
        }
    }

    /// 23.11: a chat talked to over its hourly deadline got a skip a minute,
    /// twenty of them pushed its real runs out of the history, and the hub
    /// woke every minute of the user's turn to ask whether it was free.
    #[test]
    fn a_long_user_turn_over_a_deadline_is_one_skip_and_no_timer_asks_whether_it_is_free() {
        let (mut w, id) = world();
        set(&mut w, id, Some(Repeat::new(Every::Hour, "x")));
        w.later(Duration::ZERO);
        w.agent(Event::TurnFinished { ok: true, error: None });
        // 10:30: the user starts talking to the task; their turn goes on till 12:30.
        w.later(Duration::from_secs(30 * 60));
        w.ask(Request::say(id, "давай подробнее"));
        let mut deadlines = std::collections::BTreeSet::new();
        for _ in 0..120 {
            w.later(Duration::from_secs(60));
            deadlines.insert(w.hub.repeats_deadline().unwrap());
        }
        assert_eq!(deadlines.len(), 3, "the hub is woken at 11:00, 12:00 and 13:00, not every minute");
        let runs = info(&w, id).repeat.unwrap().runs;
        assert_eq!(runs.iter().filter(|r| r.skipped).count(), 2, "11:00 and 12:00, once each: {runs:?}");
        assert!(!runs[0].skipped && runs[0].ended.is_some(), "the 10:00 run is still in the history");
        // The clock is heard again meanwhile (the machine woke): no skip twice.
        w.hub.on_clock(w.now);
        w.later(Duration::ZERO);
        assert_eq!(info(&w, id).repeat.unwrap().runs.len(), 3);
        // The user's turn ends: the run is caught up a minute on.
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.hub.repeats_deadline(), Some(w.now + Duration::from_secs(60)));
        w.later(Duration::from_secs(60));
        assert_eq!(said(&w).len(), 3, "the first run, the user's words, the run caught up");
        assert!(!info(&w, id).repeat.unwrap().runs.last().unwrap().skipped);
    }

    #[test]
    fn run_now_after_a_skip_runs_at_once() {
        let (mut w, id) = world();
        set(&mut w, id, Some(Repeat::new(Every::Hour, "x")));
        w.later(Duration::ZERO);
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.ask(Request::say(id, "busy"));
        w.later(Duration::from_secs(3600));
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.ask(Request::RunNow { id }), Message::Ok);
        assert_eq!(said(&w).len(), 3, "«Запустить сейчас» does not wait the minute");
    }

    #[test]
    fn a_skipped_daily_deadline_in_the_repeated_hour_survives_restart() {
        let (mut w, id) = world_in_europe("2026-10-24T00:58:00Z");
        set(&mut w, id, Some(Repeat::new(Every::Day { at: 2 * 60 + 59 }, "x")));
        w.later(Duration::from_secs(60));
        w.later(Duration::from_secs(24 * 3600));
        let runs = info(&w, id).repeat.unwrap().runs;
        assert_eq!(runs.len(), 2);
        assert!(runs[1].skipped);
        assert_eq!(runs[1].off, Some(7200), "the first 02:59");

        w.later(Duration::from_secs(3600));
        w.hub.on_clock(w.now);
        w.later(Duration::ZERO);
        assert_eq!(info(&w, id).repeat.unwrap().runs, runs, "the second 02:59 adds no skip");

        let mut w = w.restart();
        let start = w.now;
        let base = "2026-10-25T01:59:00Z".parse::<Timestamp>().unwrap();
        let clock = move |now: std::time::Instant| base + since(start, now);
        w.hub.set_clock(Arc::new(clock), Arc::new(nova_agent::repeat::zone::CentralEurope));
        w.hub.on_clock(w.now);
        w.later(Duration::ZERO);
        assert_eq!(said(&w).len(), 1, "one catch-up after the interrupted run");
        let kept = info(&w, id).repeat.unwrap().runs;
        assert_eq!(kept.len(), 3);
        assert!(kept[0].ended.is_some() && !kept[2].skipped);
        assert_eq!(kept[1], runs[1]);
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(Duration::from_secs(24 * 3600 - 1));
        assert_eq!(said(&w).len(), 1);
    }

    #[test]
    fn a_task_made_to_repeat_while_it_works_counts_that_work_as_its_first_run() {
        let (mut w, id) = world();
        w.ask(Request::Say { id, text: "Сведи почту.".into(), attachments: vec![], follow: Default::default(), aside: None, reaction: None, heard: false });
        assert_eq!(info(&w, id).state, State::Working);
        set(&mut w, id, Some(Repeat::new(Every::Hour, "Сведи почту.")));
        w.later(Duration::ZERO);
        assert_eq!(said(&w).len(), 1, "no second run on top of the first");
        let runs = info(&w, id).repeat.unwrap().runs;
        assert_eq!((runs.len(), runs[0].skipped, runs[0].ended), (1, false, None));
        w.later(Duration::from_secs(10 * 60));
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert!(info(&w, id).repeat.unwrap().runs[0].ended.is_some());
        w.later(Duration::from_secs(50 * 60));
        assert_eq!(said(&w).len(), 2, "an hour after the first began");
    }

    #[test]
    fn a_paused_or_cleared_repeat_runs_no_more_and_keeps_its_runs() {
        let (mut w, id) = world();
        set(&mut w, id, Some(Repeat::new(Every::Hour, "x")));
        w.later(Duration::ZERO);
        w.agent(Event::TurnFinished { ok: true, error: None });
        let mut paused = Repeat::new(Every::Hour, "x");
        paused.paused = true;
        set(&mut w, id, Some(paused));
        assert_eq!(info(&w, id).repeat.unwrap().runs.len(), 1, "runs kept");
        w.later(Duration::from_secs(3 * 3600));
        assert_eq!(said(&w).len(), 1);
        set(&mut w, id, None);
        assert_eq!(info(&w, id).repeat, None);
        w.later(Duration::from_secs(3 * 3600));
        assert_eq!(said(&w).len(), 1);
    }
}
