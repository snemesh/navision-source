// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The kernel's Wi‑Fi scan results (nl80211 over generic netlink): the
//! networks the last scan found, read without privileges — only starting a
//! scan needs them. A blocking request on the caller's thread, with a
//! deadline on the socket.

use std::{io, mem, os::fd::{AsRawFd, FromRawFd, OwnedFd}, time::Duration};

const GENL_ID_CTRL: u16 = 0x10;
const CTRL_CMD_GETFAMILY: u8 = 3;
const CTRL_ATTR_FAMILY_ID: u16 = 1;
const CTRL_ATTR_FAMILY_NAME: u16 = 2;
const NL80211_CMD_GET_SCAN: u8 = 32;
const NL80211_ATTR_IFINDEX: u16 = 3;
const NL80211_ATTR_BSS: u16 = 47;
const BSS_CAPABILITY: u16 = 5;
const BSS_INFORMATION_ELEMENTS: u16 = 6;
const BSS_SIGNAL_MBM: u16 = 7;
const BSS_STATUS: u16 = 9;
const BSS_BEACON_IES: u16 = 11;
/// `WLAN_CAPABILITY_PRIVACY`: the network asks for a key.
const PRIVACY: u16 = 1 << 4;
const NLM_F_REQUEST: u16 = 1;
const NLM_F_DUMP: u16 = 0x300;
const NLMSG_ERROR: u16 = 2;
const NLMSG_DONE: u16 = 3;
/// The kernel answers a dump of what it saw at once; it starts no scan.
const DEADLINE: Duration = Duration::from_secs(2);

/// One network a scan saw.
#[derive(Debug, Clone, PartialEq)]
pub struct Bss {
    pub ssid: String,
    pub dbm: Option<f32>,
    pub secure: bool,
    /// The interface is associated with it.
    pub associated: bool,
}

/// What the last scan of `ifname` found.
pub fn scan(ifname: &str) -> io::Result<Vec<Bss>> {
    let name = std::ffi::CString::new(ifname).map_err(io::Error::other)?;
    // SAFETY: a NUL-terminated name.
    let index = unsafe { libc::if_nametoindex(name.as_ptr()) };
    if index == 0 {
        return Err(io::Error::last_os_error());
    }
    let sock = Socket::open()?;
    let family = sock.request(GENL_ID_CTRL, CTRL_CMD_GETFAMILY, NLM_F_REQUEST, &attr(CTRL_ATTR_FAMILY_NAME, b"nl80211\0"))?;
    let id = family
        .iter()
        .flat_map(|m| attrs(m))
        .find(|(t, _)| *t == CTRL_ATTR_FAMILY_ID)
        .and_then(|(_, v)| v.get(..2).map(|b| u16::from_ne_bytes([b[0], b[1]])))
        .ok_or_else(|| io::Error::other("no nl80211 family"))?;
    let replies = sock.request(id, NL80211_CMD_GET_SCAN, NLM_F_REQUEST | NLM_F_DUMP, &attr(NL80211_ATTR_IFINDEX, &index.to_ne_bytes()))?;
    Ok(replies.iter().flat_map(|m| attrs(m)).filter(|(t, _)| *t == NL80211_ATTR_BSS).filter_map(|(_, v)| bss(v)).collect())
}

/// A network from the attributes nested in `NL80211_ATTR_BSS`.
pub fn bss(nested: &[u8]) -> Option<Bss> {
    let mut ies = None;
    let mut beacon = None;
    let (mut dbm, mut secure, mut associated) = (None, false, false);
    for (t, v) in attrs(nested) {
        match t {
            BSS_INFORMATION_ELEMENTS => ies = Some(v),
            BSS_BEACON_IES => beacon = Some(v),
            BSS_SIGNAL_MBM if v.len() >= 4 => dbm = Some(i32::from_ne_bytes([v[0], v[1], v[2], v[3]]) as f32 / 100.0),
            BSS_CAPABILITY if v.len() >= 2 => secure = u16::from_ne_bytes([v[0], v[1]]) & PRIVACY != 0,
            BSS_STATUS if v.len() >= 4 => associated = u32::from_ne_bytes([v[0], v[1], v[2], v[3]]) == 1,
            _ => {}
        }
    }
    let ssid = ies.and_then(ssid).or_else(|| beacon.and_then(ssid))?;
    Some(Bss { ssid, dbm, secure, associated })
}

/// The SSID element (id 0) of a run of information elements; hidden
/// networks (an empty or all-zero SSID) have none.
fn ssid(ies: &[u8]) -> Option<String> {
    let mut i = 0;
    while i + 2 <= ies.len() {
        let (id, len) = (ies[i], ies[i + 1] as usize);
        let body = ies.get(i + 2..i + 2 + len)?;
        if id == 0 {
            return Some(String::from_utf8_lossy(body).into_owned()).filter(|s| !s.is_empty() && body.iter().any(|b| *b != 0));
        }
        i += 2 + len;
    }
    None
}

/// Signal strength in percent: −90 dBm and below is 0, −30 and above 100.
pub fn percent(dbm: f32) -> u8 {
    ((dbm + 90.0) * 100.0 / 60.0).round().clamp(0.0, 100.0) as u8
}

fn attr(kind: u16, value: &[u8]) -> Vec<u8> {
    let len = 4 + value.len();
    let mut out = Vec::with_capacity((len + 3) & !3);
    out.extend_from_slice(&(len as u16).to_ne_bytes());
    out.extend_from_slice(&kind.to_ne_bytes());
    out.extend_from_slice(value);
    out.resize((len + 3) & !3, 0);
    out
}

/// The netlink attributes in `buf`: (type without its flags, value).
fn attrs(buf: &[u8]) -> Vec<(u16, &[u8])> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= buf.len() {
        let len = u16::from_ne_bytes([buf[i], buf[i + 1]]) as usize;
        let kind = u16::from_ne_bytes([buf[i + 2], buf[i + 3]]) & 0x3fff;
        if len < 4 || i + len > buf.len() {
            break;
        }
        out.push((kind, &buf[i + 4..i + len]));
        i += (len + 3) & !3;
    }
    out
}

struct Socket(OwnedFd);

impl Socket {
    fn open() -> io::Result<Self> {
        // SAFETY: plain socket calls on a descriptor this function owns.
        unsafe {
            let fd = libc::socket(libc::AF_NETLINK, libc::SOCK_RAW | libc::SOCK_CLOEXEC, libc::NETLINK_GENERIC);
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            let sock = Socket(OwnedFd::from_raw_fd(fd));
            let mut addr: libc::sockaddr_nl = mem::zeroed();
            addr.nl_family = libc::AF_NETLINK as u16;
            if libc::bind(fd, (&addr as *const libc::sockaddr_nl).cast(), mem::size_of::<libc::sockaddr_nl>() as u32) < 0 {
                return Err(io::Error::last_os_error());
            }
            let tv = libc::timeval { tv_sec: DEADLINE.as_secs() as libc::time_t, tv_usec: 0 };
            libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_RCVTIMEO, (&tv as *const libc::timeval).cast(), mem::size_of::<libc::timeval>() as u32);
            Ok(sock)
        }
    }

    /// Sends one generic netlink request; the payloads (past the genl
    /// header) of its replies, up to the end of a dump.
    fn request(&self, family: u16, cmd: u8, flags: u16, payload: &[u8]) -> io::Result<Vec<Vec<u8>>> {
        let len = 16 + 4 + payload.len();
        let mut msg = Vec::with_capacity(len);
        msg.extend_from_slice(&(len as u32).to_ne_bytes());
        msg.extend_from_slice(&family.to_ne_bytes());
        msg.extend_from_slice(&flags.to_ne_bytes());
        msg.extend_from_slice(&1u32.to_ne_bytes());
        msg.extend_from_slice(&0u32.to_ne_bytes());
        msg.extend_from_slice(&[cmd, 1, 0, 0]);
        msg.extend_from_slice(payload);
        let fd = self.0.as_raw_fd();
        // SAFETY: the buffer outlives the call.
        if unsafe { libc::send(fd, msg.as_ptr().cast(), msg.len(), 0) } < 0 {
            return Err(io::Error::last_os_error());
        }
        let dump = flags & NLM_F_DUMP != 0;
        let mut out = Vec::new();
        let mut buf = vec![0u8; 64 << 10];
        loop {
            // SAFETY: `buf` is writable for its length.
            let n = unsafe { libc::recv(fd, buf.as_mut_ptr().cast(), buf.len(), 0) };
            if n < 0 {
                return Err(io::Error::last_os_error());
            }
            let mut i = 0;
            let data = &buf[..n as usize];
            while i + 16 <= data.len() {
                let len = u32::from_ne_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
                let kind = u16::from_ne_bytes([data[i + 4], data[i + 5]]);
                if len < 16 || i + len > data.len() {
                    break;
                }
                match kind {
                    NLMSG_DONE => return Ok(out),
                    NLMSG_ERROR => {
                        let code = data.get(i + 16..i + 20).map_or(0, |b| i32::from_ne_bytes([b[0], b[1], b[2], b[3]]));
                        if code != 0 {
                            return Err(io::Error::from_raw_os_error(-code));
                        }
                        return Ok(out);
                    }
                    _ => out.push(data.get(i + 20..i + len).unwrap_or_default().to_vec()),
                }
                i += (len + 3) & !3;
            }
            if !dump {
                return Ok(out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ies(ssid: &[u8]) -> Vec<u8> {
        let mut v = vec![0, ssid.len() as u8];
        v.extend_from_slice(ssid);
        v.extend_from_slice(&[1, 2, 0x82, 0x84]);
        v
    }

    #[test]
    fn a_network_from_its_attributes() {
        let mut nested = attr(BSS_INFORMATION_ELEMENTS, &ies("DemoNet".as_bytes()));
        nested.extend(attr(BSS_SIGNAL_MBM, &(-3700i32).to_ne_bytes()));
        nested.extend(attr(BSS_CAPABILITY, &(0x0411u16).to_ne_bytes()));
        nested.extend(attr(BSS_STATUS, &1u32.to_ne_bytes()));
        assert_eq!(bss(&nested), Some(Bss { ssid: "DemoNet".into(), dbm: Some(-37.0), secure: true, associated: true }));
        let open = attr(BSS_INFORMATION_ELEMENTS, &ies("Гость".as_bytes()));
        assert_eq!(bss(&open), Some(Bss { ssid: "Гость".into(), dbm: None, secure: false, associated: false }));
    }

    #[test]
    fn hidden_networks_are_left_out() {
        assert_eq!(bss(&attr(BSS_INFORMATION_ELEMENTS, &ies(b""))), None);
        assert_eq!(bss(&attr(BSS_INFORMATION_ELEMENTS, &ies(&[0, 0, 0]))), None);
        assert_eq!(ssid(&[0, 9, 1]), None, "a cut element");
    }

    #[test]
    fn signal_in_percent() {
        assert_eq!(percent(-37.0), 88);
        assert_eq!(percent(-95.0), 0);
        assert_eq!(percent(-20.0), 100);
    }
}
