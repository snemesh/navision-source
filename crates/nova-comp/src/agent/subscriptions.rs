// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The subscriptions the Помощник's «Агенты» show: each CLI that can
//! keep a folder of its own (`CliAdapter::home`) with the user's login and
//! the subscriptions of their own (`nova_agent::accounts`), who is signed
//! in to each, and which one new chats of its CLI take. Reading runs the
//! CLIs and changing writes the list and the folders, so both happen on a
//! thread (the page's glue, `settings_page::accounts`); this module is the
//! work they do and the rows they leave.

use nova_agent::accounts::{self, Account, Accounts};
use nova_agent::{detect, providers, Provider};
use smithay::reexports::calloop::RegistrationToken;
use std::sync::mpsc;

/// Who is signed in there.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SignIn {
    /// Not asked yet, or being asked.
    #[default]
    Checking,
    /// The CLI is not installed.
    Missing,
    SignedOut,
    /// Signed in: plan and account as the CLI says them, maybe empty.
    SignedIn(String),
    /// The CLI did not answer.
    Silent,
}

/// One subscription as read.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SubRow {
    /// Its CLI's name («Claude»).
    pub cli: String,
    /// The person's name for it; empty: the CLI's login of the user.
    pub name: String,
    pub sign_in: SignIn,
    /// New chats of its CLI start on it.
    pub main: bool,
    /// A subscription of its own: it can be removed.
    pub own: bool,
    /// Its limits as `nova-agentd` last heard them: window and percent.
    pub limits: Vec<(String, u8)>,
}

/// A row's subscription: its CLI and its id among the subscriptions of
/// their own (`None`: the user's login).
pub type Login = (Provider, Option<u32>);

/// A change asked for on the page.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Add(Provider),
    MakeMain(Login),
    Remove(u32),
    /// Name a login: the user's name for it (empty on the user's own: the CLI's).
    Rename(Login, String),
}

/// What a thread sends back: the rows (with their logins), what went wrong,
/// and a subscription to sign in to now (one just added, its folder made).
#[derive(Debug, Default)]
pub struct Found {
    pub rows: Vec<(Login, SubRow)>,
    pub error: Option<String>,
    pub sign_in: Option<Login>,
}

/// The page's state between frames.
#[derive(Default)]
pub struct Subscriptions {
    pub(crate) rows: Vec<(Login, SubRow)>,
    pub(crate) confirm: Option<usize>,
    /// The agent whose page shows, by its row of «Агенты».
    pub(crate) page: Option<usize>,
    /// The login whose name the page's field holds: a save goes to it
    /// alone, whatever row the page's index has come to mean since.
    pub(crate) naming: Option<Login>,
    /// Its model whose effort menu is open.
    pub(crate) effort_menu: Option<usize>,
    /// «Добавить модель»'s menu is open on the page.
    pub(crate) add_menu: bool,
    /// «Добавить агента» is open; and the ACP command's form in it.
    pub(crate) adding: Option<bool>,
    pub(crate) error: Option<String>,
    pub(crate) rx: Option<mpsc::Receiver<Found>>,
    pub(crate) token: Option<RegistrationToken>,
    /// The list's file, followed while the page shows.
    pub(crate) follow: Option<(nova_watch::Watcher, mpsc::Receiver<()>, Option<RegistrationToken>)>,
    /// Something changed while a look was under way: look again after it.
    pub(crate) again: bool,
}

impl Subscriptions {
    pub fn rows(&self) -> &[(Login, SubRow)] {
        &self.rows
    }
}

/// The CLIs that can take a subscription of their own, in Settings' order.
pub fn addable() -> Vec<Provider> {
    providers::all().into_iter().filter(|a| a.home().is_some()).map(|a| a.id()).collect()
}

/// What a sign-in says, as the page has it.
fn sign_in(s: &detect::Status) -> SignIn {
    match s {
        detect::Status { program: None, .. } => SignIn::Missing,
        detect::Status { error: Some(_), .. } => SignIn::Silent,
        detect::Status { signed_in: true, account, .. } => SignIn::SignedIn(account.clone()),
        _ => SignIn::SignedOut,
    }
}

/// How each login is asked who is signed in: the user's own folder of the
/// CLI, or a subscription's folder (the CLIs; a stand-in in tests).
pub trait Ask {
    fn own(&self, provider: Provider) -> detect::Status;
    fn of(&self, account: &Account) -> detect::Status;
    /// The limits heard of every account.
    fn limits(&self) -> Vec<nova_agent::wire::AccountLimits>;
}

/// The CLIs themselves.
pub struct Clis;

impl Ask for Clis {
    fn own(&self, provider: Provider) -> detect::Status {
        detect::status(provider)
    }
    /// In its folder, made first (its links into the user's folder).
    fn of(&self, account: &Account) -> detect::Status {
        match account.ensure() {
            Ok(folder) => detect::status_in(account.provider, &folder),
            Err(err) => detect::Status { provider: account.provider, program: None, signed_in: false, account: String::new(), error: Some(err) },
        }
    }
    fn limits(&self) -> Vec<nova_agent::wire::AccountLimits> {
        heard_limits()
    }
}

/// Every row: each CLI's own login, then the subscriptions of their own in
/// the order they were added; `first` gets them before any CLI is asked.
pub fn read(list: &Accounts, ask: &dyn Ask, first: &dyn Fn(Vec<(Login, SubRow)>)) -> Result<Vec<(Login, SubRow)>, String> {
    let accounts = list.list()?;
    let clis = addable();
    let main = |p: Provider| list.main_of(p).ok().flatten();
    let label = |p: Provider| p.label().to_string();
    let own = |p: Provider| {
        let name = list.own_name(p).ok().flatten().unwrap_or_default();
        ((p, None), SubRow { cli: label(p), name, main: main(p).is_none(), ..Default::default() })
    };
    let mut rows: Vec<(Login, SubRow)> = clis.iter().map(|&p| own(p)).collect();
    for a in &accounts {
        let row = SubRow { cli: label(a.provider), name: a.name.clone(), main: main(a.provider) == Some(a.id), own: true, ..Default::default() };
        rows.push(((a.provider, Some(a.id)), row));
    }
    first(rows.clone());
    for ((provider, id), row) in &mut rows {
        let status = match id.and_then(|id| accounts.iter().find(|a| a.id == id)) {
            None => ask.own(*provider),
            Some(a) => ask.of(a),
        };
        row.sign_in = sign_in(&status);
    }
    let heard = ask.limits();
    for ((provider, _), row) in &mut rows {
        if let SignIn::SignedIn(account) = &row.sign_in {
            let key = account.rsplit(" · ").next().unwrap_or(account);
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
            row.limits = heard.iter().filter(|l| l.provider == *provider && l.account == key).flat_map(|l| bars(l, now)).collect();
        }
    }
    Ok(rows)
}

/// An account's limits as the page shows them: every window known, named
/// as the Помощник names it, the week of all models first (a Claude
/// subscription has the week and Fable's week since November 2026; Codex
/// its five hours and week); a window that has started over by `now`
/// (Unix seconds) is empty.
fn bars(l: &nova_agent::wire::AccountLimits, now: i64) -> Vec<(String, u8)> {
    use nova_agent::usage::{ended, window};
    let mut all = l.all();
    all.sort_by_key(|w| window::order(&w.window));
    let percent = |w: &nova_agent::Limits| if ended(w, now) { 0 } else { w.used_percent.round().clamp(0.0, 100.0) as u8 };
    all.into_iter().map(|w| (window::name(&w.window), percent(w))).collect()
}

/// The subscriptions' limits as `nova-agentd` keeps them
/// (`$XDG_STATE_HOME/nova/agents/limits.json`); none when it is not there.
pub fn heard_limits() -> Vec<nova_agent::wire::AccountLimits> {
    let path = nova_paths::xdg::state_home().join("nova/agents/limits.json");
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Make `change` in `list`; returns a subscription just added, to make
/// its folder for and sign in to now.
pub fn change(list: &Accounts, change: &Change) -> Result<Option<Account>, String> {
    match change {
        Change::Add(provider) => {
            let taken = list.list()?.iter().filter(|a| a.provider == *provider).count();
            // The user's own login is the first: the new one is the next.
            // Its row says the CLI already: «Claude · Подписка 2».
            list.add(*provider, &format!("Подписка {}", taken + 2)).map(Some)
        }
        Change::MakeMain((provider, id)) => list.set_main(*provider, *id).map(|()| None),
        Change::Rename((provider, None), name) => list.rename_own(*provider, name).map(|()| None),
        Change::Rename((_, Some(id)), name) => list.rename(*id, name).map(|()| None),
        Change::Remove(id) => {
            let gone = list.remove(*id)?;
            accounts::forget(&gone)?;
            Ok(None)
        }
    }
}

/// The command that signs `login` in, run by `sh` in a terminal: the CLI's
/// own (`claude auth login`), in the subscription's folder when it is one.
pub fn sign_in_script(login: Login) -> Option<String> {
    let adapter = login.0.adapter()?;
    let hint = adapter.login_hint()?;
    let Some(id) = login.1 else { return Some(hint.to_string()) };
    let account = Account { id, provider: login.0, name: String::new() };
    let (home, folder) = (account.home()?, account.folder()?);
    Some(format!("{}='{}' {hint}", home.var, folder.display().to_string().replace('\'', r"'\''")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Fake;
    impl Ask for Fake {
        fn own(&self, provider: Provider) -> detect::Status {
            detect::Status { provider, program: Some("/bin/x".into()), signed_in: true, account: "max · me@x.org".into(), error: None }
        }
        fn of(&self, account: &Account) -> detect::Status {
            detect::Status { provider: account.provider, program: Some("/bin/x".into()), signed_in: false, account: String::new(), error: None }
        }
        fn limits(&self) -> Vec<nova_agent::wire::AccountLimits> {
            let limits = nova_agent::Limits { used_percent: 41.6, resets_at: None, window: "seven_day".into() };
            vec![nova_agent::wire::AccountLimits { provider: Provider::CLAUDE, account: "me@x.org".into(), limits, seen: 0, current: true, logins: Vec::new(), windows: Vec::new(), plan: String::new(), fetched: 0 }]
        }
    }

    fn store(name: &str) -> (Accounts, PathBuf) {
        let dir = std::env::temp_dir().join(format!("nova-comp-subs-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        (Accounts::new(dir.join("accounts.json")), dir)
    }

    #[test]
    fn a_login_is_renamed_the_users_own_too() {
        let (list, dir) = store("rename");
        let added = change(&list, &Change::Add(Provider::CLAUDE)).unwrap().unwrap();
        change(&list, &Change::Rename((Provider::CLAUDE, Some(added.id)), "Работа".into())).unwrap();
        change(&list, &Change::Rename((Provider::CLAUDE, None), "Личная".into())).unwrap();
        let rows = read(&list, &Fake, &|_| {}).unwrap();
        let name = |id| rows.iter().find(|(l, _)| *l == (Provider::CLAUDE, id)).unwrap().1.name.clone();
        assert_eq!((name(None), name(Some(added.id))), ("Личная".to_string(), "Работа".to_string()));
        assert!(change(&list, &Change::Rename((Provider::CLAUDE, Some(added.id)), "личная".into())).is_err(), "the own login's name is taken");
        change(&list, &Change::Rename((Provider::CLAUDE, None), " ".into())).unwrap();
        assert_eq!(read(&list, &Fake, &|_| {}).unwrap().iter().find(|(l, _)| l.1.is_none()).unwrap().1.name, "");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rows_are_each_clis_login_then_the_subscriptions_of_their_own() {
        let (list, dir) = store("rows");
        list.add(Provider::CLAUDE, "Рабочая").unwrap();
        list.set_main(Provider::CLAUDE, Some(1)).unwrap();
        let firsts = std::cell::RefCell::new(Vec::new());
        let rows = read(&list, &Fake, &|r| firsts.borrow_mut().push(r)).unwrap();
        assert_eq!(firsts.borrow()[0][0].1.sign_in, SignIn::Checking, "names before the CLIs answer");
        let logins: Vec<Login> = rows.iter().map(|(l, _)| *l).collect();
        assert_eq!(logins, [(Provider::CLAUDE, None), (Provider::CODEX, None), (Provider::CLAUDE, Some(1))]);
        assert!(!rows[0].1.main && rows[1].1.main && rows[2].1.main, "Claude's main is the work one, Codex's the own login");
        assert_eq!(rows[0].1.sign_in, SignIn::SignedIn("max · me@x.org".into()));
        assert_eq!(rows[0].1.limits, [("Неделя".to_string(), 42)], "kept by the account's e-mail");
        assert!(rows[1].1.limits.is_empty(), "Codex heard none");
        assert!(rows[2].1.own && rows[2].1.name == "Рабочая");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Claude's limits since November 2026: the week and Fable's week, read
    /// in that order whatever order they were kept in. The page showed only
    /// the fullest, and a model's week as «Лимит».
    #[test]
    fn every_window_of_an_account_is_a_bar_the_week_first() {
        let window = |name: &str, used, resets_at| nova_agent::Limits { used_percent: used, resets_at, window: name.into() };
        let mut a = nova_agent::wire::AccountLimits::new(Provider::CLAUDE, "me@x.org".into());
        a.take(nova_agent::usage::Fetched { plan: "max".into(), windows: vec![window("seven_day:Fable", 81.4, None), window("seven_day", 86.0, Some(100))] }, 1);
        assert_eq!(bars(&a, 50), [("Неделя".to_string(), 86), ("Неделя · Fable".to_string(), 81)]);
        assert_eq!(bars(&a, 100)[0], ("Неделя".to_string(), 0), "the week started over");
        let mut codex = nova_agent::wire::AccountLimits::new(Provider::CODEX, "ChatGPT".into());
        codex.take(nova_agent::usage::Fetched { plan: String::new(), windows: vec![window("300m", 12.0, None), window("10080m", 5.0, None)] }, 1);
        assert_eq!(bars(&codex, 0), [("Неделя".to_string(), 5), ("5 часов".to_string(), 12)]);
    }

    #[test]
    fn a_new_subscription_is_named_after_its_cli_and_signs_in_at_once() {
        let (list, dir) = store("add");
        let added = change(&list, &Change::Add(Provider::CLAUDE)).unwrap().unwrap();
        assert_eq!((added.id, added.name.as_str()), (1, "Подписка 2"), "the own login is the first");
        assert_eq!(change(&list, &Change::Add(Provider::CLAUDE)).unwrap().unwrap().name, "Подписка 3");
        assert_eq!(change(&list, &Change::MakeMain((Provider::CLAUDE, Some(2)))).unwrap(), None);
        assert_eq!(list.main_of(Provider::CLAUDE).unwrap(), Some(2));
        assert!(change(&list, &Change::MakeMain((Provider::CODEX, Some(2)))).is_err(), "not Codex's");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn signing_in_to_a_subscription_points_the_cli_at_its_folder() {
        assert_eq!(sign_in_script((Provider::CLAUDE, None)).as_deref(), Some("claude auth login"));
        let script = sign_in_script((Provider::CLAUDE, Some(7))).unwrap();
        assert!(script.starts_with("CLAUDE_CONFIG_DIR='") && script.ends_with("/nova/claude-agent-7' claude auth login"), "{script}");
        assert!(sign_in_script((Provider::CODEX, Some(2))).unwrap().contains("CODEX_HOME="));
    }
}
