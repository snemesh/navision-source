// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The CLIs' login files, followed while a page that says who is signed in
//! shows (Settings → Аккаунты, the Помощник's «Агенты»): a sign-in or a
//! sign-out made anywhere — the terminal those pages open, the Помощник's
//! «Войти», a terminal of the user's own, a CLI refreshing its login — is
//! seen at once, and the pages ask the CLIs again. Before, they looked only
//! when a window closed, so a sign-in made elsewhere showed only when the
//! page was opened again.
//!
//! Followed: each CLI's own login file in the user's folder of it (what the
//! agents' folder links to, `nova_agent::providers::CliHome`) and the login
//! files of the subscriptions of their own the page last listed. Nothing is
//! followed while neither page shows. The pages' glue is
//! `settings_page::accounts`; this is the state it keeps.

use nova_agent::accounts::Account;
use nova_agent::providers;
use smithay::reexports::calloop::RegistrationToken;
use std::path::PathBuf;
use std::sync::mpsc;

/// A page that says who is signed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Accounts,
    Agents,
}

impl Page {
    fn bit(self) -> u8 {
        match self {
            Page::Accounts => 1,
            Page::Agents => 2,
        }
    }
}

/// The files followed, and which pages want them.
#[derive(Default)]
pub struct Follow {
    pages: u8,
    watch: Option<(nova_watch::Watcher, mpsc::Receiver<()>, Option<RegistrationToken>)>,
    /// What is watched now: the set is given again only when it changed.
    files: Vec<PathBuf>,
}

/// The login files of every CLI that keeps a folder: the user's own of
/// each, then those of `subscriptions` (their folders under `data`).
pub fn files(home: &std::path::Path, data: &std::path::Path, var: &dyn Fn(&str) -> Option<PathBuf>, subscriptions: &[Account]) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = providers::all()
        .into_iter()
        .filter_map(|a| a.home())
        .filter_map(|h| Some(h.user_folder(home, data, var(h.var)).join(h.shared.first()?)))
        .collect();
    for a in subscriptions {
        if let (Some(h), Some(dir)) = (a.home(), a.folder_in(data)) {
            if let Some(login) = h.shared.first() {
                files.push(dir.join(login));
            }
        }
    }
    files
}

impl Follow {
    /// `page` shows (`on`) or no more; whether any page still wants the files.
    pub fn want(&mut self, page: Page, on: bool) -> bool {
        self.pages = if on { self.pages | page.bit() } else { self.pages & !page.bit() };
        self.pages != 0
    }

    pub fn watching(&self) -> bool {
        self.watch.is_some()
    }

    /// The watcher made for the files, its channel and its wake-up source.
    pub fn start(&mut self, watcher: nova_watch::Watcher, rx: mpsc::Receiver<()>, token: Option<RegistrationToken>) {
        self.watch = Some((watcher, rx, token));
    }

    /// No page wants the files: the watcher goes; its wake-up source is the caller's to remove.
    pub fn stop(&mut self) -> Option<RegistrationToken> {
        self.files.clear();
        self.watch.take().and_then(|(_, _, token)| token)
    }

    /// Watch exactly `files` (given again only when the set changed).
    pub fn give(&mut self, files: Vec<PathBuf>) {
        let Some((w, _, _)) = &self.watch else { return };
        if self.files != files {
            use nova_watch::Watch;
            w.watch(files.iter().cloned().map(nova_watch::Target::file).collect());
            self.files = files;
        }
    }

    /// A file changed since the last look.
    pub fn changed(&self) -> bool {
        self.watch.as_ref().is_some_and(|(_, rx, _)| rx.try_iter().count() > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::Provider;
    use std::path::Path;

    #[test]
    fn the_user_s_login_of_each_cli_and_each_subscription_s() {
        let (home, data) = (Path::new("/home/u"), Path::new("/home/u/.local/share"));
        let none = |_: &str| None;
        let work = Account { id: 3, provider: Provider::CLAUDE, name: "Рабочая".into() };
        let files = files(home, data, &none, &[work]);
        assert_eq!(files[..2], [home.join(".claude/.credentials.json"), home.join(".codex/auth.json")]);
        assert_eq!(files[2], data.join("nova/claude-agent-3/.credentials.json"));
        // A sandbox points the CLI at a folder of its own: that one's login.
        let sandbox = |k: &str| (k == "CODEX_HOME").then(|| PathBuf::from("/s/codex"));
        assert_eq!(super::files(home, data, &sandbox, &[])[1], Path::new("/s/codex/auth.json"));
    }
}
