// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Аккаунты: what the person signs in to or types a key for
//! once Navision is installed — Claude Code, Codex, Claude Desktop,
//! Telegram, their own model servers, dictation and the network — each as
//! how far it is. A sign-in made here is the one System Brain runs on (the
//! CLIs' own folders, `nova_agent::providers::CliHome`): it is never asked
//! twice. On the first login it opens by itself with a welcome over it,
//! until «Готово».

use crate::ServerRow;
use serde::{Deserialize, Serialize};

/// What Аккаунты shows: facts, not words — the window says them.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountsModel {
    /// The first login's welcome over the rows, with «Позже» and «Готово»:
    /// until «Готово» is pressed once.
    pub welcome: bool,
    pub claude: Cli,
    /// Codex, the other CLI Помощник and the agents run (a ChatGPT account).
    pub codex: Cli,
    pub desktop: Desktop,
    pub telegram: Telegram,
    /// The person's own model servers, as Помощник has them.
    pub servers: Vec<ServerRow>,
    /// A dictation key is saved.
    pub voice: bool,
    pub network: Network,
}

/// An agent CLI (Claude Code, Codex), which Помощник and the agents run:
/// the user's own login of it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Cli {
    /// Not asked yet, or being asked.
    #[default]
    Checking,
    Missing,
    SignedOut,
    /// Signed in: plan and account as it says them, maybe empty.
    SignedIn(String),
    /// It did not answer.
    Silent,
}

/// The name the page had when it showed Claude Code alone.
pub type Claude = Cli;

/// Telegram as the agents reach it (`tg`, `nova_agent::telegram`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Telegram {
    /// Not asked yet, or being asked.
    #[default]
    Checking,
    /// `tg` is not installed here.
    Missing,
    /// Installed, not connected.
    SignedOut,
    /// Connected: the account's name (or @username), maybe empty.
    SignedIn(String),
    /// tg could not tell: why.
    Silent(String),
}

/// Claude Desktop, the Claude window on the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Desktop {
    #[default]
    Checking,
    Missing,
    /// Installed and never opened in NovaOS: signing in waits for it.
    Installed,
    /// Opened in NovaOS: signed in there, or its own window asks.
    Opened,
}

/// The network as Wi‑Fi tells it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Network {
    /// Not read yet.
    #[default]
    Unknown,
    /// No Wi‑Fi on this computer (a cable, or nothing NovaOS steers).
    Missing,
    /// The radio is off.
    Off,
    /// On, joined to none.
    Disconnected,
    /// Joined to this network.
    Connected(String),
}

/// The steps the welcome counts: an optional one (own servers) is not one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    Claude,
    Desktop,
    Voice,
    Network,
}

impl AccountsModel {
    /// The steps there are on this computer: Claude Desktop and Wi‑Fi only
    /// when it has them.
    pub fn steps(&self) -> Vec<Step> {
        let mut steps = vec![Step::Claude];
        if self.desktop != Desktop::Missing {
            steps.push(Step::Desktop);
        }
        steps.push(Step::Voice);
        if self.network != Network::Missing {
            steps.push(Step::Network);
        }
        steps
    }

    pub fn done(&self, step: Step) -> bool {
        match step {
            Step::Claude => matches!(self.claude, Claude::SignedIn(_)),
            Step::Desktop => self.desktop == Desktop::Opened,
            Step::Voice => self.voice,
            Step::Network => matches!(self.network, Network::Connected(_)),
        }
    }

    /// How many of [`Self::steps`] are done, of how many.
    pub fn progress(&self) -> (usize, usize) {
        let steps = self.steps();
        (steps.iter().filter(|s| self.done(**s)).count(), steps.len())
    }
}

/// What its controls do; Диктовка and Wi‑Fi open their own sections
/// ([`crate::SettingsAction::Section`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccountsAction {
    /// Claude Code's sign-in, in a terminal: it opens the browser.
    SignIn,
    /// Claude Code's own installer, in a terminal, then its sign-in.
    InstallClaude,
    /// Codex's sign-in (`codex login`), in a terminal: it opens the browser.
    SignInCodex,
    /// Codex's installer (npm), in a terminal, then its sign-in.
    InstallCodex,
    OpenDesktop,
    /// Помощник's page of the servers.
    Servers,
    /// A new server's form there.
    AddServer,
    /// Telegram's steps in Помощник (`nova-brain --connect telegram`): the app key, the QR code.
    Telegram,
    /// «Готово»: the welcome is not shown again; the window closes.
    Done,
}

impl AccountsAction {
    /// The Settings window closes once it is sent.
    pub fn closes(self) -> bool {
        self == AccountsAction::Done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_welcome_counts_what_this_computer_has() {
        let fresh = AccountsModel { welcome: true, desktop: Desktop::Installed, network: Network::Connected("Дом".into()), ..Default::default() };
        assert_eq!(fresh.steps(), [Step::Claude, Step::Desktop, Step::Voice, Step::Network]);
        assert_eq!(fresh.progress(), (1, 4), "the network is there already");
        let server = AccountsModel { desktop: Desktop::Missing, network: Network::Missing, claude: Claude::SignedIn(String::new()), ..Default::default() };
        assert_eq!(server.steps(), [Step::Claude, Step::Voice], "no Claude Desktop, a cable");
        assert_eq!(server.progress(), (1, 2));
        let all = AccountsModel { claude: Claude::SignedIn("max".into()), desktop: Desktop::Opened, voice: true, network: Network::Connected("x".into()), ..Default::default() };
        assert_eq!(all.progress(), (4, 4));
        assert_eq!(AccountsModel::default().progress(), (0, 4), "not known yet is not done");
    }

    #[test]
    fn an_older_model_reads_with_codex_and_telegram_being_asked() {
        let old: AccountsModel = serde_json::from_str(r#"{"welcome":false,"claude":{"SignedIn":"max"}}"#).unwrap();
        assert_eq!((old.codex, old.telegram), (Cli::Checking, Telegram::Checking));
        let m = AccountsModel { codex: Cli::SignedIn("ChatGPT".into()), telegram: Telegram::SignedIn("@me".into()), ..Default::default() };
        assert_eq!(serde_json::from_str::<AccountsModel>(&serde_json::to_string(&m).unwrap()).unwrap(), m);
    }

    #[test]
    fn only_done_closes_the_window() {
        assert!(AccountsAction::Done.closes());
        assert!(!AccountsAction::SignIn.closes() && !AccountsAction::AddServer.closes());
    }
}
