// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The access file `~/.config/nova/phone.json` — `{"listen": ["IP:47811", …], "reach": ["host:port", …]}`: phone access
//! is on when it names addresses to listen on. `nova-agentd` reads it when it starts (a change takes effect after its
//! restart); Settings writes `listen` with the addresses of this computer in the user's own networks
//! ([`nova_phone::scope::own`]), and switches access off by emptying it. `reach` is written by hand: where else the
//! phone finds this computer — the public end of a tunnel this computer keeps open (docs/phone/b2-public-reach.md).
//! Nothing listens there and nothing is trusted by it: a reach is one more hint of the pairing code, and Settings keeps
//! it through switching access off and on.
use nova_phone::{scope, transport::{PairingCode, DEFAULT_PORT, MAX_ENDPOINTS}};
use serde::{Deserialize, Serialize};
use std::{io, net::{IpAddr, SocketAddr}, path::{Path, PathBuf}};

/// What the user set: where the phone may reach this computer. `listen` empty or absent: phone access is off.
#[derive(Debug, Default, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    pub listen: Vec<SocketAddr>,
    /// `host:port` of a tunnel's public end, offered to the phone after the listened addresses; not listened on.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reach: Vec<String>,
}

impl Settings {
    pub fn on(&self) -> bool { !self.listen.is_empty() }

    /// The endpoints a pairing code carries: the listened addresses, then the reaches, each once, as many as a code
    /// holds — a reach keeps its place before a surplus listened address. A reach a code cannot carry is left out.
    pub fn endpoints(&self) -> Vec<String> {
        if !self.on() { return Vec::new(); }
        let carried = |e: &String| PairingCode { offer: vec![0], endpoints: vec![e.clone()] }.to_text().is_ok();
        let mut reach: Vec<String> = Vec::new();
        for e in self.reach.iter().filter(|e| carried(e)) {
            if !reach.contains(e) { reach.push(e.clone()); }
        }
        reach.truncate(MAX_ENDPOINTS - 1);
        let mut out: Vec<String> = Vec::new();
        for a in self.listen.iter().map(|a| a.to_string()) {
            if !reach.contains(&a) && !out.contains(&a) { out.push(a); }
        }
        out.truncate(MAX_ENDPOINTS - reach.len());
        out.extend(reach);
        out
    }
}

/// `$XDG_CONFIG_HOME/nova/phone.json`.
pub fn path() -> PathBuf { nova_paths::xdg::nova_config("phone.json") }

/// The file at `path`; none, or a malformed one, is off (a malformed file is never a guess).
pub fn read(path: &Path) -> Settings {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            tracing::warn!("phone: {}: {e}; phone access off", path.display());
            Settings::default()
        }),
        Err(_) => Settings::default(),
    }
}

/// Switch access on at `listen` (written whole or not at all), keeping the file's reaches.
pub fn write(path: &Path, listen: Vec<SocketAddr>) -> io::Result<()> {
    if listen.is_empty() { return Err(io::Error::other("no address of the user's own networks")); }
    store(path, &Settings { listen, reach: read(path).reach })
}

/// Switch access off: nothing listened on any more. The file goes, unless it names reaches: they stay for the next on.
pub fn remove(path: &Path) -> io::Result<()> {
    let reach = read(path).reach;
    if !reach.is_empty() { return store(path, &Settings { listen: Vec::new(), reach }); }
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn store(path: &Path, settings: &Settings) -> io::Result<()> {
    let mut text = serde_json::to_vec_pretty(settings).map_err(io::Error::other)?;
    text.push(b'\n');
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)?; }
    nova_paths::file::write_atomic(path, &text)
}

/// Interfaces of containers and virtual machines on this computer (Docker, incus/LXD, libvirt, Podman, VirtualBox,
/// VMware): a bridge's address is private but no phone reaches it. Tailscale and Wi‑Fi/Ethernet are kept.
const GUESTS: [&str; 12] = ["docker", "br-", "veth", "virbr", "incusbr", "lxdbr", "lxcbr", "podman", "cni", "flannel", "vboxnet", "vmnet"];

/// The addresses to listen on: of `ips` (interface, address), those in the user's own networks and not of a guests'
/// bridge, each once, at the default port, in order, IPv4 first, at most as many as a pairing code holds.
pub fn listen_on<'a>(ips: impl IntoIterator<Item = (&'a str, IpAddr)>) -> Vec<SocketAddr> {
    let mut out: Vec<SocketAddr> = Vec::new();
    for (_, ip) in ips.into_iter().filter(|(name, ip)| scope::own(*ip) && !GUESTS.iter().any(|g| name.starts_with(g))) {
        let addr = SocketAddr::new(ip, DEFAULT_PORT);
        if !out.contains(&addr) { out.push(addr); }
    }
    out.sort_by_key(|a| a.is_ipv6());
    out.truncate(MAX_ENDPOINTS);
    out
}

/// This computer's interface addresses (`getifaddrs`) with their interface's name, up interfaces only. Blocking only
/// briefly; still, off a window's drawing thread.
pub fn interface_ips() -> io::Result<Vec<(String, IpAddr)>> {
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs fills `list` on success; it is freed below, and each node read only before that.
    if unsafe { libc::getifaddrs(&mut list) } != 0 { return Err(io::Error::last_os_error()); }
    let mut ips = Vec::new();
    let mut node = list;
    while !node.is_null() {
        // SAFETY: `node` is a live node of the list getifaddrs made.
        let ifa = unsafe { &*node };
        let up = ifa.ifa_flags & libc::IFF_UP as u32 != 0;
        if up && !ifa.ifa_addr.is_null() {
            // SAFETY: getifaddrs gives every node a NUL-terminated name.
            let name = unsafe { std::ffi::CStr::from_ptr(ifa.ifa_name) }.to_string_lossy().into_owned();
            // SAFETY: ifa_addr is non-null and its family tells which sockaddr it is.
            match i32::from(unsafe { (*ifa.ifa_addr).sa_family }) {
                libc::AF_INET => {
                    // SAFETY: an AF_INET address is a sockaddr_in.
                    let a = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in) };
                    ips.push((name, IpAddr::from(u32::from_be(a.sin_addr.s_addr).to_be_bytes())));
                }
                libc::AF_INET6 => {
                    // SAFETY: an AF_INET6 address is a sockaddr_in6.
                    let a = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in6) };
                    ips.push((name, IpAddr::from(a.sin6_addr.s6_addr)));
                }
                _ => {}
            }
        }
        node = ifa.ifa_next;
    }
    // SAFETY: the list getifaddrs made, freed once.
    unsafe { libc::freeifaddrs(list) };
    Ok(ips)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-phone-access-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn no_file_or_a_malformed_one_is_off_and_writing_round_trips() {
        let dir = scratch("file");
        let path = dir.join("nova/phone.json");
        assert!(!read(&path).on());
        let addrs = vec!["192.168.77.42:47811".parse().unwrap(), "[fd7a::1]:47811".parse().unwrap()];
        write(&path, addrs.clone()).unwrap();
        assert_eq!(read(&path).listen, addrs);
        assert!(write(&path, Vec::new()).is_err(), "an empty list is not «on»");
        std::fs::write(&path, b"{\"listen\": [\"not an address\"]}").unwrap();
        assert_eq!(read(&path), Settings::default(), "a malformed file is off, not a guess");
        remove(&path).unwrap();
        remove(&path).unwrap();
        assert!(!path.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reaches_follow_the_listened_addresses_and_survive_switching_access_off_and_on() {
        let dir = scratch("reach");
        let path = dir.join("nova/phone.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, br#"{"listen": ["192.168.77.42:47811"], "reach": ["phone.example.org:47811", "bad host:1", "phone.example.org:47811"]}"#).unwrap();
        let read_back = read(&path);
        assert_eq!(read_back.endpoints(), ["192.168.77.42:47811", "phone.example.org:47811"], "home first, a bad or repeated reach left out");
        remove(&path).unwrap();
        let off = read(&path);
        assert!(!off.on() && off.endpoints().is_empty(), "off offers nothing, the tunnel's end included");
        assert_eq!(off.reach.len(), 3, "the hand-written reaches stay for the next on");
        write(&path, vec!["192.0.2.40:47811".parse().unwrap()]).unwrap();
        assert_eq!(read(&path).endpoints(), ["192.0.2.40:47811", "phone.example.org:47811"]);
        let many = Settings { listen: (1..=6).map(|i| SocketAddr::from(([10, 0, 0, i], DEFAULT_PORT))).collect(), reach: vec!["r.example:1".into()] };
        assert_eq!(many.endpoints().len(), MAX_ENDPOINTS);
        assert_eq!(many.endpoints().last().unwrap(), "r.example:1", "a reach keeps its place before a surplus home address");
        std::fs::write(&path, br#"{"listen": ["192.168.77.42:47811"]}"#).unwrap();
        remove(&path).unwrap();
        assert!(!path.exists(), "no reaches: switching off removes the file as before");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_listened_address_written_twice_is_offered_once() {
        // The file is hand-editable (#2797): a repeat took a reach's place in the code.
        let a: SocketAddr = "192.168.77.42:47811".parse().unwrap();
        let s = Settings { listen: vec![a, a, a, a], reach: vec!["r.example:1".into()] };
        assert_eq!(s.endpoints(), ["192.168.77.42:47811", "r.example:1"]);
    }

    #[test]
    fn only_own_networks_are_listened_on_once_at_the_default_port() {
        let ips = [("lo", "127.0.0.1"), ("enp5s0", "192.168.77.42"), ("x", "8.8.8.8"), ("x", "0.0.0.0"), ("tailscale0", "fd7a::1"),
            ("tailscale0", "100.101.1.2"), ("enp5s0", "fe80::1"), ("wlan0", "192.168.77.42"), ("incusbr0", "10.0.3.1"),
            ("incusbr0", "fd42:edf3::1"), ("docker0", "172.17.0.1"), ("br-1a2b", "172.18.0.1")].map(|(n, s)| (n, s.parse::<IpAddr>().unwrap()));
        let got: Vec<String> = listen_on(ips).iter().map(|a| a.to_string()).collect();
        assert_eq!(got, ["192.168.77.42:47811", "100.101.1.2:47811", "[fd7a::1]:47811"], "IPv4 first; no guests' bridges");
        let many = (1..=6).map(|i| ("wlan0", IpAddr::from([10, 0, 0, i])));
        assert_eq!(listen_on(many).len(), MAX_ENDPOINTS, "no more than a pairing code holds");
    }

    #[test]
    fn the_interfaces_are_read() {
        assert!(interface_ips().unwrap().iter().any(|(name, ip)| name == "lo" && ip.is_loopback()), "lo is up on any Linux");
    }
}
