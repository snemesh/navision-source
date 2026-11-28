// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The protocol of `nova-wifid`, the service that searches for Wi‑Fi networks
//! and joins them as root, so that NovaOS's user side never needs root:
//! the bus names, what a search finds ([`Found`]) and why a join fails
//! ([`Refusal`]). Both sides share these types: the service and `nova-sysd`,
//! its client.
//!
//! The service is `org.novaos.Wifi1` on the system bus, started by D-Bus
//! when called and gone after a few idle seconds. Its object
//! `/org/novaos/Wifi1` has the interface `org.novaos.Wifi1`:
//!
//! - `Scan() -> s` searches and answers when the search is over, with a
//!   JSON list of [`Found`]: the networks in range, then the networks the
//!   computer knows that are not (`away`).
//! - `Join(ssid: s, password: s, hidden: b)` joins a network and answers
//!   once the computer has an address on it; a network it knows needs no
//!   password (an empty one). A join that fails goes back to the network
//!   it was on before, and fails with an error named by a [`Refusal`].
//! - `Forget(ssid: s)` forgets a network NovaOS saved.
//!
//! Newer fields are `#[serde(default)]`, unknown ones are ignored, so an
//! older client and a newer service still understand each other.

use serde::{Deserialize, Serialize};

pub const BUS_NAME: &str = "org.novaos.Wifi1";
pub const PATH: &str = "/org/novaos/Wifi1";
pub const INTERFACE: &str = "org.novaos.Wifi1";
/// Errors of the service are named `org.novaos.Wifi1.Error.<Refusal>`.
pub const ERROR_PREFIX: &str = "org.novaos.Wifi1.Error.";

/// The polkit actions the service asks about.
pub mod action {
    pub const SCAN: &str = "org.novaos.wifi.scan";
    pub const JOIN: &str = "org.novaos.wifi.join";
    pub const FORGET: &str = "org.novaos.wifi.forget";
}

/// How a network lets devices in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Security {
    /// No password.
    Open,
    /// A password: WPA or WPA2 Personal, or WPA3 in its transition mode.
    #[default]
    Psk,
    /// A password, WPA3 Personal only.
    Sae,
    /// A user name and a certificate or password (WPA Enterprise).
    Eap,
    /// The old WEP.
    Wep,
    /// Something this side does not know.
    #[serde(other)]
    Other,
}

impl Security {
    /// The network asks for something to join.
    pub fn secure(self) -> bool {
        self != Security::Open
    }

    /// NovaOS can join it with a password alone (or nothing).
    pub fn joinable(self) -> bool {
        matches!(self, Security::Open | Security::Psk | Security::Sae)
    }

    /// The words under a network's name.
    pub fn label(self) -> &'static str {
        match self {
            Security::Open => "Открытая сеть",
            Security::Psk | Security::Sae => "Защищённая сеть",
            Security::Eap => "Корпоративная сеть",
            Security::Wep => "Устаревшая защита WEP",
            Security::Other => "Защищённая сеть",
        }
    }
}

/// One network a search found, the access points of one name taken together.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Found {
    pub ssid: String,
    /// The strongest access point's signal, 0 to 100.
    pub signal: u8,
    pub security: Security,
    /// The computer knows it (netplan has it): joining needs no password.
    pub known: bool,
    /// NovaOS saved it, so it can forget it.
    pub saved: bool,
    pub connected: bool,
    /// Known but not in range: no signal, no security seen.
    pub away: bool,
}

/// Why the service did not do what it was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The network did not take the password.
    WrongPassword,
    /// No network of that name is in range.
    NotFound,
    /// Associated, but no address came (DHCP).
    NoAddress,
    /// Nothing happened in time.
    Timeout,
    /// The network needs what NovaOS cannot give (Enterprise, WEP).
    Unsupported,
    /// polkit said no.
    NotAllowed,
    /// Another join is under way.
    Busy,
    /// No wireless link, or no wpa_supplicant on it.
    NoWifi,
    /// Anything else.
    Failed,
}

impl Refusal {
    pub const ALL: [Refusal; 9] = [
        Refusal::WrongPassword,
        Refusal::NotFound,
        Refusal::NoAddress,
        Refusal::Timeout,
        Refusal::Unsupported,
        Refusal::NotAllowed,
        Refusal::Busy,
        Refusal::NoWifi,
        Refusal::Failed,
    ];

    /// The last part of the D-Bus error name.
    pub fn name(self) -> &'static str {
        match self {
            Refusal::WrongPassword => "WrongPassword",
            Refusal::NotFound => "NotFound",
            Refusal::NoAddress => "NoAddress",
            Refusal::Timeout => "Timeout",
            Refusal::Unsupported => "Unsupported",
            Refusal::NotAllowed => "NotAllowed",
            Refusal::Busy => "Busy",
            Refusal::NoWifi => "NoWifi",
            Refusal::Failed => "Failed",
        }
    }

    /// The whole D-Bus error name.
    pub fn error_name(self) -> String {
        format!("{ERROR_PREFIX}{}", self.name())
    }

    /// The refusal a D-Bus error name stands for; an unknown one is `Failed`.
    pub fn from_error_name(name: &str) -> Refusal {
        let short = name.strip_prefix(ERROR_PREFIX).unwrap_or("");
        Refusal::ALL.into_iter().find(|r| r.name() == short).unwrap_or(Refusal::Failed)
    }

    /// What the user reads when the service tells nothing more.
    pub fn words(self) -> &'static str {
        match self {
            Refusal::WrongPassword => "Неверный пароль",
            Refusal::NotFound => "Сеть не найдена поблизости",
            Refusal::NoAddress => "Сеть не выдала адрес",
            Refusal::Timeout => "Сеть не ответила вовремя",
            Refusal::Unsupported => "Такую защиту NovaOS пока не умеет",
            Refusal::NotAllowed => "Нет разрешения",
            Refusal::Busy => "Уже идёт подключение",
            Refusal::NoWifi => "Нет Wi‑Fi",
            Refusal::Failed => "Не удалось подключиться",
        }
    }
}

/// What `Scan` answers, as text.
pub fn encode_found(found: &[Found]) -> String {
    serde_json::to_string(found).unwrap_or_else(|_| "[]".into())
}

/// `Scan`'s answer read back.
pub fn decode_found(text: &str) -> Result<Vec<Found>, String> {
    serde_json::from_str(text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_survive_the_bus() {
        for r in Refusal::ALL {
            assert_eq!(Refusal::from_error_name(&r.error_name()), r);
        }
        assert_eq!(Refusal::from_error_name("org.freedesktop.DBus.Error.ServiceUnknown"), Refusal::Failed);
        assert_eq!(Refusal::WrongPassword.error_name(), "org.novaos.Wifi1.Error.WrongPassword");
    }

    #[test]
    fn found_networks_read_back_and_tolerate_newer_fields() {
        let found = vec![Found { ssid: "Дом".into(), signal: 80, security: Security::Sae, known: true, saved: false, connected: false, away: false }];
        assert_eq!(decode_found(&encode_found(&found)).unwrap(), found);
        let newer = r#"[{"ssid":"Café","signal":40,"security":"wpa4","band":"6 GHz"}]"#;
        let read = decode_found(newer).unwrap();
        assert_eq!((read[0].security, read[0].known), (Security::Other, false));
    }

    #[test]
    fn what_can_be_joined_with_a_password() {
        assert!(Security::Psk.joinable() && Security::Sae.joinable() && Security::Open.joinable());
        assert!(!Security::Eap.joinable() && !Security::Wep.joinable());
        assert!(!Security::Open.secure() && Security::Eap.secure());
    }
}
