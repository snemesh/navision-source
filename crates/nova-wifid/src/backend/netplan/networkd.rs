// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether the link got its address on the new network: systemd-networkd
//! says, in its `Describe`, which network a wireless link is on and how far
//! its configuration is. A join waits on networkd's signals for that, with
//! a deadline, rather than asking over and over.

use serde_json::Value;
use std::{
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
use zbus::{
    blocking::{Connection, MessageIterator},
    message::Type,
    MatchRule,
};

const NETWORKD: &str = "org.freedesktop.network1";
const NETWORKD_PATH: &str = "/org/freedesktop/network1";
/// A link that shows the new network and an address this long after the
/// association has it, even if networkd was not seen taking the old
/// address down (both networks may hand out the same one).
const SETTLE: Duration = Duration::from_secs(3);

/// A wireless link, as networkd describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkState {
    pub ssid: Option<String>,
    /// It has an address and a route.
    pub routable: bool,
}

/// `iface` in networkd's `Describe`.
pub fn link_state(describe: &Value, iface: &str) -> Option<LinkState> {
    let link = describe["Interfaces"].as_array()?.iter().find(|l| l["Name"].as_str() == Some(iface))?;
    let state = link["IPv4AddressState"].as_str().or(link["OperationalState"].as_str()).unwrap_or("");
    let configured = !matches!(link["AdministrativeState"].as_str(), Some("configuring" | "pending"));
    Some(LinkState { ssid: link["SSID"].as_str().filter(|s| !s.is_empty()).map(str::to_owned), routable: state == "routable" && configured })
}

/// Where the wait is, given what networkd says now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settle {
    Done,
    /// Ask again when networkd signals, or at this moment at the latest.
    Wait(Instant),
}

/// The join is settled once the link is on `ssid` with an address, and
/// either networkd was seen reconfiguring it since the association
/// (`saw_down`) or [`SETTLE`] has passed since `connected`.
pub fn settle(now: Instant, state: Option<&LinkState>, ssid: &str, saw_down: bool, connected: Instant, deadline: Instant) -> Settle {
    let ours = state.is_some_and(|s| s.ssid.as_deref() == Some(ssid) && s.routable);
    let settled_at = connected + SETTLE;
    match ours {
        true if saw_down || now >= settled_at => Settle::Done,
        true => Settle::Wait(settled_at.min(deadline)),
        false => Settle::Wait(deadline),
    }
}

pub struct Networkd {
    conn: Connection,
}

impl Networkd {
    pub fn new(conn: Connection) -> Self {
        Self { conn }
    }

    fn describe(&self) -> Option<Value> {
        let reply = self.conn.call_method(Some(NETWORKD), NETWORKD_PATH, Some("org.freedesktop.network1.Manager"), "Describe", &()).ok()?;
        let json: String = reply.body().deserialize().ok()?;
        serde_json::from_str(&json).ok()
    }

    pub fn link(&self, iface: &str) -> Option<LinkState> {
        link_state(&self.describe()?, iface)
    }

    /// A tick on every networkd signal, from a thread of its own: started
    /// before the network is selected, so no change is missed.
    pub fn signals(&self) -> Option<Receiver<()>> {
        let rule = MatchRule::builder().msg_type(Type::Signal).path_namespace(NETWORKD_PATH).ok()?.build();
        let messages = MessageIterator::for_match_rule(rule, &self.conn, Some(64)).map_err(|err| tracing::warn!(%err, "cannot follow networkd")).ok()?;
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("networkd".into())
            .spawn(move || {
                for m in messages {
                    if m.is_err() || tx.send(()).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(rx)
    }

    /// Waits until `iface` is on `ssid` with an address, or `deadline`.
    pub fn wait_routable(&self, signals: Option<&Receiver<()>>, iface: &str, ssid: &str, connected: Instant, deadline: Instant) -> bool {
        let mut saw_down = false;
        loop {
            let state = self.link(iface);
            saw_down |= state.as_ref().is_some_and(|s| !s.routable);
            let now = Instant::now();
            let until = match settle(now, state.as_ref(), ssid, saw_down, connected, deadline) {
                Settle::Done => return true,
                Settle::Wait(until) => until,
            };
            if now >= deadline {
                return false;
            }
            let left = until.saturating_duration_since(now).max(Duration::from_millis(10));
            match signals {
                Some(rx) => {
                    let _ = rx.recv_timeout(left);
                    // A burst of signals is one change.
                    while rx.try_recv().is_ok() {}
                }
                None => std::thread::sleep(left),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_link_tells_its_network_and_address() {
        let d = json!({ "Interfaces": [
            { "Name": "lo", "OperationalState": "carrier" },
            { "Name": "wlp8s0", "Type": "wlan", "OperationalState": "routable", "IPv4AddressState": "routable", "AdministrativeState": "configured", "SSID": "DemoNet" },
        ]});
        assert_eq!(link_state(&d, "wlp8s0"), Some(LinkState { ssid: Some("DemoNet".into()), routable: true }));
        assert_eq!(link_state(&d, "wlan9"), None);
        let busy = json!({ "Interfaces": [{ "Name": "wlp8s0", "OperationalState": "routable", "AdministrativeState": "configuring", "SSID": "Дом" }] });
        assert!(!link_state(&busy, "wlp8s0").unwrap().routable, "still configuring: the old address may linger");
        let v6 = json!({ "Interfaces": [{ "Name": "wlp8s0", "OperationalState": "routable", "IPv4AddressState": "degraded", "SSID": "Дом" }] });
        assert!(!link_state(&v6, "wlp8s0").unwrap().routable, "an IPv6 route alone is not a DHCP lease");
    }

    #[test]
    fn the_join_settles_on_the_new_network_with_an_address() {
        let t0 = Instant::now();
        let deadline = t0 + Duration::from_secs(20);
        let on = |ssid: &str, routable| LinkState { ssid: Some(ssid.into()), routable };
        assert_eq!(settle(t0, Some(&on("DemoNet", true)), "Дом", false, t0, deadline), Settle::Wait(deadline), "still the old network");
        assert_eq!(settle(t0, Some(&on("Дом", false)), "Дом", false, t0, deadline), Settle::Wait(deadline));
        assert_eq!(settle(t0, Some(&on("Дом", true)), "Дом", true, t0, deadline), Settle::Done, "seen reconfiguring, then routable");
        assert_eq!(settle(t0, Some(&on("Дом", true)), "Дом", false, t0, deadline), Settle::Wait(t0 + SETTLE), "routable at once: give it a moment");
        assert_eq!(settle(t0 + SETTLE, Some(&on("Дом", true)), "Дом", false, t0, deadline), Settle::Done);
        assert_eq!(settle(t0, None, "Дом", false, t0, deadline), Settle::Wait(deadline));
    }
}
