// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent a new session runs on, as «Настройки Помощника → Роли» chose
//! ([`nova_agent::role_agents`]): a new chat the chats role's, the voice
//! the voice role's, a task of the voice the tasks role's — when it was
//! asked for on that role's CLI as it is (no other server named; a task
//! where the voice runs itself, [`Hub::as_the_voice_runs`]). Then the
//! role's fallback runs instead when the chosen agent cannot work now: its
//! subscription's limit is used up until a reset still ahead, or its
//! subscription was removed. Anything else runs on its CLI's main login
//! (the «Агенты» page's «Сделать основной»). A project's own roles go
//! before all of this ([`super::projects`]), on the subscription their
//! role names when it can work now ([`Hub::on_role_login`]).

use super::Hub;
use nova_agent::{
    projects::AgentChoice,
    role_agents::{AgentRef, AgentRole, RoleAgents},
    Provider,
};
use std::time::{SystemTime, UNIX_EPOCH};

/// Where a new session runs: its CLI, server, model and subscription.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Place {
    pub provider: Provider,
    pub profile: Option<String>,
    pub model: Option<String>,
    pub account: Option<u32>,
}

impl Hub {
    pub(super) fn creation_role(project: Option<&nova_agent::projects::Project>, parent: Option<u64>, role: nova_agent::wire::Role) -> Option<AgentRole> {
        match (project, parent, role) {
            (Some(p), Some(_), _) if p.roles.tasks.is_none() => Some(AgentRole::Tasks),
            (Some(_), ..) => None,
            (None, Some(_), _) => Some(AgentRole::Tasks),
            (None, None, nova_agent::wire::Role::Chat) => Some(AgentRole::Chats),
            _ => None,
        }
    }

    /// Where a new session of `role` asked for on `provider` (and
    /// `profile`, with `model`) runs.
    pub(super) fn place(&self, role: Option<AgentRole>, provider: Provider, profile: Option<String>, model: Option<String>) -> Place {
        let chosen = (self.models)().agents;
        let asked_for = |a: &AgentRef| a.provider == provider && (profile.is_none() || profile == a.profile);
        match role.and_then(|r| chosen.of(r)).filter(|r| asked_for(&r.agent)) {
            Some(r) => {
                let to = r.pick(|a| self.works(a)).clone();
                // Another CLI or server knows other models: its own runs.
                let model = model.filter(|_| to.provider == provider && to.profile == profile);
                Place { provider: to.provider, profile: to.profile, model, account: to.account }
            }
            None => {
                let account = if profile.is_some() { None } else { self.main_login(provider) };
                Place { provider, profile, model, account }
            }
        }
    }

    /// `place` of a project's session on the subscription its role `choice`
    /// names, when that is of the CLI the session runs and can work now
    /// (else as it is: the CLI's main login).
    pub(super) fn on_role_login(&self, mut place: Place, choice: Option<&AgentChoice>) -> Place {
        let named = choice.filter(|c| c.provider == place.provider && place.profile.is_none()).and_then(AgentChoice::account);
        if let Some(account) = named.filter(|a| !self.login_exhausted(place.provider, Some(*a))) {
            place.account = Some(account);
        }
        place
    }

    /// A task the voice asked for where it runs itself (its tools' default,
    /// no other agent named) is asked for on the tasks role's CLI.
    pub(super) fn as_the_voice_runs(
        &self,
        parent: Option<u64>,
        provider: Provider,
        profile: Option<String>,
        role: Option<AgentRole>,
    ) -> (Provider, Option<String>) {
        let voice = parent.and_then(|p| self.sessions.get(&p)).map(|s| &s.info);
        let tasks = (self.models)().agents.tasks.filter(|_| role == Some(AgentRole::Tasks));
        match (voice, tasks) {
            (Some(v), Some(t)) if v.provider == provider && v.profile == profile => (t.agent.provider, None),
            _ => (provider, profile),
        }
    }

    /// The subscription new sessions of `provider`'s CLI start on
    /// (`None`: the user's own login, and when the list cannot be read).
    pub(super) fn main_login(&self, provider: Provider) -> Option<u32> {
        self.logins.main_of(provider).inspect_err(|error| tracing::warn!(%error, "the subscriptions are not read")).ok().flatten()
    }

    /// `agent` can take work now, as far as the service knows.
    /// The subscription the service model («Служебная модель»: names and
    /// «Итог») runs on for a chat of `provider`'s CLI, as `chosen` says:
    /// the one «Роли» chose when it is of that CLI and can work now; `None`:
    /// the chat's own (another CLI cannot take a copy of its conversation).
    pub(super) fn service_login(&self, chosen: &RoleAgents, provider: Provider) -> Option<AgentRef> {
        let agent = &chosen.of(AgentRole::Naming)?.agent;
        (agent.provider == provider && agent.profile.is_none() && self.works(agent)).then(|| agent.clone())
    }

    pub(super) fn works(&self, agent: &AgentRef) -> bool {
        if let Some(profile) = &agent.profile {
            return self.routines.cli(profile) == Some(agent.provider);
        }
        if let Some(id) = agent.account {
            if !self.logins.get(id).ok().flatten().is_some_and(|a| a.provider == agent.provider) {
                return false;
            }
        }
        !self.login_exhausted(agent.provider, agent.account)
    }

    pub(super) fn login_exhausted(&self, provider: Provider, account: Option<u32>) -> bool {
        let Some(email) = self.accounts.get(&(provider, account)) else { return false };
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        self.limits.iter().any(|l| l.provider == provider && l.account == *email && l.shown(now).is_some_and(|l| l.used_percent >= 100.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        accounts::Accounts,
        role_agents::RoleAgent,
        wire::{AccountLimits, Message, Request, Role},
        Autonomy, Limits,
    };

    fn chat(w: &mut World, provider: Provider, profile: Option<&str>) -> nova_agent::wire::SessionInfo {
        let cwd = w.dir.to_string_lossy().into_owned();
        let create = Request::Create { provider, cwd, model: Some("opus".into()), autonomy: Autonomy::Ask, profile: profile.map(String::from), role: Role::Chat, parent: None };
        let Message::Created { id } = w.ask(create) else { panic!() };
        w.hub.sessions[&id].info.clone()
    }

    fn used_up_on(w: &mut World, login: (Provider, Option<u32>)) {
        w.hub.accounts.insert(login, "me@x.org".into());
        let limits = Limits { used_percent: 100.0, resets_at: None, window: "seven_day".into() };
        w.hub.limits.push(AccountLimits { provider: login.0, account: "me@x.org".into(), limits, seen: 0, current: true, logins: Vec::new(), windows: Vec::new(), plan: String::new(), fetched: 0 });
    }

    #[test]
    fn the_service_model_runs_on_its_subscription_while_it_can_and_only_for_its_cli() {
        let mut w = World::new(scratch());
        let logins = Accounts::new(w.dir.join("accounts.json"));
        let work = logins.add(Provider::CLAUDE, "Рабочая").unwrap();
        w.hub.logins = logins;
        let mut chosen = RoleAgents::default();
        assert_eq!(w.hub.service_login(&chosen, Provider::CLAUDE), None, "none chosen: the chat's own");
        chosen.set(AgentRole::Naming, Some(AgentRef::login(Provider::CLAUDE, Some(work.id))));
        assert_eq!(w.hub.service_login(&chosen, Provider::CLAUDE), Some(AgentRef::login(Provider::CLAUDE, Some(work.id))));
        assert_eq!(w.hub.service_login(&chosen, Provider::CODEX), None, "a chat of another CLI keeps its own");
        used_up_on(&mut w, (Provider::CLAUDE, Some(work.id)));
        assert_eq!(w.hub.service_login(&chosen, Provider::CLAUDE), None, "its limit is used up: the chat's own");
        chosen.set(AgentRole::Naming, Some(AgentRef::login(Provider::CLAUDE, Some(99))));
        assert_eq!(w.hub.service_login(&chosen, Provider::CLAUDE), None, "a removed subscription: the chat's own");
    }

    #[test]
    fn a_new_chat_runs_on_the_chats_role_and_its_fallback_when_its_limit_is_used_up() {
        let mut w = World::new(scratch());
        let logins = Accounts::new(w.dir.join("accounts.json"));
        let work = logins.add(Provider::CLAUDE, "Рабочая").unwrap();
        w.hub.logins = logins;
        let fallback = Some(AgentRef::login(Provider::CODEX, None));
        w.models.lock().unwrap().agents.chats = Some(RoleAgent { agent: AgentRef::login(Provider::CLAUDE, Some(work.id)), fallback });
        let first = chat(&mut w, Provider::CLAUDE, None);
        assert_eq!((first.provider, first.account, first.model.as_deref()), (Provider::CLAUDE, Some(work.id), Some("opus")));
        used_up_on(&mut w, (Provider::CLAUDE, Some(work.id)));
        let next = chat(&mut w, Provider::CLAUDE, None);
        assert_eq!((next.provider, next.account, next.model), (Provider::CODEX, None, None), "Codex's own model, not Claude's");
        let other = chat(&mut w, Provider::CLAUDE, Some("Local agent"));
        assert_eq!((other.provider, other.profile.as_deref(), other.account), (Provider::CLAUDE, Some("Local agent"), None), "another server named: as asked");
    }

    #[test]
    fn without_a_role_a_chat_runs_on_its_clis_main_login_and_a_gone_subscription_falls_back() {
        let mut w = World::new(scratch());
        let logins = Accounts::new(w.dir.join("accounts.json"));
        let work = logins.add(Provider::CLAUDE, "Рабочая").unwrap();
        logins.set_main(Provider::CLAUDE, Some(work.id)).unwrap();
        w.hub.logins = logins.clone();
        assert_eq!(chat(&mut w, Provider::CLAUDE, None).account, Some(work.id));
        w.hub.set_routine_kinds(std::sync::Arc::new(|_| Some(Provider::CLAUDE)));
        let server = AgentRef::server(Provider::CLAUDE, "Local agent");
        w.models.lock().unwrap().agents.chats = Some(RoleAgent { agent: AgentRef::login(Provider::CLAUDE, Some(99)), fallback: Some(server) });
        let on = chat(&mut w, Provider::CLAUDE, None);
        assert_eq!((on.profile.as_deref(), on.account, on.model), (Some("Local agent"), None, None), "subscription 99 is gone");
    }

    #[test]
    fn a_projects_roles_run_on_their_subscriptions_and_the_main_one_once_used_up() {
        use nova_agent::projects::{AgentChoice, MemoryStore, Project};
        let mut w = World::new(scratch());
        w.hub.set_projects(Box::new(MemoryStore::default()));
        let logins = Accounts::new(w.dir.join("accounts.json"));
        let (two, three) = (logins.add(Provider::CLAUDE, "Вторая").unwrap(), logins.add(Provider::CLAUDE, "Третья").unwrap());
        w.hub.logins = logins;
        let cwd = w.dir.to_string_lossy().into_owned();
        let mut p = Project { name: "Веб".into(), folders: vec![cwd.clone()], ..Project::default() };
        p.roles.dispatcher = Some(AgentChoice { account: Some(two.id), ..AgentChoice::new(Provider::CLAUDE) });
        p.roles.tasks = Some(AgentChoice { account: Some(three.id), ..AgentChoice::new(Provider::CLAUDE) });
        let Message::Project { project: p } = w.ask(Request::SaveProject { project: Box::new(p) }) else { panic!() };
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: Some(p.id.clone()) }) else { panic!() };
        assert_eq!(w.hub.sessions[&d].info.account, Some(two.id), "the dispatcher's role's");
        let create = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Ask, profile: None, role: Role::Chat, parent: Some(d) };
        let Message::Created { id: t } = w.ask(create.clone()) else { panic!() };
        assert_eq!(w.hub.sessions[&t].info.account, Some(three.id), "the tasks role's");
        used_up_on(&mut w, (Provider::CLAUDE, Some(three.id)));
        let Message::Created { id: t } = w.ask(create) else { panic!() };
        assert_eq!(w.hub.sessions[&t].info.account, None, "its limit is used up: the main login");
    }

    #[test]
    fn the_voice_and_its_tasks_run_on_their_roles_agents() {
        let mut w = World::new(scratch());
        let logins = Accounts::new(w.dir.join("accounts.json"));
        let work = logins.add(Provider::CLAUDE, "Рабочая").unwrap();
        w.hub.logins = logins;
        {
            let agents = &mut w.models.lock().unwrap().agents;
            agents.voice = Some(RoleAgent { agent: AgentRef::server(Provider::CLAUDE, "Local agent"), fallback: None });
            agents.tasks = Some(RoleAgent { agent: AgentRef::login(Provider::CLAUDE, Some(work.id)), fallback: None });
        }
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: Some(Provider::CODEX), model: None, autonomy: None, project: None }) else { panic!() };
        let voice = w.hub.sessions[&d].info.clone();
        assert_eq!((voice.provider, voice.profile.as_deref()), (Provider::CLAUDE, Some("Local agent")), "the role's, not the CLI asked for");
        let cwd = w.dir.to_string_lossy().into_owned();
        // As the voice runs: the tasks role's.
        let create = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: Some("Local agent".into()), role: Role::Chat, parent: Some(d) };
        let Message::Created { id: t } = w.ask(create.clone()) else { panic!() };
        let task = w.hub.sessions[&t].info.clone();
        assert_eq!((task.profile, task.account), (None, Some(work.id)));
        // Another agent named: as asked.
        let Request::Create { cwd, .. } = create else { panic!() };
        let codex = Request::Create { provider: Provider::CODEX, cwd, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(d) };
        let Message::Created { id: t } = w.ask(codex) else { panic!() };
        assert_eq!((w.hub.sessions[&t].info.provider, w.hub.sessions[&t].info.account), (Provider::CODEX, None));
    }
}
