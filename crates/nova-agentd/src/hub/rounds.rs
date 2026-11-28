// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A dispatcher's rounds over its tasks (обход), and whether it follows
//! them while nobody listens ([`SessionInfo::rest`]).
//!
//! The dispatcher decides how soon it looks again ([`Request::CheckBack`],
//! its tool `check_back`): in a few minutes for a build about to end, in
//! an hour for a long migration, never until news for a task that waits
//! for the user. When the round is due, its line and each open task's
//! line go into its updates ([`super::updates`]) and are told as any
//! updates are: once it may hear. Having been told its tasks' news with
//! tasks still open and no round asked for, it gets one after
//! [`FALLBACK`], twice as long for every round in a row nothing happened
//! before, up to [`LATEST`]. A timer on that one moment, never a poll:
//! with no tasks, or a round declined, nothing is due. Rounds are kept
//! over a restart of the service ([`super::promises`]) in wall-clock time:
//! one due while the service was down goes at once when it is back.
//!
//! [`SessionInfo::rest`]: nova_agent::wire::SessionInfo::rest
//! [`Request::CheckBack`]: nova_agent::wire::Request::CheckBack

use super::{no_session, Hub};
use crate::words::tasks as say;
use nova_agent::wire::{Role, State};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// The soonest round the dispatcher may ask for: sooner, it would only
/// hear what the tasks' own news tells it anyway.
pub const SOONEST: Duration = Duration::from_secs(60);
/// The latest: a task the dispatcher forgot is looked at a few times a day.
pub const LATEST: Duration = Duration::from_secs(4 * 60 * 60);
/// A round nobody asked for, after news with tasks still open: a task can
/// go quiet for this long (a build, a long test) without being missed.
pub const FALLBACK: Duration = Duration::from_secs(30 * 60);

#[derive(Default, Serialize, Deserialize)]
pub struct Round {
    /// When the next round is due. Kept as [`Self::due_ms`].
    #[serde(skip)]
    due: Option<Instant>,
    /// [`Self::due`] on the wall clock (Unix ms), set with it: what a
    /// restart reads back ([`Round::revive`]).
    #[serde(default)]
    due_ms: Option<i64>,
    /// What the dispatcher said it looks for; empty for a fallback round.
    #[serde(default)]
    reason: String,
    /// The dispatcher asked for no round until its tasks have news.
    #[serde(default)]
    declined: bool,
    /// Rounds in a row with no news of the tasks between them.
    #[serde(default)]
    quiet: u32,
    /// The tasks had news since the last round.
    #[serde(default)]
    news: bool,
    /// The lines of the tasks at work told at the last round: one that
    /// says the same again is marked unchanged ([`Self::mark`]). As many as
    /// the tasks at work then, replaced every round.
    #[serde(default)]
    seen: Vec<(u64, String)>,
    /// The waits for the person told in rounds, and how many times each
    /// ([`super::decisions::repeat`]). As many as the sessions that wait.
    #[serde(default)]
    pub(super) waits: Vec<super::decisions::repeat::Told>,
    /// The work in the ledger a round told to judge, each with where its
    /// session's journal stood then ([`super::ledger`]): told again only
    /// once it moved. As many as the sessions in the ledger.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    judging: Vec<(u64, i64)>,
    /// Whether the dispatcher has already received a work turn to resolve its question.
    /// A personal blocker is shown explicitly; a routine go-ahead gets a paced retry.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) pressed: bool,
    /// A repeated generic go-ahead gets a paced work turn even before the first task exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) retry_question: Option<String>,
    /// An autopilot turn started by delivered updates has yet to finish.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) handling_updates: bool,
}

impl Round {
    /// The dispatcher's word: a round in `minutes` (clamped to
    /// [`SOONEST`]..[`LATEST`]) for `reason`; 0: none until news.
    pub fn ask(&mut self, minutes: u32, reason: String, now: Instant) {
        if minutes == 0 {
            self.set_due(None, now);
            self.declined = true;
            return;
        }
        let after = Duration::from_secs(u64::from(minutes) * 60).clamp(SOONEST, LATEST);
        self.set_due(Some(now + after), now);
        (self.reason, self.declined) = (reason, false);
    }

    /// The next round is due `at` (hub time; `now` is the hub's time
    /// now), also on the wall clock, once: read each time, it would move
    /// by the gap between the two clocks.
    fn set_due(&mut self, at: Option<Instant>, now: Instant) {
        self.due = at;
        self.due_ms = at.map(|at| super::now_ms() + at.saturating_duration_since(now).as_millis() as i64);
    }

    /// The dispatcher declined rounds (`minutes` 0) while work in its ledger
    /// rests with its goal open: no news of that work comes by itself, so
    /// it is not declined — a round nobody asked for comes at [`Self::pace`]
    /// (17.11: «до естественного разговора», and two tasks slept until the
    /// person complained). Once, on the clock: each round with no news
    /// between doubles the next, up to [`LATEST`].
    fn declined_over_open_work(&mut self, now: Instant) {
        self.set_due(Some(now + self.pace()), now);
        (self.reason, self.declined) = (String::new(), false);
    }

    /// Read back after a restart at `now`, the wall clock at `wall_ms`: a
    /// round due meanwhile is due at once.
    pub fn revive(&mut self, now: Instant, wall_ms: i64) {
        self.due = self.due_ms.map(|ms| now + Duration::from_millis(ms.saturating_sub(wall_ms).max(0) as u64));
    }

    /// A task had news: rounds start over from [`FALLBACK`].
    pub fn news(&mut self) {
        (self.news, self.quiet, self.declined) = (true, 0, false);
    }

    pub(super) fn retry_continuation(&mut self, question: String, now: Instant) {
        self.retry_question = Some(question);
        self.due_within(if self.quiet == 0 { SOONEST } else { self.pace() }, now);
    }

    pub fn due(&self) -> Option<Instant> {
        self.due
    }

    /// The round due at `now`, as its line of the updates; with `open`
    /// tasks, how many.
    fn take(&mut self, now: Instant, open: usize) -> Option<String> {
        if self.due.is_none_or(|at| at > now) {
            return None;
        }
        self.set_due(None, now);
        if !std::mem::take(&mut self.news) {
            self.quiet += 1;
        }
        Some(line(&std::mem::take(&mut self.reason), open))
    }

    /// A round is due within `after` of `now`, unless one is due sooner
    /// ([`super::decisions::repeat`]).
    pub(super) fn due_within(&mut self, after: Duration, now: Instant) {
        if self.due.is_none_or(|at| at > now + after) {
            self.set_due(Some(now + after), now);
        }
    }

    /// The tasks' `lines` of a round, each with whether that task is at
    /// work: a line of a task at work that the last round told word for word
    /// is marked unchanged, so the dispatcher tells what moved and keeps
    /// silent over what did not (14.11: rounds said only «работает» and it
    /// kept silent over work that had moved).
    fn mark(&mut self, lines: Vec<(u64, String, bool)>) -> Vec<(u64, String)> {
        let seen = std::mem::take(&mut self.seen);
        lines
            .into_iter()
            .map(|(task, line, working)| {
                if !working {
                    return (task, line);
                }
                self.seen.push((task, line.clone()));
                match seen.iter().any(|(t, l)| *t == task && *l == line) {
                    true => (task, format!("{line}, {}", say::unchanged())),
                    false => (task, line),
                }
            })
            .collect()
    }

    /// The dispatcher was told its tasks' news at `now`, with tasks still
    /// `open`: a round after [`FALLBACK`] (longer after quiet ones) unless
    /// it asked for one or declined.
    fn fall_back(&mut self, now: Instant, open: bool) {
        if !open || self.due.is_some() || self.declined {
            return;
        }
        self.set_due(Some(now + self.pace()), now);
        self.reason = String::new();
    }

    /// Whether a round told session `id` to judge with its journal standing `at`.
    pub(super) fn judged(&self, id: u64, at: i64) -> bool {
        self.judging.iter().any(|(t, told)| *t == id && *told >= at)
    }

    /// A round told `told` to judge; what it told before of sessions no longer `live` goes.
    pub(super) fn told_judging(&mut self, told: &[(u64, i64)], live: impl Fn(u64) -> bool) {
        self.judging.retain(|(t, _)| live(*t) && !told.iter().any(|(n, _)| n == t));
        self.judging.extend_from_slice(told);
    }

    /// How long until a round nobody asked for: [`FALLBACK`], twice as
    /// long for every quiet round before, up to [`LATEST`].
    pub(super) fn pace(&self) -> Duration {
        FALLBACK.saturating_mul(1 << self.quiet.min(8)).min(LATEST)
    }
}

impl Hub {
    /// Dispatcher `id` asks for a round in `minutes` ([`Round::ask`]); 0
    /// with work resting with its goal open keeps rounds coming
    /// ([`Round::declined_over_open_work`]).
    pub(super) fn check_back(&mut self, id: u64, minutes: u32, reason: String, now: Instant) -> Result<(), String> {
        let open_work = minutes == 0 && !self.unfinished(id).is_empty();
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        if slot.info.role != Role::Dispatcher {
            return Err(format!("session {id} is no dispatcher"));
        }
        match open_work {
            true => slot.round.declined_over_open_work(now),
            false => slot.round.ask(minutes, reason, now),
        }
        Ok(())
    }

    /// Dispatcher `id` rests, or follows its tasks with nobody listening.
    pub(super) fn rest(&mut self, id: u64, rest: bool) -> Result<(), String> {
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        if slot.info.role != Role::Dispatcher {
            return Err(format!("session {id} is no dispatcher"));
        }
        if slot.info.rest != rest {
            slot.info.rest = rest;
            self.store.save(&slot.info, false);
        }
        Ok(())
    }

    /// The tasks of dispatcher `id` still under way: at work, or waiting
    /// for the user — on a card or with a question in words — while a
    /// round may still tell that wait ([`super::decisions::repeat`]). One
    /// whose turn ended was told as its news and is the user's to read
    /// among «Готово» (#706); a round over it would only wake the
    /// dispatcher every few hours for days with nothing to do.
    ///
    /// A project's dispatcher looks after its whole project: every session
    /// of it at work, the user's chats there among them ([`super::scope`]).
    /// A wait is anyone's it looks after ([`Hub::overseer`]): the user's
    /// own chat too (2026-11-14: two such chats waited unseen).
    pub(super) fn open_tasks(&self, id: u64) -> Vec<u64> {
        let at_work = |s: &&super::Slot| s.info.state == State::Working;
        let mut open: Vec<u64> = match self.project_of_dispatcher(id) {
            Some(project) => self.members(Some(project)).filter(at_work).map(|s| s.info.id).collect(),
            None => self.sessions.values().filter(|s| s.info.parent == Some(id)).filter(at_work).map(|s| s.info.id).collect(),
        };
        open.extend(self.waits_to_repeat(id).into_iter().map(|(task, _)| task));
        // Work in its ledger that moved and is not judged yet ([`super::ledger`]).
        open.extend(self.to_judge(id));
        // And work that rests with its goal open: nobody else moves it ([`Hub::unfinished`]).
        open.extend(self.unfinished(id));
        open.sort_unstable();
        open.dedup();
        open
    }

    /// Rounds due at `now`: their line and each open task's line go into
    /// the dispatcher's updates. A dispatcher with no tasks left has
    /// nothing to look at: its round is dropped.
    pub(super) fn go_round(&mut self, now: Instant) {
        let due: Vec<u64> = self.sessions.values().filter(|s| s.round.due().is_some_and(|at| at <= now)).map(|s| s.info.id).collect();
        for id in due {
            let tasks = self.open_tasks(id);
            let judge = self.to_judge(id);
            let unfinished = self.unfinished(id);
            let working = |s: &super::Slot| s.info.state == State::Working;
            let waits = self.waits_to_repeat(id);
            let mut authors = std::collections::BTreeMap::new();
            let mut line_of = |s: &super::Slot| {
                if let Some(author) = self.update_author(id, s) { authors.insert(s.info.id, author); }
                let task = s.info.id;
                let review = judge.contains(&task);
                let new_wait = waits.iter().any(|(t, key)| *t == task && self.sessions[&id].round.told(task, key) == 0);
                let line = self.line_with_facts(id, s, review || new_wait);
                match (review, unfinished.contains(&task)) {
                    (true, _) => format!("{line}; {}", crate::words::ledger::to_judge()),
                    (false, true) => format!("{line}; {}", crate::words::ledger::rests_open()),
                    (false, false) => line,
                }
            };
            let lines: Vec<_> = tasks.iter().filter_map(|t| self.sessions.get(t)).map(|s| (s.info.id, line_of(s), working(s))).collect();
            let due = self.sessions.get(&id).is_some_and(|d| d.round.due().is_some_and(|at| at <= now)) && !tasks.is_empty();
            if due {
                self.judging_told(id, &judge);
            }
            let Some(dispatcher) = self.sessions.get_mut(&id) else { continue };
            let Some(line) = dispatcher.round.take(now, tasks.len()) else { continue };
            if dispatcher.info.autopilot {
                if let Some(question) = dispatcher.round.retry_question.take() {
                    dispatcher.updates.own_question(crate::words::autopilot::own_question(&question));
                }
            }
            if tasks.is_empty() {
                continue;
            }
            let before = dispatcher.round.tell_waits(&waits);
            let lines: Vec<_> = lines
                .into_iter()
                .map(|(task, line, working)| match before.iter().find(|(t, _)| *t == task) {
                    Some((_, n)) => (task, super::decisions::repeat::again(line, *n), working),
                    None => (task, line, working),
                })
                .collect();
            dispatcher.updates.round(line);
            for (task, line) in dispatcher.round.mark(lines) {
                // A question the person did not hear stays owed until answered or put off ([`super::owed`]).
                let line = match dispatcher.updates.owes(task) {
                    true => format!("{line}, {}", crate::words::tasks::unheard_question()),
                    false => line,
                };
                dispatcher.updates.round_task(task, line, authors.remove(&task));
            }
        }
    }

    /// Dispatcher `id` was told its updates at `now`: a fallback round
    /// while tasks are open ([`Round::fall_back`]).
    pub(super) fn after_told(&mut self, id: u64, now: Instant) {
        let open = !self.open_tasks(id).is_empty();
        let waits = !self.waits_to_repeat(id).is_empty();
        if let Some(slot) = self.sessions.get_mut(&id) {
            slot.round.fall_back(now, open);
            // A wait is told again though the dispatcher declined rounds over its tasks at work.
            if waits && slot.round.due().is_none() {
                slot.round.due_within(slot.round.pace(), now);
            }
        }
    }

    /// The next round due.
    pub(super) fn rounds_deadline(&self) -> Option<Instant> {
        self.sessions.values().filter_map(|s| s.round.due()).min()
    }
}

/// A round's line of the updates: the dispatcher's `reason` for it, if it
/// gave one, and how many tasks are `open`.
pub(crate) fn line(reason: &str, open: usize) -> String {
    let why = match reason.trim() {
        "" => String::new(),
        r => say::you_asked(&nova_agent::cut(r, 200)),
    };
    say::round(nova_agent::words::round(), &why, open)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        doors::Door,
        hub::{world::World, REFUSED},
        journal::tests::scratch,
    };
    use nova_agent::{
        wire::{Message, Request},
        Autonomy, Event, PlanItem, PlanStatus, Provider,
    };

    fn dispatcher(w: &mut World) -> u64 {
        match w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) {
            Message::Created { id } => id,
            other => panic!("{other:?}"),
        }
    }

    /// A task of dispatcher `parent`, told `text`; its agent is the latest stand-in.
    fn task(w: &mut World, parent: u64, text: &str) -> u64 {
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let Message::Created { id } = w.ask(Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(parent) }) else { panic!() };
        assert_eq!(w.ask(Request::say(id, text)), Message::Ok);
        id
    }

    #[test]
    fn a_round_due_while_the_machine_slept_is_due_on_waking() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let tools = w.client.clone().behind(Door::Dispatcher);
        assert_eq!(w.ask_as(&tools, Request::CheckBack { id: d, minutes: 30, reason: "сборка".into() }), Message::Ok);
        assert!(w.hub.sessions[&d].round.due().is_some_and(|at| at > w.now + Duration::from_secs(29 * 60)));
        // Eight hours asleep: the hub's clock stood still, the wall clock went past the round's time.
        w.hub.sessions.get_mut(&d).unwrap().round.due_ms = Some(crate::hub::now_ms() - 7 * 3600 * 1000);
        w.hub.on_clock(w.now);
        assert!(w.hub.sessions[&d].round.due().is_some_and(|at| at <= w.now), "due at once, not in thirty minutes awake");
        // A clock that did not pass the round's time moves nothing it should not.
        assert_eq!(w.ask_as(&tools, Request::CheckBack { id: d, minutes: 30, reason: "сборка".into() }), Message::Ok);
        w.hub.on_clock(w.now);
        let left = w.hub.sessions[&d].round.due().expect("still planned") - w.now;
        assert!(left > Duration::from_secs(29 * 60) && left <= Duration::from_secs(30 * 60), "{left:?}");
    }

    /// What the dispatcher's agent was told by the service.
    fn told(w: &World) -> Vec<String> {
        w.fakes.lock().unwrap().said.iter().filter(|s| s.starts_with(nova_agent::words::updates())).cloned().collect()
    }

    /// The dispatcher's agent (the latest started) ends its turn.
    fn dispatcher_done(w: &mut World) {
        w.agent(Event::TurnFinished { ok: true, error: None });
    }

    #[test]
    fn a_dispatcher_follows_its_tasks_with_nobody_listening() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let t = task(&mut w, d, "сделай");
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(told(&w), [format!("[обновления задач]\nЗадача {t} «сделай»: закончила; цели в журнале нет")], "told at once, nobody attached");
        let info = w.hub.list().into_iter().find(|i| i.id == d).unwrap();
        assert!(!info.rest, "made following its tasks");
    }

    #[test]
    fn rounds_come_when_the_dispatcher_asked_and_by_themselves_when_it_did_not() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let t = task(&mut w, d, "собери");
        // A step done updates the task immediately. Its completion is still ahead.
        let plan = |done| vec![PlanItem { text: "сборка".into(), status: done }, PlanItem { text: "тесты".into(), status: PlanStatus::InProgress }];
        w.agent(Event::TurnStarted);
        w.agent(Event::Plan { items: plan(PlanStatus::Done) });
        assert!(told(&w).is_empty());
        assert_eq!(w.hub.sessions[&t].info.plan.unwrap().done, 1);
        assert_eq!((w.hub.updates_deadline(), w.hub.rounds_deadline()), (None, None));
        // Another task ends; the needed update brings both tasks in one turn.
        task(&mut w, d, "прочитай отчёт");
        w.agent(Event::TurnFinished { ok: true, error: None });
        let batch = told(&w);
        assert_eq!(batch.len(), 1);
        assert!(batch[0].contains("план 1/2") && batch[0].contains("прочитай отчёт"), "{}", batch[0]);
        dispatcher_done(&mut w);
        // It asked for no round: one comes after the fallback.
        assert!(w.hub.next_deadline().is_some_and(|at| at <= w.now + FALLBACK));
        w.later(FALLBACK);
        let last = told(&w).pop().unwrap();
        assert!(last.starts_with(&format!("[обновления задач]\n{}: открытых задач 1", nova_agent::words::round())), "{last}");
        assert!(last.contains(&format!("Задача {t} «собери»")), "with the task's line: {last}");
        dispatcher_done(&mut w);
        // It asks for one in 5 minutes, by its own door.
        let tools = w.client.clone().behind(Door::Dispatcher);
        assert_eq!(w.ask_as(&tools, Request::CheckBack { id: d, minutes: 5, reason: "сборка".into() }), Message::Ok);
        let before = told(&w).len();
        w.later(Duration::from_secs(4 * 60));
        assert_eq!(told(&w).len(), before, "not yet");
        w.later(Duration::from_secs(60));
        assert!(told(&w).pop().unwrap().contains("(ты просил: «сборка»)"));
        dispatcher_done(&mut w);
        // Declined, and the task closed: nothing more is due.
        assert_eq!(w.ask_as(&tools, Request::CheckBack { id: d, minutes: 0, reason: String::new() }), Message::Ok);
        w.ask(Request::Close { id: t });
        let n = told(&w).len();
        w.later(LATEST);
        assert_eq!(told(&w).len(), n);
        assert_eq!(w.hub.rounds_deadline(), None);
    }

    #[test]
    fn a_plan_step_keeps_an_existing_check_back_and_the_dispatchers_stall_deadline() {
        use crate::hub::agents::WATCHDOG;
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let t = task(&mut w, d, "долгая сборка");
        let worker = w.fakes.lock().unwrap().speak.clone().unwrap();
        w.ask(Request::say(d, "проверяй проект"));
        let manager = w.fakes.lock().unwrap().speak.clone().unwrap();
        let watchdog = w.now + WATCHDOG;
        assert_eq!(w.ask(Request::CheckBack { id: d, minutes: 20, reason: "отчёт".into() }), Message::Ok);
        let due = w.hub.rounds_deadline().unwrap();
        w.later(WATCHDOG / 2);
        let items = vec![PlanItem { text: "сборка".into(), status: PlanStatus::Done }];
        worker.send(Event::Plan { items: items.clone() }).unwrap();
        w.next();
        worker.send(Event::Plan { items }).unwrap();
        w.next();
        assert!(told(&w).is_empty());
        assert_eq!(w.hub.updates_deadline(), None);
        assert_eq!((w.hub.rounds_deadline(), w.hub.next_deadline()), (Some(due), Some(watchdog)));
        w.later(WATCHDOG / 2);
        assert!(w.hub.sessions[&d].warned, "the quiet worker update did not extend the manager's watchdog");
        manager.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
        assert!(told(&w).is_empty(), "a free manager still waits for the scheduled review");
        w.later(due - w.now);
        let batch = told(&w);
        assert_eq!(batch.len(), 1);
        assert!(batch[0].contains("отчёт") && batch[0].contains(&format!("Задача {t}")) && batch[0].contains("план 1/1"));
    }

    #[test]
    fn work_that_rests_with_its_goal_open_keeps_rounds_coming_until_it_is_settled() {
        // 2026-11-16: merged but not applied, tasks slept with open goals all
        // night and no round named them; «доведи до конца» went nowhere.
        use nova_agent::ledger::{Change, Status};
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let t = task(&mut w, d, "почини настройки");
        let tools = w.client.clone().behind(Door::Dispatcher);
        let goal = Change { goal: Some("Настройки работают".into()), done_when: Some("Проверено на установленной сборке".into()), ..Change::default() };
        assert_eq!(w.ask_as(&tools, Request::Goal { id: t, change: goal }), Message::Ok);
        w.agent(Event::TurnFinished { ok: true, error: None });
        dispatcher_done(&mut w);
        assert_eq!(w.hub.unfinished(d), [t], "its turn is over, its goal is open");
        assert!(w.hub.rounds_deadline().is_some(), "a round is due though nothing works");
        w.later(LATEST);
        let last = told(&w).pop().unwrap();
        assert!(last.contains(&format!("Задача {t}")) && last.contains("цель не достигнута"), "named in the round: {last}");
        dispatcher_done(&mut w);
        // Settled: nothing more is due for it.
        let reached = Change { status: Some(Status::Reached), note: Some("проверено".into()), ..Change::default() };
        assert_eq!(w.ask_as(&tools, Request::Goal { id: t, change: reached }), Message::Ok);
        assert!(w.hub.unfinished(d).is_empty());
        let n = told(&w).len();
        w.later(LATEST);
        w.later(LATEST);
        assert_eq!(told(&w).len(), n, "a settled task is not looked at again");
    }

    #[test]
    fn declining_rounds_over_work_resting_with_its_goal_open_does_not_put_it_to_sleep() {
        // 17.11 18:10: two tasks rested with open goals, the dispatcher asked
        // `check_back 0` «до естественного разговора» — an event no task's news
        // brings — and slept until the person complained at 18:19.
        use nova_agent::ledger::Change;
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let t = task(&mut w, d, "почини голос");
        let tools = w.client.clone().behind(Door::Dispatcher);
        let goal = Change { goal: Some("Голос связен".into()), done_when: Some("Проверено на живых репликах".into()), ..Change::default() };
        assert_eq!(w.ask_as(&tools, Request::Goal { id: t, change: goal }), Message::Ok);
        w.agent(Event::TurnFinished { ok: true, error: None });
        dispatcher_done(&mut w);
        assert_eq!(w.hub.unfinished(d), [t]);
        assert_eq!(w.ask_as(&tools, Request::CheckBack { id: d, minutes: 0, reason: "до разговора".into() }), Message::Ok);
        assert_eq!(w.hub.rounds_deadline(), Some(w.now + FALLBACK), "not declined: a round at the fallback pace");
        // The pace doubles while nothing moves, and declining again does not reset it.
        let mut gaps = Vec::new();
        for _ in 0..6 {
            let due = w.hub.rounds_deadline().expect("a round stays due");
            gaps.push((due - w.now).as_secs() / 60);
            w.later(due - w.now);
            assert!(told(&w).pop().unwrap().contains(&format!("Задача {t}")));
            dispatcher_done(&mut w);
            assert_eq!(w.ask_as(&tools, Request::CheckBack { id: d, minutes: 0, reason: String::new() }), Message::Ok);
        }
        // The first round follows the task's news, so it is not quiet yet: at most
        // 4 rounds in the first 4 h, then one every 4 h — 9 in a day with no news.
        assert_eq!(gaps, [30, 30, 60, 120, 240, 240], "once on the clock each, never a poll");
        // A task that waits for the person is a lawful wait: declined, nothing due.
        w.hub.sessions.get_mut(&t).unwrap().info.asks = Some("Проверьте голос и скажите, как звучит?".into());
        assert!(w.hub.unfinished(d).is_empty(), "it waits for the person, not for the dispatcher");
        assert_eq!(w.ask_as(&tools, Request::CheckBack { id: d, minutes: 0, reason: String::new() }), Message::Ok);
        assert!(w.hub.sessions[&d].round.declined, "declined: the wait has rounds of its own, at most a few");
    }

    #[test]
    fn an_unfinished_task_gets_its_next_step_after_the_dispatcher_restarts() {
        use nova_agent::ledger::Change;
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        assert_eq!(w.ask(Request::Autopilot { id: d, on: true }), Message::Ok);
        let t = task(&mut w, d, "Проверить сборку");
        let tools = w.client.clone().behind(Door::Dispatcher);
        let goal = Change { goal: Some("Исправлена сборка".into()), done_when: Some("Проверки пройдены".into()), ..Change::default() };
        assert_eq!(w.ask_as(&tools, Request::Goal { id: t, change: goal }), Message::Ok);
        w.agent(Event::TurnFinished { ok: false, error: Some("Проверка упала".into()) });
        dispatcher_done(&mut w);
        assert_eq!(w.ask_as(&tools, Request::CheckBack { id: d, minutes: 0, reason: String::new() }), Message::Ok);

        let mut w = w.restart();
        let due = w.hub.rounds_deadline().expect("open work kept its round across a restart");
        w.later(due.saturating_duration_since(w.now));
        assert!(told(&w).last().unwrap().contains(&format!("Задача {t}")));
        assert_eq!(w.fakes.lock().unwrap().configs.len(), 1, "only the dispatcher resumed");
        let tools = w.client.clone().behind(Door::Dispatcher);
        assert_eq!(w.ask_as(&tools, Request::say(t, "Исправь упавшую проверку")), Message::Ok);
        assert!(w.fakes.lock().unwrap().said.iter().any(|line| line == "Исправь упавшую проверку"));
    }

    #[test]
    fn a_finished_task_is_the_user_s_to_read_and_no_round_comes_for_it() {
        // #706: a task that ended stays among «Готово»; rounds over it every
        // few hours would only wake the dispatcher to archive it.
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        task(&mut w, d, "сделай");
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(told(&w).len(), 1, "its end is told");
        dispatcher_done(&mut w);
        assert_eq!(w.hub.rounds_deadline(), None);
        w.later(LATEST);
        assert_eq!(told(&w).len(), 1, "and nothing after it");
    }

    #[test]
    fn only_the_user_rests_the_dispatcher_and_it_rounds_its_own_only() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let chat = w.create();
        let tools = w.client.clone().behind(Door::Dispatcher);
        for req in [Request::Rest { id: d, rest: true }, Request::CheckBack { id: chat, minutes: 5, reason: String::new() }] {
            let reply = w.ask_as(&tools, req);
            assert!(matches!(&reply, Message::Error { message } if message.starts_with(REFUSED)), "{reply:?}");
        }
        assert!(matches!(w.ask(Request::Rest { id: chat, rest: true }), Message::Error { .. }), "a chat is no dispatcher");
        assert_eq!(w.ask(Request::Rest { id: d, rest: true }), Message::Ok);
        assert!(w.hub.list().into_iter().find(|i| i.id == d).unwrap().rest);
    }

    #[test]
    fn the_dispatcher_asks_how_soon_within_bounds() {
        let t0 = Instant::now();
        let mut r = Round::default();
        r.ask(20, "сборка".into(), t0);
        assert_eq!(r.due(), Some(t0 + Duration::from_secs(20 * 60)));
        assert_eq!(r.take(t0 + Duration::from_secs(60), 1), None, "not yet");
        let line = r.take(t0 + Duration::from_secs(20 * 60), 2).unwrap();
        assert!(line.starts_with("Обход задач (ты просил: «сборка»): открытых задач 2"), "{line}");
        assert_eq!(r.due(), None, "the next is asked again");
        r.ask(100_000, String::new(), t0);
        assert_eq!(r.due(), Some(t0 + LATEST));
        r.ask(0, String::new(), t0);
        assert_eq!(r.due(), None);
    }

    #[test]
    fn a_fallback_round_doubles_while_nothing_happens_and_starts_over_with_news() {
        let t0 = Instant::now();
        let mut r = Round::default();
        r.fall_back(t0, false);
        assert_eq!(r.due(), None, "no open tasks: nothing due");
        r.fall_back(t0, true);
        assert_eq!(r.due(), Some(t0 + FALLBACK));
        let t1 = t0 + FALLBACK;
        assert!(r.take(t1, 1).unwrap().starts_with("Обход задач: "), "no reason of its own");
        r.fall_back(t1, true);
        assert_eq!(r.due(), Some(t1 + FALLBACK * 2), "a quiet round: twice as long");
        r.news();
        let t2 = t1 + FALLBACK * 2;
        r.take(t2, 1);
        r.fall_back(t2, true);
        assert_eq!(r.due(), Some(t2 + FALLBACK), "news came between: from the start");
        for _ in 0..12 {
            let at = r.due().unwrap();
            r.take(at, 1);
            r.fall_back(at, true);
        }
        let at = r.due().unwrap();
        r.take(at, 1);
        r.fall_back(at, true);
        assert_eq!(r.due(), Some(at + LATEST), "never longer than the latest");
    }

    #[test]
    fn a_round_tells_what_a_task_at_work_said_and_marks_what_did_not_move() {
        // 14.11, live: tasks with no plan were «работает» round after round, and
        // the dispatcher kept silent over work that had moved.
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let t = task(&mut w, d, "подключи Telegram");
        // The task's own agent: once the dispatcher hears, `w.agent` speaks for the dispatcher's.
        let voice = w.fakes.lock().unwrap().speak.clone().unwrap();
        let says = |w: &mut World, event: Event| {
            voice.send(event).unwrap();
            w.next();
        };
        says(&mut w, Event::TurnStarted);
        says(&mut w, Event::Text { id: "m1".into(), delta: "Строка Telegram в «Аккаунтах» есть. Нажимаю «Подключить».".into() });
        let tools = w.client.clone().behind(Door::Dispatcher);
        let round = |w: &mut World| {
            // A minute apart: the service's watch on a silent agent would end its turn at five.
            assert_eq!(w.ask_as(&tools, Request::CheckBack { id: d, minutes: 1, reason: String::new() }), Message::Ok);
            w.later(SOONEST);
            let last = told(w).pop().unwrap();
            dispatcher_done(w);
            last.lines().find(|l| l.starts_with(&format!("Задача {t} "))).unwrap().to_string()
        };
        let first = round(&mut w);
        assert!(first.ends_with("работает, последние слова: «Строка Telegram в «Аккаунтах» есть. Нажимаю «Подключить».»"), "{first}");
        let second = round(&mut w);
        assert_eq!(second, format!("{first}, без перемен с прошлого обхода"), "nothing moved");
        says(&mut w, Event::ToolStarted { id: "c".into(), tool: nova_agent::Tool::Command { command: "cargo test".into(), cwd: None } });
        says(&mut w, Event::Text { id: "m2".into(), delta: "Прокрутка шагов добавлена.".into() });
        let third = round(&mut w);
        assert!(third.ends_with("последние слова: «Прокрутка шагов добавлена.»"), "it moved: {third}");
    }

    #[test]
    fn only_a_task_at_work_saying_the_same_again_is_unchanged() {
        let mut r = Round::default();
        let first = r.mark(vec![(1, "a".into(), true), (2, "ждёт".into(), false)]);
        assert_eq!(first, [(1, "a".into()), (2, "ждёт".into())]);
        let second = r.mark(vec![(1, "a".into(), true), (2, "ждёт".into(), false), (3, "c".into(), true)]);
        assert_eq!(second, [(1, "a, без перемен с прошлого обхода".into()), (2, "ждёт".into()), (3, "c".into())]);
        let third = r.mark(vec![(1, "b".into(), true), (3, "c".into(), true)]);
        assert_eq!(third, [(1, "b".into()), (3, "c, без перемен с прошлого обхода".into())]);
        assert_eq!(r.seen.len(), 2, "only the latest round's tasks are kept");
    }

    #[test]
    fn a_declined_round_waits_for_news() {
        let t0 = Instant::now();
        let mut r = Round::default();
        r.ask(0, String::new(), t0);
        r.fall_back(t0, true);
        assert_eq!(r.due(), None);
        r.news();
        r.fall_back(t0, true);
        assert_eq!(r.due(), Some(t0 + FALLBACK));
        r.ask(5, "тесты".into(), t0);
        assert_eq!(r.due(), Some(t0 + Duration::from_secs(300)), "the dispatcher's own wins");
    }
}
