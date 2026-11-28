// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One ordered project transaction at a time; storage and validation run only on a worker.
use super::Hub;
use crate::actor::Msg;
use nova_agent::{dispatcher_settings::Command, projects::{Catalog, MemoryStore, Project, ProjectStore}, wire::Message};
use std::{collections::VecDeque, sync::{Arc, Mutex, mpsc::Sender}};

pub(super) enum Operation {
    Save(Box<Project>),
    Delete { id: String, expected: u64 },
    Instructions { id: String, expected: u64, text: String, why: String, author: String },
    Settings { command: Command, author: String },
    /// `projects.json` changed on disk, not by us (#1331): read it again, in
    /// line with our own writes, so a read never lands between them.
    Reload,
}

pub(super) struct Job { pub operation: Operation, pub reply: Sender<Message> }

pub(super) struct State {
    store: Arc<Mutex<Box<dyn ProjectStore>>>,
    queue: VecDeque<Job>,
    busy: bool,
}

impl Default for State {
    fn default() -> Self { Self::with(Box::new(MemoryStore::default())) }
}

impl State {
    pub(super) fn with(store: Box<dyn ProjectStore>) -> Self {
        Self { store: Arc::new(Mutex::new(store)), queue: VecDeque::new(), busy: false }
    }
}

pub(crate) struct Completed {
    job: Job,
    /// Last durable catalog, including on conflict/failure. Never the uncommitted candidate.
    catalog: Option<Vec<Project>>,
    result: Result<Message, String>,
}

impl Hub {
    /// `projects.json` changed ([`crate::projects_watch`]): read again, unless
    /// a read already waits in the queue (it reads what is there by then).
    pub fn on_projects_file(&mut self) {
        if self.project_io.queue.iter().any(|j| matches!(j.operation, Operation::Reload)) {
            return;
        }
        let (reply, _) = std::sync::mpsc::channel();
        let _ = self.queue_project(Operation::Reload, reply);
    }

    pub(super) fn queue_project(&mut self, operation: Operation, reply: Sender<Message>) -> Result<(), String> {
        self.project_io.queue.push_back(Job { operation, reply });
        self.next_project();
        Ok(())
    }

    fn next_project(&mut self) {
        if self.project_io.busy { return; }
        while let Some(job) = self.project_io.queue.pop_front() {
            if self.start_project(job) {
                self.project_io.busy = true;
                return;
            }
        }
    }

    fn start_project(&self, job: Job) -> bool {
        let (store, inbox) = (self.project_io.store.clone(), self.inbox.clone());
        // Keep the job outside the spawned closure until spawn succeeds; on a spawn error
        // its reply must be answered and the queue must go on, not remain permanently busy.
        let job = Arc::new(Mutex::new(Some(job)));
        let work = job.clone();
        let spawned = nova_panic::spawn("nova-project-settings", move || {
            let job = work.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take().expect("one project job");
            let mut catalog = None;
            let result = nova_panic::catch(|| {
                let store = store.lock().map_err(|_| "Хранилище проектов остановлено после внутренней ошибки.")?;
                let loaded = store.load().map_err(|e| e.to_string())?;
                catalog = Some(loaded.projects.clone());
                let (candidate, message) = super::project_transaction::execute(loaded, &job.operation)?;
                if let Some(candidate) = candidate {
                    store.save(&candidate).map_err(|e| e.to_string())?;
                    catalog = Some(candidate.projects);
                }
                Ok(message)
            }).unwrap_or_else(|| Err("Операция проекта прервана внутренней ошибкой. Обновите снимок и повторите.".into()));
            let _ = inbox.send(Msg::ProjectChanged(Box::new(Completed { job, catalog, result })));
        });
        if let Err(error) = spawned {
            if let Some(job) = job.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
                let _ = job.reply.send(Message::Error { message: format!("Не удалось запустить запись проекта: {error}") });
            }
            return false;
        }
        true
    }

    pub(crate) fn on_project_changed(&mut self, completed: Completed) {
        let Completed { job, catalog, result } = completed;
        if let Some(projects) = catalog {
            let reload = matches!(job.operation, Operation::Reload);
            if reload && projects.is_empty() && !self.catalog.is_empty() {
                // An editor that empties the file before writing it: its write comes next.
                tracing::warn!("projects.json reads empty: the projects are kept as they were until it reads whole");
            } else {
                // Whoever changed the file, a project gone takes its dispatcher with it
                // and a new one gets its own ([`Hub::catalog_changed`]).
                self.catalog_changed(&Catalog { projects, ..Catalog::default() });
            }
        }
        if let (Operation::Save(_), Ok(Message::Project { project })) = (&job.operation, &result) {
            self.give_dispatcher(&project.id);
        }
        let message = result.unwrap_or_else(|message| Message::Error { message });
        let _ = job.reply.send(message);
        self.project_io.busy = false;
        self.next_project();
    }
}
