// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which addresses phone access may listen on and accept from (the relay in `nova-phoned`, the addresses Settings
//! writes): 127.0.0.1 and the
//! user's own networks — private IPv4 (RFC 1918), the shared range tailnets use
//! (100.64/10, RFC 6598) and IPv6 unique-local (fc00::/7). Never an unspecified
//! address (it would include every public interface), never a public peer.
//! Being reachable is not trust: the phone checks the computer by the
//! declaration's SPKI, the owner checks the phone by its registration.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

/// May the relay listen on this address?
pub fn listen(addr: &SocketAddr) -> bool {
    match addr.ip() {
        IpAddr::V4(ip) => ip == Ipv4Addr::LOCALHOST || own_v4(ip),
        IpAddr::V6(ip) => own_v6(ip.segments()[0]),
    }
}

/// May a connection from this peer be carried? Loopback only from 127.0.0.1
/// itself; otherwise the same networks as [`listen`]. An IPv4 peer mapped into
/// IPv6 is judged as IPv4.
pub fn peer(addr: &SocketAddr) -> bool {
    match addr.ip() {
        IpAddr::V4(ip) => ip == Ipv4Addr::LOCALHOST || own_v4(ip),
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(v4) => v4 == Ipv4Addr::LOCALHOST || own_v4(v4),
            None => own_v6(ip.segments()[0]),
        },
    }
}

/// An address of the user's own networks, which a phone in them may reach: what Settings offers to listen on
/// (never loopback: a phone cannot reach it).
pub fn own(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => own_v4(ip),
        IpAddr::V6(ip) => own_v6(ip.segments()[0]),
    }
}

fn own_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_private() || (a == 100 && (64..128).contains(&b))
}

/// fc00::/7 by its first segment.
fn own_v6(first: u16) -> bool {
    first & 0xfe00 == 0xfc00
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> SocketAddr {
        s.parse().unwrap()
    }

    #[test]
    fn listens_on_loopback_and_own_networks_only() {
        for ok in ["127.0.0.1:47811", "192.168.77.42:47811", "10.1.2.3:1", "172.16.0.1:1", "172.31.255.1:1",
                   "100.64.0.1:1", "100.127.255.254:1", "[fd7a:115c:a1e0::1]:1", "[fc00::1]:1"] {
            assert!(listen(&a(ok)), "{ok}");
        }
        for no in ["0.0.0.0:1", "[::]:1", "127.0.0.2:1", "[::1]:1", "8.8.8.8:1", "172.32.0.1:1", "100.128.0.1:1",
                   "100.63.255.255:1", "169.254.1.1:1", "[fe80::1]:1", "[2001:db8::1]:1", "[::ffff:192.168.77.1]:1"] {
            assert!(!listen(&a(no)), "{no}");
        }
    }

    #[test]
    fn own_networks_are_not_loopback_or_public() {
        for ok in ["192.168.77.42", "10.0.0.1", "100.100.1.1", "fd7a:115c::1"] { assert!(own(ok.parse().unwrap()), "{ok}"); }
        for no in ["127.0.0.1", "0.0.0.0", "8.8.8.8", "::1", "fe80::1", "2001:db8::1"] { assert!(!own(no.parse().unwrap()), "{no}"); }
    }

    #[test]
    fn carries_peers_of_own_networks_only() {
        for ok in ["127.0.0.1:5", "192.168.1.20:5", "100.100.1.1:5", "[fd7a:115c:a1e0::2]:5", "[::ffff:10.0.0.2]:5"] {
            assert!(peer(&a(ok)), "{ok}");
        }
        for no in ["1.1.1.1:5", "[2a00::1]:5", "[::ffff:8.8.8.8]:5", "169.254.0.9:5", "[fe80::2]:5", "0.0.0.0:5"] {
            assert!(!peer(&a(no)), "{no}");
        }
    }
}
