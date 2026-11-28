// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What Settings shows about System Brain's subscriptions: which agent CLIs
//! are installed and signed in, the models each offers, and the ones chosen
//! for new chats, the voice and its tasks, and whether Claude Desktop is
//! there (Settings → Аккаунты). Finding out runs the CLIs, so it happens
//! on a thread and is taken in after dispatch.

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_agent::{
    detect::{self, Catalog, Model, Status},
    effort, providers,
    role_agents::{AgentRef, AgentRole},
    roles, Provider,
};
use nova_shell_ui::RolePick;
use smithay::reexports::calloop::RegistrationToken;
use std::sync::mpsc;

/// The statuses, the catalogs and the versions of the CLIs, and whether Claude Desktop is installed.
type Found = (Vec<Status>, Vec<Catalog>, Vec<Option<String>>, bool);

/// What a model is chosen for in Settings → Помощник and «Роли».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelRole {
    /// New chats.
    Chats,
    /// The voice of NovaOS.
    Voice,
    /// The dispatchers: the system's and each project's; the voice's when
    /// nothing is chosen for them.
    Dispatcher,
    /// The tasks the voice starts.
    Tasks,
    /// A task's subagents.
    Subtasks,
    /// The service model: chats' names and summaries («Итог»).
    Naming,
    /// The quick voice: a live phrase in a voice talk while the dispatcher
    /// thinks («Быстрый голос»).
    Quick,
}

impl ModelRole {
    /// In the order of Settings' rows.
    pub const ALL: [ModelRole; 4] = [ModelRole::Chats, ModelRole::Voice, ModelRole::Dispatcher, ModelRole::Tasks];
    /// In the order of «Роли»' rows.
    pub const EVERY: [ModelRole; 7] =
        [ModelRole::Chats, ModelRole::Voice, ModelRole::Dispatcher, ModelRole::Tasks, ModelRole::Subtasks, ModelRole::Naming, ModelRole::Quick];

    /// The role whose agent it runs on, if it has one to choose.
    pub fn agent(self) -> Option<AgentRole> {
        match self {
            ModelRole::Chats => Some(AgentRole::Chats),
            ModelRole::Voice => Some(AgentRole::Voice),
            ModelRole::Dispatcher => Some(AgentRole::Dispatcher),
            ModelRole::Tasks => Some(AgentRole::Tasks),
            ModelRole::Naming => Some(AgentRole::Naming),
            ModelRole::Quick => Some(AgentRole::Quick),
            ModelRole::Subtasks => None,
        }
    }

    /// Its models of each CLI.
    fn models(self, m: &roles::RoleModels) -> &roles::PerCli {
        match self {
            ModelRole::Chats => &m.chats,
            ModelRole::Voice => &m.voice,
            ModelRole::Dispatcher => &m.dispatcher,
            ModelRole::Tasks => &m.tasks,
            ModelRole::Subtasks => &m.subtasks,
            ModelRole::Naming => &m.naming,
            ModelRole::Quick => &m.quick,
        }
    }

    fn models_mut(self, m: &mut roles::RoleModels) -> &mut roles::PerCli {
        match self {
            ModelRole::Chats => &mut m.chats,
            ModelRole::Voice => &mut m.voice,
            ModelRole::Dispatcher => &mut m.dispatcher,
            ModelRole::Tasks => &mut m.tasks,
            ModelRole::Subtasks => &mut m.subtasks,
            ModelRole::Naming => &mut m.naming,
            ModelRole::Quick => &mut m.quick,
        }
    }

    /// Its efforts of each CLI.
    fn efforts(self, m: &roles::RoleModels) -> Option<&roles::PerCli> {
        let e = &m.efforts;
        match self {
            ModelRole::Chats => Some(&e.chats),
            ModelRole::Voice => Some(&e.voice),
            ModelRole::Dispatcher => Some(&e.dispatcher),
            ModelRole::Tasks => Some(&e.tasks),
            ModelRole::Subtasks => Some(&e.subtasks),
            ModelRole::Naming => Some(&e.naming),
            ModelRole::Quick => Some(&e.quick),
        }
    }

    fn efforts_mut(self, m: &mut roles::RoleModels) -> Option<&mut roles::PerCli> {
        let e = &mut m.efforts;
        match self {
            ModelRole::Chats => Some(&mut e.chats),
            ModelRole::Voice => Some(&mut e.voice),
            ModelRole::Dispatcher => Some(&mut e.dispatcher),
            ModelRole::Tasks => Some(&mut e.tasks),
            ModelRole::Subtasks => Some(&mut e.subtasks),
            ModelRole::Naming => Some(&mut e.naming),
            ModelRole::Quick => Some(&mut e.quick),
        }
    }

    /// A quick model when none is chosen.
    fn quick(self) -> bool {
        matches!(self, ModelRole::Voice | ModelRole::Naming | ModelRole::Quick)
    }

    /// The role it runs as when nothing is chosen for it: the dispatcher
    /// as the voice, as it did before it had a role of its own.
    fn falls_back(self) -> Option<ModelRole> {
        (self == ModelRole::Dispatcher).then_some(ModelRole::Voice)
    }
}

#[derive(Default)]
pub struct Assistants {
    /// In `providers::all` order; empty until the first check ends.
    status: Vec<Status>,
    /// Each CLI's models as it listed them at the last check that it answered.
    models: Vec<Catalog>,
    /// Claude Desktop is installed; `None` until the first check ends.
    desktop: Option<bool>,
    checking: bool,
    rx: Option<mpsc::Receiver<Found>>,
    token: Option<RegistrationToken>,
    /// The Помощник's «Подписки»: every login of each CLI ([`super::subscriptions`]).
    subscriptions: super::subscriptions::Subscriptions,
    /// The models' windows Settings → Контекст shows ([`super::windows`]).
    windows: super::windows::Windows,
    /// The CLIs' login files, followed while a page of sign-ins shows ([`super::logins`]).
    logins: super::logins::Follow,
    /// Whether Telegram is connected, as Аккаунты says it ([`super::telegram`]).
    telegram: super::telegram::Tg,
    /// A check was asked for while one was under way: again after it.
    again: bool,
    /// Each CLI's version as it said it at the last check ([`nova_agent::CliAdapter::version`]).
    versions: Vec<Option<String>>,
}

impl Assistants {
    /// The models' windows Settings → Контекст shows.
    pub fn windows(&self) -> &super::windows::Windows {
        &self.windows
    }

    pub fn windows_mut(&mut self) -> &mut super::windows::Windows {
        &mut self.windows
    }

    pub fn logins_mut(&mut self) -> &mut super::logins::Follow {
        &mut self.logins
    }

    pub fn telegram(&self) -> &super::telegram::Tg {
        &self.telegram
    }

    pub fn telegram_mut(&mut self) -> &mut super::telegram::Tg {
        &mut self.telegram
    }

    /// What `provider`'s CLI said of its sign-in at the last check.
    pub fn status_of(&self, provider: Provider) -> Option<Status> {
        providers::index(provider).and_then(|i| self.status.get(i)).cloned()
    }

    pub fn subscriptions(&self) -> &super::subscriptions::Subscriptions {
        &self.subscriptions
    }

    pub fn subscriptions_mut(&mut self) -> &mut super::subscriptions::Subscriptions {
        &mut self.subscriptions
    }

    /// What `provider`'s CLI said its version is at the last check.
    pub fn version_of(&self, provider: Provider) -> Option<&str> {
        providers::index(provider).and_then(|i| self.versions.get(i)).and_then(|v| v.as_deref())
    }

    pub fn models_of(&self, provider: Provider) -> &[Model] {
        let i = providers::index(provider).unwrap_or(0);
        self.models.get(i).map_or(&[], |c| c.models.as_slice())
    }

    /// The models beyond [`Self::models_of`] that `provider`'s CLI takes:
    /// what its agent's page offers to add.
    pub fn more_of(&self, provider: Provider) -> &[Model] {
        let i = providers::index(provider).unwrap_or(0);
        self.models.get(i).map_or(&[], |c| c.more.as_slice())
    }

    /// `provider`'s CLI (the user's own login of it) as Аккаунты shows it.
    pub fn cli(&self, provider: Provider) -> nova_settings::accounts::Cli {
        use nova_settings::accounts::Cli;
        match providers::index(provider).and_then(|i| self.status.get(i)) {
            None => Cli::Checking,
            Some(s) if s.program.is_none() => Cli::Missing,
            Some(s) if s.error.is_some() => Cli::Silent,
            Some(s) if !s.signed_in => Cli::SignedOut,
            Some(s) => Cli::SignedIn(s.account.clone()),
        }
    }

    /// Claude Desktop is installed; `None` before the first check.
    pub fn desktop(&self) -> Option<bool> {
        self.desktop
    }

    /// Settings' subscription tiles, one per CLI NovaOS knows: name,
    /// status line, ready to use.
    pub fn rows(&self) -> Vec<(&'static str, String, bool)> {
        providers::all()
            .into_iter()
            .enumerate()
            .map(|(i, a)| {
                let status = match self.status.get(i) {
                    None if self.checking => "Проверяю…".to_string(),
                    None => String::new(),
                    Some(s) if s.program.is_none() => "Не установлен".into(),
                    Some(s) if s.error.is_some() => "Не отвечает: проверьте позже".into(),
                    Some(s) if !s.signed_in => a.login_hint().map_or_else(|| "Вход не выполнен".into(), |hint| format!("Вход не выполнен: {hint}")),
                    Some(s) if s.account.is_empty() => "Вход выполнен".into(),
                    Some(s) => s.account.clone(),
                };
                let ready = self.status.get(i).is_some_and(|s| s.signed_in);
                (a.label(), status, ready)
            })
            .collect()
    }
}

impl NovaState {
    /// The CLI of new chats, from Settings.
    pub(crate) fn assistant_provider(&self) -> Provider {
        providers::all().get(self.settings.assistant()).map(|a| a.id()).unwrap_or_default()
    }

    /// Settings' subscription tiles: name, status line, ready to use.
    pub fn assistant_rows(&self) -> Vec<(&'static str, String, bool)> {
        self.assistants.rows()
    }

    /// The agent `role` runs on, as «Роли» chose; `None`: as before.
    pub fn role_agent(&self, role: ModelRole) -> Option<AgentRef> {
        let agents = &self.settings.role_models().agents;
        match role {
            ModelRole::Subtasks => self.role_agent(ModelRole::Tasks),
            // Its own subscription, else the chats' agent.
            ModelRole::Naming => agents.naming.as_ref().map(|r| r.agent.clone()).or_else(|| self.role_agent(ModelRole::Chats)),
            r => r.agent().and_then(|a| agents.of(a)).map(|r| r.agent.clone()),
        }
    }

    /// The CLI `role` runs on: its agent's, else the CLI of new chats (the
    /// tasks and the dispatcher run where the voice does).
    pub fn role_provider(&self, role: ModelRole) -> Provider {
        match (self.role_agent(role), role) {
            (Some(a), _) => a.provider,
            (None, ModelRole::Tasks | ModelRole::Subtasks | ModelRole::Dispatcher) => self.role_provider(ModelRole::Voice),
            // Haiku of Claude Code's main login, as the service runs it.
            (None, ModelRole::Quick) => Provider::CLAUDE,
            (None, _) => self.assistant_provider(),
        }
    }

    /// Models Settings offers for `role` on its CLI, the role's default
    /// first (`None`), and which one is chosen. A chosen model the CLI did
    /// not list (yet) is still shown.
    pub fn assistant_models(&self, role: ModelRole) -> (Vec<(Option<String>, String)>, usize) {
        let provider = self.role_provider(role);
        let chosen = self.role_model(role, provider);
        let default = match role {
            _ if role.falls_back().is_some() => "Как у голоса",
            _ if role.quick() => "Быстрая",
            _ => "По умолчанию",
        };
        let mut list = vec![(None, default.to_string())];
        let shown = self.settings.role_models().models.shown(provider, self.assistants.models_of(provider));
        list.extend(shown.into_iter().map(|m| (Some(m.id), m.label)));
        if let Some(c) = &chosen {
            if !list.iter().any(|(id, _)| id.as_ref() == Some(c)) {
                list.push((Some(c.clone()), c.clone()));
            }
        }
        let selected = list.iter().position(|(id, _)| *id == chosen).unwrap_or(0);
        (list, selected)
    }

    /// Efforts Settings offers for `role`: the CLI's own first (`None`),
    /// then those the role's model takes, and which one is chosen.
    pub fn assistant_efforts(&self, role: ModelRole) -> (Vec<(Option<String>, String)>, usize) {
        let provider = self.role_provider(role);
        let default = if role.falls_back().is_some() { "Как у голоса" } else { "По умолчанию" };
        let mut list = vec![(None, default.to_string())];
        let Some(efforts) = role.efforts(self.settings.role_models()) else { return (list, 0) };
        let chosen = efforts.get(provider).map(String::from);
        list.extend(self.efforts_taken(role, provider).into_iter().map(|e| (Some(e.clone()), effort::label(&e))));
        let selected = list.iter().position(|(id, _)| *id == chosen).unwrap_or(0);
        (list, selected)
    }

    /// Choose item `i` of `role`'s models or efforts. A new model that does
    /// not take the effort chosen drops it back to the CLI's own.
    pub fn set_assistant_choice(&mut self, role: ModelRole, pick: RolePick, i: usize) {
        let provider = self.role_provider(role);
        let list = match pick {
            RolePick::Model => self.assistant_models(role).0,
            RolePick::Effort => self.assistant_efforts(role).0,
            RolePick::Agent | RolePick::Fallback => return,
        };
        let Some((id, _)) = list.into_iter().nth(i) else { return };
        if pick == RolePick::Model {
            role.models_mut(self.settings.role_models_mut()).set(provider, id);
            let taken = self.efforts_taken(role, provider);
            if let Some(efforts) = role.efforts_mut(self.settings.role_models_mut()) {
                if efforts.get(provider).is_some_and(|e| !taken.iter().any(|t| t == e)) {
                    efforts.set(provider, None);
                }
            }
        } else if let Some(efforts) = role.efforts_mut(self.settings.role_models_mut()) {
            efforts.set(provider, id);
        }
        self.settings.save();
    }

    fn role_model(&self, role: ModelRole, provider: Provider) -> Option<String> {
        role.models(self.settings.role_models()).get(provider).map(String::from)
    }

    /// The efforts `role`'s model takes (a quick role without a choice
    /// runs its fast model; the dispatcher without one the voice's).
    fn efforts_taken(&self, role: ModelRole, provider: Provider) -> Vec<String> {
        if let Some(like) = role.falls_back().filter(|_| self.role_model(role, provider).is_none()) {
            return self.efforts_taken(like, provider);
        }
        let model = self.role_model(role, provider).or_else(|| roles::fast_model(provider).filter(|_| role.quick()).map(String::from));
        effort::for_model(provider, self.assistants.models_of(provider), model.as_deref())
    }

    /// Look at the agent CLIs again (Settings opened, after a sign-in).
    pub fn check_assistants(&mut self) {
        // A sign-in made while a check runs may come after the CLI answered it.
        if self.assistants.checking {
            self.assistants.again = true;
            return;
        }
        let (wake, token) = self.loop_waker("assistants");
        let (tx, rx) = mpsc::channel();
        let spawned = nova_panic::spawn("nova-assistants", move || {
            let status = detect::all();
            let models = providers::all().into_iter().map(|a| a.catalog()).collect();
            let versions = providers::all().into_iter().map(|a| detect::find(a.id()).and_then(|program| a.version(&program))).collect();
            let _ = tx.send((status, models, versions, detect::claude_desktop()));
            wake();
        });
        if spawned.is_err() {
            if let Some(token) = token {
                self.loop_handle.remove(token);
            }
            return;
        }
        self.assistants.checking = true;
        self.assistants.rx = Some(rx);
        self.assistants.token = token;
    }

    pub fn assistants_tick(&mut self) {
        let Some(rx) = &self.assistants.rx else { return };
        let found = match rx.try_recv() {
            Ok(found) => Some(found),
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        let a = &mut self.assistants;
        if let Some((status, models, versions, desktop)) = found {
            a.desktop = Some(desktop);
            a.versions = versions;
            // Keep models found before when a CLI did not answer this time.
            for (i, m) in models.into_iter().enumerate() {
                if !m.models.is_empty() || a.models.get(i).is_none() {
                    if i < a.models.len() {
                        a.models[i] = m;
                    } else {
                        a.models.push(m);
                    }
                }
            }
            a.status = status;
        }
        a.checking = false;
        a.rx = None;
        if let Some(token) = a.token.take() {
            self.loop_handle.remove(token);
        }
        if std::mem::take(&mut self.assistants.again) {
            self.check_assistants();
        }
        self.frame.redraw(Redraw::Agents);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::{providers::Launch, CliAdapter, Config};

    /// A CLI of a test's own: Settings knows it from its adapter alone.
    struct Third;
    impl CliAdapter for Third {
        fn id(&self) -> Provider {
            Provider::new("third-settings")
        }
        fn label(&self) -> &'static str {
            "Третий"
        }
        fn program(&self) -> &'static str {
            "third"
        }
        fn launch(&self, _: &Config) -> Launch {
            unreachable!("Settings starts no session")
        }
        fn login_hint(&self) -> Option<&'static str> {
            Some("third login")
        }
    }

    /// The user asked for the dispatcher's model in «Роли» like the other
    /// roles': its row writes the dispatcher's own choice, never the voice's.
    #[test]
    fn the_dispatchers_row_keeps_its_own_choice_and_falls_back_to_the_voice() {
        let r = ModelRole::Dispatcher;
        assert!(ModelRole::EVERY.contains(&r) && ModelRole::ALL.contains(&r), "in «Роли» and in Settings' «Модели»");
        assert_eq!((r.agent(), r.falls_back()), (Some(AgentRole::Dispatcher), Some(ModelRole::Voice)));
        let mut m = roles::RoleModels::default();
        r.models_mut(&mut m).set(Provider::CLAUDE, Some("opus".into()));
        r.efforts_mut(&mut m).unwrap().set(Provider::CLAUDE, Some("high".into()));
        assert_eq!((m.dispatcher.get(Provider::CLAUDE), m.efforts.dispatcher.get(Provider::CLAUDE)), (Some("opus"), Some("high")));
        assert_eq!((m.voice.get(Provider::CLAUDE), m.efforts.voice.get(Provider::CLAUDE)), (None, None), "the voice's untouched");
        assert_eq!(ModelRole::Voice.falls_back(), None);
    }

    #[test]
    fn every_known_cli_has_a_tile_with_its_own_sign_in_hint() {
        let third = providers::register(Box::new(Third)).unwrap();
        let place = providers::index(third).unwrap();
        let status = providers::all().into_iter().map(|p| Status { provider: p.id(), program: Some("/bin/x".into()), signed_in: false, account: String::new(), error: None }).collect();
        let a = Assistants { status, ..Default::default() };
        let rows = a.rows();
        assert_eq!(rows[place], ("Третий", "Вход не выполнен: third login".to_string(), false));
        assert_eq!(rows[0].1, "Вход не выполнен: claude auth login");
        assert!(a.models_of(third).is_empty(), "nothing listed yet");
    }
}
