// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Wi‑Fi the way Ubuntu Server sets it up: netplan writes wpa_supplicant's
//! configuration and systemd-networkd gets the address. The service talks
//! to that wpa_supplicant over its control socket to search and to try a
//! network at once ([`join`]), and saves a network that worked in its own
//! netplan file ([`mod@file`]) so that it is known after a reboot. It never
//! runs `netplan apply`: that restarts wpa_supplicant and drops the link,
//! which on a computer reached over this very Wi‑Fi cuts the way back.

mod country;
pub mod file;
mod join;
pub mod networkd;

use super::{Backend, Fail, JoinRequest};
use crate::wpa::{self, parse, Ctrl, Events};
use networkd::Networkd;
use nova_wifi::{Found, Refusal};
use std::{
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

/// How long a search may take.
const SCAN: Duration = Duration::from_secs(10);

/// Where things are; tests point them at a temporary directory.
#[derive(Debug, Clone)]
pub struct Paths {
    /// wpa_supplicant's sockets.
    pub ctrl_dir: PathBuf,
    /// The service's own sockets.
    pub run_dir: PathBuf,
    pub netplan_dir: PathBuf,
    /// `netplan`, or `None` not to run it.
    pub netplan: Option<PathBuf>,
    /// The wireless link; `None` finds the first one.
    pub iface: Option<String>,
}

impl Paths {
    pub fn system() -> Self {
        let run_dir = std::env::var_os("RUNTIME_DIRECTORY").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/run/nova-wifid"));
        Self { ctrl_dir: wpa::CTRL_DIR.into(), run_dir, netplan_dir: "/etc/netplan".into(), netplan: Some("/usr/sbin/netplan".into()), iface: None }
    }
}

pub struct NetplanWpa {
    paths: Paths,
    networkd: Option<Networkd>,
}

impl NetplanWpa {
    pub fn new(paths: Paths, networkd: Option<Networkd>) -> Self {
        Self { paths, networkd }
    }

    fn iface(&self) -> Result<String, Fail> {
        self.paths.iface.clone().or_else(wpa::wireless_iface).ok_or_else(|| Fail::plain(Refusal::NoWifi))
    }

    /// The wireless link and its wpa_supplicant.
    fn link(&self) -> Result<(String, Ctrl, Events), Fail> {
        let iface = self.iface()?;
        let server = self.paths.ctrl_dir.join(&iface);
        let no = |err: std::io::Error| {
            tracing::warn!(%err, server = %server.display(), "no wpa_supplicant to talk to");
            Fail::new(Refusal::NoWifi, format!("wpa_supplicant не отвечает на {iface}"))
        };
        let ctrl = Ctrl::open(&server, &self.paths.run_dir).map_err(no)?;
        let events = Events::attach(&server, &self.paths.run_dir).map_err(no)?;
        Ok((iface, ctrl, events))
    }

    /// The netplan file says what it should: wpa_supplicant's configuration
    /// is written anew for the next start. A file netplan refuses is put back.
    fn save(&self, f: &file::File) -> Result<(), Fail> {
        let failed = |what: String| Fail::new(Refusal::Failed, format!("Не удалось сохранить сеть: {what}"));
        f.write().map_err(|e| failed(e.to_string()))?;
        if let Err(err) = self.generate() {
            let _ = f.restore();
            let _ = self.generate();
            return Err(failed(err));
        }
        Ok(())
    }

    fn generate(&self) -> Result<(), String> {
        let Some(netplan) = &self.paths.netplan else { return Ok(()) };
        let out = Command::new(netplan).arg("generate").output().map_err(|e| format!("{}: {e}", netplan.display()))?;
        if out.status.success() {
            return Ok(());
        }
        let err = String::from_utf8_lossy(&out.stderr);
        Err(err.lines().find(|l| l.contains("ERROR") || l.contains("Error")).unwrap_or("netplan generate failed").trim().to_owned())
    }
}

/// Starts a search and waits for its results; a search already under way
/// is waited for too. A search that fails leaves what was seen last.
pub(crate) fn search(ctrl: &Ctrl, events: &Events) {
    events.drain();
    match ctrl.request("SCAN").map(|r| r.trim_end().to_owned()) {
        Ok(r) if r == "OK" || r == "FAIL-BUSY" => {}
        Ok(r) => return tracing::debug!(reply = %r, "the search did not start"),
        Err(err) => return tracing::debug!(%err, "the search did not start"),
    }
    let deadline = Instant::now() + SCAN;
    while let Some(line) = events.next(deadline) {
        match wpa::event::classify(&line) {
            wpa::event::Event::ScanResults => return,
            wpa::event::Event::ScanFailed => return tracing::debug!("the search failed"),
            _ => {}
        }
    }
    tracing::debug!("the search took too long");
}

/// What wpa_supplicant knows now.
pub(crate) struct Seen {
    pub bss: Vec<parse::Bss>,
    pub known: Vec<parse::Known>,
    pub status: parse::Status,
}

pub(crate) fn seen(ctrl: &Ctrl) -> Result<Seen, Fail> {
    let ask = |cmd: &str| ctrl.request(cmd).map_err(|e| Fail::new(Refusal::NoWifi, format!("wpa_supplicant: {e}")));
    Ok(Seen { bss: parse::scan_results(&ask("SCAN_RESULTS")?), known: parse::list_networks(&ask("LIST_NETWORKS")?), status: parse::status(&ask("STATUS")?) })
}

impl Backend for NetplanWpa {
    fn scan(&mut self) -> Result<Vec<Found>, Fail> {
        let (iface, ctrl, events) = self.link()?;
        // Before the search: a radio without a country loses the link after it.
        self.learn_country(&iface, &ctrl);
        search(&ctrl, &events);
        let seen = seen(&ctrl)?;
        let saved = file::File::read(&self.paths.netplan_dir).map(|f| f.ssids(&iface)).unwrap_or_default();
        Ok(parse::found(&seen.bss, &seen.known, &saved, &seen.status))
    }

    fn join(&mut self, req: &JoinRequest) -> Result<(), Fail> {
        let (iface, ctrl, events) = self.link()?;
        join::Join { iface: &iface, ctrl: &ctrl, events: &events, networkd: self.networkd.as_ref(), backend: self }.run(req)
    }

    fn forget(&mut self, ssid: &str) -> Result<(), Fail> {
        let dir = &self.paths.netplan_dir;
        let iface = self.iface()?;
        let mut f = file::File::read(dir).map_err(|e| Fail::new(Refusal::Failed, e))?;
        if !f.remove(&iface, ssid) {
            return Err(match file::saved_elsewhere(dir, ssid) {
                Some(p) => Fail::new(Refusal::Failed, format!("Сеть «{ssid}» задана в {}: её NovaOS не забывает", p.display())),
                None => Fail::new(Refusal::NotFound, format!("NovaOS не сохраняла сеть «{ssid}»")),
            });
        }
        self.save(&f)?;
        // wpa_supplicant forgets it too; a link on it drops, and wpa_supplicant
        // goes on to another network it knows.
        if let Ok((_, ctrl, _)) = self.link() {
            if let Ok(seen) = seen(&ctrl) {
                for k in seen.known.iter().filter(|k| k.ssid == ssid) {
                    let _ = ctrl.ok(&format!("REMOVE_NETWORK {}", k.id));
                }
            }
        }
        tracing::info!(ssid, "forgot a network");
        Ok(())
    }
}
