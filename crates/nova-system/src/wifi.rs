// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Wi‑Fi as NovaOS shows it: the radio, the network it is on, the networks
//! in range with how they let devices in, a search and a join under way —
//! and how a change of Wi‑Fi shows at once.

pub use nova_wifi::Security;
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Wifi {
    /// The radio is on.
    pub on: bool,
    /// A hardware switch keeps it off: software cannot turn it on.
    pub blocked: bool,
    /// The network it is connected to.
    pub network: Option<String>,
    /// Networks in range, as the last scan found them: the connected one
    /// first, then by signal.
    pub networks: Vec<Network>,
    /// NovaOS searches and joins by itself (`nova-wifid` is installed);
    /// without it Помощник does.
    pub can_join: bool,
    /// A search is under way.
    pub scanning: bool,
    /// A join under way, or one that failed and is not dismissed yet.
    pub joining: Option<Joining>,
    /// The networks the computer knows, in range or not, as the last search
    /// told (empty before one).
    pub known: Vec<KnownNetwork>,
}

/// A network the computer knows (netplan has it).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct KnownNetwork {
    pub ssid: String,
    /// NovaOS saved it, so it can forget it; the others are in another
    /// netplan file (the installer's).
    pub saved: bool,
    /// The last search saw it.
    pub nearby: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Network {
    pub ssid: String,
    /// Strength, 0 to 100.
    pub signal: u8,
    /// It asks for a password.
    pub secure: bool,
    pub connected: bool,
    /// How it lets devices in; a plain `secure` from an older service is a password.
    pub security: Security,
    /// The computer knows it: joining needs no password.
    pub known: bool,
    /// NovaOS saved it, so it can forget it.
    pub saved: bool,
}

impl Network {
    /// Joining asks for a password first.
    pub fn needs_password(&self) -> bool {
        self.secure && !self.known
    }
}

/// Joining a network: which, and how it goes.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Joining {
    pub ssid: String,
    pub step: JoinStep,
}

/// Where a join is.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum JoinStep {
    /// The network did not take the password: ask again.
    WrongPassword,
    /// It did not work, and `reason` says why in words for the user.
    Failed { reason: String },
    /// Under way. Last, so that a step this side does not know waits.
    #[default]
    #[serde(other)]
    Connecting,
}

/// A network's password on its way to the service: never in a log, wiped
/// when dropped.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Passphrase(String);

impl Passphrase {
    pub fn new(text: String) -> Self {
        Self(text)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Passphrase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Passphrase({} chars)", self.0.chars().count())
    }
}

impl Drop for Passphrase {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl Wifi {
    pub fn network(&self, ssid: &str) -> Option<&Network> {
        self.networks.iter().find(|n| n.ssid == ssid)
    }

    pub(crate) fn power(&mut self, on: bool) {
        self.on = on && !self.blocked;
        if !self.on {
            self.network = None;
            self.networks.clear();
            self.scanning = false;
        }
    }

    pub(crate) fn scan(&mut self, on: bool) {
        self.scanning = on && self.on && self.can_join;
    }

    pub(crate) fn join(&mut self, ssid: &str) {
        if self.on {
            self.joining = Some(Joining { ssid: ssid.to_owned(), step: JoinStep::Connecting });
        }
    }

    /// A failed join is dismissed; one under way goes on.
    pub(crate) fn dismiss(&mut self) {
        if self.joining.as_ref().is_some_and(|j| j.step != JoinStep::Connecting) {
            self.joining = None;
        }
    }

    pub(crate) fn forget(&mut self, ssid: &str) {
        if let Some(n) = self.networks.iter_mut().find(|n| n.ssid == ssid && n.saved) {
            n.saved = false;
            n.known = false;
        }
        self.known.retain(|k| !(k.ssid == ssid && k.saved));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wifi() -> Wifi {
        let net = |ssid: &str, secure, known, saved| Network { ssid: ssid.into(), signal: 60, secure, known, saved, ..Default::default() };
        Wifi { on: true, can_join: true, networks: vec![net("Дом", true, true, true), net("Кафе", false, false, false), net("Офис", true, false, false)], ..Default::default() }
    }

    #[test]
    fn a_password_is_asked_only_of_a_secure_network_the_computer_does_not_know() {
        let w = wifi();
        let needs: Vec<bool> = w.networks.iter().map(Network::needs_password).collect();
        assert_eq!(needs, [false, false, true]);
    }

    #[test]
    fn a_join_shows_at_once_and_a_failed_one_is_dismissed() {
        let mut w = wifi();
        w.join("Офис");
        assert_eq!(w.joining, Some(Joining { ssid: "Офис".into(), step: JoinStep::Connecting }));
        w.dismiss();
        assert!(w.joining.is_some(), "one under way goes on");
        w.joining.as_mut().unwrap().step = JoinStep::WrongPassword;
        w.dismiss();
        assert_eq!(w.joining, None);
        w.power(false);
        w.join("Офис");
        assert_eq!(w.joining, None, "nothing to join with the radio off");
    }

    #[test]
    fn a_search_needs_the_radio_and_the_service() {
        let mut w = wifi();
        w.scan(true);
        assert!(w.scanning);
        w.power(false);
        assert!(!w.scanning);
        let mut without = Wifi { can_join: false, ..wifi() };
        without.scan(true);
        assert!(!without.scanning);
    }

    #[test]
    fn only_what_novaos_saved_is_forgotten() {
        let mut w = wifi();
        let k = |ssid: &str, saved| KnownNetwork { ssid: ssid.into(), saved, nearby: false };
        w.known = vec![k("Дом", true), k("DemoNet", false)];
        w.forget("Дом");
        w.forget("Офис");
        assert!(!w.network("Дом").unwrap().known);
        assert!(!w.network("Офис").unwrap().saved);
        assert_eq!(w.known, [k("DemoNet", false)], "the installer's network stays");
    }

    #[test]
    fn a_password_never_shows_in_a_log_but_travels_as_text() {
        let p = Passphrase::new("correct horse".into());
        assert_eq!(format!("{p:?}"), "Passphrase(13 chars)");
        assert_eq!(serde_json::to_string(&p).unwrap(), r#""correct horse""#);
    }

    #[test]
    fn steps_a_newer_service_adds_wait() {
        let j: Joining = serde_json::from_str(r#"{"ssid":"Дом","step":{"step":"asking_for_sim"}}"#).unwrap();
        assert_eq!(j.step, JoinStep::Connecting);
        let w: Wifi = serde_json::from_str(r#"{"on":true,"networks":[{"ssid":"A","secure":true}]}"#).unwrap();
        assert_eq!(w.networks[0].security, Security::Psk, "an older service's secure network takes a password");
    }
}
