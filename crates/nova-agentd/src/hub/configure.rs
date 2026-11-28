// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A session's own settings for its next agent: model, autonomy, effort
//! and who does it (an LLM profile or the subscription, which of the
//! subscriptions of its CLI: «Кто делает»). They apply from the agent's next start: an idle agent stops
//! now, so the next message starts it with them; a working one stops when
//! its turn ends. An agent with a command still running under it (a build
//! it left in the background) is not stopped for them: stopping would
//! kill the command; it takes them when it sleeps on its own.

use super::{no_session, Hub};
use nova_agent::{wire::{SessionInfo, State}, Autonomy};

impl Hub {
    /// New model and autonomy (`None`: unchanged; an empty model is the
    /// CLI's own default).
    pub(super) fn configure(&mut self, id: u64, model: Option<String>, autonomy: Option<Autonomy>) -> Result<(), String> {
        // A new mode alone, which the running CLI takes at once: no restart
        // (unless a dispatcher gains or loses its hands: `dispatch_access`).
        if let (None, Some(mode)) = (&model, autonomy) {
            let was = self.sessions.get(&id).map(|s| (s.info.role, s.info.autonomy));
            let live = was.is_some_and(|(role, was)| !super::dispatch_access::restarts(role, was, mode));
            if live && self.switch_mode(id, mode)? {
                return Ok(());
            }
        }
        self.change(id, |info| {
            if let Some(model) = model {
                info.model = Some(model).filter(|m| !m.is_empty());
            }
            if let Some(autonomy) = autonomy {
                info.autonomy = autonomy;
            }
        })
    }

    /// Session `id` runs on `profile` (`None`: its CLI's subscription) from
    /// its next turn, the profile's model. A profile on another CLI is
    /// refused: the session is its CLI's own and cannot go on in another.
    pub(super) fn use_profile(&mut self, id: u64, profile: Option<String>) -> Result<(), String> {
        let profile = profile.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
        let provider = self.sessions.get(&id).ok_or_else(|| no_session(id))?.info.provider;
        if let Some(name) = &profile {
            let cli = self.routines.cli(name).ok_or_else(|| crate::words::chat::no_profile(name))?;
            if cli != provider {
                return Err(crate::words::chat::profile_on_other_cli(name, cli.label(), provider.label()));
            }
        }
        self.change(id, |info| {
            if info.profile != profile {
                info.model = None;
            }
            if profile.is_some() { info.account = None; }
            info.profile = profile;
        })
    }

    /// Session `id` runs on subscription `account` of its CLI (`None`: the
    /// user's own login) from its next turn, on the subscription and not a
    /// profile. Its model stays: the subscriptions of one CLI offer the
    /// same. Whether the account is its CLI's is told when it starts
    /// (`nova-agentd`'s starter reads the list): the actor reads no file.
    pub(super) fn use_account(&mut self, id: u64, account: Option<u32>) -> Result<(), String> {
        self.change(id, |info| {
            if info.profile.take().is_some() { info.model = None; }
            info.account = account;
        })
    }

    /// The session's own effort (`None` or empty: its role's in Settings).
    pub(super) fn set_effort(&mut self, id: u64, effort: Option<String>) -> Result<(), String> {
        self.change(id, |info| info.effort = effort.filter(|e| !e.is_empty()))
    }

    /// Change session `id`'s settings with `apply`; they take effect from
    /// its agent's next start.
    pub(super) fn change(&mut self, id: u64, apply: impl FnOnce(&mut SessionInfo)) -> Result<(), String> {
        let previous = &self.sessions.get(&id).ok_or_else(|| no_session(id))?.info;
        let mut next = previous.clone(); apply(&mut next);
        if self.project_of(&next) != self.project_of(previous) || next.parent != previous.parent { self.phone_scope_changing(id); }
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        slot.info = next;
        match slot.info.state {
            // What it left running in the background (a command, a subagent)
            // would die with its CLI ([`Slot::may_stop`]).
            State::Idle if !slot.may_stop() => {
                tracing::info!(id, background = slot.background(), "new settings wait while the agent's background work runs");
                slot.reconfigure = true;
            }
            State::Idle => {
                slot.stop();
                slot.cool();
            }
            State::Working | State::Waiting => slot.reconfigure = true,
            State::Asleep | State::Unknown => {}
        }
        self.store.save(&slot.info, false);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{wire::{Message, Request, State}, Event};

    #[test]
    fn a_chat_thinks_with_its_own_effort_over_its_role() {
        let mut w = World::new(scratch());
        w.models.lock().unwrap().efforts.chats.set(nova_agent::Provider::CLAUDE, Some("low".into()));
        let id = w.create();
        assert_eq!(w.ask(Request::Effort { id, effort: Some("max".into()) }), Message::Ok);
        assert_eq!(w.hub.list()[0].effort.as_deref(), Some("max"), "shown to every client");
        w.ask(Request::say(id, "привет"));
        assert_eq!(w.fakes.lock().unwrap().configs[0].effort.as_deref(), Some("max"));
        // Back to the role's: Settings' again, from the next start (the turn ends first).
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.ask(Request::Effort { id, effort: Some(String::new()) }), Message::Ok);
        w.ask(Request::say(id, "ещё"));
        assert_eq!(w.fakes.lock().unwrap().configs.last().unwrap().effort.as_deref(), Some("low"));
        assert!(matches!(w.ask(Request::Effort { id: 99, effort: None }), Message::Error { .. }));
    }

    #[test]
    fn new_settings_do_not_kill_a_command_left_running() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "собери в фоне"));
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.fakes.lock().unwrap().commands = 1;
        assert_eq!(w.ask(Request::Configure { id, model: Some("opus".into()), autonomy: None }), Message::Ok);
        assert_eq!(w.hub.list()[0].state, State::Idle, "the build goes on");
        // A turn that ends while it still runs does not stop the agent either.
        w.ask(Request::say(id, "как там?"));
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.hub.list()[0].state, State::Idle);
        assert_eq!(w.fakes.lock().unwrap().configs.len(), 1);
        // Done: it sleeps, and the next message starts it with the new model.
        w.fakes.lock().unwrap().commands = 0;
        w.later(crate::hub::agents::IDLE_SLEEP);
        assert_eq!(w.hub.list()[0].state, State::Asleep);
        w.ask(Request::say(id, "дальше"));
        assert_eq!(w.fakes.lock().unwrap().configs.last().unwrap().model.as_deref(), Some("opus"));
    }

    #[test]
    fn a_chat_moves_to_a_profile_of_its_own_cli_and_back() {
        use nova_agent::Provider;
        let mut w = World::new(scratch());
        w.hub.set_routine_kinds(std::sync::Arc::new(|p| match p {
            "Local agent" => Some(Provider::CLAUDE),
            "Gpt" => Some(Provider::CODEX),
            _ => None,
        }));
        let id = w.create();
        let account = w.hub.logins.add(Provider::CLAUDE, "Рабочая").unwrap();
        assert_eq!(w.ask(Request::UseAccount { id, account: Some(account.id) }), Message::Ok);
        w.ask(Request::Configure { id, model: Some("opus".into()), autonomy: None });
        assert_eq!(w.ask(Request::UseProfile { id, profile: Some("Local agent".into()) }), Message::Ok);
        let info = w.hub.list()[0].clone();
        assert_eq!((info.profile.as_deref(), info.model, info.account), (Some("Local agent"), None, None), "the profile's model, not the subscription's");
        let Message::Error { message } = w.ask(Request::UseProfile { id, profile: Some("Gpt".into()) }) else { panic!("another CLI") };
        assert!(message.contains("новую беседу"), "{message}");
        assert!(matches!(w.ask(Request::UseProfile { id, profile: Some("нет".into()) }), Message::Error { .. }));
        assert_eq!(w.ask(Request::UseProfile { id, profile: None }), Message::Ok);
        assert_eq!(w.hub.list()[0].profile, None, "back on the subscription");
    }

    #[test]
    fn a_chat_moves_to_another_subscription_of_its_cli_and_its_conversation_goes_on() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "привет"));
        w.agent(Event::Started { session: "conv-1".into(), model: "opus".into(), cwd: "/p".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.ask(Request::UseAccount { id, account: Some(2) }), Message::Ok);
        assert_eq!(w.hub.list()[0].account, Some(2), "shown to every client");
        w.ask(Request::say(id, "дальше"));
        let config = w.fakes.lock().unwrap().configs.last().unwrap().clone();
        assert_eq!((config.account, config.resume.as_deref()), (Some(2), Some("conv-1")));
        assert!(matches!(w.ask(Request::UseAccount { id: 99, account: None }), Message::Error { .. }));
    }
}
