// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A role's row on the project page: three pop-up buttons — the agent
//! (each available CLI on its main login
//! or a subscription of its own; with one subscription that one), its model (the CLI's own list, as the header's menu reads
//! it) and its effort (the levels the chosen model takes) — each with «Как
//! в Настройках» for the system's choice. «Охрана» is a role apart: no agent
//! is «Только правила» (no reviewer), its model unset is the CLI's fast one,
//! and it takes no effort (one quick question). What a button shows and
//! what its menu offers are here; the page keeps which menu is open.

use super::form::Form;
use crate::words::forms as w;
use crate::models::ModelMenu;
use nova_agent::projects::{agents::Available, AgentChoice, Role, Roles};
use nova_agent::{effort, Provider};

/// «Как в Настройках»: the system's choice (Settings → «Модели»).
pub use crate::words::forms::as_in_settings as settings;
/// «Охрана» without a reviewer: the fast rules alone.
pub use crate::words::forms::rules_only;
/// The reviewer's model when none is chosen: the CLI's quick one.
pub use crate::words::forms::fast;

/// What a role's unset agent or model reads as.
fn unset(role: Role, slot: Slot) -> &'static str {
    match (role, slot) {
        (Role::Guard, Slot::Agent) => rules_only(),
        (Role::Guard, _) => fast(),
        _ => settings(),
    }
}

/// A button of a role's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    Agent,
    Model,
    Effort,
}

impl Slot {
    pub const ALL: [Slot; 3] = [Slot::Agent, Slot::Model, Slot::Effort];

    pub fn label(self) -> &'static str {
        match self {
            Slot::Agent => w::agent(),
            Slot::Model => w::model(),
            Slot::Effort => w::effort(),
        }
    }
}

/// What a choice of a menu sets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// `None`: the system's agent for the role; else the CLI on its main login.
    Agent(Option<Provider>),
    /// The CLI on a subscription of its own ([`AgentChoice::account`]).
    Login(Provider, u32),
    Server(Provider, String),
    /// `None`: the role's model in Settings (else the CLI's default).
    Model(Option<String>),
    Effort(Option<String>),
}

/// One line of a role's menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub value: Value,
    pub label: String,
    pub picked: bool,
    /// Why the line cannot be chosen here (shown grey under its name); `None`: it can.
    pub off: Option<String>,
}

/// A role's name and what it is for.
pub fn about(role: Role) -> (&'static str, &'static str) {
    match role {
        Role::Dispatcher => (crate::words::chat::dispatcher(), w::dispatcher_about()),
        Role::Tasks => (w::tasks(), w::tasks_about()),
        Role::Subtasks => (w::subtasks(), w::subtasks_about()),
        Role::Guard => (w::guard(), w::guard_about()),
    }
}

/// What the button of `slot` shows for `role`, and whether it takes a
/// choice: the model and effort of a role with no agent chosen are the
/// system's, and a role on an LLM profile runs the profile's model and its
/// server's effort. `agents` name the subscriptions (`None` while read).
pub fn shown(form: &Form, role: Role, slot: Slot, agents: Option<&[Available]>, models: &ModelMenu,
    profiles: &[nova_agent::profiles::Profile],
) -> (String, bool) {
    let choice = form.roles.of(role);
    let profile = choice.and_then(AgentChoice::profile).and_then(|n| profiles.iter().find(|p| p.named(n)));
    match (slot, choice) {
        (Slot::Agent, None) => (unset(role, slot).into(), true),
        (Slot::Agent, Some(c)) => (profile.map_or_else(|| agent_name(c, agents), |p| p.name.clone()), true),
        (_, None) => (unset(role, slot).into(), false),
        // The reviewer asks one quick question: no effort to choose.
        (Slot::Effort, Some(_)) if role == Role::Guard => (w::as_cli().into(), false),
        (Slot::Model, Some(c)) if c.profile().is_some() => (profile.and_then(|p| p.model.clone()).unwrap_or_else(|| w::profile_model().into()), false),
        (Slot::Effort, Some(c)) if c.profile().is_some() => (w::as_on_server().into(), false),
        (Slot::Model, Some(c)) => match c.model() {
            None => (unset(role, slot).into(), true),
            Some(m) => (models.models(c.provider).and_then(|list| list.iter().find(|x| x.id == m)).map_or(m, |x| x.label.as_str()).to_string(), true),
        },
        (Slot::Effort, Some(c)) => (c.effort().map_or_else(|| settings().to_string(), effort::label), true),
    }
}

fn effort_model<'a>(choice: &'a AgentChoice, role: Role, models: &'a ModelMenu) -> Option<&'a str> {
    choice.model().or_else(|| match role {
        Role::Dispatcher => models.settings.session_model(choice.provider, nova_agent::wire::Role::Dispatcher, false, false),
        Role::Tasks => models.settings.tasks.get(choice.provider),
        Role::Subtasks => models.settings.subtasks.get(choice.provider),
        Role::Guard => None,
    })
}

/// What the menu of `slot` offers for `role`; `None` while the list is
/// being read (the agents, or the CLI's models).
pub fn choices(form: &Form, role: Role, slot: Slot, agents: Option<&[Available]>, models: &ModelMenu,
    profiles: &[nova_agent::profiles::Profile],
) -> Option<Vec<Choice>> {
    let choice = form.roles.of(role);
    let line = |value: Value, label: String, picked: bool| Choice { value, label, picked, off: None };
    let mut out = Vec::new();
    match slot {
        Slot::Agent => {
            // A task's subagents live inside its CLI, on its login: a subscription
            // of its own is listed for the subtasks but cannot be chosen.
            let apart = |a: &Available| role == Role::Subtasks && a.subscription.is_some();
            let unavailable = |provider: Provider| {
                (role == Role::Guard && !provider.adapter().is_some_and(|a| a.supports_review())).then(w::no_project_review)
            };
            if agents.is_none() && profiles.is_empty() { return None }
            let agents = agents.unwrap_or_default();
            let now = choice.filter(|c| c.profile().is_none()).map(|c| (c.provider, c.account()));
            out.push(line(Value::Agent(None), unset(role, slot).into(), choice.is_none()));
            if let Some(c) = choice.filter(|c| c.profile().is_none() && !agents.iter().any(|a| (a.provider, a.login()) == (c.provider, c.account()))) {
                let agent = models.agents.agent(c.provider);
                let off = agent.server_unavailable().or_else(|| if c.account().is_some() {
                    Some(crate::words::chat::login_signed_out().into())
                } else { agent.hint() });
                out.push(Choice { off, ..line(value_of(c.provider, c.account()), w::signed_out(&agent_name(c, None)), true) });
            }
            out.extend(agents.iter().map(|a| Choice {
                off: apart(a).then(w::subagents_on_task_login).or_else(|| unavailable(a.provider)).map(String::from),
                ..line(value_of(a.provider, a.login()), a.name(), now == Some((a.provider, a.login())))
            }));
            for agent in models.agents.list().into_iter().filter(|a| !a.usable()) {
                let value = Value::Agent(Some(agent.provider));
                if !out.iter().any(|row| row.value == value) {
                    out.push(Choice { off: agent.hint(), ..line(value, models.agents.logins().own_label(agent.provider), false) });
                }
            }
            if let Some(c) = choice.filter(|c| c.profile().is_some_and(|n| !profiles.iter().any(|p| p.named(n)))) {
                let name = c.profile().unwrap_or_default();
                out.push(Choice { off: Some(w::missing_server().into()), ..line(Value::Server(c.provider, name.into()), name.into(), true) });
            }
            out.extend(profiles.iter().map(|p| {
                let provider = p.kind.provider();
                let picked = choice.and_then(AgentChoice::profile).is_some_and(|n| p.named(n));
                let off = models.agents.agent(provider).server_unavailable().or_else(|| {
                    (role == Role::Subtasks).then(w::subagents_on_task_login).or_else(|| unavailable(provider)).map(String::from)
                });
                Choice { off, ..line(Value::Server(provider, p.name.clone()), p.name.clone(), picked) }
            }));
        }
        Slot::Model => {
            let c = choice?;
            let list = models.models(c.provider)?;
            out.push(line(Value::Model(None), unset(role, slot).into(), c.model().is_none()));
            // A model typed elsewhere (`nova-ctl project`) and not listed.
            if let Some(m) = c.model().filter(|m| !list.iter().any(|x| x.id == *m)) {
                out.push(line(Value::Model(Some(m.to_string())), m.to_string(), true));
            }
            out.extend(list.iter().map(|m| line(Value::Model(Some(m.id.clone())), m.label.clone(), c.model() == Some(m.id.as_str()))));
        }
        Slot::Effort => {
            let c = choice?;
            out.push(line(Value::Effort(None), settings().into(), c.effort().is_none()));
            let levels = effort::for_model(c.provider, models.models(c.provider).unwrap_or_default(), effort_model(c, role, models));
            out.extend(levels.into_iter().map(|e| line(Value::Effort(Some(e.clone())), effort::label(&e), c.effort() == Some(e.as_str()))));
        }
    }
    Some(out)
}

/// The menu's value for `provider` on `account` (`None`: its main login).
fn value_of(provider: Provider, account: Option<u32>) -> Value {
    match account {
        Some(id) => Value::Login(provider, id),
        None => Value::Agent(Some(provider)),
    }
}

/// A chosen agent's name: «Claude», «Claude · Рабочая» as `agents` name its
/// subscription (else by its number).
fn agent_name(c: &AgentChoice, agents: Option<&[Available]>) -> String {
    if let Some(name) = c.profile() { return name.into() }
    let Some(id) = c.account() else { return c.provider.label().into() };
    match agents.into_iter().flatten().find(|a| a.provider == c.provider && a.login() == Some(id)) {
        Some(a) => a.name(),
        None => w::subscription_n(c.provider.label(), id),
    }
}

/// Set `value` on `role`. A new agent starts on Settings' model and effort
/// (a model or profile of one CLI means nothing to another); a new model
/// keeps the effort only if it takes it. Another login of the same CLI
/// keeps them: its subscriptions offer the same models.
pub fn set(form: &mut Form, role: Role, value: Value, models: &ModelMenu) {
    let now = form.roles.of(role).cloned();
    let next = match (value, now) {
        (Value::Agent(None), _) => None,
        (Value::Agent(Some(p)), Some(c)) if c.provider == p && c.profile().is_none() => Some(AgentChoice { account: None, ..c }),
        (Value::Agent(Some(p)), _) => Some(AgentChoice::new(p)),
        (Value::Login(p, id), Some(c)) if c.provider == p && c.profile().is_none() => Some(AgentChoice { account: Some(id), profile: None, ..c }),
        (Value::Login(p, id), _) => Some(AgentChoice { account: Some(id), ..AgentChoice::new(p) }),
        (Value::Server(p, name), _) if role != Role::Subtasks => Some(AgentChoice { profile: Some(name), ..AgentChoice::new(p) }),
        (Value::Server(..), _) => return,
        (_, None) => return,
        (Value::Model(m), Some(mut c)) => {
            c.model = m;
            let levels = effort::for_model(c.provider, models.models(c.provider).unwrap_or_default(), effort_model(&c, role, models));
            if c.effort().is_some_and(|e| !levels.iter().any(|l| l == e)) {
                c.effort = None;
            }
            Some(c)
        }
        (Value::Effort(e), Some(mut c)) => {
            c.effort = e;
            Some(c)
        }
    };
    form.set_role(role, next);
}

/// The subtasks run on another CLI than the tasks: a task's subagents live
/// inside its own CLI, so the role does nothing (`docs/BRAIN-UI.md`,
/// «Проекты и роли»).
pub fn subtasks_apart(roles: &Roles) -> Option<(Provider, Provider)> {
    match (&roles.tasks, &roles.subtasks) {
        (Some(t), Some(s)) if t.provider != s.provider => Some((t.provider, s.provider)),
        _ => None,
    }
}

/// The note under the subtasks' row.
pub fn subtasks_note(roles: &Roles) -> (String, bool) {
    match subtasks_apart(roles) {
        Some((tasks, sub)) => (
            w::subtasks_apart(sub.label(), tasks.label()),
            true,
        ),
        None => (w::subtasks_note().into(), false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Model;
    use nova_agent::projects::Project;
    use std::sync::Arc;

    fn models() -> ModelMenu {
        let mut m = ModelMenu::default();
        m.set_loader(Arc::new(|p| match p {
            Provider::CODEX => vec![Model { id: "gpt-6".into(), label: "GPT-6".into(), efforts: vec!["low".into(), "high".into(), "xhigh".into()] }, Model { id: "gpt-6-luna".into(), label: "Luna".into(), efforts: vec!["minimal".into(), "low".into()] }],
            _ => vec![Model { id: "opus".into(), label: "Opus".into(), ..Default::default() }],
        }));
        m
    }

    fn read(m: &mut ModelMenu, p: Provider) {
        m.load(p, &(Arc::new(|| {}) as crate::Waker));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while m.models(p).is_none() && std::time::Instant::now() < until {
            m.take();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    fn agent(p: Provider) -> Available {
        Available { provider: p, label: p.label(), account: String::new(), subscription: None, own_name: String::new() }
    }

    fn labels(c: &[Choice]) -> Vec<(&str, bool)> {
        c.iter().map(|c| (c.label.as_str(), c.picked)).collect()
    }

    #[test]
    fn one_subscription_one_agent_and_several_with_the_systems_choice() {
        let m = models();
        let mut f = Form::new(Project::default());
        f.set_role(Role::Tasks, Some(AgentChoice::new(Provider::CODEX)));
        let one = [agent(Provider::CODEX)];
        assert_eq!(labels(&choices(&f, Role::Tasks, Slot::Agent, Some(&one), &m, &[]).unwrap()), [(settings(), false), ("Codex", true)]);
        let two = [agent(Provider::CLAUDE), agent(Provider::CODEX)];
        assert_eq!(labels(&choices(&f, Role::Tasks, Slot::Agent, Some(&two), &m, &[]).unwrap()), [(settings(), false), ("Claude", false), ("Codex", true)]);
        assert_eq!(labels(&choices(&f, Role::Tasks, Slot::Agent, Some(&[agent(Provider::CLAUDE)]), &m, &[]).unwrap()), [(settings(), false), ("Codex — не вошли", true), ("Claude", false)], "a signed-out CLI stays visible");
        assert_eq!(choices(&f, Role::Tasks, Slot::Agent, None, &m, &[]), None, "being read");
        assert_eq!(shown(&f, Role::Dispatcher, Slot::Model, None, &m, &[]), (settings().into(), false), "no agent: the system's model");
    }

    #[test]
    fn a_role_runs_on_a_subscription_of_its_own_and_keeps_its_model() {
        let m = models();
        let work = Available { subscription: Some((2, "Рабочая".into())), ..agent(Provider::CLAUDE) };
        let list = [agent(Provider::CLAUDE), work.clone(), agent(Provider::CODEX)];
        let mut f = Form::new(Project::default());
        f.set_role(Role::Tasks, Some(AgentChoice { model: Some("opus".into()), ..AgentChoice::new(Provider::CLAUDE) }));
        assert_eq!(labels(&choices(&f, Role::Tasks, Slot::Agent, Some(&list), &m, &[]).unwrap()), [(settings(), false), ("Claude", true), ("Claude · Рабочая", false), ("Codex", false)]);
        set(&mut f, Role::Tasks, Value::Login(Provider::CLAUDE, 2), &m);
        let c = f.roles.tasks.clone().unwrap();
        assert_eq!((c.account, c.model.as_deref()), (Some(2), Some("opus")), "another login of the CLI, the same models");
        assert_eq!(shown(&f, Role::Tasks, Slot::Agent, Some(&list), &m, &[]).0, "Claude · Рабочая");
        assert_eq!(shown(&f, Role::Tasks, Slot::Agent, None, &m, &[]).0, "Claude · подписка 2", "named by its number while the list is read");
        let gone = [agent(Provider::CLAUDE)];
        assert_eq!(labels(&choices(&f, Role::Tasks, Slot::Agent, Some(&gone), &m, &[]).unwrap())[1], ("Claude · подписка 2 — не вошли", true), "signed out: still there");
        set(&mut f, Role::Tasks, Value::Agent(Some(Provider::CLAUDE)), &m);
        assert_eq!(f.roles.tasks.as_ref().map(|c| c.account), Some(None), "back on the main login");
        let sub = choices(&f, Role::Subtasks, Slot::Agent, Some(&list), &m, &[]).unwrap();
        assert!(sub.iter().filter(|c| matches!(c.value, Value::Login(..))).all(|c| c.off.is_some()), "subagents run on their task's login: {sub:?}");
    }

    #[test]
    fn a_model_keeps_only_an_effort_it_takes_and_a_new_agent_starts_afresh() {
        let mut m = models();
        read(&mut m, Provider::CODEX);
        let mut f = Form::new(Project::default());
        set(&mut f, Role::Tasks, Value::Agent(Some(Provider::CODEX)), &m);
        set(&mut f, Role::Tasks, Value::Model(Some("gpt-6".into())), &m);
        assert_eq!(shown(&f, Role::Tasks, Slot::Model, None, &m, &[]), ("GPT-6".into(), true));
        let efforts = choices(&f, Role::Tasks, Slot::Effort, None, &m, &[]).unwrap();
        assert_eq!(labels(&efforts), [(settings(), true), ("Низкое", false), ("Высокое", false), ("Очень высокое", false)]);
        set(&mut f, Role::Tasks, Value::Effort(Some("xhigh".into())), &m);
        set(&mut f, Role::Tasks, Value::Model(Some("gpt-6-luna".into())), &m);
        assert_eq!(f.roles.tasks.as_ref().unwrap().effort, None, "luna takes no xhigh");
        set(&mut f, Role::Tasks, Value::Effort(Some("low".into())), &m);
        set(&mut f, Role::Tasks, Value::Agent(Some(Provider::CODEX)), &m);
        assert_eq!(f.roles.tasks.as_ref().unwrap().effort.as_deref(), Some("low"), "the same agent: nothing changes");
        set(&mut f, Role::Tasks, Value::Agent(Some(Provider::CLAUDE)), &m);
        assert_eq!(f.roles.tasks, Some(AgentChoice::new(Provider::CLAUDE)));
        assert_eq!(choices(&f, Role::Tasks, Slot::Model, None, &m, &[]), None, "Claude's models are not read yet");
        set(&mut f, Role::Tasks, Value::Agent(None), &m);
        assert_eq!(f.roles.tasks, None);
        set(&mut f, Role::Tasks, Value::Model(Some("x".into())), &m);
        assert_eq!(f.roles.tasks, None, "no model without an agent");
    }

    #[test]
    fn the_guard_is_rules_only_until_a_reviewer_is_chosen() {
        let mut m = models();
        read(&mut m, Provider::CLAUDE);
        let mut f = Form::new(Project::default());
        assert_eq!(shown(&f, Role::Guard, Slot::Agent, None, &m, &[]), (rules_only().into(), true));
        let one = [agent(Provider::CLAUDE)];
        assert_eq!(labels(&choices(&f, Role::Guard, Slot::Agent, Some(&one), &m, &[]).unwrap()), [(rules_only(), true), ("Claude", false)], "one subscription still offers no reviewer");
        set(&mut f, Role::Guard, Value::Agent(Some(Provider::CLAUDE)), &m);
        assert_eq!(labels(&choices(&f, Role::Guard, Slot::Agent, Some(&one), &m, &[]).unwrap()), [(rules_only(), false), ("Claude", true)], "and the way back");
        assert_eq!(shown(&f, Role::Guard, Slot::Model, None, &m, &[]), (fast().into(), true), "the CLI's quick model");
        assert!(!shown(&f, Role::Guard, Slot::Effort, None, &m, &[]).1, "one quick question takes no effort");
        assert_eq!(about(Role::Guard).0, "Охрана");
    }

    #[test]
    fn the_subtasks_list_a_subscription_but_do_not_take_it() {
        let m = models();
        let sub = |name: &str| Available { subscription: Some((7, name.into())), ..agent(Provider::CLAUDE) };
        let list = [Available { own_name: "Анна".into(), ..agent(Provider::CLAUDE) }, sub("developer.developer")];
        let f = Form::new(Project::default());
        let off = |role| choices(&f, role, Slot::Agent, Some(&list), &m, &[]).unwrap().into_iter().map(|c| (c.label, c.off)).collect::<Vec<_>>();
        let why = Some(w::subagents_on_task_login().to_string());
        assert_eq!(off(Role::Subtasks), [(settings().into(), None), ("Claude · Анна".into(), None), ("Claude · developer.developer".into(), why)]);
        assert!(off(Role::Tasks).iter().all(|(_, o)| o.is_none()), "the tasks take any login");
        let mut f = Form::new(Project::default());
        f.set_role(Role::Subtasks, Some(AgentChoice { account: Some(7), ..AgentChoice::new(Provider::CLAUDE) }));
        let now = choices(&f, Role::Subtasks, Slot::Agent, Some(&list), &m, &[]).unwrap();
        assert!(now.iter().all(|c| !c.label.contains("не вошли")), "a chosen subscription is not «signed out»");
    }

    #[test]
    fn the_server_of_a_task_is_selected_by_name_and_switching_back_clears_its_profile() {
        let m = models();
        let mut f = Form::new(Project::default());
        let server = nova_agent::profiles::Profile {
            aliases: vec!["old".into()], name: "Local".into(), kind: nova_agent::ApiKind::OpenAi,
            base_url: "http://localhost:8000".into(), model: Some("qwen".into()), runner: Default::default(), window: None,
        };
        let list = [server];
        let cli = [agent(Provider::CODEX)];
        set(&mut f, Role::Tasks, Value::Server(Provider::CODEX, "old".into()), &m);
        let menu = choices(&f, Role::Tasks, Slot::Agent, Some(&cli), &m, &list).unwrap();
        assert_eq!(labels(&menu), [(settings(), false), ("Codex", false), ("Local", true)]);
        assert_eq!(shown(&f, Role::Tasks, Slot::Model, Some(&cli), &m, &list), ("qwen".into(), false));
        set(&mut f, Role::Tasks, Value::Login(Provider::CODEX, 4), &m);
        let choice = f.roles.tasks.as_ref().unwrap();
        assert_eq!((choice.account(), choice.profile()), (Some(4), None));
        let guard = choices(&f, Role::Guard, Slot::Agent, Some(&cli), &m, &list).unwrap();
        assert!(guard.iter().skip(1).all(|row| row.off.is_some()));
    }

    #[test]
    fn a_profile_runs_its_own_model_and_the_subtasks_follow_the_tasks_cli() {
        let m = models();
        let mut f = Form::new(Project::default());
        f.set_role(Role::Dispatcher, Some(AgentChoice { profile: Some("vLLM".into()), ..AgentChoice::new(Provider::CODEX) }));
        assert_eq!(shown(&f, Role::Dispatcher, Slot::Model, None, &m, &[]), (w::profile_model().into(), false));
        assert!(!subtasks_note(&f.roles).1);
        f.set_role(Role::Tasks, Some(AgentChoice::new(Provider::CODEX)));
        f.set_role(Role::Subtasks, Some(AgentChoice::new(Provider::CLAUDE)));
        let (note, warn) = subtasks_note(&f.roles);
        assert!(warn && note.contains("Claude") && note.contains("Codex"), "{note}");
    }
}
