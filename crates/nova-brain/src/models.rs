// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The menus of the composer's chips, as Claude Code's: which model the
//! shown chat runs (with its effort in a flyout), how freely it acts, and the
//! folder of a new chat (recent ones), and what «+» adds to the draft. The models are the CLI's own (`nova_agent::detect::models`),
//! read on a short thread (the CLI starts itself to list them) when the
//! menu opens for it, again once the list is [`FRESH`] old: the one read
//! before stays shown meanwhile. A choice goes to the shown session
//! (`configure`: from the agent's next start) or, before the first
//! message, to the new chat.

use crate::{io::Req, Autonomy, BrainApp, Provider, Waker};
pub use nova_agent::detect::Model;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc,
    },
};

/// How long a CLI's list is shown without asking it again. New models come
/// over weeks, not minutes; the menu opens many times while choosing, and
/// each read starts the CLI (Codex's `app-server` for seconds). A window
/// left open for days still sees a new model the next time its menu opens.
const FRESH: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// Reads the models of a CLI (tests give a stand-in).
pub type Loader = Arc<dyn Fn(Provider) -> Vec<Model> + Send + Sync>;
/// A CLI's models, read.
type Read = (Provider, Vec<Model>);

/// Which chip's menu is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Chip {
    /// The model, with the effort a flyout of it ([`Flyout::Effort`]).
    #[default]
    Model,
    /// The permission modes.
    Mode,
    /// A new chat's folder: recent ones and the chooser.
    Folder,
    /// The composer's «+»: files to attach, the `/` and `@` lists.
    Add,
    /// A new chat's «Повторять»: it starts as a task of the dispatcher
    /// that repeats ([`crate::repeat`]).
    Repeat,
    /// «Кто делает»: the subscription or an LLM profile ([`crate::who`]).
    Who,
    /// How full the chat's context is, and «Сжать сейчас» ([`crate::context`]).
    Context,
    /// The subscription's limits, every window, and «Обновить» ([`crate::limits`]).
    Limit,
}

/// A flyout of a chip's menu: a row of the menu that opens a menu of its
/// own beside it («Усилие ›»). The window opens and closes it the same way
/// for each; what it lists is the shell's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flyout {
    /// The model menu's efforts.
    Effort,
}

pub struct ModelMenu {
    /// A chip's menu is open: [`ModelMenu::chip`]'s.
    pub open: bool,
    pub chip: Chip,
    /// The open menu's flyout, if one is open.
    pub flyout: Option<Flyout>,
    /// The lit row of the open menu and of its flyout, by their order among
    /// the rows to pick (the pointer's or the arrows' choice).
    pub row: Option<usize>,
    pub sub_row: Option<usize>,
    /// The effort of the next new chat (`None`: Settings' for chats).
    pub new_effort: Option<String>,
    /// The agents a new chat can run on («Агент ›», [`crate::agents`]).
    pub agents: crate::agents::Agents,
    /// The other computers a new chat can run on (the folder menu's
    /// «Компьютер», [`crate::remote`]).
    pub hosts: crate::remote::Hosts,
    /// Each CLI's models as the menus offer them ([`Self::set_prefs`]);
    /// `None` while they are being read.
    lists: HashMap<Provider, Option<Vec<Model>>>,
    /// …and as the CLI listed them.
    raw: HashMap<Provider, Vec<Model>>,
    /// When each CLI last listed models ([`FRESH`]).
    read_at: HashMap<Provider, std::time::Instant>,
    /// The CLIs being asked now.
    reading: HashSet<Provider>,
    /// The agents' pages' hidden and own models.
    prefs: nova_agent::model_prefs::ModelPrefs,
    /// Settings' effort of each role («Роли»).
    pub(crate) settings: nova_agent::roles::RoleModels,
    done: (Sender<Read>, Receiver<Read>),
    loader: Loader,
}

impl Default for ModelMenu {
    fn default() -> Self {
        Self {
            open: false, chip: Chip::Model, flyout: None, row: None, sub_row: None, new_effort: None, agents: Default::default(), hosts: Default::default(),
            lists: HashMap::new(), raw: HashMap::new(), read_at: HashMap::new(), reading: HashSet::new(),
            prefs: Default::default(), settings: Default::default(), done: mpsc::channel(),
            loader: Arc::new(nova_agent::detect::models),
        }
    }
}

impl ModelMenu {
    /// Read models with `loader` from now on.
    pub fn set_loader(&mut self, loader: Loader) {
        self.loader = loader;
        self.lists.clear();
        self.read_at.clear();
    }

    /// [`Self::set_prefs`] from the settings file's text.
    pub fn read_prefs(&mut self, settings: &str) {
        let models = nova_agent::roles::RoleModels::parse(settings);
        self.set_prefs(models.models.clone());
        self.settings = models;
    }

    /// The agents' pages changed what the menus offer: hidden models go,
    /// the user's own come.
    pub fn set_prefs(&mut self, prefs: nova_agent::model_prefs::ModelPrefs) {
        if prefs == self.prefs {
            return;
        }
        self.prefs = prefs;
        for (provider, raw) in &self.raw {
            self.lists.insert(*provider, Some(self.prefs.shown(*provider, raw)));
        }
    }

    /// The models of `provider`'s CLI; `None` while they are being read.
    pub fn models(&self, provider: Provider) -> Option<&[Model]> {
        self.lists.get(&provider).and_then(|l| l.as_deref())
    }

    /// Read `provider`'s models unless they are on their way or were read
    /// less than [`FRESH`] ago; the ones read before stay meanwhile.
    pub(crate) fn load(&mut self, provider: Provider, wake: &Waker) {
        let fresh = self.read_at.get(&provider).is_some_and(|at| at.elapsed() < FRESH);
        if fresh || self.reading.contains(&provider) {
            return;
        }
        self.lists.entry(provider).or_insert(None);
        self.reading.insert(provider);
        let (tx, loader, wake) = (self.done.0.clone(), self.loader.clone(), wake.clone());
        let spawned = nova_jobs::spawn("nova-brain-models", wake, move || {
            let _ = tx.send((provider, loader(provider)));
        });
        if let Err(err) = spawned {
            tracing::error!(%err, "cannot read the models");
            self.reading.remove(&provider);
            self.lists.entry(provider).or_insert(None).get_or_insert_with(Vec::new);
        }
    }

    /// Take in the lists read since. True when one came.
    pub(crate) fn take(&mut self) -> bool {
        let mut got = false;
        while let Ok((provider, models)) = self.done.1.try_recv() {
            self.reading.remove(&provider);
            got = true;
            // A CLI that did not answer this time keeps what it listed before.
            if models.is_empty() && self.raw.get(&provider).is_some_and(|r| !r.is_empty()) {
                continue;
            }
            if !models.is_empty() {
                self.read_at.insert(provider, std::time::Instant::now());
            }
            self.lists.insert(provider, Some(self.prefs.shown(provider, &models)));
            self.raw.insert(provider, models);
        }
        got | self.agents.take() | self.hosts.take()
    }
}

impl BrainApp {
    /// The CLI of the shown chat (or of the next new one).
    pub fn menu_provider(&self) -> Provider {
        self.who_now().0
    }

    /// The model the shown chat asks for (`None`: the CLI's default).
    pub fn chosen_model(&self) -> Option<String> {
        match self.current_info() {
            Some(s) => s.model.clone().filter(|m| !m.is_empty()),
            None => self.chat().model,
        }
    }

    /// What the shown chat's project role chose for it, when the chat has
    /// no choice of its own: the role and its agent, as the service starts
    /// it ([`nova_agent::projects::Role::of_session`]). The menu says it
    /// instead of «По умолчанию» (seen live 2026-10-27: a task on its
    /// role's GPT-6-Luna showed «По умолчанию»).
    pub fn role_choice(&self) -> Option<(nova_agent::projects::Role, nova_agent::projects::AgentChoice)> {
        let s = self.current_info()?;
        if s.role == crate::Role::Companion { return None }
        let role = nova_agent::projects::Role::of_session(s.role, s.parent).unwrap_or(nova_agent::projects::Role::Tasks);
        let project = self.known_project(s.project.as_deref()?)?;
        project.roles.on(role, s.provider).cloned().map(|c| (role, c))
    }

    /// The shown chat's own effort (`None`: Settings' for chats).
    pub fn chosen_effort(&self) -> Option<String> {
        match self.current_info() {
            Some(s) => s.effort.clone(),
            None => self.menu.new_effort.clone(),
        }
    }

    /// The effort Settings give the shown chat when neither it nor its
    /// project role has one, as `nova-agentd` picks it: «Роли»' for chats
    /// (for a task, tasks'), else its model's own from its agent's page.
    /// `None`: the CLI's own.
    pub fn settings_effort(&self) -> Option<String> {
        let provider = self.who_now().0;
        if self.on_profile() { return None }
        let info = self.current_info();
        let role = info.map_or(crate::Role::Chat, |s| s.role);
        self.menu.settings.session_effort(provider, role, self.is_task_model(), self.effective_model().as_deref()).map(String::from)
    }

    /// What the CLI will be asked to run, with the same defaults as the service.
    pub fn effective_model(&self) -> Option<String> {
        if let (provider, Some(name)) = self.who_now() {
            return self.profiles.list.iter().find(|p| p.kind.provider() == provider && p.named(&name)).and_then(|p| p.model.clone());
        }
        self.chosen_model().or_else(|| self.role_choice().and_then(|(_, c)| c.model().map(String::from))).or_else(|| self.effective_default_model())
    }

    fn is_task_model(&self) -> bool {
        self.current_info().map_or(self.new_project.is_some(), |s| s.parent.is_some() || s.project.is_some())
    }

    pub fn effective_default_model(&self) -> Option<String> {
        let info = self.current_info();
        let role = info.map_or(crate::Role::Chat, |s| s.role);
        self.menu.settings.session_model(self.menu_provider(), role, self.is_task_model(), info.is_some_and(|s| s.voice_of.is_some()))
            .map(String::from)
    }

    /// The efforts the shown chat's model takes, least first
    /// ([`nova_agent::effort`]).
    pub fn menu_efforts(&self) -> Vec<String> {
        let provider = self.menu_provider();
        nova_agent::effort::for_model(provider, self.menu.models(provider).unwrap_or_default(), self.effective_model().as_deref())
    }

    /// Think with `effort` in the shown chat (`None`: Settings' for chats),
    /// from the agent's next start.
    pub fn pick_effort(&mut self, effort: Option<String>) {
        self.menu.open = false;
        match self.current {
            Some(id) => {
                if let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) {
                    s.effort = effort.clone();
                }
                self.ask(Req::Effort { id, effort });
            }
            None => self.menu.new_effort = effort,
        }
    }

    pub fn chosen_autonomy(&self) -> Autonomy {
        self.current_info().map_or(self.new_chat.autonomy, |s| s.autonomy)
    }

    /// Open or close the model chip's menu; opening reads the models the
    /// first time.
    pub fn toggle_menu(&mut self) {
        self.toggle_chip(Chip::Model);
    }

    /// Open `chip`'s menu, or close it when it is the one open; another
    /// chip's menu gives way, as Claude Code's.
    pub fn toggle_chip(&mut self, chip: Chip) {
        let open = !(self.menu.open && self.menu.chip == chip);
        self.menu.open = open;
        self.menu.chip = chip;
        self.menu.flyout = None;
        self.menu.row = None;
        self.menu.sub_row = None;
        if open && matches!(chip, Chip::Model | Chip::Who) {
            self.run(crate::profiles::Job::List);
        }
        if open && chip == Chip::Model {
            let provider = self.menu_provider();
            self.menu.load(provider, &self.wake);
            if self.can_pick_agent() {
                self.menu.agents.ask(&self.wake);
            }
        }
        if open && chip == Chip::Limit {
            self.refresh_limits();
        }
        if open && chip == Chip::Folder {
            self.menu.hosts.ask(&self.wake);
            if let Some(r) = crate::remote::of(&self.new_chat.cwd) {
                self.menu.hosts.ask_projects(r.host, &self.wake);
            }
        }
        if open && chip == Chip::Who {
            self.menu.agents.ask(&self.wake);
            // How the user's own servers are doing, once: the menu says so.
            let names: Vec<String> = self.profiles.list.iter().filter(|p| !self.profiles.looks.contains_key(&p.name)).map(|p| p.name.clone()).collect();
            if !names.is_empty() {
                for name in &names {
                    self.profiles.looks.entry(name.clone()).or_default().health = crate::profiles::Health::Checking;
                }
                self.run(crate::profiles::Job::Look(names));
            }
        }
    }

    /// Open `flyout` of the open menu, as a press or a rest on its row
    /// does: it stays open when it is (a second press does not close it,
    /// as macOS's and Claude Code's); another flyout gives way.
    pub fn open_flyout(&mut self, flyout: Flyout) {
        if self.menu.flyout != Some(flyout) {
            self.menu.flyout = Some(flyout);
            self.menu.sub_row = None;
        }
    }

    /// Close the open menu's flyout: whether one was open.
    pub fn close_flyout(&mut self) -> bool {
        self.menu.sub_row = None;
        self.menu.flyout.take().is_some()
    }

    /// Folders new chats ran in, the latest first, each once: the folder
    /// menu's «Недавние», as Claude Code's.
    pub fn recent_folders(&self) -> Vec<String> {
        let mut by: Vec<_> = self.sessions.iter().map(|s| (s.updated, s.cwd.as_str())).collect();
        by.sort_by_key(|s| std::cmp::Reverse(s.0));
        let mut out: Vec<String> = Vec::new();
        for (_, cwd) in by {
            if !cwd.is_empty() && !out.iter().any(|c| c == cwd) {
                out.push(cwd.to_string());
            }
        }
        out
    }

    /// Run the next new chat on `host` (`None`: this computer): in the
    /// latest folder a chat ran in there, else its home.
    pub fn pick_host(&mut self, host: Option<&str>) {
        if self.current.is_some() {
            return;
        }
        // A computer chosen: not the cloud ([`crate::cloud`]).
        self.cloud.next = false;
        let on = |f: &str| crate::remote::of(f).map(|r| r.host) == host;
        if on(&self.new_chat.cwd) {
            return;
        }
        let home = || match host {
            Some(h) => crate::remote::folder(h, "~"),
            None => std::env::var("HOME").unwrap_or_default(),
        };
        self.new_chat.cwd = self.recent_folders().into_iter().find(|f| on(f)).unwrap_or_else(home);
        if let Some(h) = host {
            self.menu.hosts.ask_projects(h, &self.wake);
        }
    }

    /// Run the next new chat in `folder`.
    pub fn pick_folder(&mut self, folder: String) {
        self.menu.open = false;
        // An open chat moves there ([`crate::gone`]).
        if self.current.is_some() {
            return self.move_chat(folder);
        }
        // In a project's folder the chat is the project's ([`crate::aim`]).
        self.aim_new(crate::aim::Place::Folder(folder));
    }

    /// Run the shown chat on `model` (`None`: the CLI's default).
    pub fn pick_model(&mut self, model: Option<String>) {
        self.menu.open = false;
        match self.current {
            Some(id) => {
                // Shown at once; the agent takes it at its next start.
                if let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) {
                    s.model = model.clone();
                }
                self.model = model.clone().unwrap_or_default();
                self.ask(Req::Configure { id, model: Some(model.unwrap_or_default()), autonomy: None });
            }
            None => self.new_chat.model = model,
        }
    }

    /// The shown chat runs on an LLM profile: its model is the profile's.
    pub fn on_profile(&self) -> bool {
        self.who_now().1.is_some()
    }

    /// Let the shown chat act on its own or ask first.
    pub fn pick_autonomy(&mut self, autonomy: Autonomy) {
        self.menu.open = false;
        match self.current {
            Some(id) => {
                if let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) {
                    s.autonomy = autonomy;
                }
                self.ask(Req::Configure { id, model: None, autonomy: Some(autonomy) });
            }
            None => self.new_chat.autonomy = autonomy,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Autonomy, BrainApp, NewChat, Provider};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    fn app() -> BrainApp {
        let chat = NewChat { provider: Provider::CODEX, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        BrainApp::new("/nonexistent/nova-brain-models.sock".into(), chat, Arc::new(|| {}))
    }

    #[test]
    fn a_stale_list_is_read_again_and_shown_until_the_new_one_comes() {
        let mut a = app();
        let reads = Arc::new(AtomicUsize::new(0));
        let counted = reads.clone();
        a.menu.set_loader(Arc::new(move |_| {
            let n = counted.fetch_add(1, Ordering::SeqCst);
            // The first read lists one; the second, none (the CLI did not
            // answer); the third, a new model.
            let ids: &[&str] = [&["a"][..], &[], &["a", "b"]][n.min(2)];
            ids.iter().map(|id| super::Model { id: id.to_string(), ..Default::default() }).collect()
        }));
        let ids = |a: &BrainApp| a.menu.models(Provider::CODEX).map(|m| m.iter().map(|m| m.id.clone()).collect::<Vec<_>>());
        a.toggle_menu();
        a.rest();
        assert_eq!(ids(&a), Some(vec!["a".to_string()]));
        let stale = |a: &mut BrainApp| *a.menu.read_at.get_mut(&Provider::CODEX).unwrap() -= super::FRESH;
        stale(&mut a);
        a.toggle_menu();
        a.toggle_menu();
        assert_eq!(ids(&a), Some(vec!["a".to_string()]), "the old list while the new one is read");
        a.rest();
        assert_eq!((reads.load(Ordering::SeqCst), ids(&a)), (2, Some(vec!["a".to_string()])), "no answer: the old list stays");
        a.toggle_menu();
        a.toggle_menu();
        a.rest();
        assert_eq!((reads.load(Ordering::SeqCst), ids(&a)), (3, Some(vec!["a".to_string(), "b".to_string()])), "asked again at once, the new model in");
        a.toggle_menu();
        a.toggle_menu();
        a.rest();
        assert_eq!(reads.load(Ordering::SeqCst), 3, "fresh: not asked again");
    }

    #[test]
    fn models_are_read_once_when_the_menu_opens_and_a_choice_goes_to_the_new_chat() {
        let mut a = app();
        let reads = Arc::new(AtomicUsize::new(0));
        let counted = reads.clone();
        a.menu.set_loader(Arc::new(move |p| {
            counted.fetch_add(1, Ordering::SeqCst);
            vec![super::Model { id: format!("{}-1", p.program()), label: "Первая".into(), ..Default::default() }]
        }));
        assert_eq!(reads.load(Ordering::SeqCst), 0, "nothing is read before the menu opens");
        a.toggle_menu();
        assert!(a.menu.open && a.menu.models(Provider::CODEX).is_none(), "being read");
        a.rest();
        assert_eq!(a.menu.models(Provider::CODEX).map(|m| m[0].id.as_str()), Some("codex-1"));
        a.toggle_menu();
        a.toggle_menu();
        assert_eq!(reads.load(Ordering::SeqCst), 1, "read once while fresh");
        a.pick_model(Some("codex-1".into()));
        a.pick_autonomy(Autonomy::Auto);
        assert!(!a.menu.open);
        assert_eq!((a.chat().model.as_deref(), a.chosen_autonomy()), (Some("codex-1"), Autonomy::Auto));
    }

    #[test]
    fn a_choice_for_a_session_shows_at_once() {
        use crate::{SessionInfo, State};
        let mut a = app();
        a.sessions.push(SessionInfo { goal: None, talk: false, remote: None, account: None, id: 4, provider: Provider::CLAUDE, cwd: "/".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: String::new(), state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Default::default(), parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false });
        a.current = Some(4);
        assert_eq!((a.menu_provider(), a.chosen_model()), (Provider::CLAUDE, None));
        a.pick_model(Some("sonnet".into()));
        a.pick_autonomy(Autonomy::Auto);
        assert_eq!((a.chosen_model().as_deref(), a.chosen_autonomy(), a.model.as_str()), (Some("sonnet"), Autonomy::Auto, "sonnet"));
        a.pick_model(None);
        assert_eq!(a.chosen_model(), None, "the CLI's default again");
    }

    #[test]
    fn one_chip_menu_is_open_at_a_time() {
        use super::Chip;
        let mut a = app();
        a.toggle_chip(Chip::Mode);
        assert!(a.menu.open && a.menu.chip == Chip::Mode);
        a.toggle_menu();
        assert!(a.menu.open && a.menu.chip == Chip::Model, "the model's takes the mode's place");
        a.open_flyout(super::Flyout::Effort);
        a.menu.sub_row = Some(1);
        a.open_flyout(super::Flyout::Effort);
        assert_eq!((a.menu.flyout, a.menu.sub_row), (Some(super::Flyout::Effort), Some(1)), "opening the open one keeps it as it is");
        a.toggle_chip(Chip::Folder);
        assert!(a.menu.chip == Chip::Folder && a.menu.flyout.is_none() && a.menu.row.is_none(), "the flyout goes with its menu");
        a.open_flyout(super::Flyout::Effort);
        assert!(a.close_flyout() && !a.close_flyout(), "closed once");
        a.toggle_chip(Chip::Folder);
        assert!(!a.menu.open, "its own chip closes it");
    }

    #[test]
    fn recent_folders_are_the_latest_first_each_once() {
        use crate::{SessionInfo, State};
        let mut a = app();
        let s = |id, cwd: &str, updated| SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: Provider::CLAUDE, cwd: cwd.into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: String::new(), state: State::Idle, agent_session: None, created: 0, updated, plan: None, role: Default::default(), parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false };
        a.sessions = vec![s(1, "/a", 10), s(2, "/b", 30), s(3, "/a", 20), s(4, "", 40)];
        assert_eq!(a.recent_folders(), ["/b", "/a"]);
        a.toggle_chip(super::Chip::Folder);
        a.pick_folder("/b".into());
        assert_eq!((a.new_chat.cwd.as_str(), a.menu.open), ("/b", false));
        a.sessions.push(s(5, "ssh://bs/~/projects/NovaOS", 5));
        // Listed already: no ssh from a test.
        a.menu.hosts.set_projects("bs", vec![]);
        a.menu.hosts.set_projects("mac", vec![]);
        a.pick_host(Some("bs"));
        assert_eq!(a.new_chat.cwd, "ssh://bs/~/projects/NovaOS", "the host's latest folder");
        a.pick_host(Some("mac"));
        assert_eq!(a.new_chat.cwd, "ssh://mac/~", "else its home");
        a.pick_host(None);
        assert_eq!(a.new_chat.cwd, "/b", "and back here");
    }
}
