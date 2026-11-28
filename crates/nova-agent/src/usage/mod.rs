// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The limits of a subscription read from its provider when asked
//! ([`crate::wire::Request::RefreshLimits`]), every window of them — for
//! Claude the week and the week of one model (Fable), for Codex its five
//! hours and week ([`window`]) — not only the one a chat's CLI happened to
//! tell in a turn ([`crate::Event::Limits`]).
//!
//! Each CLI's provider is an adapter behind [`UsageSource`], and each asks
//! the CLI itself: Claude Code its `get_usage` control request ([`claude`]),
//! Codex its app-server's `account/rateLimits/read` ([`codex`]). Both run on
//! the caller's thread and wait for the CLI: the service calls them on a
//! thread of its own. Nothing here signs in, renews a sign-in, opens a
//! login file or talks to a provider's server: that is the CLI's.
//!
//! How the windows of an account are kept together is [`AccountLimits`]'s
//! here: what a chat hears replaces its window, what is read replaces all;
//! the chip shows the fullest one whose window has not started over.

pub mod claude;
mod codex;
pub mod window;

use crate::words::usage as w;
use crate::{wire::AccountLimits, Limits, Provider};
use std::path::{Path, PathBuf};

/// What a provider says of an account's limits now.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fetched {
    /// The plan as the provider names it («max», «pro»); empty: not said.
    pub plan: String,
    pub windows: Vec<Limits>,
}

/// Where the limits of a login are read: a provider's adapter.
pub trait UsageSource: Send + Sync {
    /// The limits of `provider`'s login whose CLI keeps its sign-in in
    /// `folder`; an error says why not, in words for the user.
    fn fetch(&self, provider: Provider, folder: &Path) -> Result<Fetched, String>;

    /// Who is signed in there, as the CLI says it («max · me@x.org»).
    fn account(&self, provider: Provider, folder: &Path) -> Result<String, String>;
}

/// The installed CLIs themselves, each asked in the login's folder.
pub struct Live;

impl UsageSource for Live {
    fn fetch(&self, provider: Provider, folder: &Path) -> Result<Fetched, String> {
        match provider {
            Provider::CLAUDE => claude::fetch(folder, &claude::Cli),
            Provider::CODEX => codex::fetch(folder),
            other => Err(w::no_usage(other.label())),
        }
    }

    fn account(&self, provider: Provider, folder: &Path) -> Result<String, String> {
        let status = crate::detect::status_in(provider, folder);
        match status.signed_in && !status.account.is_empty() {
            true => Ok(status.account),
            false => Err(status.error.unwrap_or_else(|| w::not_signed_in(provider.label()))),
        }
    }
}

/// The folder `provider`'s CLI keeps login `login` in: the user's own
/// (`None`: the one its variable names, else in the home) or a
/// subscription's, as listed in `accounts` ([`crate::accounts`]). Reads
/// the list: not on a thread that must not wait.
pub fn folder_of(accounts: &crate::accounts::Accounts, provider: Provider, login: Option<u32>) -> Result<PathBuf, String> {
    let home = provider.adapter().and_then(|a| a.home()).ok_or_else(|| w::no_usage(provider.label()))?;
    match login {
        None => {
            let named = std::env::var_os(home.var).filter(|v| !v.is_empty()).map(PathBuf::from);
            Ok(named.unwrap_or_else(|| nova_paths::xdg::home().join(home.user)))
        }
        Some(id) => {
            let account = accounts.get(id)?.ok_or_else(|| crate::words::accounts::no_account().to_string())?;
            account.folder().filter(|f| f.is_dir()).ok_or_else(|| w::no_folder().to_string())
        }
    }
}

impl AccountLimits {
    /// The limits of `provider`'s `account` known of nothing yet.
    pub fn new(provider: Provider, account: String) -> Self {
        let limits = Limits { used_percent: 0.0, resets_at: None, window: String::new() };
        AccountLimits { provider, account, limits, seen: 0, current: false, logins: Vec::new(), windows: Vec::new(), plan: String::new(), fetched: 0 }
    }

    /// Every window known: all read or heard, or the one an older service told.
    pub fn all(&self) -> Vec<&Limits> {
        if self.windows.is_empty() && !(self.limits.window.is_empty() && self.seen == 0) {
            return vec![&self.limits];
        }
        self.windows.iter().collect()
    }

    /// The chip's window at `now` (Unix seconds): the fullest one that has
    /// not started over since it was told.
    pub fn shown(&self, now: i64) -> Option<&Limits> {
        self.all().into_iter().filter(|l| !ended(l, now)).max_by(|a, b| a.used_percent.total_cmp(&b.used_percent))
    }

    /// A chat told the limits of one window at `seen` (Unix ms).
    pub fn hear(&mut self, limits: Limits, seen: i64) {
        if self.windows.is_empty() && !self.limits.window.is_empty() && self.limits.window != limits.window {
            // Kept by an older build: the one window it knew stays a window.
            self.windows.push(self.limits.clone());
        }
        self.windows.retain(|w| w.window != limits.window);
        self.windows.push(limits);
        self.seen = seen;
        self.fold();
    }

    /// The provider was asked at `at` (Unix ms): what it said is all there is.
    pub fn take(&mut self, fetched: Fetched, at: i64) {
        self.windows = fetched.windows;
        if !fetched.plan.is_empty() {
            self.plan = fetched.plan;
        }
        (self.seen, self.fetched) = (at, at);
        self.fold();
    }

    /// `limits`, which older builds read: the fullest window now.
    fn fold(&mut self) {
        let fullest = self.windows.iter().max_by(|a, b| a.used_percent.total_cmp(&b.used_percent));
        if let Some(l) = fullest {
            self.limits = l.clone();
        }
    }
}

/// Whether `l`'s window has started over by `now`: what it says is no longer so.
pub fn ended(l: &Limits, now: i64) -> bool {
    l.resets_at.is_some_and(|at| at <= now)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(name: &str, used: f32, resets_at: Option<i64>) -> Limits {
        Limits { used_percent: used, resets_at, window: name.into() }
    }

    #[test]
    fn the_chip_shows_the_fullest_window_still_counting() {
        let mut a = AccountLimits::new(Provider::CLAUDE, "me@x.org".into());
        assert!(a.all().is_empty() && a.shown(0).is_none(), "nothing known");
        a.take(Fetched { plan: "max".into(), windows: vec![window("seven_day", 71.0, Some(1_000)), window("seven_day:Fable", 90.0, Some(50))] }, 7);
        assert_eq!(a.shown(10).map(|l| l.window.as_str()), Some("seven_day:Fable"));
        assert_eq!(a.shown(60).map(|l| l.window.as_str()), Some("seven_day"), "Fable's week started over");
        assert_eq!(a.limits.window, "seven_day:Fable", "older builds read the fullest");
        assert_eq!((a.plan.as_str(), a.fetched, a.seen), ("max", 7, 7));
        assert!(a.shown(2_000).is_none(), "every window started over");
    }

    #[test]
    fn a_heard_window_replaces_its_own_and_keeps_the_rest() {
        let mut a = AccountLimits::new(Provider::CLAUDE, "me@x.org".into());
        a.take(Fetched { plan: String::new(), windows: vec![window("seven_day", 71.0, None), window("seven_day:Fable", 12.0, None)] }, 1);
        a.hear(window("seven_day", 80.0, None), 5);
        assert_eq!(a.all().iter().map(|l| (l.window.as_str(), l.used_percent)).collect::<Vec<_>>(), [("seven_day:Fable", 12.0), ("seven_day", 80.0)]);
        assert_eq!((a.limits.window.as_str(), a.seen, a.fetched), ("seven_day", 5, 1), "heard, not read");
    }

    #[test]
    fn the_one_window_of_an_older_build_stays_one() {
        let mut a = AccountLimits::new(Provider::CLAUDE, "me@x.org".into());
        (a.limits, a.seen) = (window("seven_day", 40.0, None), 3);
        assert_eq!(a.all().len(), 1, "an older service's limits are a window");
        a.hear(window("seven_day:Fable", 10.0, None), 4);
        assert_eq!(a.all().iter().map(|l| l.window.as_str()).collect::<Vec<_>>(), ["seven_day", "seven_day:Fable"]);
    }

    /// The providers themselves, for the user's own logins: needs the
    /// network and signed-in CLIs (`cargo test -p nova-agent -- --ignored live_providers`).
    #[test]
    #[ignore]
    fn live_providers_answer() {
        let accounts = crate::accounts::Accounts::user();
        for provider in [Provider::CLAUDE, Provider::CODEX] {
            let folder = folder_of(&accounts, provider, None).unwrap();
            let read = Live.fetch(provider, &folder);
            eprintln!("{} {}: {read:?}", provider.label(), folder.display());
            assert!(read.is_ok_and(|f| !f.windows.is_empty()));
        }
    }

    #[test]
    fn old_and_new_builds_read_each_others_limits() {
        let old = r#"{"provider":"claude","account":"me@x.org","limits":{"used_percent":4.0,"resets_at":null,"window":"seven_day"},"seen":1}"#;
        let a: AccountLimits = serde_json::from_str(old).unwrap();
        assert!(a.windows.is_empty() && a.plan.is_empty() && a.fetched == 0);
        let mut b = a.clone();
        b.take(Fetched { plan: "max".into(), windows: vec![window("seven_day:Fable", 1.0, None)] }, 9);
        let json = serde_json::to_string(&b).unwrap();
        assert!(json.contains(r#""windows""#) && json.contains(r#""fetched":9"#));
        assert!(!serde_json::to_string(&a).unwrap().contains("windows"), "nothing new written when there is nothing");
    }
}
