// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What wpa_supplicant's control interface answers, read: `SCAN_RESULTS`,
//! `LIST_NETWORKS` and `STATUS`, with SSIDs in its printf escaping.

use nova_wifi::{Found, Security};

/// One access point of `SCAN_RESULTS`.
#[derive(Debug, Clone, PartialEq)]
pub struct Bss {
    pub ssid: String,
    pub dbm: i32,
    pub security: Security,
}

/// One network wpa_supplicant knows (`LIST_NETWORKS`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    pub id: u32,
    pub ssid: String,
    pub current: bool,
    pub disabled: bool,
}

/// Where wpa_supplicant is (`STATUS`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    /// `COMPLETED` once associated.
    pub state: String,
    pub ssid: Option<String>,
    /// The network it is on, by id.
    pub id: Option<u32>,
}

impl Status {
    pub fn completed(&self) -> bool {
        self.state == "COMPLETED"
    }
}

/// An SSID as wpa_supplicant writes it (`printf_encode`): `\\`, `\"`, `\e`,
/// `\n`, `\r`, `\t` and `\xNN` for every other byte outside printable ASCII.
/// Names that are not UTF-8 keep what they can.
pub fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'\\' || i + 1 == b.len() {
            out.push(b[i]);
            i += 1;
            continue;
        }
        let hex = |at: usize| b.get(at).and_then(|c| (*c as char).to_digit(16));
        match b[i + 1] {
            b'x' => match (hex(i + 2), hex(i + 3)) {
                (Some(h), Some(l)) => {
                    out.push((h * 16 + l) as u8);
                    i += 4;
                    continue;
                }
                _ => out.push(b'x'),
            },
            b'e' => out.push(0x1b),
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            other => out.push(other),
        }
        i += 2;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What the flags of an access point say of its security:
/// `[WPA2-PSK-CCMP][ESS]`, `[RSN-SAE-CCMP]`, `[WPA2-EAP-CCMP]`, `[WEP]`.
pub fn security(flags: &str) -> Security {
    let tokens: Vec<&str> = flags.split(['[', ']']).filter(|t| !t.is_empty()).collect();
    let any = |what: &str| tokens.iter().any(|t| t.contains(what));
    let secured = tokens.iter().any(|t| t.starts_with("WPA") || t.starts_with("RSN") || t.starts_with("OSEN") || t.starts_with("OWE"));
    if any("EAP") {
        Security::Eap
    } else if secured && any("PSK") {
        Security::Psk
    } else if secured && any("SAE") {
        Security::Sae
    } else if any("WEP") {
        Security::Wep
    } else if secured {
        Security::Other
    } else {
        Security::Open
    }
}

/// `SCAN_RESULTS`: a header, then `bssid\tfrequency\tsignal\tflags\tssid`.
/// Hidden networks (no name) are left out.
pub fn scan_results(text: &str) -> Vec<Bss> {
    text.lines()
        .skip_while(|l| l.starts_with("bssid"))
        .filter_map(|line| {
            let mut f = line.splitn(5, '\t');
            let (_bssid, _freq, dbm, flags, ssid) = (f.next()?, f.next()?, f.next()?, f.next()?, f.next().unwrap_or(""));
            let ssid = unescape(ssid);
            if ssid.is_empty() || ssid.bytes().all(|b| b == 0) {
                return None;
            }
            Some(Bss { ssid, dbm: dbm.trim().parse().ok()?, security: security(flags) })
        })
        .collect()
}

/// `LIST_NETWORKS`: a header, then `id\tssid\tbssid\tflags`.
pub fn list_networks(text: &str) -> Vec<Known> {
    text.lines()
        .skip_while(|l| l.starts_with("network id"))
        .filter_map(|line| {
            let mut f = line.splitn(4, '\t');
            let id = f.next()?.trim().parse().ok()?;
            let ssid = unescape(f.next()?);
            let flags = f.nth(1).unwrap_or("");
            Some(Known { id, ssid, current: flags.contains("[CURRENT]"), disabled: flags.contains("[DISABLED]") })
        })
        .collect()
}

/// The network the computer is on, by id and name: `STATUS` once
/// associated, else the network `LIST_NETWORKS` marks `[CURRENT]` — after a
/// search wpa_supplicant may be moving to another access point of the same
/// network for a few seconds, and `STATUS` names none meanwhile.
pub fn on<'a>(known: &'a [Known], status: &'a Status) -> Option<(u32, &'a str)> {
    let completed = status.completed().then(|| status.id.zip(status.ssid.as_deref())).flatten();
    completed.or_else(|| known.iter().find(|k| k.current).map(|k| (k.id, k.ssid.as_str())))
}

/// `STATUS`: `key=value` lines.
pub fn status(text: &str) -> Status {
    let mut s = Status::default();
    for line in text.lines() {
        match line.split_once('=') {
            Some(("wpa_state", v)) => s.state = v.to_owned(),
            Some(("ssid", v)) => s.ssid = Some(unescape(v)),
            Some(("id", v)) => s.id = v.parse().ok(),
            _ => {}
        }
    }
    s
}

/// A signal in dBm as a strength from 0 to 100, as `nova-sysd` reads it.
pub fn percent(dbm: i32) -> u8 {
    ((dbm as f32 + 90.0) * 100.0 / 60.0).round().clamp(0.0, 100.0) as u8
}

/// One network per name, the strongest access point's signal, the
/// connected one first, then by signal.
pub fn found(bss: &[Bss], known: &[Known], saved: &[String], status: &Status) -> Vec<Found> {
    let connected = on(known, status).map(|(_, ssid)| ssid);
    let mut strongest: Vec<&Bss> = Vec::new();
    for b in bss {
        match strongest.iter_mut().find(|best| best.ssid == b.ssid) {
            // Compare dBm before converting to display percentages, and break ties as Join does.
            Some(best) if b.dbm >= best.dbm => *best = b,
            Some(_) => {}
            None => strongest.push(b),
        }
    }
    let mut out: Vec<Found> = strongest.into_iter().map(|b| Found {
        ssid: b.ssid.clone(),
        signal: percent(b.dbm),
        security: b.security,
        known: known.iter().any(|k| k.ssid == b.ssid),
        saved: saved.contains(&b.ssid),
        connected: connected == Some(b.ssid.as_str()),
        away: false,
    }).collect();
    out.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.signal.cmp(&a.signal)));
    // The networks it knows that the search did not see, after those it did.
    for k in known {
        if !k.ssid.is_empty() && out.iter().all(|f| f.ssid != k.ssid) {
            out.push(Found { ssid: k.ssid.clone(), known: true, saved: saved.contains(&k.ssid), away: true, ..Default::default() });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssids_come_back_from_printf_escaping() {
        assert_eq!(unescape(r"\xd0\x94\xd0\xbe\xd0\xbc-5G"), "Дом-5G");
        assert_eq!(unescape(r#"Say \"hi\" \\ there"#), r#"Say "hi" \ there"#);
        assert_eq!(unescape(r"tab\there"), "tab\there");
        assert_eq!(unescape(r"broken\x4"), r"brokenx4", "a cut escape keeps what it can");
        assert_eq!(unescape("plain"), "plain");
        assert_eq!(unescape("end\\"), "end\\");
    }

    #[test]
    fn flags_tell_the_security() {
        assert_eq!(security("[WPA2-PSK-CCMP][ESS]"), Security::Psk);
        assert_eq!(security("[WPA2-PSK+SAE-CCMP][ESS]"), Security::Psk, "WPA3 transition takes a password like WPA2");
        assert_eq!(security("[RSN-SAE-CCMP][ESS]"), Security::Sae);
        assert_eq!(security("[WPA2-EAP-CCMP][ESS]"), Security::Eap);
        assert_eq!(security("[WEP][ESS]"), Security::Wep);
        assert_eq!(security("[ESS]"), Security::Open);
        assert_eq!(security(""), Security::Open);
        assert_eq!(security("[RSN-OWE-CCMP][ESS]"), Security::Other);
        assert_eq!(security("[WPA-PSK-TKIP][WPA2-PSK-CCMP][WPS][ESS]"), Security::Psk);
    }

    #[test]
    fn scan_results_one_row_per_name_connected_first() {
        let text = "bssid / frequency / signal level / flags / ssid\n\
            aa:aa:aa:aa:aa:01\t5180\t-40\t[WPA2-PSK-CCMP][ESS]\tDemoNet\n\
            aa:aa:aa:aa:aa:02\t2412\t-70\t[WPA2-PSK-CCMP][ESS]\tDemoNet\n\
            aa:aa:aa:aa:aa:03\t2437\t-55\t[ESS]\t\\xd0\\x9a\\xd0\\xb0\\xd1\\x84\\xd0\\xb5\n\
            aa:aa:aa:aa:aa:04\t2462\t-30\t[WPA2-EAP-CCMP][ESS]\tOffice\n\
            aa:aa:aa:aa:aa:05\t2462\t-20\t[WPA2-PSK-CCMP][ESS]\t\n";
        let bss = scan_results(text);
        assert_eq!(bss.len(), 4, "the hidden one is left out: {bss:?}");
        let known = list_networks("network id / ssid / bssid / flags\n0\tDemoNet\tany\t[CURRENT]\n1\tOld\tany\t[DISABLED]\n");
        assert_eq!(known[0], Known { id: 0, ssid: "DemoNet".into(), current: true, disabled: false });
        assert!(known[1].disabled);
        let st = status("bssid=aa:aa:aa:aa:aa:01\nfreq=5180\nssid=DemoNet\nid=0\nmode=station\nwpa_state=COMPLETED\nip_address=192.0.2.88\n");
        assert_eq!((st.completed(), st.id, st.ssid.as_deref()), (true, Some(0), Some("DemoNet")));
        let rows = found(&bss, &known, &["Кафе".to_string()], &st);
        let names: Vec<&str> = rows.iter().map(|f| f.ssid.as_str()).collect();
        assert_eq!(names, ["DemoNet", "Office", "Кафе", "Old"], "a known network out of range comes last");
        assert_eq!((rows[0].signal, rows[0].known, rows[0].connected), (83, true, true));
        assert_eq!((rows[2].security, rows[2].saved, rows[2].known), (Security::Open, true, false));
        assert_eq!(rows[1].security, Security::Eap);
    }

    #[test]
    fn nothing_is_connected_before_association_completes() {
        let st = status("wpa_state=SCANNING\nssid=DemoNet\n");
        let rows = found(&[Bss { ssid: "DemoNet".into(), dbm: -50, security: Security::Psk }], &[], &[], &st);
        assert!(!rows[0].connected);
        assert_eq!(status("").id, None);
    }

    #[test]
    fn security_comes_from_the_strongest_access_point_when_displayed_signals_tie() {
        let bss = [
            Bss { ssid: "Дом".into(), dbm: -30, security: Security::Open },
            Bss { ssid: "Дом".into(), dbm: -25, security: Security::Psk },
        ];
        let rows = found(&bss, &[], &[], &Status::default());
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].signal, rows[0].security), (100, Security::Psk));
    }

    #[test]
    fn known_networks_out_of_range_come_last_and_away() {
        let known = list_networks("network id / ssid / bssid / flags\n0\tDemoNet\tany\t[CURRENT]\n1\tДача\tany\t\n");
        let bss = [Bss { ssid: "DemoNet".into(), dbm: -40, security: Security::Sae }, Bss { ssid: "Кафе".into(), dbm: -60, security: Security::Open }];
        let rows = found(&bss, &known, &["Дача".to_string()], &Status::default());
        let names: Vec<(&str, bool)> = rows.iter().map(|f| (f.ssid.as_str(), f.away)).collect();
        assert_eq!(names, [("DemoNet", false), ("Кафе", false), ("Дача", true)]);
        assert!(rows[2].known && rows[2].saved && rows[2].signal == 0);
    }

    #[test]
    fn moving_to_another_access_point_still_counts_as_on_the_network() {
        // What STATUS said right after a search on this server, mid-roam.
        let st = status("wpa_state=AUTHENTICATING\naddress=02:fa:ce:00:00:04\n");
        let known = list_networks("network id / ssid / bssid / flags\n0\tDemoNet\tany\t[CURRENT]\n");
        assert_eq!(on(&known, &st), Some((0, "DemoNet")));
        let rows = found(&[Bss { ssid: "DemoNet".into(), dbm: -40, security: Security::Sae }], &known, &[], &st);
        assert!(rows[0].connected);
        assert_eq!(on(&[], &st), None, "nothing marked current: on no network");
    }
}
