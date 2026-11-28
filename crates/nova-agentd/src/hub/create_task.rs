// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Resolve the choices in a dispatcher's new task before creating its session.

use super::{pick::Place, Hub};
use nova_agent::{
    role_agents::{AgentRef, AgentRole},
    wire::{Message, Role, TaskAgent, TaskLogin},
    Autonomy, Provider,
};
use std::sync::mpsc::Sender;

impl Hub {
    pub(super) fn create_on(&mut self, req: nova_agent::wire::ChatOn, reply: &Sender<Message>) -> Result<Option<Message>, String> {
        let nova_agent::wire::ChatOn { provider, cwd, autonomy, model, profile, login, parent, project, inherit_tasks } = req;
        let project = project.map(|id| self.project(&id)).transpose()?;
        let place = if inherit_tasks {
            let project = project.as_ref().ok_or("a project is required to inherit its task executor")?;
            if let Some(choice) = &project.roles.tasks {
                let login = choice.account().map(TaskLogin::Account);
                self.chosen_place(choice.provider, choice.profile().map(String::from), login, model)?
            } else {
                let agents = (self.models)().agents;
                let cli = agents.tasks.as_ref().map_or(provider, |r| r.agent.provider);
                let place = self.place(Some(AgentRole::Tasks), cli, None, model);
                self.check_task_login(place.provider, place.account, place.profile.as_deref())?;
                place
            }
        } else {
            self.chosen_place(provider, profile, login, model)?
        };
        let id = self.create_at(place, &cwd, autonomy, Role::Chat, parent)?;
        self.join_project(id, project);
        Ok(self.task_tree(id, parent, reply))
    }

    pub(super) fn chosen_place(
        &self, provider: Provider, profile: Option<String>, login: Option<TaskLogin>, model: Option<String>,
    ) -> Result<Place, String> {
        if let Some(name) = &profile {
            if login.is_some() || self.routines.cli(name) != Some(provider) {
                return Err(format!("model server «{name}» is unavailable on {}", provider.label()));
            }
            return Ok(Place { provider, profile, model: None, account: None });
        }
        let account = match login {
            Some(TaskLogin::Account(id)) => Some(id),
            Some(TaskLogin::Own) => None,
            _ => self.main_login(provider),
        };
        self.check_task_login(provider, account, None)?;
        Ok(Place { provider, profile: None, model, account })
    }

    pub(super) fn create_task(
        &mut self, parent: u64, cwd: &str, autonomy: Autonomy, agent: TaskAgent, reply: &Sender<Message>,
    ) -> Result<Option<Message>, String> {
        let dispatcher = self.sessions.get(&parent).filter(|s| s.info.role == Role::Dispatcher)
            .ok_or_else(|| format!("session {parent} is no dispatcher"))?;
        let project = dispatcher.project.clone();
        let choice = project.as_ref().and_then(|p| p.roles.tasks.as_ref());
        let TaskAgent { provider, profile, login, model } = agent;
        let profile = profile.filter(|p| !p.trim().is_empty());
        if login.is_some() && profile.is_some() {
            return Err("choose a subscription or a model server".into());
        }
        let provider = match login {
            Some(TaskLogin::Account(id)) => {
                let account = self.logins.get(id)?.ok_or_else(|| format!("no subscription #{id}"))?;
                if provider.is_some_and(|p| p != account.provider) {
                    return Err(format!("subscription #{id} belongs to {}", account.provider.label()));
                }
                Some(account.provider)
            }
            _ => provider,
        };
        if let Some(name) = profile.as_deref().filter(|_| project.is_some()) {
            let profile = nova_agent::profiles::Profiles::user().get(name).ok().flatten();
            let same = |saved: &str| saved == name || profile.as_ref().is_some_and(|p| p.named(saved));
            let assigned = choice.and_then(|c| c.profile()).is_some_and(same);
            let settings = choice.is_none() && (self.models)().agents.tasks
                .is_some_and(|r| r.pick(|a| self.works(a)).profile.as_deref().is_some_and(same));
            if !assigned && !settings && !self.user_asked_for(parent, name) {
                return Err(format!("model server «{name}» was not selected for this project's tasks"));
            }
        }
        let place = if let Some(profile) = profile {
            let cli = self.routines.cli(&profile).ok_or_else(|| format!("no model server «{profile}»"))?;
            if provider.is_some_and(|p| p != cli) {
                return Err(format!("model server «{profile}» runs on {}", cli.label()));
            }
            Place { provider: cli, profile: Some(profile), model, account: None }
        } else if let Some(choice) = choice.filter(|c| provider.is_none_or(|p| p == c.provider)) {
            let profile = if login.is_none() { choice.profile().map(String::from) } else { None };
            let place = self.place(None, choice.provider, profile, model);
            if login.is_none() { self.on_role_login(place, Some(choice)) } else { place }
        } else if choice.is_none() && login.is_none() {
            let inherited = dispatcher.info.profile.clone().filter(|_| project.is_none() && provider.is_none_or(|p| p == dispatcher.info.provider));
            let cli = provider.unwrap_or(dispatcher.info.provider);
            if let Some(cli) = provider {
                // A Settings fallback may change CLI only when it was left open.
                let agents = (self.models)().agents;
                let on = agents.tasks.as_ref().map(|r| r.pick(|a| a.provider == cli && self.works(a)))
                    .filter(|a| a.provider == cli && (inherited.is_none() || inherited == a.profile));
                match on {
                    Some(a) => Place { provider: cli, profile: a.profile.clone(), model, account: a.account },
                    None => self.place(None, cli, inherited, model),
                }
            } else {
                let desired = (self.models)().agents.tasks.map(|r| r.agent.provider);
                let (cli, inherited) = desired.map_or((cli, inherited), |p| (p, None));
                let mut place = self.place(Some(AgentRole::Tasks), cli, inherited, None);
                place.model = model;
                place
            }
        } else {
            self.place(None, provider.unwrap_or(dispatcher.info.provider), None, model)
        };
        let mut place = place;
        match login {
            Some(TaskLogin::Own) => place.account = None,
            Some(TaskLogin::Account(id)) => place.account = Some(id),
            Some(TaskLogin::Main) | None => {}
        }
        self.check_task_login(place.provider, place.account, place.profile.as_deref())?;
        let id = self.create_at(place, cwd, autonomy, Role::Chat, Some(parent))?;

        self.join_project(id, project);
        Ok(self.task_tree(id, Some(parent), reply))
    }

    fn check_task_login(&self, provider: Provider, account: Option<u32>, profile: Option<&str>) -> Result<(), String> {
        if profile.is_some() || self.works(&AgentRef::login(provider, account)) {
            return Ok(());
        }
        let login = account.map_or_else(|| "the CLI's own login".into(), |id| format!("subscription #{id}"));
        if self.login_exhausted(provider, account) {
            return Err(format!("{} {login} has reached its usage limit. Choose another subscription or CLI.", provider.label()));
        }
        Err(format!("{} {login} is unavailable. Choose another subscription or CLI.", provider.label()))
    }

    /// An older client uses Create, may then override the login, and only
    /// starts the task with Say. Check that final login before the first word.
    pub(super) fn check_first_task_login(&self, id: u64) -> Result<(), String> {
        let Some(info) = self.sessions.get(&id).map(|s| &s.info)
            .filter(|i| i.title.is_empty() && i.project.is_some()) else { return Ok(()) };
        if info.parent.and_then(|p| self.sessions.get(&p)).is_some_and(|s| s.info.role == Role::Dispatcher) {
            self.check_task_login(info.provider, info.account, info.profile.as_deref())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{hub::world::World, journal::tests::scratch};
    use nova_agent::{
        projects::{AgentChoice, MemoryStore, Project},
        wire::{Request, SessionInfo},
        Limits,
    };

    fn project(w: &mut World, role: AgentChoice) -> u64 {
        w.hub.set_projects(Box::new(MemoryStore::default()));
        let mut p = Project { name: "Проект".into(), folders: vec![w.dir.to_string_lossy().into_owned()], ..Project::default() };
        p.roles.tasks = Some(role);
        let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(p) }) else { panic!() };
        let request = Request::Dispatcher { provider: None, model: None, autonomy: None, project: Some(project.id) };
        let Message::Created { id } = w.ask(request) else { panic!() };
        id
    }

    fn request(w: &World, parent: u64, agent: TaskAgent) -> Request {
        Request::CreateTask { parent, cwd: w.dir.to_string_lossy().into_owned(), autonomy: Autonomy::Ask, agent }
    }

    fn created(w: &mut World, parent: u64, agent: TaskAgent) -> SessionInfo {
        let answer = w.ask(request(w, parent, agent));
        let Message::Created { id } = answer else { panic!("{answer:?}") };
        w.hub.sessions[&id].info.clone()
    }

    #[test]
    fn a_project_with_no_task_executor_inherits_the_same_server_from_the_window_and_dispatcher() {
        use nova_agent::role_agents::RoleAgent;
        let mut w = World::new(scratch());
        w.hub.set_projects(Box::new(MemoryStore::default()));
        w.hub.set_routine_kinds(std::sync::Arc::new(|p| (p == "Local").then_some(Provider::CODEX)));
        let cwd = w.dir.to_string_lossy().into_owned();
        let p = Project { name: "Project".into(), folders: vec![cwd.clone()], ..Project::default() };
        let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(p) }) else { panic!() };
        w.models.lock().unwrap().agents.tasks = Some(RoleAgent {
            agent: AgentRef::server(Provider::CLAUDE, "removed"), fallback: Some(AgentRef::server(Provider::CODEX, "Local")),
        });
        let Message::Created { id: dispatcher } = w.ask(Request::Dispatcher {
            provider: None, model: None, autonomy: None, project: Some(project.id.clone()),
        }) else { panic!() };
        let task = created(&mut w, dispatcher, TaskAgent::default());
        let open = Request::CreateOn(nova_agent::wire::ChatOn {
            cwd, provider: Provider::CLAUDE, profile: None, model: None, login: None, autonomy: Autonomy::Ask,
            project: Some(project.id.clone()), inherit_tasks: true, parent: None,
        });
        let Message::Created { id } = w.ask(open) else { panic!() };
        for info in [&task, &w.hub.sessions[&id].info] {
            assert_eq!((info.provider, info.profile.as_deref(), info.account), (Provider::CODEX, Some("Local"), None));
            assert_eq!(info.project.as_deref(), Some(project.id.as_str()));
        }
    }

    #[test]
    fn explicit_subscription_selects_its_cli_and_model_before_the_first_turn() {
        let mut w = World::new(scratch());
        let claude = w.hub.logins.add(Provider::CLAUDE, "Роль").unwrap().id;
        let codex = w.hub.logins.add(Provider::CODEX, "Рабочая").unwrap().id;
        let role = AgentChoice { account: Some(claude), ..AgentChoice::new(Provider::CLAUDE) };
        let d = project(&mut w, role);
        let t = created(&mut w, d, TaskAgent { login: Some(TaskLogin::Account(codex)), model: Some("gpt-6.2-sol".into()), ..Default::default() });
        assert_eq!((t.provider, t.account, t.model.as_deref()), (Provider::CODEX, Some(codex), Some("gpt-6.2-sol")));
        let t = created(&mut w, d, TaskAgent { login: Some(TaskLogin::Own), ..Default::default() });
        assert_eq!((t.provider, t.account), (Provider::CLAUDE, None));
        let t = created(&mut w, d, TaskAgent { model: Some("sonnet".into()), ..Default::default() });
        assert_eq!((t.provider, t.account, t.model.as_deref()), (Provider::CLAUDE, Some(claude), Some("sonnet")));
    }

    #[test]
    fn an_exhausted_fallback_or_explicit_login_is_reported_before_creation() {
        let mut w = World::new(scratch());
        let claude = w.hub.logins.add(Provider::CLAUDE, "Роль").unwrap().id;
        let role = AgentChoice { account: Some(claude), ..AgentChoice::new(Provider::CLAUDE) };
        let d = project(&mut w, role);
        let cli = Provider::CLAUDE;
        w.hub.on_accounts(vec![((cli, Some(claude)), "role@example.org".into()), ((cli, None), "main@example.org".into())]);
        let full = Limits { used_percent: 100.0, resets_at: None, window: "seven_day".into() };
        w.hub.heard_limits((cli, Some(claude)), full.clone());
        let t = created(&mut w, d, TaskAgent::default());
        assert_eq!(t.account, None, "a usable main login can take over");
        w.hub.heard_limits((cli, None), full.clone());
        let before = w.hub.sessions.len();
        for login in [None, Some(TaskLogin::Account(claude)), Some(TaskLogin::Own)] {
            let answer = w.ask(request(&w, d, TaskAgent { login, ..Default::default() }));
            let Message::Error { message } = answer else { panic!("{answer:?}") };
            assert!(message.contains("has reached its usage limit") && !message.contains('@'), "{message}");
        }
        assert_eq!(w.hub.sessions.len(), before);
        let cwd = w.dir.to_string_lossy().into_owned();
        let legacy = Request::Create { provider: cli, cwd, model: None, autonomy: Autonomy::Ask, profile: None, role: Role::Chat, parent: Some(d) };
        let Message::Created { id } = w.ask(legacy) else { panic!("an older client can still Create before choosing a login") };
        assert!(matches!(w.ask(Request::say(id, "первая задача")), Message::Error { .. }));
        assert!(w.fakes.lock().unwrap().configs.is_empty(), "the exhausted login was never started");
        let other = w.hub.logins.add(cli, "Свободна").unwrap().id;
        assert_eq!(w.ask(Request::UseAccount { id, account: Some(other) }), Message::Ok);
        assert_eq!(w.ask(Request::say(id, "первая задача")), Message::Ok);
        w.hub.heard_limits((cli, None), Limits { resets_at: Some(1), ..full });
        assert_eq!(created(&mut w, d, TaskAgent::default()).account, None, "a reset releases the login");
    }

    #[test]
    fn an_explicit_server_in_a_project_still_requires_user_authorization() {
        let mut w = World::new(scratch());
        w.hub.set_routine_kinds(std::sync::Arc::new(|p| (p == "Шлюз").then_some(Provider::CODEX)));
        let d = project(&mut w, AgentChoice::new(Provider::CLAUDE));
        let ask = TaskAgent { profile: Some("Шлюз".into()), ..Default::default() };
        let before = w.hub.sessions.len();
        assert!(matches!(w.ask(request(&w, d, ask.clone())), Message::Error { .. }));
        assert_eq!(w.hub.sessions.len(), before);
        w.ask(Request::say(d, "Запусти на Шлюзе"));
        let t = created(&mut w, d, ask);
        assert_eq!((t.provider, t.profile.as_deref()), (Provider::CODEX, Some("Шлюз")));
    }
}
