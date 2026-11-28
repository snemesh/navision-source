// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The networks in range as rows: what the kernel's last scan holds, or —
//! while something shows them and `nova-wifid` searched — what the search
//! found, with how each network lets devices in and whether the computer
//! knows it. One row per name, the connected network first, then by signal.

use crate::nl80211;
use nova_system::{KnownNetwork, Network, Security};
use nova_wifi::Found;

/// The rows of the kernel's scan results.
pub fn from_scan(found: Vec<nl80211::Bss>, connected: Option<&str>) -> Vec<Network> {
    let mut out: Vec<Network> = Vec::new();
    for b in found {
        let signal = b.dbm.map_or(0, nl80211::percent);
        let is_connected = b.associated || connected == Some(b.ssid.as_str());
        match out.iter_mut().find(|n| n.ssid == b.ssid) {
            Some(n) => {
                n.signal = n.signal.max(signal);
                n.connected |= is_connected;
                n.secure |= b.secure;
            }
            None => out.push(Network { ssid: b.ssid, signal, secure: b.secure, connected: is_connected, ..Default::default() }),
        }
    }
    for n in &mut out {
        n.security = if n.secure { Security::Psk } else { Security::Open };
        // The kernel cannot tell which networks netplan has; the one it is on it knows.
        n.known = n.connected;
    }
    sort(&mut out);
    out
}

/// The rows of a search by `nova-wifid`; the network the link is on now
/// counts as connected, whatever the search saw.
pub fn from_search(found: &[Found], connected: Option<&str>) -> Vec<Network> {
    let is_connected = |f: &Found| connected.map_or(f.connected, |c| c == f.ssid);
    let mut out: Vec<Network> = found
        .iter()
        .filter(|f| !f.ssid.is_empty() && (!f.away || is_connected(f)))
        .map(|f| {
            let connected = is_connected(f);
            Network { ssid: f.ssid.clone(), signal: f.signal, secure: f.security.secure(), connected, security: f.security, known: f.known || connected, saved: f.saved }
        })
        .collect();
    sort(&mut out);
    out
}

/// The networks the computer knows, from a search: those in range first.
pub fn known(found: &[Found]) -> Vec<KnownNetwork> {
    found.iter().filter(|f| f.known && !f.ssid.is_empty()).map(|f| KnownNetwork { ssid: f.ssid.clone(), saved: f.saved, nearby: !f.away }).collect()
}

fn sort(rows: &mut [Network]) {
    rows.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.signal.cmp(&a.signal)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_network_stays_visible_when_the_scan_misses_it() {
        let found = [
            Found { ssid: "Гость".into(), signal: 70, ..Default::default() },
            Found { ssid: "Дом".into(), known: true, away: true, ..Default::default() },
            Found { ssid: "Дача".into(), known: true, away: true, ..Default::default() },
        ];
        let rows = from_search(&found, Some("Дом"));
        assert_eq!(rows.iter().map(|row| row.ssid.as_str()).collect::<Vec<_>>(), ["Дом", "Гость"]);
        assert!(rows[0].connected);
    }

    #[test]
    fn one_row_per_network_the_connected_one_first() {
        let bss = |ssid: &str, dbm: f32, secure, associated| nl80211::Bss { ssid: ssid.into(), dbm: Some(dbm), secure, associated };
        let rows = from_scan(vec![bss("Гость", -80.0, false, false), bss("DemoNet", -40.0, true, false), bss("DemoNet", -37.0, true, true), bss("Дом", -50.0, true, false)], Some("DemoNet"));
        let names: Vec<&str> = rows.iter().map(|n| n.ssid.as_str()).collect();
        assert_eq!(names, ["DemoNet", "Дом", "Гость"]);
        assert_eq!((rows[0].signal, rows[0].connected, rows[2].secure), (88, true, false));
        assert_eq!((rows[0].known, rows[1].known, rows[1].security, rows[2].security), (true, false, Security::Psk, Security::Open));
    }

    #[test]
    fn a_search_tells_security_and_what_is_known() {
        let f = |ssid: &str, signal, security, known, connected| Found { ssid: ssid.into(), signal, security, known, saved: false, connected, away: false };
        let found = [f("Офис", 50, Security::Eap, false, false), f("DemoNet", 70, Security::Psk, true, true), f("", 90, Security::Open, false, false), f("Дом", 80, Security::Sae, false, false)];
        let rows = from_search(&found, Some("Дом"));
        let names: Vec<&str> = rows.iter().map(|n| n.ssid.as_str()).collect();
        assert_eq!(names, ["Дом", "DemoNet", "Офис"], "the link is on Дом now; a hidden network has no row");
        assert!(rows[0].connected && rows[0].known && !rows[1].connected && rows[1].known);
        assert_eq!((rows[2].security, rows[2].secure), (Security::Eap, true));
        let away = Found { ssid: "Дача".into(), known: true, saved: true, away: true, ..Default::default() };
        let with_away: Vec<Found> = found.iter().cloned().chain([away]).collect();
        assert_eq!(from_search(&with_away, None).len(), 3, "a network out of range has no row");
        let known: Vec<(String, bool, bool)> = known(&with_away).into_iter().map(|k| (k.ssid, k.saved, k.nearby)).collect();
        assert_eq!(known, [("DemoNet".into(), false, true), ("Дача".into(), true, false)]);
    }
}
