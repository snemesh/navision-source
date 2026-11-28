// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The subscription limits of each account, as the service last heard them
//! from any of its chats: a chat that never heard them (a new one, a quiet
//! one) still shows the limits of the account it runs on. Kept in
//! `limits.json` next to the sessions, so a restart keeps them.
//!
//! Which account a chat runs on is the account its CLI is signed in to
//! now, in the folder of the chat's subscription ([`Login`]): a short
//! thread asks each CLI at the start, and for each subscription of its own
//! ([`ask_accounts`], [`Msg::Accounts`]), and again when a chat hears
//! limits of a login not known yet (one signed in since). Limits heard
//! before the answer have no account to go to and are left to the journal.
//! A chat on an LLM profile has no subscription.

use super::Hub;
use crate::actor::Msg;
use nova_agent::{accounts::Account, role_agents::AgentRole, roles::RoleModels, wire::{AccountLimits, SessionInfo}, Limits, Provider};
use std::{
    sync::mpsc::Sender,
    time::{SystemTime, UNIX_EPOCH},
};

/// The account of a CLI's sign-in, as limits are kept by it: its e-mail
/// («max · me@example.com» → «me@example.com»); a plan changing is the same
/// account.
pub fn account_key(signed_in_as: &str) -> String {
    signed_in_as.rsplit(" · ").next().unwrap_or(signed_in_as).to_string()
}

/// A CLI's login: its CLI and the subscription of its own it is in
/// (`None`: the user's own, [`nova_agent::accounts`]).
pub type Login = (Provider, Option<u32>);

/// Ask every installed CLI who is signed in, in the user's own folder and
/// in each subscription's, on a thread of its own; the answer goes to the
/// actor.
pub fn ask_accounts(inbox: Sender<Msg>) {
    let spawned = std::thread::Builder::new().name("nova-agentd-accounts".into()).spawn(move || {
        let mut accounts: Vec<(Login, String)> = nova_agent::detect::all()
            .into_iter()
            .filter(|s| s.signed_in && !s.account.is_empty())
            .map(|s| ((s.provider, None), account_key(&s.account)))
            .collect();
        let list = nova_agent::accounts::Accounts::user().list().inspect_err(|err| tracing::warn!(%err, "the subscriptions are not read"));
        for a in list.unwrap_or_default() {
            let Ok(folder) = a.ensure() else { continue };
            let s = nova_agent::detect::status_in(a.provider, &folder);
            if s.signed_in && !s.account.is_empty() {
                accounts.push(((a.provider, Some(a.id)), account_key(&s.account)));
            }
        }
        let _ = inbox.send(Msg::Accounts(accounts));
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "no thread to ask the CLIs who is signed in");
    }
}

/// What asks the CLIs who is signed in and sends the answer to the actor.
pub type Asker = std::sync::Arc<dyn Fn(Sender<Msg>) + Send + Sync>;

impl Hub {
    /// Login for a side model without an explicit override. A chat's
    /// profile is an endpoint, so it cannot supply a subscription.
    pub(super) fn side_account(&self, chat: &SessionInfo, provider: Provider, models: &RoleModels) -> Option<u32> {
        if chat.provider == provider && chat.profile.is_none() {
            return chat.account;
        }
        models.agents.of(AgentRole::Naming).map(|r| &r.agent)
            .filter(|a| a.provider == provider && a.profile.is_none()).and_then(|a| a.account)
    }

    /// Use the chosen subscription or fail if it is no longer available.
    /// Do not accidentally start a CLI on its own login after a read error.
    pub(super) fn side_login(&self, (provider, id): Login) -> Result<Option<Account>, String> {
        crate::account::get(&self.logins, provider, id)
    }

    /// Skip known exhausted windows without waking a process or arranging a retry.
    /// The next ordinary call rechecks the cache against the current time.
    pub(super) fn side_available(&self, id: u64, call: &str, login: Login, model: Option<&str>) -> bool {
        let now = super::now_ms() / 1000;
        let Some(email) = self.accounts.get(&login) else { return true };
        let reset = self.limits.iter().filter(|a| a.provider == login.0 && a.account == *email)
            .flat_map(AccountLimits::all)
            .filter(|l| l.used_percent >= 100.0 && covers_model(&l.window, model))
            .filter_map(|l| l.resets_at)
            .filter(|&at| at > now)
            .max();
        if let Some(resets_at) = reset {
            tracing::info!(id, call, provider = %login.0, account = ?login.1, model, resets_at, "side call skipped: subscription exhausted");
        }
        reset.is_none()
    }

    /// Another way to ask who is signed in: a test's hub must not run the
    /// CLIs of the machine it is tested on — their answer, coming from
    /// another thread whenever it comes, replaced the accounts the test
    /// had set (the test was red now and then, in CI more than at home).
    #[cfg(test)]
    pub fn set_account_asker(&mut self, asker: Asker) {
        self.account_asker = asker;
    }

    /// Who each CLI is signed in to now.
    pub fn on_accounts(&mut self, accounts: Vec<(Login, String)>) {
        self.accounts = accounts.into_iter().collect();
        self.asking_accounts = false;
    }

    /// An agent on `login` (on a subscription) told its limits. A login
    /// not known yet is asked about once more: the limits after the answer
    /// are kept.
    pub(super) fn heard_limits(&mut self, login: Login, limits: Limits) {
        let provider = login.0;
        let Some(account) = self.accounts.get(&login).cloned() else {
            if !self.asking_accounts {
                self.asking_accounts = true;
                (self.account_asker)(self.inbox.clone());
            }
            return;
        };
        let seen = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        self.limits_of(provider, account).hear(limits, seen);
        self.store.save_limits(&self.limits);
    }

    /// The limits kept of `provider`'s `account`, new ones if none are.
    pub(super) fn limits_of(&mut self, provider: Provider, account: String) -> &mut AccountLimits {
        match self.limits.iter().position(|l| l.provider == provider && l.account == account) {
            Some(i) => &mut self.limits[i],
            None => {
                self.limits.push(AccountLimits::new(provider, account));
                self.limits.last_mut().expect("just pushed")
            }
        }
    }

    /// The limits of every account, the ones the CLIs are signed in to now
    /// marked with the logins on them: a CLI with subscriptions of its own
    /// is on several accounts at once, and a chat's are its login's.
    pub(super) fn account_limits(&self) -> Vec<AccountLimits> {
        let logins = |l: &AccountLimits| {
            let mut on: Vec<Option<u32>> = self.accounts.iter().filter(|((p, _), a)| *p == l.provider && **a == l.account).map(|((_, id), _)| *id).collect();
            on.sort_unstable();
            on
        };
        self.limits.iter().map(|l| (l, logins(l))).map(|(l, on)| AccountLimits { current: !on.is_empty(), logins: on, ..l.clone() }).collect()
    }
}

fn covers_model(window: &str, model: Option<&str>) -> bool {
    nova_agent::usage::window::model(window).is_none_or(|family| {
        model.is_some_and(|model| model.split(['-', '_']).any(|part| part.eq_ignore_ascii_case(&family)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::world::{World, approval};
    use crate::journal::tests::scratch;
    use nova_agent::{wire::{Message, Request}, Event};

    fn limits(used: f32) -> Event {
        Event::Limits(Limits { used_percent: used, resets_at: Some(2_000_000_000), window: "seven_day".into() })
    }

    #[test]
    fn a_side_call_uses_the_chats_account_or_the_other_clis_service_role() {
        use nova_agent::role_agents::{AgentRef, AgentRole};
        let mut w = World::new(scratch());
        let id = w.create();
        let chat = &mut w.hub.sessions.get_mut(&id).unwrap().info;
        chat.provider = Provider::CODEX;
        chat.account = Some(2);
        let mut chosen = RoleModels::default();
        chosen.agents.set(AgentRole::Naming, Some(AgentRef::login(Provider::CLAUDE, Some(3))));
        let chat = &w.hub.sessions[&id].info;
        assert_eq!(w.hub.side_account(chat, Provider::CODEX, &chosen), Some(2));
        assert_eq!(w.hub.side_account(chat, Provider::CLAUDE, &chosen), Some(3));
        assert_eq!(w.hub.side_account(chat, Provider::CLAUDE, &RoleModels::default()), None);
    }

    #[test]
    fn a_model_specific_window_only_blocks_that_model_and_until_its_reset() {
        let mut w = World::new(scratch());
        let login = (Provider::CLAUDE, Some(7));
        w.hub.on_accounts(vec![(login, "me@example.org".into())]);
        let now = super::super::now_ms() / 1000;
        let window = |resets_at| Limits { used_percent: 100.0, resets_at, window: "seven_day:Sonnet".into() };
        w.hub.heard_limits(login, window(Some(now + 3600)));
        assert!(!w.hub.side_available(1, "test", login, Some("claude-sonnet-5")));
        assert!(w.hub.side_available(1, "test", login, Some("haiku")));
        assert!(w.hub.side_available(1, "test", (Provider::CLAUDE, None), Some("sonnet")));
        w.hub.heard_limits(login, window(None));
        assert!(w.hub.side_available(1, "test", login, Some("sonnet")));
        w.hub.heard_limits(login, window(Some(now - 1)));
        assert!(w.hub.side_available(1, "test", login, Some("sonnet")));
    }

    #[test]
    fn limits_are_kept_by_account_and_outlive_the_service() {
        let dir = scratch();
        let mut w = World::new(dir.clone());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "hi"));
        w.agent(limits(40.0));
        let Message::Sessions { limits: told, .. } = w.ask(Request::List) else { panic!() };
        assert!(told.is_empty(), "no account known yet: nothing to keep them by");
        w.hub.on_accounts(vec![((Provider::CLAUDE, None), account_key("max · me@x.org"))]);
        w.agent(limits(41.0));
        w.agent(approval("a"));
        let Message::Sessions { limits: told, .. } = w.ask(Request::List) else { panic!() };
        assert_eq!(told.iter().map(|l| (l.account.as_str(), l.limits.used_percent, l.current)).collect::<Vec<_>>(), [("me@x.org", 41.0, true)]);
        w.hub.store.sync();
        // Another account signed in: the old one's limits stay, not current.
        let mut again = World::new(dir);
        again.hub.on_accounts(vec![((Provider::CLAUDE, None), "other@x.org".into())]);
        let Message::Sessions { limits: told, .. } = again.ask(Request::List) else { panic!() };
        assert_eq!(told.iter().map(|l| (l.account.as_str(), l.current)).collect::<Vec<_>>(), [("me@x.org", false)], "read back after a restart");
    }

    #[test]
    fn a_chat_on_a_subscription_of_its_own_keeps_that_ones_limits() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::UseAccount { id, account: Some(2) });
        w.hub.on_accounts(vec![((Provider::CLAUDE, None), "me@x.org".into()), ((Provider::CLAUDE, Some(2)), "work@x.org".into())]);
        w.ask(Request::say(id, "hi"));
        w.agent(limits(70.0));
        w.agent(approval("a"));
        let Message::Sessions { limits: told, .. } = w.ask(Request::List) else { panic!() };
        assert_eq!(told.iter().map(|l| (l.account.as_str(), l.current)).collect::<Vec<_>>(), [("work@x.org", true)], "not the own login's");
    }

    #[test]
    fn each_current_account_names_the_logins_on_it() {
        let mut w = World::new(scratch());
        w.hub.on_accounts(vec![((Provider::CLAUDE, None), "me@x.org".into()), ((Provider::CLAUDE, Some(1)), "work@x.org".into())]);
        // Each chat's agent tells its limits in turn: the latest one spawned speaks.
        for (login, used) in [(None, 64.0), (Some(1), 0.0)] {
            let id = w.create();
            w.ask(Request::UseAccount { id, account: login });
            w.ask(Request::Attach { id, after: 0 });
            w.ask(Request::say(id, "hi"));
            w.agent(limits(used));
            w.agent(approval("a"));
        }
        let Message::Sessions { limits: told, .. } = w.ask(Request::List) else { panic!() };
        let mut seen: Vec<_> = told.iter().map(|l| (l.account.as_str(), l.limits.used_percent, l.current, l.logins.clone())).collect();
        seen.sort_by(|a, b| a.0.cmp(b.0));
        assert_eq!(seen, [("me@x.org", 64.0, true, vec![None]), ("work@x.org", 0.0, true, vec![Some(1)])], "both current, each on its own login");
    }
}
