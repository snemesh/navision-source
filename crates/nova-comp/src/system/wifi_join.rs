// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Joining Wi‑Fi networks from the top bar's popover, the control centre's
//! sheet and Settings → Wi‑Fi. While any of them shows the networks,
//! `nova-sysd` searches (`Change::WifiScan`), once each time they open;
//! Settings → Wi‑Fi also holds the service, as Settings → Bluetooth does. A
//! click on a network joins it; a secure one the computer does not know
//! asks for its password in NovaOS's dialog first ([`crate::chrome::password`]), a
//! hidden one for its name and password. How the join went comes back in
//! the state's `joining`: a toast when it is done or failed, the dialog
//! again when the password was wrong. Without `nova-wifid`, and for networks
//! it cannot join (Enterprise, WEP), Помощник does it.

use crate::{
    chrome::password::{Asker, PasswordAsk},
    state::NovaState,
    system::Holder,
};
use nova_shell_ui::{ControlSheet, PopKind};
use nova_system::{Change, JoinStep, Network, Passphrase, Security};

/// A WPA password has at least this many characters.
pub const MIN_PASSWORD: usize = 8;

/// What the compositor keeps of joining.
#[derive(Debug, Default)]
pub struct WifiJoin {
    /// The popover, the sheet or Settings show the networks: a search was asked.
    shown: bool,
    /// Settings → Wi‑Fi shows, and holds `nova-sysd`.
    page: bool,
    /// The network a join was asked for, and whether it is hidden, until
    /// its outcome is told.
    waiting: Option<(String, bool)>,
}

/// What a click on a network does.
#[derive(Debug, PartialEq, Eq)]
enum Way {
    /// Join it now.
    Join,
    /// Ask for its password first.
    AskPassword,
    /// Помощник does it.
    Assistant,
}

fn way(network: Option<&Network>, can_join: bool) -> Way {
    match network {
        Some(n) if can_join && n.security.joinable() => {
            if n.needs_password() { Way::AskPassword } else { Way::Join }
        }
        _ => Way::Assistant,
    }
}

/// What Помощник is asked, the request typed in for the user to read and send.
fn assistant_ask(ssid: &str, network: Option<&Network>, can_join: bool) -> String {
    let base = "Ubuntu, netplan и systemd-networkd";
    match network {
        _ if ssid.is_empty() => format!("Помоги подключить Wi‑Fi к скрытой сети ({base}); имя сети и пароль спроси у меня."),
        Some(n) if n.security == Security::Eap => format!("Подключи Wi‑Fi к корпоративной сети «{ssid}» (WPA Enterprise; {base}); логин и пароль спроси у меня."),
        _ if !can_join => format!("Подключи Wi‑Fi к сети «{ssid}» ({base}); пароль спроси у меня. Службы nova-wifid нет: её ставит sudo scripts/install-wifi."),
        _ => format!("Подключи Wi‑Fi к сети «{ssid}» ({base}); пароль спроси у меня."),
    }
}

impl NovaState {
    /// Call whenever the Wi‑Fi popover, the control centre or its sheet, or
    /// Settings (or its section) opens or closes.
    pub fn wifi_page(&mut self) {
        let pop = self.shell.pop().is_some_and(|p| p.kind() == PopKind::Wifi);
        let sheet = self.shell.control().as_ref().is_some_and(|c| c.is_open() && c.sheet().is_some_and(|s| s.kind == ControlSheet::Wifi));
        let page = self.settings_shows(nova_shell_ui::SectionId::Wifi);
        if page && !self.system.wifi.page {
            self.system.wifi.page = true;
            self.system_hold(Holder::Wifi, true);
        }
        let shows = pop || sheet || page;
        if shows != self.system.wifi.shown {
            self.system.wifi.shown = shows;
            // A service already gone has no search to stop.
            if shows || self.system.link.running() {
                self.system_set(Change::WifiScan(shows));
            }
        }
        if !page && self.system.wifi.page {
            self.system.wifi.page = false;
            self.system_hold(Holder::Wifi, false);
        }
    }

    /// «Скрытая сеть»: its name and password in NovaOS's dialog.
    pub fn join_hidden(&mut self) {
        let can_join = self.system_view().wifi.ready().is_some_and(|w| w.can_join);
        if !can_join {
            let ask = assistant_ask("", None, false);
            return self.open_brain(&["--ask".into(), ask]);
        }
        if !self.passwords.asks_for_hidden() {
            self.ask_password(PasswordAsk::of(Asker::Hidden { name: String::new(), on_name: true, wrong: false }));
        }
    }

    /// A network's row was clicked.
    pub fn join_network(&mut self, ssid: &str) {
        let state = self.system_view();
        let wifi = state.wifi.ready();
        let network = wifi.and_then(|w| w.network(ssid)).cloned();
        let can_join = wifi.is_some_and(|w| w.can_join);
        drop(state);
        match way(network.as_ref(), can_join) {
            Way::Join => self.start_join(ssid.to_owned(), None, false),
            Way::AskPassword => {
                if !self.passwords.asks_for_network(ssid) {
                    self.ask_password(PasswordAsk::of(Asker::Network { ssid: ssid.to_owned(), wrong: false }));
                }
            }
            Way::Assistant => {
                self.close_control();
                self.close_pop();
                let ask = assistant_ask(ssid, network.as_ref(), can_join);
                self.open_brain(&["--ask".into(), ask]);
            }
        }
    }

    fn start_join(&mut self, ssid: String, password: Option<Passphrase>, hidden: bool) {
        self.system.wifi.waiting = Some((ssid.clone(), hidden));
        self.system_set(Change::Join { ssid, password, hidden });
    }

    /// The password dialog of network `ssid` (`hidden`: named by the user)
    /// ended: with the password (empty: an open hidden network), or `None`
    /// (cancelled).
    pub fn network_password(&mut self, ssid: String, password: Option<String>, hidden: bool) {
        match password {
            Some(p) => self.start_join(ssid, (!p.is_empty()).then(|| Passphrase::new(p)), hidden),
            None => {
                if self.system.wifi.waiting.as_ref().is_some_and(|(s, _)| *s == ssid) {
                    self.system.wifi.waiting = None;
                }
                // «Неверный пароль» under the row goes with the dialog.
                self.system_set(Change::DismissJoin);
            }
        }
    }

    /// After every change of the state: how the join asked for went.
    pub fn wifi_join_heard(&mut self) {
        let Some((ssid, hidden)) = self.system.wifi.waiting.clone() else { return };
        let state = self.system_view();
        let Some(w) = state.wifi.ready() else { return };
        let step = w.joining.as_ref().filter(|j| j.ssid == ssid).map(|j| j.step.clone());
        let on_it = w.network.as_deref() == Some(ssid.as_str());
        drop(state);
        match step {
            Some(JoinStep::Connecting) => return,
            Some(JoinStep::WrongPassword) if hidden => {
                if !self.passwords.asks_for_hidden() {
                    self.ask_password(PasswordAsk::of(Asker::Hidden { name: ssid.clone(), on_name: false, wrong: true }));
                }
            }
            Some(JoinStep::WrongPassword) => {
                if !self.passwords.asks_for_network(&ssid) {
                    self.ask_password(PasswordAsk::of(Asker::Network { ssid: ssid.clone(), wrong: true }));
                }
            }
            Some(JoinStep::Failed { reason }) => {
                self.toast(format!("Не удалось подключиться к {ssid}: {reason}"));
                self.system_set(Change::DismissJoin);
            }
            // The service went away mid-join, or the link went elsewhere.
            None if !on_it => self.toast(format!("Не удалось подключиться к {ssid}")),
            None => self.toast(format!("Подключено к {ssid}")),
        }
        self.system.wifi.waiting = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(security: Security, known: bool) -> Network {
        Network { ssid: "Дом".into(), secure: security.secure(), security, known, ..Default::default() }
    }

    #[test]
    fn a_click_joins_asks_for_the_password_or_goes_to_the_assistant() {
        assert_eq!(way(Some(&net(Security::Psk, false)), true), Way::AskPassword);
        assert_eq!(way(Some(&net(Security::Sae, true)), true), Way::Join, "a known network needs no password");
        assert_eq!(way(Some(&net(Security::Open, false)), true), Way::Join);
        assert_eq!(way(Some(&net(Security::Eap, false)), true), Way::Assistant);
        assert_eq!(way(Some(&net(Security::Psk, false)), false), Way::Assistant, "no service: Помощник");
        assert_eq!(way(None, true), Way::Assistant, "«Другие сети…»");
    }

    #[test]
    fn the_assistant_hears_what_is_special() {
        assert!(assistant_ask("", None, true).contains("скрытой"));
        assert!(assistant_ask("Офис", Some(&net(Security::Eap, false)), true).contains("Enterprise"));
        assert!(assistant_ask("Дом", Some(&net(Security::Psk, false)), false).contains("install-wifi"));
    }
}
