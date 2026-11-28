// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Кто делает» under the composer of every chat: the subscriptions of
//! the CLIs (each CLI's own login, then its subscriptions of its own,
//! [`crate::agents::Logins`]) and the user's own agents (LLM profiles), a
//! tick on the one the chat runs on. A new chat takes any of them. An open
//! chat goes on on any of them from its next turn: one of its own CLI
//! (Claude Code on another subscription or on Local agent) keeps its
//! session ([`Request::UseAccount`], [`Request::UseProfile`]); one of
//! another CLI takes the chat over and is
//! given what of it it did not see ([`Request::UseAgent`],
//! `docs/system-brain/switch-agent.md`). One that cannot be chosen (not
//! installed, signed out) is grey, with why.
//!
//! [`Request::UseProfile`]: nova_agent::wire::Request::UseProfile
//! [`Request::UseAccount`]: nova_agent::wire::Request::UseAccount
//! [`Request::UseAgent`]: nova_agent::wire::Request::UseAgent

use crate::words::chat as w;
use crate::{agents::Ready, BrainApp, Req};
use nova_agent::{wire::Request, Provider};
pub use nova_agent::role_agents::AgentRef;

/// One choice of «Кто делает».
#[derive(Debug, Clone, PartialEq)]
pub struct Who {
    /// Its name: the CLI's («Claude») or the profile's («Local agent»).
    pub name: String,
    /// What it is, under the name: «Подписка» or the profile's address.
    pub sub: String,
    pub provider: Provider,
    /// The LLM profile; `None`: the subscription.
    pub profile: Option<String>,
    /// A subscription of the CLI's own ([`nova_agent::accounts`]); `None`
    /// (with no profile): the CLI's user's own login.
    pub account: Option<u32>,
    /// The chat runs on it.
    pub on: bool,
    /// Why it cannot be chosen here; `None`: it can.
    pub why_not: Option<String>,
    /// Chosen in an open chat, it takes the chat over from another CLI.
    pub takes_over: bool,
}

impl Who {
    pub fn target(&self) -> AgentRef {
        AgentRef { provider: self.provider, account: self.account, profile: self.profile.clone() }
    }
}

impl BrainApp {
    fn inherited_chat_agent(&self) -> Option<&AgentRef> {
        let role = if self.inherit_task_executor {
            self.menu.settings.agents.tasks.as_ref()
        } else if self.chosen.is_none() && self.new_chat.profile.is_none() && self.new_login.is_none() && self.before_choice.is_none() {
            self.menu.settings.agents.chats.as_ref()
        } else { None }?;
        Some(role.pick(|a| {
            if let Some(name) = &a.profile {
                return !self.profiles.loaded || self.profiles.list.iter().any(|p| p.named(name) && p.kind.provider() == a.provider);
            }
            if let Some(id) = a.account {
                if !self.menu.agents.unknown() && !self.menu.agents.logins().of(a.provider).any(|(login, _)| login.id == id) { return false }
            }
            let now = crate::limits::now_ms() / 1000;
            !self.limits.iter().any(|l| l.runs(a.provider, a.account) && l.shown(now).is_some_and(|w| w.used_percent >= 100.0))
        }))
    }

    /// What the shown chat runs on: its CLI and profile.
    pub fn who_now(&self) -> (Provider, Option<String>) {
        match self.current_info() {
            Some(s) => (s.provider, s.profile.clone()),
            None => {
                if let Some(a) = self.inherited_chat_agent() { return (a.provider, a.profile.clone()) }
                let chat = self.chat();
                (chat.provider, chat.profile)
            }
        }
    }

    /// The login the shown chat runs on (else the next new chat's: the one
    /// chosen, else its CLI's main one); `None`: the CLI's user's own.
    pub fn who_login(&self) -> Option<u32> {
        match self.current_info() {
            Some(s) => s.account,
            None if self.inherited_chat_agent().is_some() => self.inherited_chat_agent().and_then(|a| a.account),
            None => self.new_login.unwrap_or_else(|| self.menu.agents.logins().main_of(self.chat().provider)),
        }
    }

    /// The chip's words: the profile's name, or the CLI's on its
    /// subscription, «Claude» («Claude · Рабочая» on one of its own,
    /// «Claude · Нет входа» when it is signed out): the agent is named
    /// here, the model chip beside it names only the model (#846).
    /// «Подписка» is said in the menu.
    pub fn who_label(&self) -> String {
        let (provider, profile) = self.who_now();
        if self.signed_out().is_some() {
            return format!("{} · {}", provider.label(), w::no_sign_in());
        }
        match (profile, self.who_login()) {
            (Some(profile), _) => self.profiles.list.iter().find(|p| p.named(&profile)).map_or(profile, |p| p.name.clone()),
            (None, Some(id)) => login_name(provider, id, self.menu.agents.logins().name(id)),
            (None, None) => self.menu.agents.logins().own_label(provider),
        }
    }

    /// The agent as the sidebar's foot names it: its CLI, and the user's
    /// name for the login the chat runs on when it has one («Claude ·
    /// Рабочая»); on a server of the user's own, the CLI alone.
    pub fn login_label(&self) -> String {
        let agent = self.agent();
        let logins = self.menu.agents.logins();
        let named = match self.who_login() {
            _ if self.who_now().1.is_some() => None,
            Some(id) => logins.name(id),
            None => logins.own.iter().find(|(p, _)| *p == agent.provider).map(|(_, n)| n.as_str()),
        };
        match named {
            Some(name) => format!("{} · {name}", agent.label()),
            None => agent.label().to_string(),
        }
    }

    /// Every choice: the subscriptions, then the user's agents.
    pub fn whos(&self) -> Vec<Who> {
        let (now, profile) = self.who_now();
        let login = self.who_login();
        let open = self.current_info().is_some();
        let takes_over = |p: Provider| open && p != now;
        let logins = self.menu.agents.logins();
        let mut out: Vec<Who> = Vec::new();
        for agent in self.menu.agents.list() {
            let why_not = (!agent.usable()).then(|| agent.hint()).flatten();
            let takes_over = takes_over(agent.provider);
            let provider = agent.provider;
            let who = |name: String, sub: String, account, on, why_not| Who { name, sub, provider, profile: None, account, on, why_not, takes_over };
            // An open chat's CLI is there even before the CLIs answer.
            if agent.ready == Ready::Missing && agent.provider != now {
                let sub = agent.hint().unwrap_or_default();
                out.push(who(agent.label().into(), sub, None, false, why_not));
                continue;
            }
            let sub = match agent.ready {
                Ready::Checking => w::subscription_checking().into(),
                Ready::SignedOut => agent.hint().unwrap_or_default(),
                _ => w::subscription().into(),
            };
            let on = agent.provider == now && profile.is_none() && login.is_none();
            out.push(who(logins.own_label(agent.provider), sub, None, on, why_not));
            if agent.ready == Ready::Missing {
                continue;
            }
            for (a, status) in logins.of(agent.provider) {
                let on = agent.provider == now && profile.is_none() && login == Some(a.id);
                let why_not = (!status.signed_in).then(|| w::login_signed_out().to_string());
                out.push(who(login_name(a.provider, a.id, Some(&a.name)), w::subscription().into(), Some(a.id), on, why_not));
            }
        }
        if !out.iter().any(|w| w.provider == now && w.profile.is_none()) {
            let sub = w::subscription().into();
            let on = profile.is_none() && login.is_none();
            out.insert(0, Who { name: logins.own_label(now), sub, provider: now, profile: None, account: None, on, why_not: None, takes_over: false });
        }
        // The chat's subscription, even before the list is read.
        if let Some(id) = login.filter(|_| profile.is_none()).filter(|id| !out.iter().any(|w| w.provider == now && w.account == Some(*id))) {
            let name = login_name(now, id, logins.name(id));
            out.push(Who { name, sub: w::subscription().into(), provider: now, profile: None, account: Some(id), on: true, why_not: None, takes_over: false });
        }
        for p in &self.profiles.list {
            let provider = p.kind.provider();
            let sub = w::own_agent(short_address(&p.base_url));
            let on = profile.as_deref().is_some_and(|n| p.named(n));
            let takes_over = takes_over(provider);
            let agent = self.menu.agents.agent(provider);
            let why_not = agent.server_unavailable();
            out.push(Who { name: p.name.clone(), sub, provider, profile: Some(p.name.clone()), account: None, on, why_not, takes_over });
        }
        if let Some(name) = profile.filter(|_| self.profiles.loaded && !out.iter().any(|w| w.on && w.profile.is_some())) {
            let why = nova_agent::words::servers::no_profile(&name);
            out.push(Who { name: name.clone(), sub: String::new(), provider: now, profile: Some(name),
                account: None, on: true, why_not: Some(why), takes_over: false });
        }
        out
    }

    /// Choice `i` of [`BrainApp::whos`]: a new chat starts on it (a
    /// subscription with `model_of` its CLI: Settings' «Чаты» model), an
    /// open one goes on on it from its next turn — another CLI taking it
    /// over with the same model a new chat would get, another login of its
    /// own CLI with its model as it is.
    #[cfg(test)]
    fn pick_who(&mut self, i: usize, model_of: impl Fn(Provider) -> Option<String>) {
        let target = self.whos()[i].target();
        self.pick_executor(&target, model_of);
    }

    pub fn pick_executor(&mut self, target: &AgentRef, model_of: impl Fn(Provider) -> Option<String>) {
        self.menu.open = false;
        let Some(who) = self.whos().into_iter().find(|w| w.target() == *target && w.why_not.is_none() && !w.on) else { return };
        if self.current.is_none() && self.before_choice.is_none() {
            self.before_choice = Some((self.new_chat.clone(), self.menu.new_effort.clone(), self.chosen.clone()));
        }
        self.inherit_task_executor = false;
        match self.current_info().map(|s| s.id) {
            None => match who.profile {
                Some(name) => {
                    self.new_login = None;
                    self.choose(Some(&name));
                }
                None if self.can_pick_agent() => {
                    self.choose(None);
                    self.pick_agent(who.provider, model_of(who.provider));
                    self.new_login = Some(who.account);
                }
                None => {}
            },
            Some(id) if who.takes_over => {
                let model = if who.profile.is_none() { model_of(who.provider) } else { None };
                if let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) {
                    s.provider = who.provider;
                    s.profile = who.profile.clone();
                    s.model = model.clone();
                    s.account = who.account;
                }
                // The model the old CLI told is not the new one's (#1859).
                self.model.clear();
                self.model_session.clear();
                let login = who.profile.is_none().then(|| who.account.map_or(nova_agent::wire::TaskLogin::Own, nova_agent::wire::TaskLogin::Account));
                self.ask(Req::Plain(Request::UseAgent { id, provider: who.provider, profile: who.profile, model, login }));
            }
            // Another login of its CLI: the same session, its model as it is.
            Some(id) if who.profile.is_none() => {
                if let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) {
                    if s.profile.is_some() {
                        s.model = None;
                    }
                    s.profile = None;
                    s.account = who.account;
                }
                self.ask(Req::Plain(Request::UseAccount { id, account: who.account }));
            }
            Some(id) => {
                if let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) {
                    if s.profile != who.profile {
                        s.model = None;
                    }
                    s.profile = who.profile.clone();
                    s.account = None;
                }
                self.ask(Req::Plain(Request::UseProfile { id, profile: who.profile }));
            }
        }
    }
}

/// A subscription's name in the menu and the chip: «Claude · Рабочая»,
/// «Claude · подписка 3» while the list is not read.
fn login_name(provider: Provider, id: u32, name: Option<&str>) -> String {
    match name {
        Some(name) => format!("{} · {name}", provider.label()),
        None => crate::words::forms::subscription_n(provider.label(), id),
    }
}

/// «http://192.0.2.29:8080/v1» → «192.0.2.29:8080».
fn short_address(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split('/').next().unwrap_or(rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Autonomy, NewChat, SessionInfo, State};
    use nova_agent::{profiles::Profile, ApiKind};
    use std::sync::Arc;

    fn app() -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-who.sock".into(), chat, Arc::new(|| {}));
        let p = |name: &str, kind| Profile { aliases: Vec::new(), window: None, name: name.into(), kind, base_url: "http://192.0.2.29:8080/v1".into(), model: None, runner: Default::default() };
        a.profiles.list = vec![p("Local agent", ApiKind::Anthropic), p("vLLM", ApiKind::OpenAi)];
        a
    }

    #[test]
    fn project_and_task_show_the_same_install_hint_for_a_local_server() {
        use crate::project::{form::Form, roles::{choices, Slot, Value}, Project, Role};
        let mut a = app();
        for installed in [false, true] {
            a.menu.agents.set_loader(Arc::new(move || vec![nova_agent::detect::Status {
                provider: Provider::CODEX, program: installed.then(|| "/test/codex".into()),
                signed_in: false, account: String::new(), error: None,
            }]));
            a.menu.agents.ask(&a.wake);
            nova_jobs::rest(&a.wake);
            assert!(a.menu.agents.take());
            let task = a.whos().into_iter().find(|w| w.name == "vLLM").unwrap();
            let project = choices(&Form::new(Project::default()), Role::Tasks, Slot::Agent, Some(&[]), &a.menu, &a.profiles.list).unwrap();
            let row = project.iter().find(|r| r.value == Value::Server(Provider::CODEX, "vLLM".into())).unwrap();
            assert_eq!(row.off, task.why_not);
            assert_eq!(row.off.is_none(), installed, "a server supplies its own credentials");
            let subscription = a.whos().into_iter().find(|w| w.provider == Provider::CODEX && w.profile.is_none() && w.account.is_none()).unwrap();
            let row = project.iter().find(|r| r.value == Value::Agent(Some(Provider::CODEX))).unwrap();
            assert!(row.off.is_some(), "the subscription needs a sign-in when the CLI is installed");
            assert_eq!(row.off, subscription.why_not);
        }
    }

    #[test]
    fn a_new_chat_takes_any_agent() {
        let mut a = app();
        let whos = a.whos();
        assert_eq!(whos[0].name, "Claude");
        assert!(whos[0].on);
        let local = whos.iter().position(|w| w.name == "Local agent").unwrap();
        assert_eq!(whos[local].sub, "Свой агент · 192.0.2.29:8080");
        assert!(whos.iter().all(|w| w.why_not.is_none() || w.profile.is_none()), "profiles are all open to a new chat");
        a.pick_who(local, |_| None);
        assert_eq!((a.who_label(), a.chat().provider), ("Local agent".to_string(), Provider::CLAUDE));
        let vllm = a.whos().iter().position(|w| w.name == "vLLM").unwrap();
        a.pick_who(vllm, |_| None);
        assert_eq!(a.chat().provider, Provider::CODEX, "its CLI is the profile's");
        a.start_new(None);
        assert_eq!((a.chat().provider, a.chat().profile), (Provider::CLAUDE, None), "a manual choice is scoped to that chat");
    }

    #[test]
    fn an_open_chat_goes_on_with_another_cli_too() {
        let mut a = app();
        a.sessions = vec![SessionInfo { goal: None, talk: false, remote: None, account: None, id: 3, provider: Provider::CLAUDE, cwd: "/".into(), model: Some("opus".into()), autonomy: Autonomy::Ask, effort: None, profile: None, title: String::new(), state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Default::default(), parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }];
        a.current = Some(3);
        let whos = a.whos();
        let vllm = whos.iter().find(|w| w.name == "vLLM").unwrap();
        assert!(vllm.why_not.is_none() && vllm.takes_over, "another CLI takes the chat over: {vllm:?}");
        let local = whos.iter().position(|w| w.name == "Local agent").unwrap();
        assert!(whos[local].why_not.is_none() && !whos[local].takes_over, "its own CLI keeps its session");
        a.pick_who(local, |_| None);
        let s = &a.sessions[0];
        assert_eq!((s.profile.as_deref(), s.model.as_deref()), (Some("Local agent"), None));
        assert_eq!(a.who_label(), "Local agent");
        let vllm = a.whos().iter().position(|w| w.name == "vLLM").unwrap();
        a.pick_who(vllm, |_| Some("gpt-5".into()));
        let s = &a.sessions[0];
        assert_eq!((s.provider, s.profile.as_deref(), s.model.as_deref()), (Provider::CODEX, Some("vLLM"), None), "a profile's model is its own");
        let codex = a.whos().iter().position(|w| w.provider == Provider::CLAUDE && w.profile.is_none()).unwrap();
        assert!(a.whos()[codex].takes_over, "and back to Claude is a handoff again");
    }

    /// Claude and Codex signed in; Claude's subscriptions «Рабочая» (the
    /// main one) and «Без входа» (signed out).
    fn with_logins(a: &mut BrainApp, own_signed_in: bool) {
        use crate::agents::Logins;
        use nova_agent::{accounts::Account, detect::Status};
        let status = |provider, signed_in| Status { provider, program: Some("/bin/true".into()), signed_in, account: String::new(), error: None };
        a.menu.agents.set_loader(Arc::new(move || vec![status(Provider::CLAUDE, own_signed_in), status(Provider::CODEX, true)]));
        a.menu.agents.set_logins_loader(Arc::new(move || {
            let sub = |id, name: &str| Account { id, provider: Provider::CLAUDE, name: name.into() };
            Logins { list: vec![(sub(2, "Рабочая"), status(Provider::CLAUDE, true)), (sub(3, "Без входа"), status(Provider::CLAUDE, false))], main: vec![(Provider::CLAUDE, 2)], own: Vec::new() }
        }));
        let wake = a.wake.clone();
        a.menu.agents.ask(&wake);
        nova_jobs::rest(&a.wake);
        assert!(a.menu.agents.take(), "the agents answer");
    }

    #[test]
    fn the_users_own_login_goes_by_the_name_they_gave_it() {
        use crate::agents::Logins;
        let mut a = app();
        a.menu.agents.set_logins_loader(Arc::new(|| Logins { own: vec![(Provider::CLAUDE, "Личная".into())], ..Logins::default() }));
        let wake = a.wake.clone();
        a.menu.agents.ask(&wake);
        nova_jobs::rest(&a.wake);
        assert!(a.menu.agents.take(), "the agents answer");
        assert_eq!(a.who_label(), "Claude · Личная", "the chip, and the limit menu's caption");
        assert_eq!(a.login_label(), "Claude · Личная", "the sidebar's foot");
        assert!(a.whos().iter().any(|w| w.name == "Claude · Личная" && w.account.is_none()), "the menu: {:?}", a.whos());
    }

    fn at(a: &BrainApp, name: &str) -> usize {
        a.whos().iter().position(|w| w.name == name).unwrap_or_else(|| panic!("no «{name}»: {:?}", a.whos()))
    }

    #[test]
    fn another_clis_signed_out_own_login_does_not_hide_its_working_subscription() {
        let mut a = app();
        with_logins(&mut a, false);
        a.new_chat.provider = Provider::CODEX;
        let target = AgentRef::login(Provider::CLAUDE, Some(2));
        assert!(a.whos().iter().any(|w| w.target() == target && w.why_not.is_none()));
        a.pick_executor(&target, |_| None);
        assert_eq!((a.menu_provider(), a.who_login(), a.signed_out()), (Provider::CLAUDE, Some(2), None));
    }

    #[test]
    fn a_new_chat_starts_on_any_subscription_and_on_the_main_one_by_default() {
        let mut a = app();
        with_logins(&mut a, true);
        let names: Vec<String> = a.whos().iter().map(|w| w.name.clone()).collect();
        assert_eq!(names[..4], ["Claude", "Claude · Рабочая", "Claude · Без входа", "Codex"]);
        let whos = a.whos();
        assert!(whos[1].on && !whos[0].on, "the main subscription is ticked");
        assert!(whos[2].why_not.is_some(), "signed out: grey, with why");
        assert_eq!(a.who_label(), "Claude · Рабочая");
        a.pick_who(at(&a, "Claude"), |_| None);
        assert_eq!((a.new_login, a.who_label()), (Some(None), "Claude".to_string()), "the user's own login, chosen");
        a.pick_who(at(&a, "Claude · Рабочая"), |_| None);
        assert_eq!(a.new_login, Some(Some(2)));
        a.start_new(None);
        assert_eq!(a.new_login, None, "the next new chat is as the service picks again");
    }

    #[test]
    fn an_open_chat_moves_to_another_subscription_and_keeps_its_session() {
        let mut a = app();
        with_logins(&mut a, true);
        a.sessions = vec![SessionInfo { goal: None, talk: false, remote: None, account: None, id: 3, provider: Provider::CLAUDE, cwd: "/".into(), model: Some("opus".into()), autonomy: Autonomy::Ask, effort: None, profile: None, title: String::new(), state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Default::default(), parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }];
        a.current = Some(3);
        assert!(a.whos()[at(&a, "Claude")].on, "on the user's own login");
        let work = at(&a, "Claude · Рабочая");
        assert!(!a.whos()[work].takes_over, "its own CLI: the same session");
        a.pick_who(work, |_| Some("sonnet".into()));
        let s = &a.sessions[0];
        assert_eq!((s.account, s.model.as_deref(), s.provider), (Some(2), Some("opus"), Provider::CLAUDE), "its model as it was");
        assert_eq!(a.who_label(), "Claude · Рабочая");
        a.pick_who(at(&a, "Codex"), |_| Some("gpt-5".into()));
        let s = &a.sessions[0];
        assert_eq!((s.provider, s.account), (Provider::CODEX, None), "Codex takes it over on its own login");
        a.pick_who(at(&a, "Claude · Рабочая"), |_| Some("opus".into()));
        assert_eq!((a.sessions[0].provider, a.sessions[0].account), (Provider::CLAUDE, Some(2)), "and back, on the subscription chosen");
    }

    #[test]
    fn addresses_are_shortened() {
        assert_eq!(short_address("https://openrouter.ai/api/v1"), "openrouter.ai");
        assert_eq!(short_address("gpu:8000"), "gpu:8000");
    }
}
