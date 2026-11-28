// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Joining a network through wpa_supplicant, with the way back: the network
//! is added to the running wpa_supplicant (or one it knows is chosen), the
//! join waits for the association and then for networkd's address, and only
//! a join that worked is saved in netplan. One that did not is taken out
//! again, and wpa_supplicant goes back to the network it was on.

use super::{file, networkd::Networkd, search, seen, NetplanWpa};
use crate::{
    backend::{check_password, unsupported, Fail, JoinRequest},
    wpa::{
        event::{classify, Waiter},
        parse::{self, Bss},
        Ctrl, Events,
    },
};
use nova_wifi::{Refusal, Security};
use std::{
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

/// Association and keys. wpa_supplicant tells a refused password, a refusal
/// by the access point and a network out of range by itself; only an access
/// point that stays silent runs this out. Wi‑Fi may be the only uplink, so
/// the computer goes back to its old network rather than wait longer.
const ASSOCIATE: Duration = Duration::from_secs(20);
/// An address from DHCP, once associated: a few DHCP retries.
const ADDRESS: Duration = Duration::from_secs(15);
/// The way back: associated again with the old network…
const BACK: Duration = Duration::from_secs(12);
/// …and its address again.
const BACK_ADDRESS: Duration = Duration::from_secs(8);

pub(super) struct Join<'a> {
    pub iface: &'a str,
    pub ctrl: &'a Ctrl,
    pub events: &'a Events,
    pub networkd: Option<&'a Networkd>,
    pub backend: &'a NetplanWpa,
}

/// The security of the strongest access point named `ssid`.
fn strongest(bss: &[Bss], ssid: &str) -> Option<Security> {
    bss.iter().filter(|b| b.ssid == ssid).max_by_key(|b| b.dbm).map(|b| b.security)
}

fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

impl Join<'_> {
    pub fn run(&self, req: &JoinRequest) -> Result<(), Fail> {
        let mut now = seen(self.ctrl)?;
        // Where to go back to: also while wpa_supplicant is moving between access points.
        let on = parse::on(&now.known, &now.status).map(|(id, ssid)| (id, ssid.to_owned()));
        if on.as_ref().is_some_and(|(_, s)| *s == req.ssid) && req.password.is_empty() {
            return Ok(());
        }
        let known = now.known.iter().find(|k| k.ssid == req.ssid).map(|k| k.id);
        let reuse = known.filter(|_| req.password.is_empty());
        let mut security = strongest(&now.bss, &req.ssid);
        if security.is_none() && !req.hidden && reuse.is_none() {
            search(self.ctrl, self.events);
            now = seen(self.ctrl)?;
            security = strongest(&now.bss, &req.ssid);
        }
        let security = match security {
            Some(s) => s,
            None if req.hidden || known.is_some() => if req.password.is_empty() { Security::Open } else { Security::Psk },
            None => return Err(Fail::new(Refusal::NotFound, format!("Сеть «{}» не найдена поблизости", req.ssid))),
        };
        if !security.joinable() {
            return Err(unsupported(security));
        }
        if reuse.is_none() {
            check_password(security, &req.password)?;
        }
        // Followed before the network is chosen, so no change of the link is missed.
        let signals = self.networkd.and_then(Networkd::signals);
        let (id, added) = match reuse {
            Some(id) => (id, false),
            None => (self.add(req, security)?, true),
        };
        match self.attempt(id, &req.ssid, signals.as_ref()) {
            Ok(()) => {
                let _ = self.ctrl.ok("ENABLE_NETWORK all");
                if added {
                    // A password that changed: the old entry would only fail.
                    for k in now.known.iter().filter(|k| k.ssid == req.ssid && k.id != id) {
                        let _ = self.ctrl.ok(&format!("REMOVE_NETWORK {}", k.id));
                    }
                    if let Err(fail) = self.persist(req, security) {
                        tracing::warn!(ssid = %req.ssid, err = %fail.message, "joined, but the network is not saved");
                    }
                }
                tracing::info!(ssid = %req.ssid, "joined");
                self.backend.learn_country(self.iface, self.ctrl);
                Ok(())
            }
            Err(fail) => {
                tracing::info!(ssid = %req.ssid, refusal = fail.refusal.name(), "the join failed, going back");
                self.back(id, added, on, signals.as_ref());
                Err(fail)
            }
        }
    }

    /// Adds the network to the running wpa_supplicant, the way netplan would
    /// write it; nothing is left behind if a step fails.
    fn add(&self, req: &JoinRequest, security: Security) -> Result<u32, Fail> {
        let failed = |e: String| Fail::new(Refusal::Failed, format!("wpa_supplicant: {e}"));
        let reply = self.ctrl.request("ADD_NETWORK").map_err(|e| failed(e.to_string()))?;
        let id: u32 = reply.trim().parse().map_err(|_| failed(reply.trim().to_owned()))?;
        let mut cmds: Vec<Zeroizing<String>> = vec![Zeroizing::new(format!("SET_NETWORK {id} ssid {}", hex(&req.ssid)))];
        if security.secure() {
            cmds.push(Zeroizing::new(format!("SET_NETWORK {id} key_mgmt WPA-PSK WPA-PSK-SHA256 SAE")));
            cmds.push(Zeroizing::new(format!("SET_NETWORK {id} ieee80211w 1")));
            let key = req.password.as_str();
            let hex_key = key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit());
            cmds.push(Zeroizing::new(if hex_key { format!("SET_NETWORK {id} psk {key}") } else { format!("SET_NETWORK {id} psk \"{key}\"") }));
        } else {
            cmds.push(Zeroizing::new(format!("SET_NETWORK {id} key_mgmt NONE")));
        }
        if req.hidden {
            cmds.push(Zeroizing::new(format!("SET_NETWORK {id} scan_ssid 1")));
        }
        for cmd in &cmds {
            if let Err(e) = self.ctrl.ok(cmd) {
                let _ = self.ctrl.ok(&format!("REMOVE_NETWORK {id}"));
                return Err(failed(e));
            }
        }
        Ok(id)
    }

    /// Chooses network `id` and waits for it, then for its address.
    fn attempt(&self, id: u32, ssid: &str, signals: Option<&Receiver<()>>) -> Result<(), Fail> {
        self.events.drain();
        self.ctrl.ok(&format!("SELECT_NETWORK {id}")).map_err(|e| Fail::new(Refusal::Failed, format!("wpa_supplicant: {e}")))?;
        let deadline = Instant::now() + ASSOCIATE;
        let mut waiter = Waiter::new(id);
        let decided = loop {
            let Some(line) = self.events.next(deadline) else { break None };
            if let Some(d) = waiter.feed(&classify(&line)) {
                break Some(d);
            }
        };
        match decided {
            None => return Err(Fail::new(Refusal::Timeout, format!("Сеть «{ssid}» не подключилась за {} с; попытка отменена", ASSOCIATE.as_secs()))),
            Some(Err(Refusal::WrongPassword)) => return Err(Fail::new(Refusal::WrongPassword, format!("Сеть «{ssid}» не приняла пароль"))),
            Some(Err(Refusal::NotFound)) => return Err(Fail::new(Refusal::NotFound, format!("Сеть «{ssid}» не найдена поблизости"))),
            Some(Err(r)) => return Err(Fail::plain(r)),
            Some(Ok(())) => {}
        }
        let connected = Instant::now();
        match self.networkd {
            Some(nd) if !nd.wait_routable(signals, self.iface, ssid, connected, connected + ADDRESS) => {
                Err(Fail::new(Refusal::NoAddress, format!("Сеть «{ssid}» не выдала адрес за {} с (DHCP); попытка отменена", ADDRESS.as_secs())))
            }
            _ => Ok(()),
        }
    }

    /// Takes the tried network out and goes back to `on`, the network the
    /// computer was on, as far as it comes back in time.
    fn back(&self, id: u32, added: bool, on: Option<(u32, String)>, signals: Option<&Receiver<()>>) {
        if added {
            let _ = self.ctrl.ok(&format!("REMOVE_NETWORK {id}"));
        }
        if let Some((old, ssid)) = on.filter(|(old, _)| *old != id) {
            self.events.drain();
            if self.ctrl.ok(&format!("SELECT_NETWORK {old}")).is_ok() {
                let deadline = Instant::now() + BACK;
                let mut waiter = Waiter::new(old);
                let mut back = false;
                while let Some(line) = self.events.next(deadline) {
                    if let Some(d) = waiter.feed(&classify(&line)) {
                        back = d.is_ok();
                        break;
                    }
                }
                let now = Instant::now();
                let addressed = back && self.networkd.is_none_or(|nd| nd.wait_routable(signals, self.iface, &ssid, now, now + BACK_ADDRESS));
                if addressed {
                    tracing::info!(%ssid, "back on the old network");
                } else {
                    tracing::warn!(%ssid, associated = back, "the old network did not come back in time");
                }
            }
        }
        let _ = self.ctrl.ok("ENABLE_NETWORK all");
    }

    /// Saves a network that worked in NovaOS's netplan file.
    fn persist(&self, req: &JoinRequest, security: Security) -> Result<(), Fail> {
        let dir = &self.backend.paths.netplan_dir;
        let mut f = file::File::read(dir).map_err(|e| Fail::new(Refusal::Failed, e))?;
        let dhcp = !file::defined_elsewhere(dir, self.iface);
        let password = security.secure().then_some(req.password.as_str());
        f.put(self.iface, &file::Saved { ssid: &req.ssid, password, hidden: req.hidden }, dhcp);
        self.backend.save(&f)
    }
}

#[cfg(test)]
mod tests {
    use super::super::Paths;
    use super::*;
    use crate::{backend::Backend, wpa::tests::{temp_dir, FakeSupplicant}};

    const STATUS: &str = "wpa_state=COMPLETED\nssid=DemoNet\nid=0\n";
    const LIST: &str = "network id / ssid / bssid / flags\n0\tDemoNet\tany\t[CURRENT]\n";
    const SCAN: &str = "bssid / frequency / signal level / flags / ssid\n\
        aa:aa:aa:aa:aa:01\t5180\t-40\t[WPA2-PSK-CCMP][ESS]\tDemoNet\n\
        aa:aa:aa:aa:aa:02\t2412\t-60\t[WPA2-PSK+SAE-CCMP][ESS]\t\\xd0\\x94\\xd0\\xbe\\xd0\\xbc\n\
        aa:aa:aa:aa:aa:03\t2412\t-60\t[WPA2-EAP-CCMP][ESS]\tOffice\n";

    /// A wpa_supplicant on DemoNet (id 0) where the new network, added as
    /// id 1, takes only the password `nova-pass`.
    fn supplicant() -> FakeSupplicant {
        let psk = std::sync::Mutex::new(String::new());
        FakeSupplicant::start(move |cmd| {
            let ok = || ("OK\n".to_string(), vec![]);
            match cmd {
                "STATUS" => (STATUS.into(), vec![]),
                "LIST_NETWORKS" => (LIST.into(), vec![]),
                "SCAN_RESULTS" => (SCAN.into(), vec![]),
                "ADD_NETWORK" => ("1\n".into(), vec![]),
                "SELECT_NETWORK 1" if psk.lock().unwrap().as_str() == "\"nova-pass\"" => ("OK\n".into(), vec!["<3>CTRL-EVENT-CONNECTED - Connection to aa:aa:aa:aa:aa:02 completed [id=1 id_str=]".into()]),
                "SELECT_NETWORK 1" => ("OK\n".into(), vec!["<3>CTRL-EVENT-SSID-TEMP-DISABLED id=1 ssid=\"x\" auth_failures=1 duration=10 reason=WRONG_KEY".into()]),
                "SELECT_NETWORK 0" => ("OK\n".into(), vec!["<3>CTRL-EVENT-CONNECTED - Connection to aa:aa:aa:aa:aa:01 completed [id=0 id_str=]".into()]),
                c if c.starts_with("SET_NETWORK 1 psk ") => {
                    *psk.lock().unwrap() = c["SET_NETWORK 1 psk ".len()..].to_owned();
                    ok()
                }
                c if c.starts_with("SET_NETWORK") || c.starts_with("REMOVE_NETWORK") || c == "ENABLE_NETWORK all" => ok(),
                _ => ("UNKNOWN COMMAND\n".into(), vec![]),
            }
        })
    }

    fn backend(wpa: &FakeSupplicant, netplan: &std::path::Path) -> NetplanWpa {
        let paths = Paths { ctrl_dir: wpa.path.parent().unwrap().into(), run_dir: wpa.run.clone(), netplan_dir: netplan.into(), netplan: None, iface: Some("wlan0".into()) };
        NetplanWpa::new(paths, None)
    }

    fn req(ssid: &str, password: &str) -> JoinRequest {
        JoinRequest { ssid: ssid.into(), password: Zeroizing::new(password.into()), hidden: false }
    }

    #[test]
    fn a_join_that_works_is_saved() {
        let wpa = supplicant();
        let netplan = temp_dir("join");
        backend(&wpa, &netplan.0).join(&req("Дом", "nova-pass")).unwrap();
        let cmds = wpa.commands();
        let at = |c: &str| cmds.iter().position(|x| x == c).unwrap_or_else(|| panic!("{c} not sent: {cmds:?}"));
        assert!(at("SET_NETWORK 1 ssid d094d0bed0bc") < at("SELECT_NETWORK 1"));
        assert!(at("SET_NETWORK 1 key_mgmt WPA-PSK WPA-PSK-SHA256 SAE") < at("SELECT_NETWORK 1"));
        assert!(at("SELECT_NETWORK 1") < at("ENABLE_NETWORK all"), "the others are allowed again once it worked");
        let saved = file::File::read(&netplan.0).unwrap();
        assert_eq!(saved.ssids("wlan0"), ["Дом"]);
        assert!(saved.text().contains("\"password\": \"nova-pass\""));
    }

    #[test]
    fn a_wrong_password_goes_back_and_saves_nothing() {
        let wpa = supplicant();
        let netplan = temp_dir("join");
        let err = backend(&wpa, &netplan.0).join(&req("Дом", "not-the-one")).unwrap_err();
        assert_eq!(err.refusal, Refusal::WrongPassword);
        let cmds = wpa.commands();
        let at = |c: &str| cmds.iter().position(|x| x == c).unwrap_or_else(|| panic!("{c} not sent: {cmds:?}"));
        assert!(at("SELECT_NETWORK 1") < at("REMOVE_NETWORK 1"));
        assert!(at("REMOVE_NETWORK 1") < at("SELECT_NETWORK 0"), "the tried network goes, the old one comes back");
        assert!(at("SELECT_NETWORK 0") < at("ENABLE_NETWORK all"));
        assert!(file::File::read(&netplan.0).unwrap().ssids("wlan0").is_empty());
    }

    #[test]
    fn what_cannot_be_joined_is_refused_before_anything_changes() {
        let wpa = supplicant();
        let netplan = temp_dir("join");
        let mut b = backend(&wpa, &netplan.0);
        assert_eq!(b.join(&req("Office", "whatever-1")).unwrap_err().refusal, Refusal::Unsupported);
        assert_eq!(b.join(&req("Дом", "short")).unwrap_err().refusal, Refusal::WrongPassword);
        assert_eq!(b.join(&req("DemoNet", "")), Ok(()), "already on it");
        assert!(!wpa.commands().iter().any(|c| c.starts_with("ADD_NETWORK") || c.starts_with("SELECT")), "nothing was tried");
    }

    #[test]
    fn a_scan_reads_what_wpa_supplicant_found() {
        let wpa = FakeSupplicant::start(|cmd| match cmd {
            "SCAN" => ("OK\n".into(), vec!["<3>CTRL-EVENT-SCAN-RESULTS ".into()]),
            "STATUS" => (STATUS.into(), vec![]),
            "LIST_NETWORKS" => (LIST.into(), vec![]),
            "SCAN_RESULTS" => (SCAN.into(), vec![]),
            _ => ("UNKNOWN COMMAND\n".into(), vec![]),
        });
        let netplan = temp_dir("scan");
        let found = backend(&wpa, &netplan.0).scan().unwrap();
        let names: Vec<&str> = found.iter().map(|f| f.ssid.as_str()).collect();
        assert_eq!(names, ["DemoNet", "Дом", "Office"]);
        assert!(found[0].connected && found[0].known);
    }
}
