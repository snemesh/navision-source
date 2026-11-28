// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The country of the radio. Without one the kernel's is the "world"
//! domain whenever the link drops, where 6 GHz (and part of 5 GHz) cannot
//! be used: after a search wpa_supplicant tries to move to such an access
//! point of the same network, fails and falls back, and the link is gone
//! for seconds. The country comes from the system's time zone
//! (`/etc/localtime` → `zone.tab`), not from the access point: a router may
//! tell the wrong one (the one on this server says Germany in Slovakia).
//! wpa_supplicant gets it at once (`SET country`), and NovaOS's netplan file
//! keeps it (`regulatory-domain`) for the next start. A time zone with no
//! country (UTC) sets nothing; a country set elsewhere (another netplan
//! file) is left alone.

use super::{file, NetplanWpa};
use crate::wpa::Ctrl;
use std::path::Path;

const LOCALTIME: &str = "/etc/localtime";
const ZONE_TAB: &str = "/usr/share/zoneinfo/zone.tab";

/// A country code as wpa_supplicant and netplan take it: two capital letters.
fn code(s: &str) -> Option<String> {
    let s = s.trim();
    (s.len() == 2 && s.bytes().all(|b| b.is_ascii_uppercase())).then(|| s.to_owned())
}

/// wpa_supplicant's `GET country`: a set country, or `None` ("00", unset, an error).
pub fn set_country(reply: &str) -> Option<String> {
    code(reply)
}

/// The time zone `/etc/localtime` links to ("Europe/Bratislava").
fn zone_of(link: &Path) -> Option<String> {
    let target = std::fs::read_link(link).ok()?;
    let text = target.to_str()?;
    text.split_once("zoneinfo/").map(|(_, zone)| zone.to_owned())
}

/// The country of `zone` in `zone.tab` (`SK\t+4809+01707\tEurope/Bratislava`).
pub fn country_of(zone: &str, tab: &str) -> Option<String> {
    tab.lines().filter(|l| !l.starts_with('#')).find_map(|l| {
        let mut cols = l.split('\t');
        let cc = cols.next()?;
        (cols.nth(1)? == zone).then(|| code(cc)).flatten()
    })
}

/// The country of the system's time zone, if it has one.
fn system_country() -> Option<String> {
    let zone = zone_of(Path::new(LOCALTIME))?;
    country_of(&zone, &std::fs::read_to_string(ZONE_TAB).ok()?)
}

impl NetplanWpa {
    /// Gives the radio the system's country, now and in NovaOS's netplan
    /// file, unless another netplan file chose one; quiet when anything is
    /// missing.
    pub(super) fn learn_country(&self, iface: &str, ctrl: &Ctrl) {
        let Some(country) = system_country() else { return };
        let dir = &self.paths.netplan_dir;
        if file::regulatory_elsewhere(dir) {
            return;
        }
        if ctrl.request("GET country").ok().as_deref().and_then(set_country).as_deref() != Some(country.as_str()) {
            if let Err(err) = ctrl.ok(&format!("SET country {country}")) {
                return tracing::warn!(%err, %country, "wpa_supplicant took no country");
            }
            tracing::info!(%country, "the radio's country, from the time zone");
        }
        match file::File::read(dir) {
            Ok(mut f) if f.regulatory(iface) != Some(country.as_str()) => {
                f.set_regulatory(iface, &country);
                match self.save(&f) {
                    Ok(()) => tracing::info!(%country, "the radio's country is saved in netplan"),
                    Err(fail) => tracing::warn!(err = %fail.message, "the country is not saved"),
                }
            }
            Ok(_) => {}
            Err(err) => tracing::warn!(%err, "the country is not saved"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_country_is_two_capital_letters() {
        assert_eq!(set_country("DE\n"), Some("DE".into()));
        assert_eq!(set_country("00\n"), None, "the world domain is no country");
        assert_eq!(set_country("FAIL\n"), None);
    }

    #[test]
    fn the_time_zone_tells_the_country() {
        let tab = "# comment\nDE\t+5230+01322\tEurope/Berlin\tmost of Germany\nSK\t+4809+01707\tEurope/Bratislava\n";
        assert_eq!(country_of("Europe/Bratislava", tab), Some("SK".into()));
        assert_eq!(country_of("Europe/Berlin", tab), Some("DE".into()));
        assert_eq!(country_of("Etc/UTC", tab), None, "UTC is no country");
        assert_eq!(country_of("Europe/Brat", tab), None);
    }
}
