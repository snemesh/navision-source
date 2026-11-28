// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which agent each role runs on, as «Настройки Помощника → Роли» chose:
//! new chats, the voice of NovaOS, the dispatchers (the voice's agent when
//! none is chosen) and the tasks they start, and the service model
//! («Служебная модель»: chats' names and summaries, on a subscription of
//! its own) and the quick voice («Быстрый голос»: a live phrase while the
//! dispatcher thinks). An agent is a login of a CLI (the user's own sign-in, or one of
//! [`crate::accounts`]) or a model server (an LLM profile); a role may name
//! a second one, its fallback, taken when the first cannot work: its
//! subscription's limit is used up, its account or server is gone. Kept
//! in [`crate::roles::RoleModels::agents`]; none chosen: the role runs as
//! before (the CLI of new chats, the user's main login of it).

use crate::Provider;
use serde::{Deserialize, Serialize};

/// An agent a role may run on.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AgentRef {
    pub provider: Provider,
    /// One of the CLI's other subscriptions ([`crate::accounts::Account::id`]);
    /// none: its main login.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<u32>,
    /// A model server (an LLM profile's name), run by `provider`'s CLI.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
}

impl AgentRef {
    pub fn login(provider: Provider, account: Option<u32>) -> AgentRef {
        AgentRef { provider, account, profile: None }
    }

    pub fn server(provider: Provider, profile: impl Into<String>) -> AgentRef {
        AgentRef { provider, account: None, profile: Some(profile.into()) }
    }
}

/// A role's agent and its fallback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleAgent {
    pub agent: AgentRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<AgentRef>,
}

impl RoleAgent {
    /// The agent to run on: the chosen one unless it cannot work and the
    /// fallback can (`works` says which can); then the fallback.
    pub fn pick(&self, works: impl Fn(&AgentRef) -> bool) -> &AgentRef {
        match &self.fallback {
            Some(fallback) if !works(&self.agent) && works(fallback) => fallback,
            _ => &self.agent,
        }
    }
}

/// Whose agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentRole {
    Chats,
    Voice,
    Tasks,
    /// The dispatchers: the system's and each project's.
    Dispatcher,
    /// The service model: names and «Итог» of chats of its CLI, on its
    /// subscription; none, or one that cannot work now: the chat's own.
    Naming,
    /// The quick voice: one short live phrase in a voice talk while the
    /// dispatcher thinks; none: Claude Code's main login, else Codex's.
    Quick,
}

/// Each role's agent; none: as before.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleAgents {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chats: Option<RoleAgent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<RoleAgent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tasks: Option<RoleAgent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dispatcher: Option<RoleAgent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub naming: Option<RoleAgent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quick: Option<RoleAgent>,
}

impl RoleAgents {
    pub fn is_empty(&self) -> bool {
        self == &RoleAgents::default()
    }

    pub fn of(&self, role: AgentRole) -> Option<&RoleAgent> {
        match role {
            AgentRole::Chats => self.chats.as_ref(),
            AgentRole::Voice => self.voice.as_ref(),
            AgentRole::Tasks => self.tasks.as_ref(),
            AgentRole::Dispatcher => self.dispatcher.as_ref(),
            AgentRole::Naming => self.naming.as_ref(),
            AgentRole::Quick => self.quick.as_ref(),
        }
    }

    pub fn of_mut(&mut self, role: AgentRole) -> &mut Option<RoleAgent> {
        match role {
            AgentRole::Chats => &mut self.chats,
            AgentRole::Voice => &mut self.voice,
            AgentRole::Tasks => &mut self.tasks,
            AgentRole::Dispatcher => &mut self.dispatcher,
            AgentRole::Naming => &mut self.naming,
            AgentRole::Quick => &mut self.quick,
        }
    }

    /// Run `role` on `agent`; none: as before (and no fallback then). A
    /// fallback equal to the new agent goes.
    pub fn set(&mut self, role: AgentRole, agent: Option<AgentRef>) {
        let slot = self.of_mut(role);
        *slot = agent.map(|agent| {
            let fallback = slot.take().and_then(|r| r.fallback).filter(|f| *f != agent);
            RoleAgent { agent, fallback }
        });
    }

    /// `role`'s fallback; only a role with an agent of its own has one.
    pub fn set_fallback(&mut self, role: AgentRole, fallback: Option<AgentRef>) {
        if let Some(r) = self.of_mut(role) {
            r.fallback = fallback.filter(|f| *f != r.agent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_short_and_read_back() {
        let mut a = RoleAgents::default();
        assert!(a.is_empty());
        a.set(AgentRole::Tasks, Some(AgentRef::login(Provider::CLAUDE, Some(2))));
        a.set_fallback(AgentRole::Tasks, Some(AgentRef::server(Provider::CLAUDE, "Local agent")));
        let text = serde_json::to_string(&a).unwrap();
        assert_eq!(text, r#"{"tasks":{"agent":{"provider":"claude","account":2},"fallback":{"provider":"claude","profile":"Local agent"}}}"#);
        assert_eq!(serde_json::from_str::<RoleAgents>(&text).unwrap(), a);
        let mut b = RoleAgents::default();
        b.set(AgentRole::Naming, Some(AgentRef::login(Provider::CLAUDE, Some(3))));
        let text = serde_json::to_string(&b).unwrap();
        assert_eq!(text, r#"{"naming":{"agent":{"provider":"claude","account":3}}}"#, "the service model's subscription");
        assert_eq!(serde_json::from_str::<RoleAgents>(&text).unwrap(), b);
    }

    #[test]
    fn a_fallback_needs_an_agent_and_differs_from_it() {
        let mut a = RoleAgents::default();
        a.set_fallback(AgentRole::Voice, Some(AgentRef::login(Provider::CODEX, None)));
        assert!(a.voice.is_none(), "no agent of its own: nothing to fall back from");
        a.set(AgentRole::Voice, Some(AgentRef::login(Provider::CLAUDE, None)));
        a.set_fallback(AgentRole::Voice, Some(AgentRef::login(Provider::CODEX, None)));
        a.set(AgentRole::Voice, Some(AgentRef::login(Provider::CODEX, None)));
        assert_eq!(a.voice.as_ref().unwrap().fallback, None, "the fallback became the agent");
        a.set(AgentRole::Voice, None);
        assert!(a.is_empty());
    }

    #[test]
    fn the_fallback_runs_only_when_the_agent_cannot_and_it_can() {
        let main = AgentRef::login(Provider::CLAUDE, None);
        let spare = AgentRef::login(Provider::CODEX, None);
        let r = RoleAgent { agent: main.clone(), fallback: Some(spare.clone()) };
        assert_eq!(r.pick(|_| true), &main);
        assert_eq!(r.pick(|a| *a != main), &spare);
        assert_eq!(r.pick(|_| false), &main, "neither works: the chosen one says why");
        assert_eq!(RoleAgent { agent: main.clone(), fallback: None }.pick(|_| false), &main);
    }
}
