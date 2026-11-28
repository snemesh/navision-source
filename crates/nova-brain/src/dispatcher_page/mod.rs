// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Dispatcher Settings form: scope-local drafts, typed requests, and worker replies.
pub mod worker;
mod actions;
mod base;
mod built_in;
mod extend;
mod model;
mod pointer;
mod replies;
pub mod saving;
pub mod service;
mod soul;
mod user_desk;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod built_in_tests;
use nova_agent::{dispatcher_settings::Scope, projects::Project};
use nova_edit::Field;
use nova_settings::dispatcher::Input;
use std::collections::HashMap;

pub use service::Service;
pub use worker::{Answer, Job, Kind, Work};
pub struct Draft {
    pub backend: crate::dispatcher_settings::Controller,
    pub fields: [Field; 18],
    pub focus: Option<Input>,
    pub seq: u64,
    pub inherit: bool,
    pub auto: bool,
    project_save: Option<saving::ProjectSave>,
    pub roots: Vec<String>,
    pub paths: Vec<String>,
    pub found: Vec<String>,
    /// What the disk says about the shown knowledge paths (found ones, or the manual list).
    pub facts: Vec<nova_settings::dispatcher::PathRow>,
    /// The paths [`Draft::facts`] are of, row for row: a row's «Открыть» and «Убрать» act on its own path
    /// even while the facts of a newer list are still with the worker.
    pub facts_of: Vec<String>,
    pub found_at: String,
    /// The reason of this window's last save, for «сохранено».
    pub last_reason: String,
    /// A kept draft waiting for the saved settings, to be laid over them.
    pub restore: Option<worker::drafts::Kept>,
    pub extras: extend::Extras,
    pub availability: String,
    pub goals: Vec<nova_settings::dispatcher::GoalRow>,
    pub selected: Option<u64>,
    pub status: usize,
    pub panel: (String, Vec<String>),
    pub skill_form: bool,
    pub error: String,
    pub note: String,
    pub soul: soul::SoulDraft,
    pub built: built_in::BuiltDraft,
    /// The saved texts its unsaved edits started from (#1720).
    pub bases: base::Bases,
}
impl Draft {
    fn new(scope: Scope) -> Self {
        Self { backend: crate::dispatcher_settings::Controller::new(scope), fields: std::array::from_fn(|_| Field::default()),
            focus: None, seq: 0, inherit: true, auto: true, project_save: None, roots: vec![], paths: vec![], found: vec![], extras: Default::default(),
            availability: String::new(), facts: vec![], facts_of: vec![], found_at: String::new(), last_reason: String::new(), restore: None,
            goals: vec![], selected: None, status: 0, panel: Default::default(), skill_form: false,
            error: String::new(), note: String::new(), soul: Default::default(), built: Default::default(), bases: Default::default() }
    }
    fn role_dirty(&self) -> bool { self.rules_dirty() }
    pub fn text(&self, input: Input) -> &str { self.fields[input.index()].text() }
    fn set(&mut self, input: Input, text: &str) { self.fields[input.index()] = Field::new(text); }
}

pub struct Page {
    pub scopes: Vec<(Scope, String)>,
    pub projects: Vec<Project>,
    pub scope: usize,
    pub tab: usize,
    pub menu: bool,
    pub drafts: HashMap<String, Draft>,
    pub service: Service,
    /// «Перезапустить службу…» was pressed and waits for its confirmation.
    pub asking_restart: bool,
    /// Confirmed: the window asks the compositor to restart nova-agentd (it owns how).
    pub restart: bool,
    /// Drafts kept on disk, by scope key.
    pub kept: worker::drafts::Drafts,
    /// «Допуск на мой стол», as the service said last ([`user_desk`]); `None`: not known.
    desk: Option<nova_agent::user_desk::State>,
    jobs: Vec<Job>,
    pending: usize,
}
impl Default for Page {
    fn default() -> Self {
        let scopes = vec![(Scope::Defaults, "Все проекты · общие правила".into()), (Scope::System, "Системный Диспетчер".into())];
        let mut page = Self { scopes, projects: vec![], scope: 0, tab: 0, menu: false, drafts: HashMap::new(), service: Service::Loading,
            asking_restart: false, restart: false, kept: Default::default(), desk: None, jobs: vec![], pending: 0 };
        page.ensure();
        page
    }
}
impl Page {
    pub fn scope(&self) -> Scope { self.scopes[self.scope].0.clone() }
    pub fn key(&self) -> String { key(&self.scope()) }
    pub fn draft(&self) -> &Draft { &self.drafts[&self.key()] }
    pub fn draft_mut(&mut self) -> &mut Draft { self.drafts.get_mut(&self.key()).expect("selected draft") }
    fn ensure(&mut self) {
        let scope = self.scope();
        self.drafts.entry(key(&scope)).or_insert_with(|| Draft::new(scope));
    }
    /// A save can still have a follow-up request even when its worker is idle.
    pub fn project_saving(&self) -> bool { self.drafts.values().any(|draft| draft.project_save.is_some()) }
    pub fn take_jobs(&mut self) -> Vec<Job> { std::mem::take(&mut self.jobs) }
    fn job(&mut self, kind: Kind, work: Work) {
        self.pending += 1;
        self.jobs.push(Job { scope: self.key(), seq: self.draft().seq, kind, work });
    }
    pub fn open(&mut self) {
        self.job(Kind::Drafts, Work::Drafts);
        self.job(Kind::Projects, Work::Agent(nova_agent::wire::Request::Projects));
        self.desk_load();
        self.refresh();
    }
    /// The window goes away or the scope changes: unsaved text stays on this computer.
    pub fn hidden(&mut self) { self.keep(); }
    pub fn refresh(&mut self) {
        self.draft_mut().error.clear();
        if !self.service.usable() { self.service = Service::Loading; }
        self.job(Kind::LoadRules, Work::Agent(self.draft().backend.load()));
        if matches!(self.scope(), Scope::Project { .. }) {
            self.job(Kind::LoadProject, Work::Agent(self.draft().backend.load_project()));
        }
        if self.tab == TAB_LEDGER { self.ledger(); }
        if self.tab == TAB_SKILLS { self.sources(); }
        if self.tab == TAB_BUILT_IN { self.ask_built_in(); }
    }
    fn ledger(&mut self) {
        self.job(Kind::Ledger, Work::Ledger { scope: self.scope(), projects: self.projects.clone() });
    }
    fn sources(&mut self) {
        let project = self.draft().backend.project.clone();
        let mut roots = self.draft().backend.snapshot().map(|s| s.effective.skill_roots.iter()
            .filter(|r| !s.record.settings.skill_roots.contains(r)).cloned().collect::<Vec<_>>()).unwrap_or_default();
        if !self.draft().inherit && matches!(self.scope(), Scope::Project { .. }) { roots.clear(); }
        roots.extend(self.draft().roots.clone()); roots.sort(); roots.dedup();
        self.job(Kind::Skills, Work::Skills { scope: self.scope(), project, roots });
    }
}
impl Page {
    /// A page whose shown scope has `text` as its saved rules, as if the service had answered:
    /// for tests of the windows that host the form (its fields are read-only until then).
    #[doc(hidden)]
    pub fn with_saved(text: &str) -> Page {
        let mut page = Page::default();
        let mut catalog = nova_agent::dispatcher_settings::Catalog::default();
        let settings = nova_agent::dispatcher_settings::Settings { instructions: text.into(), ..Default::default() };
        if let Ok(snapshot) = catalog.save(page.scope(), 0, settings, "fixture".into(), 1) {
            page.pending += 1;
            page.receive(worker::Reply { scope: page.key(), seq: page.draft().seq, kind: Kind::LoadRules,
                result: Ok(Answer::Agent(Box::new(nova_agent::wire::Message::DispatcherSettings { snapshot: Box::new(snapshot) }), vec![])) });
        }
        page.take_jobs();
        page
    }
}

pub use nova_settings::dispatcher::{TAB_BUILT_IN, TAB_CONNECTIONS, TAB_KNOWLEDGE, TAB_LEDGER, TAB_RULES, TAB_SKILLS, TAB_SOUL};

pub fn key(scope: &Scope) -> String {
    match scope { Scope::Defaults => "defaults".into(), Scope::System => "system".into(), Scope::Project { id } => format!("project:{id}") }
}
