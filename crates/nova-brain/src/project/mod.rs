// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The project page of the Помощник window, as a model: making and editing
//! a project ([`nova_agent::projects`]) — its name, folders, instructions
//! and the agents of its roles ([`roles`]) — in place of the chat, as the
//! «Профили» page is. `docs/BRAIN-UI.md`, «Проекты: окно».
//!
//! The service is the only writer of the projects: the page lists, saves
//! and deletes through its socket ([`Ask`], run by the window's worker,
//! answered as [`Reply`]), and says the service's errors on the page. Which
//! agents a role may run is read once, on a short thread, the first time
//! the page opens (`agents::available` asks every CLI who is signed in);
//! the models of a role's CLI come from the header's menu
//! ([`crate::models`]), read the same way when first needed. Nothing here
//! wakes on its own.

pub mod adopt;
pub mod forget;
mod learn;
pub mod form;
pub mod roles;
pub mod status;

use crate::words::forms as w;
use crate::{io::Req, models::ModelMenu, tree::Known, BrainApp, Effect, NewChat, Key, Layout, Mods, Waker};
pub use form::{Field, Form};
use nova_agent::projects::agents;
pub use nova_agent::projects::{agents::Available, Project, Role};
use roles::{Slot, Value};
use std::sync::{
    mpsc::{self, Receiver, Sender},
    Arc,
};

/// Reads which agents a role may run (tests give a stand-in).
pub type AgentsLoader = Arc<dyn Fn() -> Vec<Available> + Send + Sync>;

/// A request of the page to the service.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Ask {
    List,
    Save(Box<Project>),
    Delete(String),
}

/// What the service said to an [`Ask`].
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Listed(Result<Vec<Project>, String>),
    Saved(Result<Box<Project>, String>),
    Deleted(Result<String, String>),
    StatusDispatcher { project: String, id: Option<u64> },
}

/// A menu over the page or the sidebar.
#[derive(Debug, Clone, PartialEq)]
pub enum Popup {
    /// A role's pop-up button is open.
    Role(Role, Slot),
    /// A project's menu in the sidebar (its head's «⋯», a right click on
    /// its head or its dispatcher), at the pointer.
    Project { id: String, at: (f32, f32) },
    /// The menu of a group that is no project (a folder, «Система»): move
    /// it, hide it; by its head's key (#1133).
    Group { group: crate::tree::GroupId, at: (f32, f32) },
    /// A chat's menu: the header's name and ⌄, a right click on its row
    /// («Переименовать», «Открыть папку», «Скопировать путь», «Закрыть»).
    Chat { id: u64, at: (f32, f32) },
    /// «Отложить» of a chat's menu or of its row on «Задачи»: until when
    /// ([`crate::snooze::choices`]), at `at`. `menu`: the chat's menu it
    /// opened from, still open beside it as its submenu's parent (#881).
    Snooze { id: u64, at: (f32, f32), menu: Option<(f32, f32)> },
    /// «Освободить место» or «Архивировать завершённые»: the service's report ([`crate::tidy`]).
    Tidy { project: String, at: (f32, f32) },
    /// A CLI session's row menu in the sidebar (a right click, its «⋯»),
    /// by the session's id ([`crate::shelf`]).
    Past { id: String, at: (f32, f32) },
    /// A right click on a file or picture in the transcript (a link in an
    /// answer, a step's card, a thumbnail): «Открыть», «Показать в
    /// Файлах», «Скопировать путь».
    File { link: crate::markdown::Link, at: (f32, f32) },
    /// A right click on text, as macOS's: «Копировать» and «Выделить всё»,
    /// and in a text field (`field`) «Вырезать» and «Вставить» too.
    Edit { at: (f32, f32), field: bool },
}

pub struct ProjectPage {
    /// The page is shown in place of the chat.
    pub open: bool,
    pub form: Option<Form>,
    /// The projects as the service last listed them.
    pub list: Vec<Project>,
    pub loaded: bool,
    /// The agents a role may run; `None` until read.
    pub agents: Option<Vec<Available>>,
    pub popup: Option<Popup>,
    /// «Удалить проект…» was pressed: the page asks first.
    pub confirm: bool,
    /// What happened, or what is wrong, in the user's words.
    pub status: Option<String>,
    /// A save or a delete is with the service.
    pub busy: bool,
    /// The save with the service is the open form's: another form opened meanwhile is not closed by its answer.
    saving_shown: bool,
    /// The list is being read.
    pub listing: bool,
    /// How far the page is scrolled from its top.
    pub scroll: f32,
    /// A project to open once the list is in.
    wanted: Option<String>,
    /// Where the sidebar's grouping learns the projects.
    known: Known,
    /// A folder's group being saved as a project: what to do once it is
    /// ([`adopt`]) and the project asked for.
    adopting: Option<(adopt::Then, Project)>,
    /// «Статус проекта» of this project: its dispatcher is asked once shown ([`status`]).
    status_for: Option<String>,
    agents_read: (Sender<Vec<Available>>, Receiver<Vec<Available>>),
    reading: bool,
    loader: AgentsLoader,
    /// «Настроить»: what Claude Code gets in the chat's folder ([`crate::kit`]).
    pub kit: crate::kit::Kit,
    /// «Удалить проект…» of a project's menu: its card ([`forget`]).
    forget: forget::Forget,
    /// Projects named by sessions and asked for once ([`learn`]).
    asked_for: std::collections::BTreeSet<String>,
}

impl ProjectPage {
    pub fn new(known: Known) -> Self {
        Self { open: false, form: None, list: Vec::new(), loaded: false, agents: None, popup: None, confirm: false, status: None, busy: false, saving_shown: false, listing: false, scroll: 0.0, wanted: None, known, adopting: None, status_for: None, agents_read: mpsc::channel(), reading: false, loader: Arc::new(agents::available), kit: Default::default(), forget: Default::default(), asked_for: Default::default() }
    }

    /// The id of the project whose folders hold `path`, as last listed:
    /// the service's rule ([`nova_agent::projects::member::by_folder`]).
    pub fn holding(&self, path: &str) -> Option<String> {
        self.known.with(|list| nova_agent::projects::member::by_folder(path, list).map(|p| p.id.clone()))
    }

    /// The id of the project session `s` is of, `sessions` holding its
    /// parents: the service's rule ([`nova_agent::projects::member::project_of`]).
    pub fn of_session(&self, s: &nova_agent::wire::SessionInfo, sessions: &[nova_agent::wire::SessionInfo]) -> Option<String> {
        let parent = |id: u64| sessions.iter().find(|p| p.id == id);
        self.known.with(|list| nova_agent::projects::member::project_of(s, parent, list).map(|p| p.id.clone()))
    }

    /// Read the user's projects file (off the window's thread, `wake`
    /// woken when they are in): the window's start does it, a test never
    /// does (#1059).
    pub fn read_user(&self, wake: &crate::Waker) {
        crate::tree::ByProjects::read_user(self.known.clone(), wake);
    }

    /// The service told the projects as they are now (#1331): the groups,
    /// and the page's list once it was listed, follow them.
    pub fn heard(&mut self, list: Vec<Project>) {
        self.known.set(list.clone());
        if self.loaded {
            self.list = list;
        }
    }

    /// The projects listed as the service would (for tests elsewhere).
    #[cfg(test)]
    pub(crate) fn know(&self, list: Vec<Project>) {
        self.known.set(list);
    }

    /// Read the agents with `loader` from now on.
    pub fn set_loader(&mut self, loader: AgentsLoader) {
        self.loader = loader;
        self.agents = None;
        self.reading = false;
    }

    fn show(&mut self, form: Option<Form>) {
        self.open = true;
        // One page in place of the chat: «Настроить» goes.
        self.kit.open = false;
        // The project asked for before this page is wanted no more (#2275).
        self.wanted = None;
        self.form = form;
        self.saving_shown = false;
        self.popup = None;
        self.confirm = false;
        self.status = None;
        self.scroll = 0.0;
    }

    /// Close the page; what was typed is dropped.
    pub fn close(&mut self) {
        self.open = false;
        self.form = None;
        self.popup = None;
        self.confirm = false;
        self.wanted = None;
    }

    /// The service answered.
    fn done(&mut self, reply: Reply) -> Option<Ask> {
        match reply {
            Reply::Listed(_) => self.listing = false,
            Reply::Saved(_) | Reply::Deleted(_) => self.busy = false,
            Reply::StatusDispatcher { .. } => return None,
        }
        match reply {
            Reply::Listed(Ok(list)) => {
                self.known.set(list.clone());
                self.list = list;
                self.loaded = true;
                if let Some(id) = self.wanted.take() {
                    match self.list.iter().find(|p| p.id == id) {
                        Some(p) => {
                            self.form = Some(Form::new(p.clone()));
                            self.status = None;
                        }
                        None => self.status = Some(w::project_gone().into()),
                    }
                }
                None
            }
            Reply::Listed(Err(err)) => {
                self.wanted = None;
                // An open form's own word (what its save is missing) stays (#990).
                if self.form.is_none() || self.status.is_none() {
                    self.status = Some(said(w::projects_unread(), &err));
                }
                None
            }
            // Done: the page closes, the sidebar shows the project as listed anew.
            Reply::Saved(Ok(_)) => {
                if std::mem::take(&mut self.saving_shown) || self.form.is_none() {
                    self.close();
                }
                self.listing = true;
                Some(Ask::List)
            }
            // The page closes when it showed this project (the menu's card deletes another's too).
            Reply::Deleted(Ok(id)) => {
                if self.form.as_ref().is_none_or(|f| f.id() == id) {
                    self.close();
                }
                self.listing = true;
                Some(Ask::List)
            }
            Reply::Saved(Err(err)) => {
                self.status = Some(said(w::project_unsaved(), &err));
                None
            }
            Reply::StatusDispatcher { .. } => None,
            Reply::Deleted(Err(err)) => {
                self.confirm = false;
                self.status = Some(said(w::project_undeleted(), &err));
                None
            }
        }
    }

    /// Update the available executors without changing the project's saved roles.
    fn take_agents(&mut self) -> bool {
        let Ok(list) = self.agents_read.1.try_recv() else { return false };
        self.agents = Some(list);
        true
    }

    /// Read the agents unless they are read or on their way.
    fn read_agents(&mut self, wake: &Waker) {
        if self.agents.is_some() || self.reading {
            return;
        }
        self.reading = true;
        let (tx, loader) = (self.agents_read.0.clone(), self.loader.clone());
        // No limit of its own: each CLI's sign-in check has its adapter's
        // (`detect::all`); the menu says «Проверяю агентов…» meanwhile.
        let spawned = nova_jobs::spawn("nova-brain-agents", wake.clone(), move || {
            let _ = tx.send(loader());
        });
        if let Err(err) = spawned {
            tracing::error!(%err, "cannot read which agents are signed in");
            self.agents = Some(Vec::new());
        }
    }

    /// A key while the page is open: Esc closes a menu, then the question,
    /// then the page; Enter in the name and ⌘Enter save; the rest edits the
    /// field in focus. `layout`: the instructions' lines as drawn. `Some`
    /// ask to send; the effect for the window.
    fn key(&mut self, key: Key, mods: Mods, layout: &dyn Layout) -> (Option<Ask>, Option<Effect>) {
        if key == Key::Escape {
            if self.popup.take().is_none() && !std::mem::take(&mut self.confirm) {
                self.close();
            }
            return (None, None);
        }
        let Some(form) = self.form.as_mut() else { return (None, None) };
        match form.key(key, mods, layout) {
            (true, effect) => (None, effect),
            (false, _) => (self.save(), None),
        }
    }

    /// The form's project, sent to the service, or what to fix.
    fn save(&mut self) -> Option<Ask> {
        let form = self.form.as_mut()?;
        if self.busy {
            return None;
        }
        match form.project() {
            Ok(p) => {
                self.busy = true;
                self.saving_shown = true;
                self.status = Some(w::saving().into());
                Some(Ask::Save(Box::new(p)))
            }
            Err((why, field)) => {
                if let Some(f) = field {
                    form.focus = f;
                }
                self.status = Some(why);
                None
            }
        }
    }
}

/// The service's error after what failed. An older service knows no
/// projects: it says so in its own words, the page says what to do.
fn said(what: &str, err: &str) -> String {
    if err.contains("unknown variant") {
        return w::service_too_old(what);
    }
    format!("{what}: {err}")
}

impl BrainApp {
    fn ask_projects(&self, ask: Ask) {
        self.ask(Req::Project(Box::new(ask)));
    }

    /// Take in what the service answered the page.
    pub(crate) fn project_reply(&mut self, reply: Reply) {
        if let Reply::StatusDispatcher { project, id } = reply {
            self.project_status_found(&project, id);
            return;
        }
        let adopted = self.adopted(&reply);
        self.forget_reply(&reply);
        if let Some(ask) = self.projects.done(reply) {
            self.ask_projects(ask);
        }
        if let Some((then, saved, asked)) = adopted {
            self.after_adopt(then, saved, asked);
        }
        // A project opened for editing: its roles' models.
        self.read_role_models();
    }

    /// Agents read since, and the models of the roles' CLIs to read for them.
    pub(crate) fn take_project_agents(&mut self) -> bool {
        let got = self.projects.take_agents();
        if got {
            self.read_role_models();
        }
        got
    }

    /// The models of every CLI a role of the form runs.
    fn read_role_models(&mut self) {
        let Some(form) = &self.projects.form else { return };
        let providers: Vec<_> = Role::ALL.iter().filter_map(|r| form.roles.of(*r).map(|c| c.provider)).collect();
        for p in providers {
            self.menu.load(p, &self.wake);
        }
    }

    /// Open the page on a new project; `folder`, if any, is its main one.
    pub fn new_project(&mut self, folder: Option<&str>) {
        let mut form = Form::new(Project::default());
        if let Some(f) = folder {
            form.add_folder(f);
        }
        self.projects.show(Some(form));
        self.projects.read_agents(&self.wake);
        self.read_role_models();
        self.want_projects();
    }

    /// The projects are wanted (the page, `@` in the draft): ask the
    /// service for them once, unless they are listed or being listed.
    pub(crate) fn want_projects(&mut self) {
        if !self.projects.loaded && !self.projects.listing {
            self.projects.listing = true;
            self.ask_projects(Ask::List);
        }
    }

    /// A chat pressed in the sidebar: shown in place of the servers' or a
    /// project's page open before it (#751). A form there holding what the
    /// user typed and did not save is never dropped silently: its page
    /// stays and says to save or cancel first.
    pub fn show_chat(&mut self, id: u64) {
        if self.profiles.open && self.profiles.form.as_ref().is_some_and(|f| f.edited()) {
            self.profiles.status = Some(crate::words::forms::unsaved().into());
            return;
        }
        if self.projects.open && self.projects.form.as_ref().is_some_and(|f| f.edited()) {
            self.projects.status = Some(crate::words::forms::unsaved().into());
            return;
        }
        self.profiles.hide();
        self.projects.close();
        self.select(id);
    }

    /// Open the page on project `id`, as the service has it now.
    pub fn edit_project(&mut self, id: &str) {
        self.projects.show(None);
        self.projects.wanted = Some(id.to_string());
        self.projects.status = Some(w::reading_project().into());
        self.projects.listing = true;
        self.projects.read_agents(&self.wake);
        self.ask_projects(Ask::List);
    }

    pub fn save_project(&mut self) {
        if let Some(ask) = self.projects.save() {
            self.ask_projects(ask);
        }
    }

    /// «Удалить проект…»: asked first, deleted on the second press.
    pub fn delete_project(&mut self) {
        let Some(form) = &self.projects.form else { return };
        if form.is_new() || self.projects.busy {
            return;
        }
        if !self.projects.confirm {
            self.projects.confirm = true;
            return;
        }
        self.projects.confirm = false;
        self.projects.busy = true;
        self.ask_projects(Ask::Delete(form.id().to_string()));
    }

    /// Open or close a role's menu; opening reads its CLI's models the first time.
    pub fn toggle_role_menu(&mut self, role: Role, slot: Slot) {
        let open = Popup::Role(role, slot);
        if self.projects.popup.as_ref() == Some(&open) {
            self.projects.popup = None;
            return;
        }
        self.projects.popup = Some(open);
        if slot == Slot::Agent {
            self.menu.agents.ask(&self.wake);
            self.run(crate::profiles::Job::List);
        }
        let provider = self.projects.form.as_ref().and_then(|f| f.roles.of(role)).map(|c| c.provider);
        if let Some(p) = provider {
            self.menu.load(p, &self.wake);
        }
    }

    /// A choice of a role's menu.
    pub fn pick_role(&mut self, role: Role, value: Value) {
        self.projects.popup = None;
        let Some(form) = self.projects.form.as_mut() else { return };
        roles::set(form, role, value, &self.menu);
        self.read_role_models();
    }

    /// A key for the page; see [`ProjectPage::key`].
    pub fn project_key(&mut self, key: Key, mods: Mods, layout: &dyn Layout) -> Option<Effect> {
        let (ask, effect) = self.projects.key(key, mods, layout);
        if let Some(ask) = ask {
            self.ask_projects(ask);
        }
        effect
    }

    /// A new chat in project `id`: in its main folder, on the agent of its
    /// tasks role, joined to it when it is made (its agents get the
    /// project's instructions).
    pub fn new_chat_in(&mut self, id: &str) {
        let Some(p) = self.projects.list.iter().find(|p| p.id == id).cloned().or_else(|| self.known_project(id)) else { return };
        self.start_new(p.folder().map(String::from));
        self.before_choice = Some((self.new_chat.clone(), self.menu.new_effort.clone(), self.chosen.clone()));
        if let Some(c) = &p.roles.tasks {
            self.chosen = None;
            self.new_chat.profile = c.profile().map(String::from);
            self.new_login = c.account().map(Some);
            self.new_chat.provider = c.provider;
            self.new_chat.model = c.model().map(String::from);
            self.menu.new_effort = c.effort().map(String::from);
        } else {
            self.inherit_task_executor = true;
            self.chosen = None;
            self.new_chat.profile = None;
            self.new_chat.model = None;
            self.menu.new_effort = None;
        }
        self.new_project = Some(p.id.clone());
        // Its own worktree, a branch of its own: parallel tasks of a project do not edit each other's files.
        if !self.pasts.isolate {
            self.pasts.isolate = true;
            self.pasts.by_project = true;
        }
    }

    /// Settings' choice for new chats, read off the thread: the next new
    /// chat starts with it. A project's new chat runs on its tasks role, so
    /// while one is open (or was sent from) the choice waits for the chat
    /// after it — it arrived late and would put Settings' model over the
    /// role's (seen live 2026-10-27: «+» right after the window opened gave
    /// Opus for a Haiku role).
    pub fn settings_chat(&mut self, chat: NewChat) {
        match &mut self.before_choice {
            Some((before, _, _)) => *before = NewChat { cwd: before.cwd.clone(), ..chat },
            None => self.new_chat = NewChat { cwd: self.new_chat.cwd.clone(), ..chat },
        }
    }

    /// Show project `id`'s dispatcher, made now if there is none.
    pub fn open_project_dispatcher(&mut self, id: &str) {
        if self.projects.status_for.as_deref() != Some(id) {
            self.projects.status_for = None;
        }
        self.show_project_dispatcher(id, false);
    }

    /// Project `id`'s dispatcher shown, asked of the service when there is none yet.
    fn show_project_dispatcher(&mut self, id: &str, status: bool) {
        self.projects.close();
        match self.sessions.iter().find(|s| s.role == crate::Role::Dispatcher && s.project.as_deref() == Some(id)) {
            Some(d) => {
                let d = d.id;
                if status {
                    self.project_status_found(id, Some(d));
                } else {
                    self.project_dispatcher_found(d);
                }
            }
            None if status => self.ask(Req::ProjectStatusDispatcher(id.to_string())),
            None => self.ask(Req::ProjectDispatcher(id.to_string())),
        }
    }

    /// The service named (or made) a project's dispatcher: shown, its tasks open.
    pub(crate) fn project_dispatcher_found(&mut self, id: u64) {
        self.sidebar.folds.open(&crate::tree::Fold::Tasks(id));
        self.select(id);
    }

    /// Project `id` as the sidebar's grouping knows it.
    pub fn known_project(&self, id: &str) -> Option<Project> {
        self.projects.known.get(id)
    }

    /// The models the role menus read come with the header's.
    pub fn role_models(&self) -> &ModelMenu {
        &self.menu
    }
}

#[cfg(test)]
mod tests;
