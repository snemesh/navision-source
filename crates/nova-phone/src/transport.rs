// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The connection a phone opens to its computer, as both ends must agree on it (b2-pairing-transport.md, plan R2/R3):
//! TLS 1.3 only, a full handshake, no resumption, no early data, this ALPN, the RFC 9266 exporter as the channel of
//! every intent. The computer is authenticated by the SHA-256 of its certificate's SubjectPublicKeyInfo, which must
//! equal `TransportDeclaration::transport` — never by a CA, a name or the address. The key is ECDSA P-256 (Apple's
//! TLS stack verifies it; Ed25519 server certificates it does not). Frames: a 4-byte big-endian length, then the body.

/// ALPN of the first released profile. A peer offering anything else is refused in the handshake.
pub const ALPN: &[u8] = b"navision-connect/1";
/// RFC 9266 `tls-exporter` label; context empty, 32 bytes.
pub const EXPORTER_LABEL: &[u8] = b"EXPORTER-Channel-Binding";
pub const EXPORTER_LEN: usize = 32;
/// Default TCP port of the computer's listener; the pairing QR carries the actual endpoints.
pub const DEFAULT_PORT: u16 = 47811;

/// What the pairing QR carries: the encoded `trust::Offer` (signed facts: root key, declaration digest, one-use id,
/// expiry) and where the computer may be reached. The endpoints are hints, not trust — a wrong or forged one leads
/// only to a peer that cannot show the declared SPKI. The text form is
/// `navision-connect:pair/1?o=<offer, lowercase hex>&e=<host:port>[&e=<host:port>…]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairingCode { pub offer: Vec<u8>, pub endpoints: Vec<String> }

const SCHEME: &str = "navision-connect:pair/1?";
/// Bounds of the QR text: an offer is ~150 bytes; four endpoints cover LAN v4, v6 and a tailnet name.
pub const MAX_OFFER: usize = 512;
pub const MAX_ENDPOINTS: usize = 4;
pub const MAX_ENDPOINT: usize = 255;

impl PairingCode {
    pub fn to_text(&self) -> Result<String, &'static str> {
        self.check()?;
        let mut text = String::from(SCHEME);
        text.push_str("o=");
        for b in &self.offer { text.push_str(&format!("{b:02x}")); }
        for e in &self.endpoints { text.push_str("&e="); text.push_str(e); }
        Ok(text)
    }

    /// Strict parse: the exact scheme, one `o` first, then only `e`; anything else is refused.
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        let rest = text.strip_prefix(SCHEME).ok_or("not a Navision Connect pairing code")?;
        let mut parts = rest.split('&');
        let hex = parts.next().and_then(|p| p.strip_prefix("o=")).ok_or("offer first")?;
        if hex.len() % 2 != 0 || hex.len() > 2 * MAX_OFFER { return Err("offer length"); }
        let digit = |c: u8| match c { b'0'..=b'9' => Some(c - b'0'), b'a'..=b'f' => Some(c - b'a' + 10), _ => None };
        let offer = hex.as_bytes().chunks(2).map(|p| Some(digit(p[0])? << 4 | digit(p[1])?)).collect::<Option<Vec<u8>>>().ok_or("offer hex")?;
        let endpoints = parts.map(|p| p.strip_prefix("e=").map(String::from).ok_or("unknown field")).collect::<Result<Vec<_>, _>>()?;
        let code = Self { offer, endpoints };
        code.check()?;
        Ok(code)
    }

    fn check(&self) -> Result<(), &'static str> {
        if self.offer.is_empty() || self.offer.len() > MAX_OFFER { return Err("offer length"); }
        if self.endpoints.is_empty() || self.endpoints.len() > MAX_ENDPOINTS { return Err("endpoint count"); }
        for e in &self.endpoints {
            let (host, port) = e.rsplit_once(':').ok_or("endpoint port")?;
            let port_ok = !port.is_empty() && port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|p| p > 0);
            let host_ok = !host.is_empty() && e.len() <= MAX_ENDPOINT
                && host.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.[]:".contains(&b));
            if !port_ok || !host_ok { return Err("endpoint"); }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_round_trips_and_stays_strict() {
        let code = PairingCode { offer: vec![0, 1, 0xab, 0xff], endpoints: vec!["192.0.2.36:47811".into(), "[fd7a:115c::1]:47811".into(),
            "build-node.tail1234.ts.net:47811".into()] };
        let text = code.to_text().unwrap();
        assert_eq!(text, "navision-connect:pair/1?o=0001abff&e=192.0.2.36:47811&e=[fd7a:115c::1]:47811&e=build-node.tail1234.ts.net:47811");
        assert_eq!(PairingCode::parse(&text).unwrap(), code);
        for bad in ["navision-connect:pair/2?o=00&e=a:1", "navision-connect:pair/1?e=a:1&o=00", "navision-connect:pair/1?o=0&e=a:1",
            "navision-connect:pair/1?o=0G&e=a:1", "navision-connect:pair/1?o=00", "navision-connect:pair/1?o=00&e=a:0",
            "navision-connect:pair/1?o=00&e=a:70000", "navision-connect:pair/1?o=00&e=a", "navision-connect:pair/1?o=00&e=a b:1",
            "navision-connect:pair/1?o=00&x=1", "navision-connect:pair/1?o=00&e=a:1&e=a:1&e=a:1&e=a:1&e=a:1", "navision-connect:pair/1?o=AB&e=a:1"] {
            assert!(PairingCode::parse(bad).is_err(), "{bad}");
        }
        assert!(PairingCode { offer: vec![0; MAX_OFFER + 1], endpoints: vec!["a:1".into()] }.to_text().is_err());
    }
}
