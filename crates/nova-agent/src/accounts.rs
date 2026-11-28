// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Subscriptions beyond the user's own login: a second Claude account, a
//! work Codex. Each is a settings folder of the CLI's own,
//! `$XDG_DATA_HOME/nova/<cli>-agent-<id>`, where the CLI itself signs in
//! (`CLAUDE_CONFIG_DIR=… claude auth login`): NovaOS never opens its login file.
//! Every named Claude login has private settings, skills and conversations.
//! A named Codex login shares its CLI's non-login files via [`CliHome::link`].
//!
//! The list is `$XDG_CONFIG_HOME/nova/accounts.json`. The user's own login
//! of each CLI is no entry: it is what a session with no account runs on,
//! unless the file names another as the CLI's main one, which new chats
//! take ([`Accounts::main_of`]).

use crate::providers::CliHome;
use crate::words::accounts as w;
use crate::Provider;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Longest subscription name.
const NAME_CHARS: usize = 40;

/// One subscription of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// Never reused: it names the folder, and sessions keep it.
    pub id: u32,
    pub provider: Provider,
    /// The user's name for it («Рабочая»).
    pub name: String,
}

impl Account {
    /// Its CLI's settings folder ([`CliHome`]); `None`: the CLI has none,
    /// so it cannot have a subscription of its own.
    pub fn home(&self) -> Option<CliHome> {
        self.provider.adapter()?.home()
    }

    /// Its folder under `data` (`$XDG_DATA_HOME`).
    pub fn folder_in(&self, data: &Path) -> Option<PathBuf> {
        Some(data.join("nova").join(format!("{}-{}", self.home()?.name, self.id)))
    }

    /// Its folder for this user.
    pub fn folder(&self) -> Option<PathBuf> {
        self.folder_in(&nova_paths::xdg::data_home())
    }

    /// Prepare a private Claude home or link the shared files of a Codex home.
    pub fn ensure_in(&self, data: &Path, user: &Path) -> Result<PathBuf, String> {
        let (Some(home), Some(dir)) = (self.home(), self.folder_in(data)) else {
            return Err(w::no_folder(self.provider.label()));
        };
        let ready = if self.provider == Provider::CLAUDE { home.isolate(&dir) } else { home.link(&dir, user, true) };
        ready.map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(dir)
    }

    /// [`Self::ensure_in`] for this user: the CLI's folder in the home, or
    /// the one its variable names (a sandbox's).
    pub fn ensure(&self) -> Result<PathBuf, String> {
        let home = self.home().ok_or_else(|| w::no_folder(self.provider.label()))?;
        let set = std::env::var_os(home.var).filter(|v| !v.is_empty()).map(PathBuf::from);
        let user = home.user_folder(&nova_paths::xdg::home(), &nova_paths::xdg::data_home(), set);
        self.ensure_in(&nova_paths::xdg::data_home(), &user)
    }

    /// The variable and the folder that point a session's CLI at it.
    pub fn env(&self) -> Result<(String, String), String> {
        let var = self.home().ok_or_else(|| w::no_folder(self.provider.label()))?.var;
        Ok((var.into(), self.ensure()?.display().to_string()))
    }
}

/// The file as written.
#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    accounts: Vec<Account>,
    #[serde(default)]
    last_id: u32,
    /// Each CLI's main subscription, by its id; a CLI not named: the
    /// user's own login.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    main: BTreeMap<Provider, u32>,
    /// The user's name for each CLI's own login («Личная»); none: the CLI's name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    names: BTreeMap<Provider, String>,
}

/// The user's subscriptions of their own, in a file.
#[derive(Debug, Clone)]
pub struct Accounts {
    path: PathBuf,
}

impl Accounts {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// The user's own: [`default_path`].
    pub fn user() -> Self {
        Self::new(default_path())
    }

    /// Every one, in the order they were added; no file: none.
    pub fn list(&self) -> Result<Vec<Account>, String> {
        Ok(self.read()?.accounts)
    }

    /// The subscription new chats of `provider`'s CLI start on; `None`:
    /// the user's own login.
    pub fn main_of(&self, provider: Provider) -> Result<Option<u32>, String> {
        Ok(self.read()?.main.get(&provider).copied())
    }

    /// Make `account` (`None`: the user's own login) the main one of
    /// `provider`'s CLI.
    pub fn set_main(&self, provider: Provider, account: Option<u32>) -> Result<(), String> {
        let _lock = nova_paths::file::lock_sibling(&self.path).map_err(|e| e.to_string())?;
        let mut file = self.read()?;
        match account {
            Some(id) if !file.accounts.iter().any(|a| a.id == id && a.provider == provider) => return Err(w::no_account().into()),
            Some(id) => file.main.insert(provider, id),
            None => file.main.remove(&provider),
        };
        self.write(file)
    }

    fn read(&self) -> Result<File, String> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => {
                let mut file: File = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", self.path.display()))?;
                file.last_id = file.last_id.max(file.accounts.iter().map(|a| a.id).max().unwrap_or(0));
                Ok(file)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(File::default()),
            Err(e) => Err(format!("{}: {e}", self.path.display())),
        }
    }

    pub fn get(&self, id: u32) -> Result<Option<Account>, String> {
        Ok(self.list()?.into_iter().find(|a| a.id == id))
    }

    /// A new one for `provider`'s CLI, named `name`; its folder is made
    /// when it signs in or runs ([`Account::ensure`]).
    pub fn add(&self, provider: Provider, name: &str) -> Result<Account, String> {
        let _lock = nova_paths::file::lock_sibling(&self.path).map_err(|e| e.to_string())?;
        let mut file = self.read()?;
        let name = checked(&file.accounts, file.names.get(&provider), provider, name, None)?;
        let id = file.last_id.checked_add(1).ok_or_else(|| "Subscription IDs exhausted".to_string())?;
        let account = Account { id, provider, name };
        file.last_id = id;
        if account.home().is_none() {
            return Err(w::no_folder(provider.label()));
        }
        file.accounts.push(account.clone());
        self.write(file)?;
        Ok(account)
    }

    pub fn rename(&self, id: u32, name: &str) -> Result<(), String> {
        let _lock = nova_paths::file::lock_sibling(&self.path).map_err(|e| e.to_string())?;
        let mut file = self.read()?;
        let list = &mut file.accounts;
        let i = list.iter().position(|a| a.id == id).ok_or_else(|| w::no_account().to_string())?;
        list[i].name = checked(list, file.names.get(&list[i].provider), list[i].provider, name, Some(id))?;
        self.write(file)
    }

    /// The user's name for `provider`'s own login; `None`: it has none.
    pub fn own_name(&self, provider: Provider) -> Result<Option<String>, String> {
        Ok(self.read()?.names.get(&provider).cloned())
    }

    /// The user's names for the CLIs' own logins, those that have one.
    pub fn own_names(&self) -> Result<Vec<(Provider, String)>, String> {
        Ok(self.read()?.names.into_iter().collect())
    }

    /// Name `provider`'s own login `name`; empty: back to the CLI's name.
    pub fn rename_own(&self, provider: Provider, name: &str) -> Result<(), String> {
        let _lock = nova_paths::file::lock_sibling(&self.path).map_err(|e| e.to_string())?;
        let mut file = self.read()?;
        let name = name.trim();
        if name.is_empty() {
            file.names.remove(&provider);
        } else {
            if name.chars().count() > NAME_CHARS {
                return Err(crate::words::servers::name_too_long(NAME_CHARS));
            }
            if file.accounts.iter().any(|a| a.provider == provider && a.name.to_lowercase() == name.to_lowercase()) {
                return Err(w::name_taken(name));
            }
            file.names.insert(provider, name.to_string());
        }
        self.write(file)
    }

    /// Takes it out of the list (a main one: the user's own login is main
    /// again) and returns it; its folder (its login) is the caller's to
    /// remove ([`forget`]).
    pub fn remove(&self, id: u32) -> Result<Account, String> {
        let _lock = nova_paths::file::lock_sibling(&self.path).map_err(|e| e.to_string())?;
        let mut file = self.read()?;
        let i = file.accounts.iter().position(|a| a.id == id).ok_or_else(|| w::no_account().to_string())?;
        let gone = file.accounts.remove(i);
        file.main.retain(|_, main| *main != id);
        self.write(file)?;
        Ok(gone)
    }

    fn write(&self, file: File) -> Result<(), String> {
        let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
        nova_paths::file::write_atomic(&self.path, text.as_bytes()).map_err(|e| format!("{}: {e}", self.path.display()))
    }
}

/// `name` trimmed, or why it cannot be one of `provider`'s (`except`: the
/// one being renamed).
fn checked(list: &[Account], own: Option<&String>, provider: Provider, name: &str, except: Option<u32>) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(w::name_account().into());
    }
    if name.chars().count() > NAME_CHARS {
        return Err(crate::words::servers::name_too_long(NAME_CHARS));
    }
    if own.is_some_and(|n| n.to_lowercase() == name.to_lowercase()) {
        return Err(w::name_taken(name));
    }
    if list.iter().any(|a| a.provider == provider && Some(a.id) != except && a.name.to_lowercase() == name.to_lowercase()) {
        return Err(w::name_taken(name));
    }
    Ok(name.to_string())
}

/// Who is signed in to each of `list`, as its CLI says in its folder: all
/// asked at once, each on a thread of its own, as [`crate::detect::all`]
/// asks the CLIs (each check bounded by its adapter). Blocks for as long
/// as the slowest takes: call it off a window's thread.
pub fn statuses(list: Vec<Account>) -> Vec<(Account, crate::detect::Status)> {
    use crate::detect::Status;
    let failed = |a: &Account, err: String| Status { provider: a.provider, program: None, signed_in: false, account: String::new(), error: Some(err) };
    let ask = move |a: &Account| match a.ensure() {
        Ok(folder) => crate::detect::status_in(a.provider, &folder),
        Err(err) => failed(a, err),
    };
    let asked: Vec<_> = list
        .into_iter()
        .map(|a| {
            let on = a.clone();
            (a, std::thread::Builder::new().name("nova-agent-status".into()).spawn(move || ask(&on)))
        })
        .collect();
    asked
        .into_iter()
        .map(|(a, thread)| {
            let status = match thread {
                Ok(thread) => thread.join().unwrap_or_else(|_| failed(&a, "the check failed".into())),
                // No thread: asked here.
                Err(_) => ask(&a),
            };
            (a, status)
        })
        .collect()
}

/// Remove a removed subscription's folder: its login and the CLI's state
/// there. The links in it go, never what they point to.
pub fn forget(account: &Account) -> Result<(), String> {
    let Some(dir) = account.folder() else { return Ok(()) };
    match std::fs::remove_dir_all(&dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", dir.display())),
        _ => Ok(()),
    }
}

/// `$XDG_CONFIG_HOME/nova/accounts.json`.
pub fn default_path() -> PathBuf {
    nova_paths::xdg::nova_config("accounts.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-accounts-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn subscriptions_are_kept_by_ids_that_are_never_reused() {
        let dir = temp("ids");
        let store = Accounts::new(dir.join("accounts.json"));
        assert_eq!(store.list().unwrap(), vec![], "no file: none");
        let work = store.add(Provider::CLAUDE, "  Рабочая ").unwrap();
        assert_eq!((work.id, work.name.as_str()), (1, "Рабочая"));
        let codex = store.add(Provider::CODEX, "Рабочая").unwrap();
        assert_eq!(codex.id, 2, "the same name on another CLI is fine");
        assert_eq!(store.add(Provider::CLAUDE, "рабочая"), Err(w::name_taken("рабочая")));
        assert_eq!(store.add(Provider::CLAUDE, " "), Err(w::name_account().into()));
        store.remove(2).unwrap();
        assert_eq!(store.add(Provider::CLAUDE, "Третья").unwrap().id, 3, "retired IDs stay retired");
        store.rename(1, "Основная работа").unwrap();
        assert_eq!(store.get(1).unwrap().unwrap().name, "Основная работа");
        store.rename(1, "Основная работа").unwrap();
        assert_eq!(store.rename(9, "x"), Err(w::no_account().into()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn four_concurrent_additions_preserve_every_account_and_retired_legacy_ids() {
        let dir = temp("parallel");
        let path = dir.join("accounts.json");
        std::fs::write(&path, r#"{"accounts":[{"id":17,"provider":"claude","name":"old"}]}"#).unwrap();
        let store = Accounts::new(path);
        store.remove(17).unwrap();
        let start = std::sync::Barrier::new(4);
        let mut ids = std::thread::scope(|scope| {
            let jobs: Vec<_> = (0..4).map(|i| {
                let (store, start) = (&store, &start);
                scope.spawn(move || { start.wait(); store.add(Provider::CLAUDE, &format!("account-{i}")).unwrap().id })
            }).collect();
            jobs.into_iter().map(|t| t.join().unwrap()).collect::<Vec<_>>()
        });
        ids.sort_unstable();
        assert_eq!(ids, [18, 19, 20, 21]);
        assert_eq!(store.list().unwrap().len(), 4);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn each_cli_has_a_main_subscription_for_new_chats() {
        let dir = temp("main");
        let store = Accounts::new(dir.join("accounts.json"));
        assert_eq!(store.main_of(Provider::CLAUDE).unwrap(), None, "the user's own login");
        let work = store.add(Provider::CLAUDE, "Рабочая").unwrap();
        assert!(store.set_main(Provider::CODEX, Some(work.id)).is_err(), "not Codex's");
        store.set_main(Provider::CLAUDE, Some(work.id)).unwrap();
        assert_eq!((store.main_of(Provider::CLAUDE).unwrap(), store.main_of(Provider::CODEX).unwrap()), (Some(work.id), None));
        store.remove(work.id).unwrap();
        assert_eq!(store.main_of(Provider::CLAUDE).unwrap(), None, "gone: the own login is main again");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_cli_with_no_folder_has_no_subscription_of_its_own() {
        let dir = temp("acp");
        let store = Accounts::new(dir.join("accounts.json"));
        assert!(store.add(Provider::named("opencode"), "x").is_err());
        assert_eq!(store.list().unwrap(), vec![]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn claude_subscriptions_retire_shared_links_and_keep_their_login() {
        let root = temp("folder");
        let claude = root.join("home/.claude");
        std::fs::create_dir_all(claude.join("projects")).unwrap();
        std::fs::write(claude.join(".credentials.json"), "{}").unwrap();
        std::fs::write(claude.join("settings.json"), "{}").unwrap();
        let account = Account { id: 3, provider: Provider::CLAUDE, name: "Рабочая".into() };
        let dir = account.folder_in(&root.join("data")).unwrap();
        account.home().unwrap().link(&dir, &claude, true).unwrap();
        account.ensure_in(&root.join("data"), &claude).unwrap();
        assert_eq!(dir, root.join("data/nova/claude-agent-3"));
        assert!(dir.join(".credentials.json").symlink_metadata().is_err(), "it signs in on its own");
        assert!(!dir.join("projects").exists() && claude.join("projects").is_dir());
        assert!(!dir.join("settings.json").exists() && claude.join("settings.json").is_file());
        std::fs::write(dir.join(".credentials.json"), "{\"own\":1}").unwrap();
        account.ensure_in(&root.join("data"), &claude).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join(".credentials.json")).unwrap(), "{\"own\":1}", "its own login stays");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
