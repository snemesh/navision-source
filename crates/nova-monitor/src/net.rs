// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The network: the machine's own adapters (`/sys/class/net/*/device`),
//! bytes a second each way (`/proc/net/dev` between two samples), which
//! one the default route takes (`/proc/net/route`) and its IPv4 address.

use crate::fs::Root;
use std::{collections::HashMap, time::Instant};

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub name: String,
    pub wireless: bool,
    pub up: bool,
    /// The default route goes through it.
    pub main: bool,
    pub address: Option<String>,
    /// Bytes a second since the last sample.
    pub down: f64,
    pub up_rate: f64,
    /// Since boot.
    pub received: u64,
    pub sent: u64,
    pub dropped: u64,
    /// Mbit/s the link was negotiated at (wired); `None` when the driver
    /// does not say (Wi‑Fi, a cable out).
    pub speed: Option<u32>,
}

#[derive(Debug, Default)]
pub struct Net {
    last: HashMap<String, (u64, u64, Instant)>,
}

/// `/proc/net/dev`: name → (received, received dropped, sent).
pub fn parse_dev(text: &str) -> HashMap<String, (u64, u64, u64)> {
    text.lines()
        .filter_map(|l| {
            let (name, rest) = l.split_once(':')?;
            let w: Vec<u64> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            Some((name.trim().to_string(), (*w.first()?, *w.get(3)?, *w.get(8)?)))
        })
        .collect()
}

/// The interface of the default route (destination 0.0.0.0).
pub fn default_route(text: &str) -> Option<String> {
    text.lines().skip(1).find_map(|l| {
        let w: Vec<&str> = l.split_whitespace().collect();
        (w.get(1) == Some(&"00000000")).then(|| w[0].to_string())
    })
}

/// The interface's IPv4 address on this machine (`getifaddrs`).
fn ipv4(name: &str) -> Option<String> {
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // Safety: getifaddrs fills the list, freed below; every node is read
    // while it lives.
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return None;
    }
    let mut found = None;
    let mut node = list;
    while !node.is_null() {
        let ifa = unsafe { &*node };
        node = ifa.ifa_next;
        if ifa.ifa_addr.is_null() || unsafe { (*ifa.ifa_addr).sa_family } as i32 != libc::AF_INET {
            continue;
        }
        let ifname = unsafe { std::ffi::CStr::from_ptr(ifa.ifa_name) };
        if ifname.to_bytes() != name.as_bytes() {
            continue;
        }
        let sin = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in) };
        found = Some(std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr)).to_string());
        break;
    }
    unsafe { libc::freeifaddrs(list) };
    found
}

impl Net {
    pub fn sample(&mut self, root: &Root, at: Instant) -> Vec<Link> {
        let dev = root.text("proc/net/dev").map(|t| parse_dev(&t)).unwrap_or_default();
        let main = root.text("proc/net/route").and_then(|t| default_route(&t));
        let mut links: Vec<Link> = root
            .names("sys/class/net")
            .into_iter()
            // The machine's own adapters have a device; lo, bridges, veth and tunnels do not.
            .filter(|n| root.path(&format!("sys/class/net/{n}/device")).exists())
            .map(|name| {
                let (rx, dropped, tx) = dev.get(&name).copied().unwrap_or_default();
                let (mut down, mut up_rate) = (0.0, 0.0);
                if let Some((prx, ptx, pat)) = self.last.insert(name.clone(), (rx, tx, at)) {
                    let secs = at.duration_since(pat).as_secs_f64();
                    if secs > 0.05 {
                        down = rx.saturating_sub(prx) as f64 / secs;
                        up_rate = tx.saturating_sub(ptx) as f64 / secs;
                    }
                }
                let up = root.line(&format!("sys/class/net/{name}/operstate")).as_deref() == Some("up");
                Link {
                    wireless: root.path(&format!("sys/class/net/{name}/wireless")).exists(),
                    main: main.as_deref() == Some(name.as_str()),
                    address: if up { ipv4(&name) } else { None },
                    speed: root.number::<i64>(&format!("sys/class/net/{name}/speed")).filter(|s| *s > 0).map(|s| s as u32),
                    name,
                    up,
                    down,
                    up_rate,
                    received: rx,
                    sent: tx,
                    dropped,
                }
            })
            .collect();
        // The one the traffic takes first, then those that are up.
        links.sort_by_key(|l| (!l.main, !l.up));
        links
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::fake::Fake;
    use std::time::Duration;

    const DEV: &str = "Inter-|   Receive                                                |  Transmit\n face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n    lo: 462919133 1 0 0 0 0 0 0 462919133 1 0 0 0 0 0 0\nwlp8s0: 32867017617 2 0 73340 0 0 0 0 3350590187 3 0 15 0 0 0 0\n";

    #[test]
    fn dev_and_route() {
        let d = parse_dev(DEV);
        assert_eq!(d["wlp8s0"], (32867017617, 73340, 3350590187));
        assert_eq!(default_route("Iface\tDestination\tGateway\nwlp8s0\t0000A8C0\t00000000\nwlp8s0\t00000000\t0100A8C0\n").as_deref(), Some("wlp8s0"));
    }

    #[test]
    fn only_adapters_with_a_device_and_rates_between_samples() {
        let f = Fake::new("net");
        f.file("proc/net/dev", DEV)
            .file("proc/net/route", "Iface\tDestination\nwlp8s0\t00000000\n")
            .file("sys/class/net/lo/operstate", "unknown\n")
            .file("sys/class/net/wlp8s0/device/x", "")
            .file("sys/class/net/wlp8s0/wireless/x", "")
            .file("sys/class/net/wlp8s0/operstate", "up\n")
            .file("sys/class/net/eno1/device/x", "")
            .file("sys/class/net/eno1/operstate", "down\n")
            .file("sys/class/net/eno1/speed", "-1\n");
        let root = f.root();
        let mut net = Net::default();
        let t0 = Instant::now();
        let first = net.sample(&root, t0);
        let names: Vec<&str> = first.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["wlp8s0", "eno1"], "the default route's adapter first; no lo");
        assert!(first[0].wireless && first[0].main && !first[1].up);
        assert_eq!(first[1].speed, None, "-1: the cable is out");
        f.file("proc/net/dev", &DEV.replace("32867017617", "32869017617"));
        let second = net.sample(&root, t0 + Duration::from_secs(2));
        assert!((second[0].down - 1_000_000.0).abs() < 1.0);
    }
}
