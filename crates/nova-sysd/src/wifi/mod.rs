// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Wi‑Fi through systemd-networkd and rfkill, the way Ubuntu Server sets it up
//! (netplan, networkd, wpa_supplicant): the radio switch from rfkill, the
//! network from networkd's description of its links, the networks in range
//! from the kernel's last scan ([`list`]). Searching and joining take root:
//! a [`Joiner`] does them (`nova-wifid`, [`joiner`]). A search runs while
//! something shows the networks (`Change::WifiScan`), once each time it
//! starts. A NetworkManager adapter would be another [`Source`] of the same
//! domain.

mod joiner;
mod list;

use crate::{
    dbus,
    rfkill::{self, Radio},
    source::{Poke, Source, Tell, Update},
};
use crate::nl80211;
pub use joiner::{Joiner, Wifid};
use nova_system::{Change, Domain, JoinStep, Joining, Network, Part, Wifi};
use nova_wifi::{Found, Refusal};
use serde_json::Value;
use std::path::Path;
use zbus::blocking::Connection;

const NETWORKD: &str = "org.freedesktop.network1";
const NETWORKD_PATH: &str = "/org/freedesktop/network1";

pub struct NetworkdWifi {
    bus: Option<Connection>,
    joiner: Box<dyn Joiner>,
    /// The service can be asked; looked up again whenever a search starts.
    can_join: bool,
    /// A search is due at the next read.
    scan_due: bool,
    /// What the last search of this hold found.
    found: Option<Vec<Found>>,
    joining: Option<Joining>,
    poke: Option<Poke>,
    tell: Option<Tell>,
}

impl NetworkdWifi {
    pub fn new(bus: Option<Connection>, joiner: Box<dyn Joiner>) -> Self {
        let can_join = joiner.available();
        Self { bus, joiner, can_join, scan_due: false, found: None, joining: None, poke: None, tell: None }
    }

    /// The network a wireless link is on, from networkd's description.
    fn network(&self) -> Option<String> {
        let bus = self.bus.as_ref()?;
        let json: String = dbus::call(bus, NETWORKD, NETWORKD_PATH, "org.freedesktop.network1.Manager", "Describe", &()).ok()?;
        network_in(&serde_json::from_str(&json).ok()?, &wireless_links())
    }
}

/// Names of the wireless network interfaces.
fn wireless_links() -> Vec<String> {
    let Ok(entries) = std::fs::read_dir("/sys/class/net") else { return Vec::new() };
    entries
        .flatten()
        .filter(|e| Path::new(&e.path()).join("wireless").is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect()
}

/// The SSID of the first of `links` that is associated, in networkd's `Describe`.
fn network_in(describe: &Value, links: &[String]) -> Option<String> {
    describe["Interfaces"].as_array()?.iter().find_map(|link| {
        let name = link["Name"].as_str()?;
        let wireless = links.iter().any(|l| l == name) || link["Type"].as_str() == Some("wlan");
        let up = matches!(link["OperationalState"].as_str(), Some("carrier" | "degraded" | "routable" | "enslaved"));
        if !wireless || !up {
            return None;
        }
        link["SSID"].as_str().filter(|s| !s.is_empty()).map(str::to_owned)
    })
}

/// What the kernel's last scan found on the first wireless link. Only
/// starting a scan needs privileges: without one the list holds what was
/// seen last.
fn kernel_networks(links: &[String], connected: Option<&str>) -> Vec<Network> {
    let Some(link) = links.first() else { return Vec::new() };
    let found = nl80211::scan(link).unwrap_or_else(|err| {
        tracing::debug!(%err, link, "no scan results");
        Vec::new()
    });
    list::from_scan(found, connected)
}

impl NetworkdWifi {
    /// The state with the radio as `switch` has it, searching first if a search is due.
    fn state(&mut self, on: bool, blocked: bool) -> Wifi {
        let network = if on { self.network() } else { None };
        if on && self.scan_due {
            self.scan_due = false;
            match self.joiner.scan() {
                Ok(found) => self.found = Some(found),
                Err(err) => tracing::warn!(%err, "no search"),
            }
        }
        let networks = match (&self.found, on) {
            (_, false) => Vec::new(),
            (Some(found), true) => list::from_search(found, network.as_deref()),
            (None, true) => kernel_networks(&wireless_links(), network.as_deref()),
        };
        let known = self.found.as_deref().filter(|_| on).map(list::known).unwrap_or_default();
        Wifi { on, blocked, network, networks, can_join: self.can_join, scanning: on && self.scan_due, joining: self.joining.clone(), known }
    }

    /// The state as it stands, without searching: what goes out while a change is made.
    fn quick(&mut self) -> Update {
        let due = std::mem::take(&mut self.scan_due);
        let update = self.read();
        self.scan_due = due;
        match update {
            Update::Wifi(Part::Ready(mut w)) => {
                w.scanning = due && w.on;
                Update::Wifi(Part::Ready(w))
            }
            other => other,
        }
    }

    /// Something shows the networks (`held`), or no longer; asked again
    /// while held, it searches again («Обновить»).
    fn hold(&mut self, held: bool) {
        if held {
            self.can_join = self.joiner.available();
            self.scan_due = self.can_join;
            // The read that searches comes next, after the state that says it searches.
            if let Some(poke) = &self.poke {
                poke.poke();
            }
        }
        if !held {
            self.scan_due = false;
            self.found = None;
        }
    }

    fn join(&mut self, ssid: String, password: Option<nova_system::Passphrase>, hidden: bool) -> Result<Option<Update>, String> {
        if !self.can_join {
            return Err("NovaOS не может подключаться сам: нужна служба nova-wifid (sudo scripts/install-wifi)".into());
        }
        self.joining = Some(Joining { ssid: ssid.clone(), step: JoinStep::Connecting });
        let now = self.quick();
        if let Some(tell) = &self.tell {
            tell.tell(now);
        }
        match self.joiner.join(&ssid, password.as_ref(), hidden) {
            Ok(()) => {
                self.joining = None;
                if let Some(found) = &mut self.found {
                    for f in found.iter_mut() {
                        f.connected = f.ssid == ssid;
                        f.known |= f.connected;
                    }
                }
                Ok(None)
            }
            Err((refusal, words)) => {
                let step = if refusal == Refusal::WrongPassword { JoinStep::WrongPassword } else { JoinStep::Failed { reason: words.clone() } };
                self.joining = Some(Joining { ssid, step });
                Err(words)
            }
        }
    }

    fn forget(&mut self, ssid: &str) -> Result<Option<Update>, String> {
        self.joiner.forget(ssid)?;
        if let Some(f) = self.found.iter_mut().flatten().find(|f| f.ssid == ssid) {
            f.saved = false;
            f.known = false;
        }
        Ok(None)
    }
}

impl Source for NetworkdWifi {
    fn domain(&self) -> Domain {
        Domain::Wifi
    }

    fn read(&mut self) -> Update {
        let switch = rfkill::state(Radio::Wlan);
        if switch.is_none() && wireless_links().is_empty() {
            return Update::Wifi(Part::Missing);
        }
        let switch = switch.unwrap_or_default();
        Update::Wifi(Part::Ready(self.state(switch.on(), switch.hard)))
    }

    fn watch(&mut self, poke: Poke) {
        rfkill::watch(poke.clone());
        if let Some(bus) = &self.bus {
            dbus::watch(bus, NETWORKD, NETWORKD_PATH, &poke);
        }
        self.poke = Some(poke);
    }

    fn tell(&mut self, tell: Tell) {
        self.tell = Some(tell);
    }

    fn apply(&mut self, change: Change) -> Result<Option<Update>, String> {
        match change {
            // networkd and wpa_supplicant bring the link up again on their own.
            Change::Wifi(on) => {
                if !on {
                    self.found = None;
                }
                rfkill::set(Radio::Wlan, on).map(|()| None)
            }
            Change::WifiScan(on) => {
                self.hold(on);
                Ok(Some(self.quick()))
            }
            Change::Join { ssid, password, hidden } => self.join(ssid, password, hidden),
            Change::DismissJoin => {
                if self.joining.as_ref().is_some_and(|j| j.step != JoinStep::Connecting) {
                    self.joining = None;
                }
                Ok(Some(self.quick()))
            }
            Change::ForgetNetwork { ssid } => self.forget(&ssid),
            other => Err(format!("{other:?} is not Wi‑Fi's")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_system::{Passphrase, Security};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    /// A service that finds two networks and takes one password, counting searches.
    struct Scripted(Arc<Mutex<usize>>);

    impl Joiner for Scripted {
        fn available(&self) -> bool {
            true
        }
        fn scan(&self) -> Result<Vec<Found>, String> {
            *self.0.lock().unwrap() += 1;
            let f = |ssid: &str, security, known| Found { ssid: ssid.into(), signal: 60, security, known, ..Default::default() };
            Ok(vec![f("Дом", Security::Psk, false), f("DemoNet", Security::Sae, true)])
        }
        fn join(&self, _ssid: &str, password: Option<&Passphrase>, _hidden: bool) -> Result<(), (Refusal, String)> {
            match password.map(Passphrase::expose) {
                Some("12345678") => Ok(()),
                _ => Err((Refusal::WrongPassword, "Неверный пароль".into())),
            }
        }
        fn forget(&self, _ssid: &str) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn a_hold_searches_once_and_a_join_tells_how_it_went() {
        let searches = Arc::new(Mutex::new(0));
        let mut wifi = NetworkdWifi::new(None, Box::new(Scripted(searches.clone())));
        wifi.hold(true);
        assert!(wifi.scan_due);
        let w = wifi.state(true, false);
        assert_eq!((w.scanning, w.networks.len(), w.can_join), (false, 2, true));
        assert_eq!(w.networks.iter().find(|n| n.ssid == "DemoNet").map(|n| (n.security, n.known)), Some((Security::Sae, true)));
        wifi.state(true, false);
        assert_eq!(*searches.lock().unwrap(), 1, "one search per hold");
        wifi.hold(true);
        wifi.state(true, false);
        assert_eq!(*searches.lock().unwrap(), 2, "asked again, it searches again");
        let join = |p: &str| Change::Join { ssid: "Дом".into(), password: Some(Passphrase::new(p.into())), hidden: false };
        assert_eq!(wifi.apply(join("nope")), Err("Неверный пароль".into()));
        assert_eq!(wifi.state(true, false).joining.map(|j| j.step), Some(JoinStep::WrongPassword));
        wifi.apply(join("12345678")).unwrap();
        let w = wifi.state(true, false);
        assert_eq!(w.joining, None);
        wifi.hold(false);
        assert!(wifi.found.is_none(), "what a search found goes with the hold");
    }

    #[test]
    fn the_network_is_the_ssid_of_an_associated_wireless_link() {
        let links = vec!["wlp8s0".to_string()];
        let describe = json!({ "Interfaces": [
            { "Name": "lo", "Type": "loopback", "OperationalState": "carrier" },
            { "Name": "eno1", "Type": "ether", "OperationalState": "no-carrier" },
            { "Name": "wlp8s0", "Type": "wlan", "OperationalState": "routable", "SSID": "DemoNet" },
        ]});
        assert_eq!(network_in(&describe, &links).as_deref(), Some("DemoNet"));
        let down = json!({ "Interfaces": [{ "Name": "wlp8s0", "Type": "wlan", "OperationalState": "no-carrier", "SSID": "DemoNet" }] });
        assert_eq!(network_in(&down, &links), None, "a lost link is on no network");
        let wired = json!({ "Interfaces": [{ "Name": "eno1", "Type": "ether", "OperationalState": "routable" }] });
        assert_eq!(network_in(&wired, &links), None);
        assert_eq!(network_in(&json!({}), &links), None);
    }
}
