// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A bug hunt's run is told the known issues first ([`nova_agent::known`]):
//! a run of a repeating task about bugs waits, as part of the run, while a
//! thread of its own asks its folder's GitHub for the issues; the list
//! comes back to the actor ([`Msg::Issues`]) and goes after the task's
//! words. Without a list (no GitHub, no network) the run starts all the
//! same and is told why there is none.
//!
//! [`Msg::Issues`]: crate::actor::Msg::Issues

use super::Hub;
use crate::actor::Msg;
use nova_agent::known::{self, Gh, Issue, IssueSource};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Arc,
    time::Instant,
};

pub(super) struct Known {
    source: Arc<dyn IssueSource>,
    /// Runs waiting for their issues, with what each is told.
    waiting: HashMap<u64, String>,
}

impl Default for Known {
    fn default() -> Self {
        Known { source: Arc::new(Gh), waiting: HashMap::new() }
    }
}

impl Hub {
    /// Tests: where the issues come from.
    #[cfg(test)]
    pub fn set_issue_source(&mut self, source: Arc<dyn IssueSource>) {
        self.known.source = source;
    }

    /// Start a run of session `id` told `told`: a bug hunt first gets the
    /// known issues of its folder, the others at once.
    pub(super) fn tell_run(&mut self, id: u64, told: String, prompt: &str, now: Instant) {
        let Some(slot) = self.sessions.get(&id) else { return };
        if !known::about_bugs(prompt) {
            return self.start_run(id, &told, now);
        }
        let dir = PathBuf::from(&slot.info.cwd);
        let (source, inbox) = (self.known.source.clone(), self.inbox.clone());
        let spawned = std::thread::Builder::new().name("nova-agentd-issues".into()).spawn(move || {
            let _ = inbox.send(Msg::Issues(id, source.issues(&dir)));
        });
        match spawned {
            Ok(_) => {
                self.known.waiting.insert(id, told);
            }
            Err(err) => {
                tracing::warn!(id, %err, "no thread to read the known issues: the run starts without them");
                let told = told + &known::told(Err(crate::words::tasks::no_thread()));
                self.start_run(id, &told, now);
            }
        }
    }

    /// The known issues of session `id`'s folder came: its run starts.
    pub fn on_issues(&mut self, id: u64, issues: Result<Vec<Issue>, String>, now: Instant) {
        let Some(told) = self.known.waiting.remove(&id) else { return };
        // Stopped or closed while the issues were read: no run to start.
        if !self.repeats.runs(id) {
            return;
        }
        match &issues {
            Ok(list) => tracing::info!(id, n = list.len(), "a bug hunt is told the known issues"),
            Err(why) => tracing::warn!(id, %why, "a bug hunt runs without the known issues"),
        }
        let told = told + &known::told(issues.as_deref().map_err(String::as_str));
        self.start_run(id, &told, now);
        self.tell_watchers();
    }

    /// A run of `id` waiting for its issues no longer does (the user
    /// stopped it): true if one did.
    pub(super) fn drop_issues_wait(&mut self, id: u64) -> bool {
        self.known.waiting.remove(&id).is_some()
    }

    /// A run of `id` waits for its issues: it has not started yet.
    #[cfg(test)] // the test world's check that the hub settled
    pub(super) fn waits_for_issues(&self, id: u64) -> bool {
        self.known.waiting.contains_key(&id)
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        known::{Issue, IssueSource},
        repeat::{Every, Repeat},
        wire::{Message, Request, State},
    };
    use std::{
        path::Path,
        sync::{Arc, Mutex},
        time::Duration,
    };

    /// Issues as a test sets them, and the folders they were asked for.
    #[derive(Default)]
    struct Fixed {
        issues: Option<Vec<Issue>>,
        asked: Mutex<Vec<String>>,
    }

    impl IssueSource for Fixed {
        fn issues(&self, dir: &Path) -> Result<Vec<Issue>, String> {
            self.asked.lock().unwrap().push(dir.to_string_lossy().into_owned());
            self.issues.clone().ok_or_else(|| "GitHub для агентов выключен".into())
        }
    }

    fn world(issues: Option<Vec<Issue>>) -> (World, u64, Arc<Fixed>) {
        let mut w = World::new(scratch());
        let source = Arc::new(Fixed { issues, ..Fixed::default() });
        w.hub.set_issue_source(source.clone());
        let id = w.create();
        (w, id, source)
    }

    fn said(w: &World) -> Vec<String> {
        w.fakes.lock().unwrap().said.clone()
    }

    fn repeat(w: &mut World, id: u64, prompt: &str) {
        assert_eq!(w.ask(Request::Repeat { id, repeat: Some(Repeat::new(Every::Hour, prompt)) }), Message::Ok);
        w.later(Duration::ZERO);
    }

    #[test]
    fn a_bug_hunt_run_is_told_the_open_and_lately_closed_issues_after_its_task() {
        let issues = vec![Issue { number: 612, title: "Pin label".into(), open: true }, Issue { number: 621, title: "a11y".into(), open: false }];
        let (mut w, id, source) = world(Some(issues));
        repeat(&mut w, id, "Найди баги в Доке.");
        assert!(said(&w).is_empty(), "the run waits for the issues");
        w.next();
        let told = &said(&w)[0];
        assert!(told.starts_with("[повтор · запуск 1 · каждый час]\nНайди баги в Доке."), "{told}");
        assert!(told.contains("#612 Pin label") && told.contains("#621 a11y") && told.contains("уже есть: #N"), "{told}");
        assert_eq!(*source.asked.lock().unwrap(), [std::env::temp_dir().to_string_lossy().into_owned()], "the task's folder");
        let list = w.hub.list();
        assert_eq!(list.iter().find(|i| i.id == id).unwrap().state, State::Working);
    }

    #[test]
    fn a_hunt_without_issues_runs_and_is_told_why_and_other_tasks_get_no_list() {
        let (mut w, id, _) = world(None);
        repeat(&mut w, id, "Ищи bugs");
        w.next();
        assert!(said(&w)[0].contains("получить не удалось (GitHub для агентов выключен)"), "{:?}", said(&w));
        let (mut w, id, source) = world(None);
        repeat(&mut w, id, "Проверь почту.");
        assert_eq!(said(&w), ["[повтор · запуск 1 · каждый час]\nПроверь почту."], "at once, no list");
        assert!(source.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn a_hunt_stopped_while_its_issues_are_read_does_not_start() {
        let (mut w, id, _) = world(Some(vec![]));
        repeat(&mut w, id, "Найди баги.");
        assert_eq!(w.ask(Request::Interrupt { id }), Message::Ok);
        let runs = w.hub.list().into_iter().find(|i| i.id == id).unwrap().repeat.unwrap().runs;
        assert!(runs[0].ended.is_some(), "the run is over: {runs:?}");
        w.next();
        assert!(said(&w).is_empty(), "the issues came too late: nothing is said");
    }
}
