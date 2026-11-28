// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the service promised its dispatchers and tasks, kept over its
//! restart (a new binary, a crash): the dispatchers' updates not told yet
//! ([`super::updates`]), their next rounds ([`super::rounds`]), the
//! messages waiting for their model's server ([`super::queue`]) and the
//! pull requests the train took off, told or waiting for their chat's turn
//! to end ([`super::returned`]).
//!
//! One small file beside the sessions ([`crate::journal::Store::save_promises`]),
//! written on the writer thread whenever what it says changed: the hub
//! looks after every message it takes in ([`Hub::keep_promises`]), nothing
//! polls. Read as the service starts: a closed task's lines are dropped,
//! a round's timer is set on its moment (one due meanwhile goes at once),
//! the waiting messages wait again with their tasks queued, and the first
//! tick after the start ([`Promises::wake`]) sends the first of them, the
//! server being free then (no agent runs), and tells the returns waiting
//! to their chats, which rest then too.

use super::{queue::Queue, returned, rounds::Round, updates::Updates, Hub};
use nova_agent::wire::Role;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, time::Instant};

/// What the hub keeps, as written.
#[derive(Serialize)]
struct Writing<'a> {
    dispatchers: Vec<DispatcherOut<'a>>,
    held: &'a Queue,
    #[serde(skip_serializing_if = "returned::Kept::is_empty")]
    returned: returned::Kept<'a>,
    /// The open «Проверить и закрыть» subtasks ([`super::close_check`]): what
    /// they say is a report, never the user's question, after a restart too.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    close_checks: Vec<u64>,
    /// The release the service runs from ([`super::release`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    release: Option<&'a str>,
}

#[derive(Serialize)]
struct DispatcherOut<'a> {
    id: u64,
    updates: &'a Updates,
    round: &'a Round,
}

impl<'a> DispatcherOut<'a> {
    fn of(s: &'a super::Slot) -> Self {
        DispatcherOut { id: s.info.id, updates: &s.updates, round: &s.round }
    }
}

/// What the hub keeps, as read back.
#[derive(Deserialize)]
struct Kept {
    #[serde(default)]
    dispatchers: Vec<DispatcherIn>,
    #[serde(default)]
    held: Queue,
    #[serde(default)]
    returned: returned::Revived,
    #[serde(default)]
    close_checks: Vec<u64>,
    #[serde(default)]
    release: Option<String>,
}

#[derive(Deserialize)]
struct DispatcherIn {
    id: u64,
    #[serde(default)]
    updates: Updates,
    #[serde(default)]
    round: Round,
}

#[derive(Default)]
pub(super) struct Promises {
    /// The file as last written or read: while it says the same, nothing
    /// is written.
    last: Vec<u8>,
    /// Promises read back at the start are taken up at the first tick,
    /// once the hub is set up (its profiles' slots, models).
    wake: Option<Instant>,
    /// The release the service runs from, as kept: the one read back until
    /// the service says its own ([`super::release`]).
    pub(super) release: Option<String>,
    /// What the last run kept of its release, until the service says its own.
    pub(super) before: super::release::Before,
    /// The release this run runs from, read at the start and compared at
    /// the first tick ([`Hub::runs_release`]), once the hub is set up.
    pub(super) running: Option<String>,
}

impl Promises {
    /// The first tick after a start with promises read back.
    pub(super) fn wake(&self) -> Option<Instant> {
        self.wake
    }

    /// Something read back at the start waits for the first tick at `at`
    /// ([`super::outcome`]: a task the restart cut).
    pub(super) fn wake_at(&mut self, at: Instant) {
        self.wake = Some(self.wake.map_or(at, |w| w.min(at)));
    }
}

impl Hub {
    /// The promises kept by the service before its restart at `now`.
    pub(super) fn revive_promises(&mut self, now: Instant) {
        let Some(text) = self.store.load_promises() else { return };
        let kept: Kept = match serde_json::from_slice(&text) {
            Ok(kept) => kept,
            Err(err) => {
                tracing::warn!(%err, "unreadable promises of the last run: dropped");
                return;
            }
        };
        let open: HashSet<u64> = self.sessions.keys().copied().collect();
        let wall = super::now_ms();
        let mut lines = 0;
        for d in kept.dispatchers {
            let Some(slot) = self.sessions.get_mut(&d.id) else { continue };
            slot.updates = d.updates;
            slot.updates.keep_open(slot.info.role, |t| open.contains(&t));
            lines += usize::from(!slot.updates.is_empty());
            slot.round = d.round;
            slot.round.revive(now, wall);
        }
        for id in kept.close_checks {
            if let Some(slot) = self.sessions.get_mut(&id) {
                slot.sub.close_check = true;
            }
        }
        self.promises.before = kept.release.clone().map_or(super::release::Before::Unknown, super::release::Before::Was);
        self.promises.release = kept.release;
        self.revive_held(kept.held);
        let returns = self.returned.revive(kept.returned);
        tracing::info!(dispatchers_with_news = lines, waiting = self.held.len(), returns, "promises of the last run read back");
        // Written again at the first change: a closed task's lines dropped
        // above make one.
        self.promises.last = text;
        self.promises.wake = Some(now);
    }

    /// Write the promises down if they changed. Called after every message
    /// the hub takes in ([`Hub::tick`]) and on shutdown.
    pub(super) fn keep_promises(&mut self) {
        // A task's news of its subtasks too ([`super::parents`]), while it has some.
        let dispatchers = self.sessions.values().filter(|s| s.info.role == Role::Dispatcher || s.updates.keeps_promises()).map(DispatcherOut::of).collect();
        let mut close_checks: Vec<u64> = self.sessions.values().filter(|s| s.sub.close_check).map(|s| s.info.id).collect();
        close_checks.sort_unstable();
        let release = self.promises.release.as_deref();
        let writing = Writing { dispatchers, held: &self.held, returned: self.returned.kept(), close_checks, release };
        let bytes = match serde_json::to_vec_pretty(&writing) {
            Ok(bytes) => bytes,
            Err(err) => return tracing::warn!(%err, "cannot write the promises down"),
        };
        if bytes != self.promises.last {
            self.store.save_promises(bytes.clone());
            self.promises.last = bytes;
        }
    }

    /// The first tick after a start: the release it runs from is compared
    /// ([`super::release`]); the waiting messages whose server is free go
    /// ([`Hub::release_held`]).
    pub(super) fn take_up_promises(&mut self, now: Instant) {
        if let Some(release) = self.promises.running.take() {
            self.runs_release(Some(release), now);
        }
        if self.promises.wake.is_some_and(|at| at <= now) {
            self.promises.wake = None;
            self.release_held(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::{
        updates::GAP,
        world::{approval, World},
    };
    use crate::journal::tests::scratch;
    use nova_agent::{
        wire::{Message, Request, Role, State},
        Autonomy, Event, Provider,
    };
    use std::{sync::Arc, time::Duration};

    const LOCAL: &str = "Шлюз";

    fn dispatcher(w: &mut World) -> u64 {
        let req = Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None };
        let Message::Created { id } = w.ask(req) else { panic!() };
        id
    }

    /// A task of dispatcher `parent` on `profile`, not told anything yet.
    fn task(w: &mut World, parent: u64, profile: Option<&str>) -> u64 {
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let profile = profile.map(String::from);
        let req = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile, role: Role::Chat, parent: Some(parent) };
        let Message::Created { id } = w.ask(req) else { panic!() };
        id
    }

    /// The service stops and starts again on the same folder.
    fn restart(w: World) -> World {
        let mut w0 = w;
        w0.hub.shutdown();
        let dir = w0.dir.clone();
        drop(w0);
        World::new(dir)
    }

    /// What the dispatcher's agent was told by the service.
    fn told(w: &World) -> Vec<String> {
        w.fakes.lock().unwrap().said.iter().filter(|s| s.starts_with(nova_agent::words::updates())).cloned().collect()
    }

    /// What the tasks' agents were told (not the dispatcher's updates).
    fn said(w: &World) -> Vec<String> {
        w.fakes.lock().unwrap().said.iter().filter(|s| !s.starts_with(nova_agent::words::updates())).cloned().collect()
    }

    fn state(w: &World, id: u64) -> State {
        w.hub.list().into_iter().find(|i| i.id == id).unwrap().state
    }

    #[test]
    fn a_tasks_question_waiting_for_a_resting_dispatcher_is_told_after_a_restart() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        assert_eq!(w.ask(Request::Rest { id: d, rest: true }), Message::Ok);
        let t = task(&mut w, d, None);
        assert_eq!(w.ask(Request::say(t, "поставь ripgrep")), Message::Ok);
        w.agent(approval("a1"));
        let closed = task(&mut w, d, None);
        w.ask(Request::say(closed, "вторая"));
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(GAP * 10);
        assert!(told(&w).is_empty(), "nobody listens, the dispatcher rests");
        // The second task is closed while the service is down (by an older
        // service, say): its line is in the file still, it is on no list.
        w.hub.shutdown();
        let meta = w.dir.join(format!("{closed}.json"));
        let mut info: serde_json::Value = serde_json::from_slice(&std::fs::read(&meta).unwrap()).unwrap();
        info["closed"] = serde_json::json!(true);
        std::fs::write(&meta, serde_json::to_vec(&info).unwrap()).unwrap();
        let mut w = restart(w);
        assert!(told(&w).is_empty());
        w.ask(Request::Attach { id: d, after: 0 });
        // Its agent went with the service: the question is gone, the cut is the news (#1125).
        let cut = crate::words::endings::cut_by_restart();
        // It still waits for the user: off autopilot, the line that only they answer comes first (#1782).
        let off = crate::words::autopilot::off_reminder();
        let line = format!("[обновления задач]\n{off}\nЗадача {t} «поставь ripgrep»: ошибка: {cut}; цели в журнале нет");
        assert_eq!(told(&w), [line], "the task's line survived, the closed task's line did not");
        // Told: nothing more to keep for the next start.
        let mut w = restart(w);
        w.ask(Request::Attach { id: d, after: 0 });
        w.later(GAP);
        assert!(told(&w).is_empty(), "told once: {:?}", told(&w));
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    #[test]
    fn old_promises_keep_actionable_rows_and_preserve_an_explicit_quiet_queue() {
        for old_wake in [None, Some(true), Some(false)] {
            let mut w = World::new(scratch());
            let d = dispatcher(&mut w);
            let t = task(&mut w, d, None);
            let text = "сохранённая строка из старой очереди";
            let mut updates = serde_json::json!({ "warnings": [[d, text]] });
            if let Some(wakes) = old_wake { updates["wakes"] = serde_json::json!(wakes); }
            let file = serde_json::json!({ "dispatchers": [{ "id": d, "updates": updates }] });
            w.hub.store.save_promises(serde_json::to_vec(&file).unwrap());
            let mut w = w.restart();
            w.later(GAP);
            if old_wake == Some(false) {
                assert!(told(&w).is_empty() && w.hub.next_deadline().is_none());
                w.ask(Request::say(t, "проверь"));
                w.agent(Event::TurnFinished { ok: false, error: Some("проверка упала".into()) });
                assert!(told(&w)[0].contains("проверка упала"));
            }
            let batch = told(&w);
            assert_eq!(batch.len(), 1);
            assert_eq!(batch[0].matches(text).count(), 1);
            let mut w = w.restart();
            w.later(GAP * 2);
            assert!(told(&w).is_empty(), "the older format did not replay a delivered row");
        }
    }

    #[test]
    fn a_round_asked_for_is_due_after_a_restart_at_its_moment() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let t = task(&mut w, d, None);
        w.ask(Request::say(t, "долгая сборка"));
        assert_eq!(w.ask(Request::CheckBack { id: d, minutes: 10, reason: "сборка".into() }), Message::Ok);
        let mut w = restart(w);
        // The restart stopped the task's agent; told to go on, it is under way again.
        w.ask(Request::say(t, "продолжай"));
        assert_eq!(state(&w, t), State::Working);
        let due = w.hub.rounds_deadline().expect("a timer on the round");
        assert!(due > w.now + Duration::from_secs(9 * 60) && due <= w.now + Duration::from_secs(10 * 60 + 5), "at its moment: {:?}", due - w.now);
        w.ask(Request::Attach { id: d, after: 0 });
        w.later(Duration::from_secs(10 * 60 + 5));
        let round = told(&w);
        assert_eq!(round.len(), 1, "{round:?}");
        assert!(round[0].contains("сборка") && round[0].contains(&format!("Задача {t}")), "{}", round[0]);
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    #[test]
    fn a_round_due_while_the_service_was_down_goes_at_once() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let t = task(&mut w, d, None);
        w.ask(Request::say(t, "тесты"));
        w.ask(Request::CheckBack { id: d, minutes: 1, reason: String::new() });
        // Down for longer than the round's minute.
        let path = w.dir.join("promises.json");
        w.hub.shutdown();
        let mut kept: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let due = &mut kept["dispatchers"][0]["round"]["due_ms"];
        *due = serde_json::json!(due.as_i64().unwrap() - 120_000);
        std::fs::write(&path, serde_json::to_vec_pretty(&kept).unwrap()).unwrap();
        let w = restart(w);
        assert!(w.hub.rounds_deadline().is_some_and(|at| at <= w.now), "due now");
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    #[test]
    fn messages_waiting_for_the_server_wait_again_and_the_first_goes_once_back() {
        let mut w = World::new(scratch());
        w.hub.set_slots(Arc::new(|p| (p == LOCAL).then_some(1)));
        let d = dispatcher(&mut w);
        let a = task(&mut w, d, Some(LOCAL));
        let b = task(&mut w, d, Some(LOCAL));
        let c = task(&mut w, d, Some(LOCAL));
        w.ask(Request::say(a, "найди баги в files"));
        w.resolved();
        w.ask(Request::say(b, "найди баги в voice"));
        w.ask(Request::say(c, "найди баги в shell"));
        assert_eq!((state(&w, b), state(&w, c)), (State::Asleep, State::Asleep), "the server works on a");
        let mut w = restart(w);
        w.hub.set_slots(Arc::new(|p| (p == LOCAL).then_some(1)));
        let Message::Brief { brief } = w.ask(Request::Brief { id: c }) else { panic!() };
        assert!(brief.queued, "queued again, not stopped with nothing said");
        // The first tick after the start: a's agent is gone, the server is free, b goes.
        w.later(Duration::ZERO);
        w.resolved();
        assert_eq!((state(&w, b), state(&w, c)), (State::Working, State::Asleep));
        assert_eq!(said(&w), ["найди баги в voice"]);
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.resolved();
        assert_eq!(state(&w, c), State::Working, "then c, in order");
        assert_eq!(said(&w), ["найди баги в voice", "найди баги в shell"]);
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    #[test]
    fn nothing_kept_is_written_once_and_not_again() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        w.ask(Request::Rest { id: d, rest: true });
        w.hub.shutdown();
        let path = w.dir.join("promises.json");
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        for _ in 0..3 {
            w.later(Duration::from_secs(1));
        }
        w.hub.shutdown();
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), before, "unchanged: not written again");
        let _ = std::fs::remove_dir_all(&w.dir);
    }
}
