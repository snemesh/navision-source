// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Аккаунты: what is signed in and which keys are there, made
//! from what other parts already know — Claude Code, Codex and Claude
//! Desktop (`crate::agent::assistant`, `crate::session::claude_desks`),
//! Telegram (`crate::agent::telegram`), the model servers
//! (`crate::agent::servers`), the dictation key (`crate::voice`) and Wi‑Fi
//! (`nova-sysd`, held while the page shows) — and the first login's welcome
//! ([`welcome_at_start`]), which opens Settings here until «Готово».
//!
//! One sign-in for everyone: «Войти» here runs the CLI's own sign-in in the
//! user's folder of it, which the agents' folders link to
//! (`nova_agent::providers::CliHome`), the same command the Помощник's
//! «Агенты» and «Войти» run. While this page or «Агенты» shows, the login
//! files are followed (`crate::agent::logins`): a sign-in made anywhere
//! shows on both at once. Beside it the Помощник's «Агенты» ([`mod@agents`]).

mod agents;

pub(super) use agents::{agents, Agents};

use super::Page;
use crate::agent::logins::Page as LoginsPage;
use crate::agent::subscriptions as subs;
use crate::state::NovaState;
use crate::system::Holder;
use nova_agent::Provider;
use nova_settings::accounts::{Desktop, Network};
use nova_settings::{AccountsAction, AccountsModel, SectionId, SectionModel};
use nova_system::{Part, SystemState};

pub(super) struct Accounts;

impl Page for Accounts {
    fn model(&self, state: &NovaState, system: &SystemState) -> SectionModel {
        let desktop = match state.assistants.desktop() {
            None => Desktop::Checking,
            Some(false) => Desktop::Missing,
            Some(true) if state.claude_desks.used() => Desktop::Opened,
            Some(true) => Desktop::Installed,
        };
        AccountsModel {
            welcome: !state.settings.welcomed(),
            claude: state.assistants.cli(Provider::CLAUDE),
            codex: state.assistants.cli(Provider::CODEX),
            desktop,
            telegram: state.assistants.telegram().said(),
            servers: state.servers.rows().to_vec(),
            voice: state.voice.configured(),
            network: network(&system.wifi),
        }
        .into()
    }
    /// Signed in since the last look? Wi‑Fi is read and the login files
    /// are followed while it shows.
    fn shown(&self, state: &mut NovaState) {
        state.check_assistants();
        state.check_telegram();
        state.show_servers();
        state.follow_logins(LoginsPage::Accounts, true);
        state.system_hold(Holder::Accounts, true);
    }
    fn left(&self, state: &mut NovaState, _closing: bool) {
        state.leave_servers();
        state.follow_logins(LoginsPage::Accounts, false);
        state.system_hold(Holder::Accounts, false);
    }
}

/// The network as Аккаунты says it.
fn network(wifi: &Part<nova_system::Wifi>) -> Network {
    match wifi {
        Part::Unknown => Network::Unknown,
        Part::Missing => Network::Missing,
        Part::Ready(w) if !w.on => Network::Off,
        Part::Ready(w) => w.network.clone().map_or(Network::Disconnected, Network::Connected),
    }
}

pub(super) fn act(state: &mut NovaState, a: AccountsAction) {
    match a {
        AccountsAction::SignIn => sign_in(state, Provider::CLAUDE),
        AccountsAction::SignInCodex => sign_in(state, Provider::CODEX),
        AccountsAction::InstallClaude => install(state, Provider::CLAUDE, "\"$HOME/.local/bin/claude\" auth login"),
        AccountsAction::InstallCodex => install(state, Provider::CODEX, "\"$HOME/.local/bin/codex\" login"),
        AccountsAction::OpenDesktop => state.open_or_launch("claude"),
        // The servers are rows of the Помощник's «Агенты», in its own settings window.
        AccountsAction::Servers => state.open_settings_at(SectionId::Agents.index()),
        AccountsAction::AddServer => state.open_brain(&["--add-server".into()]),
        AccountsAction::Telegram => state.open_brain(&["--connect".into(), "telegram".into()]),
        AccountsAction::Done => {
            state.settings.set_welcomed();
            state.settings.save();
        }
    }
}

/// The user's own login of `provider`'s CLI, signed in in a terminal: the
/// command «Агенты» runs for that row, so both pages sign in one login.
fn sign_in(state: &mut NovaState, provider: Provider) {
    if let Some(script) = subs::sign_in_script((provider, None)) {
        in_terminal(state, &script);
    }
}

/// `provider`'s CLI installed by its own installer, then `then` (its sign-in).
fn install(state: &mut NovaState, provider: Provider, then: &str) {
    let Some(hint) = provider.adapter().and_then(|a| a.install_hint()) else { return };
    in_terminal(state, &format!("{hint} && {then}"));
}

/// `script` run by `sh` in a new terminal window, which closes when it
/// ends well and waits for Enter when it fails, so its error can be read.
/// Its window closing is when Аккаунты looks again ([`window_closed`]).
fn in_terminal(state: &mut NovaState, script: &str) {
    terminal(state, script);
}

/// [`in_terminal`], telling the terminal's pid and a descriptor that turns
/// readable when it exits (its pidfd; `None` without pidfds), or `None`
/// when the terminal did not start (said in a toast).
fn terminal(state: &mut NovaState, script: &str) -> Option<(u32, Option<std::os::fd::OwnedFd>)> {
    let mut argv = crate::programs::launch::argv_of(state.launch.resolve("terminal"));
    let script = format!("{script} || {{ printf '\\nНе вышло. Enter закроет окно.'; read _; }}");
    argv.extend(["sh".into(), "-c".into(), script.into()]);
    let token = state.protocols.launch_token();
    let workspace = state.wm.desktop().active_workspace() + 1;
    let env = nova_launch::Env { socket: Some(&state.socket_name), workspace: Some(workspace), activation: Some(&token) };
    match nova_launch::launch_watched(&argv, &env, nova_launch::Scope::Before) {
        Ok(started) => Some(started),
        Err(err) => {
            tracing::warn!(%err, "accounts: no terminal");
            state.toast(format!("Терминал не открылся: {err}"));
            None
        }
    }
}

/// A window closed: when Аккаунты shows, the sign-in it was for (a
/// terminal, Claude Desktop) may be done — Claude Code is asked again.
pub fn window_closed(state: &mut NovaState) {
    signed_in_elsewhere(state);
    if state.settings_shows(SectionId::Accounts) {
        state.check_telegram();
    }
}

/// A sign-in may have been made (a login file changed, a terminal closed):
/// the pages that show it ask again.
pub fn signed_in_elsewhere(state: &mut NovaState) {
    if state.settings_shows(SectionId::Accounts) {
        state.check_assistants();
    }
    if state.settings_shows(SectionId::Agents) {
        state.look_subscriptions(None);
    }
}

/// The Settings window came forward while Аккаунты shows: Telegram may
/// have been connected in the Помощник meanwhile (its own window, which
/// stays open), so tg is asked again.
pub fn settings_focused(state: &mut NovaState) {
    if state.settings_shows(SectionId::Accounts) {
        state.check_telegram();
    }
}

impl NovaState {
    /// `page` shows (`on`) or no more: the login files are followed while any does.
    pub(crate) fn follow_logins(&mut self, page: LoginsPage, on: bool) {
        if !self.assistants.logins_mut().want(page, on) {
            if let Some(token) = self.assistants.logins_mut().stop() {
                self.loop_handle.remove(token);
            }
            return;
        }
        if !self.assistants.logins_mut().watching() {
            let (wake, token) = self.loop_waker("login files");
            let (tx, rx) = std::sync::mpsc::channel();
            match nova_watch::Watcher::new(move |_| {
                let _ = tx.send(());
                wake();
            }) {
                Ok(w) => self.assistants.logins_mut().start(w, rx, token),
                Err(err) => {
                    tracing::warn!(%err, "accounts: the login files are not followed");
                    if let Some(token) = token {
                        self.loop_handle.remove(token);
                    }
                    return;
                }
            }
        }
        self.watch_logins();
    }

    /// The watcher gets the files as they are now: each CLI's user login and
    /// those of the subscriptions «Агенты» last listed.
    pub(crate) fn watch_logins(&mut self) {
        let subscriptions: Vec<nova_agent::accounts::Account> = self
            .assistants
            .subscriptions()
            .rows()
            .iter()
            .filter_map(|((provider, id), row)| id.map(|id| nova_agent::accounts::Account { id, provider: *provider, name: row.name.clone() }))
            .collect();
        let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
        let files = crate::agent::logins::files(&nova_paths::xdg::home(), &nova_paths::xdg::data_home(), &var, &subscriptions);
        self.assistants.logins_mut().give(files);
    }

    /// A login file changed: the pages that show ask the CLIs again.
    pub fn logins_tick(&mut self) {
        if self.assistants.logins_mut().changed() {
            tracing::info!("accounts: a login file changed, the CLIs are asked again");
            signed_in_elsewhere(self);
        }
    }

    /// Ask tg whether Telegram is connected, on a thread; one ask under
    /// way: once more after it.
    pub(crate) fn check_telegram(&mut self) {
        if self.assistants.telegram_mut().asking() {
            return;
        }
        let (wake, token) = self.loop_waker("telegram");
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = nova_panic::spawn("nova-telegram-status", move || {
            let _ = tx.send(crate::agent::telegram::said(nova_agent::telegram::ask_status()));
            wake();
        });
        match spawned {
            Ok(_) => self.assistants.telegram_mut().start(rx, token),
            Err(_) => {
                if let Some(token) = token {
                    self.loop_handle.remove(token);
                }
            }
        }
    }

    /// Take in what tg said.
    pub fn telegram_tick(&mut self) {
        let Some((token, again)) = self.assistants.telegram_mut().take() else { return };
        if let Some(token) = token {
            self.loop_handle.remove(token);
        }
        if again {
            self.check_telegram();
        }
        self.frame.redraw(crate::frame::clock::Redraw::Agents);
    }
}

/// The first login of a new home: Settings opens at Аккаунты with the
/// welcome, until «Готово» is pressed. «Позже» only closes it.
pub fn welcome_at_start(state: &mut NovaState) {
    if !state.settings.welcomed() {
        state.open_settings_at(SectionId::Accounts.index());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_system::Wifi;

    #[test]
    fn wifi_reads_as_the_network() {
        assert_eq!(network(&Part::Missing), Network::Missing);
        assert_eq!(network(&Part::Unknown), Network::Unknown);
        assert_eq!(network(&Part::Ready(Wifi { on: false, ..Default::default() })), Network::Off);
        assert_eq!(network(&Part::Ready(Wifi { on: true, ..Default::default() })), Network::Disconnected);
        let home = Wifi { on: true, network: Some("Дом".into()), ..Default::default() };
        assert_eq!(network(&Part::Ready(home)), Network::Connected("Дом".into()));
    }
}
