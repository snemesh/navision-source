// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which agents a project's roles may run: the CLIs that are installed and
//! signed in ([`crate::detect`], each adapter's own status check and its
//! limit), then the subscriptions of their own signed in too
//! ([`crate::accounts`]): one choice per subscription.

use crate::{accounts::Account, detect::Status, Provider};

/// An agent a role may run.
#[derive(Debug, Clone, PartialEq)]
pub struct Available {
    pub provider: Provider,
    /// «Claude», «Codex».
    pub label: &'static str,
    /// Plan and account as the CLI says them; may be empty.
    pub account: String,
    /// A subscription of the CLI's own (its id and the user's name for it);
    /// `None`: the CLI's main login.
    pub subscription: Option<(u32, String)>,
    /// The user's name for the CLI's main login («Личная»); empty: none.
    pub own_name: String,
}

impl Available {
    /// Its name in a menu: «Claude», «Claude · Рабочая».
    pub fn name(&self) -> String {
        match &self.subscription {
            Some((_, name)) => format!("{} · {name}", self.label),
            None if !self.own_name.is_empty() => format!("{} · {}", self.label, self.own_name),
            None => self.label.to_string(),
        }
    }

    /// Its subscription's id, if one of its own.
    pub fn login(&self) -> Option<u32> {
        self.subscription.as_ref().map(|(id, _)| *id)
    }
}

/// The CLIs among `statuses` a role may run: installed and signed in, in
/// the adapters' order.
pub fn of(statuses: &[Status]) -> Vec<Available> {
    statuses
        .iter()
        .filter(|s| s.program.is_some() && s.signed_in)
        .map(|s| Available { provider: s.provider, label: s.provider.label(), account: s.account.clone(), subscription: None, own_name: String::new() })
        .collect()
}

/// `own` (from [`of`]) with the signed-in ones of `subscriptions`, each
/// after its CLI's own login.
pub fn with_subscriptions(own: Vec<Available>, subscriptions: &[(Account, Status)]) -> Vec<Available> {
    let theirs = |p: Provider| {
        subscriptions.iter().filter(move |(a, s)| a.provider == p && s.program.is_some() && s.signed_in).map(|(a, s)| Available {
            provider: a.provider,
            label: a.provider.label(),
            account: s.account.clone(),
            subscription: Some((a.id, a.name.clone())),
            own_name: String::new(),
        })
    };
    let mut out = Vec::new();
    for p in crate::providers::all().into_iter().map(|a| a.id()) {
        out.extend(own.iter().filter(|a| a.provider == p).cloned());
        out.extend(theirs(p));
    }
    out
}

/// What runs now: asks every CLI at once ([`crate::detect::all`]). Blocks
/// for as long as the slowest CLI takes to say who is signed in (bounded
/// by its adapter's check): call it off a window's thread.
pub fn available() -> Vec<Available> {
    let accounts = crate::accounts::Accounts::user();
    let list = accounts.list().unwrap_or_default();
    let names = accounts.own_names().unwrap_or_default();
    let subscriptions = std::thread::Builder::new().name("nova-agent-subscriptions".into()).spawn(move || crate::accounts::statuses(list));
    let mut own = of(&crate::detect::all());
    for a in &mut own {
        a.own_name = names.iter().find(|(p, _)| *p == a.provider).map(|(_, n)| n.clone()).unwrap_or_default();
    }
    // Not asked (no thread): the CLIs' own logins alone.
    let subscriptions = subscriptions.ok().and_then(|t| t.join().ok()).unwrap_or_default();
    with_subscriptions(own, &subscriptions)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(provider: Provider, installed: bool, signed_in: bool) -> Status {
        Status { provider, program: installed.then(|| "/usr/bin/x".into()), signed_in, account: if signed_in { "max".into() } else { String::new() }, error: None }
    }

    #[test]
    fn only_signed_in_clis_are_choices() {
        let list = of(&[status(Provider::CLAUDE, true, true), status(Provider::CODEX, true, false)]);
        assert_eq!(list, [Available { provider: Provider::CLAUDE, label: "Claude", account: "max".into(), subscription: None, own_name: String::new() }]);
        assert!(of(&[status(Provider::CODEX, false, true)]).is_empty(), "not installed");
    }

    #[test]
    fn the_subscriptions_signed_in_follow_their_clis_own_login() {
        let own = of(&[status(Provider::CLAUDE, true, true), status(Provider::CODEX, true, true)]);
        let sub = |id, provider, name: &str| Account { id, provider, name: name.into() };
        let subs = [
            (sub(2, Provider::CLAUDE, "Рабочая"), status(Provider::CLAUDE, true, true)),
            (sub(3, Provider::CLAUDE, "Без входа"), status(Provider::CLAUDE, true, false)),
            (sub(4, Provider::CODEX, "Вторая"), status(Provider::CODEX, true, true)),
        ];
        let names: Vec<String> = with_subscriptions(own, &subs).iter().map(Available::name).collect();
        assert_eq!(names, ["Claude", "Claude · Рабочая", "Codex", "Codex · Вторая"]);
        let only = with_subscriptions(Vec::new(), &subs[..1]);
        assert_eq!(only[0].login(), Some(2), "signed in even when the CLI's own login is signed out");
    }
}
