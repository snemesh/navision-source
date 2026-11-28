// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A Bluetooth Classic L2CAP channel to a device, as a packet socket
//! (`SOCK_SEQPACKET`): what AirPods speak their own protocol over. BlueZ
//! keeps the link; the socket is the computer's, an ordinary user may open it.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

/// `BTPROTO_L2CAP` (linux/bluetooth.h); `libc` names the family, not the protocol.
const BTPROTO_L2CAP: libc::c_int = 0;

/// `struct sockaddr_l2` (bluetooth/l2cap.h): the address is little-endian.
#[repr(C)]
struct SockaddrL2 {
    family: libc::sa_family_t,
    psm: u16,
    bdaddr: [u8; 6],
    cid: u16,
    bdaddr_type: u8,
}

/// «02:FA:CE:00:00:01» as the kernel wants it: bytes, last first.
pub fn bdaddr(address: &str) -> Option<[u8; 6]> {
    let parts: Vec<u8> = address.split(':').map(|p| u8::from_str_radix(p, 16)).collect::<Result<_, _>>().ok()?;
    let mut out: [u8; 6] = parts.try_into().ok()?;
    out.reverse();
    Some(out)
}

pub struct Channel(OwnedFd);

impl Channel {
    /// A socket not yet connected: it can be shut from another thread while
    /// [`Channel::connect`] waits.
    pub fn new() -> io::Result<Channel> {
        // SAFETY: a plain socket(2) call; the descriptor is owned at once.
        let fd = unsafe { libc::socket(libc::AF_BLUETOOTH, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, BTPROTO_L2CAP) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `fd` was just opened and nothing else owns it.
        Ok(Channel(unsafe { OwnedFd::from_raw_fd(fd) }))
    }

    /// Connects to `psm` of the device at `address`. Blocks for as long as
    /// the kernel's own L2CAP connection timeout, or until [`Channel::shut`].
    pub fn connect(&self, address: &str, psm: u16) -> io::Result<()> {
        let bdaddr = bdaddr(address).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, format!("not a Bluetooth address: {address}")))?;
        let sa = SockaddrL2 { family: libc::AF_BLUETOOTH as libc::sa_family_t, psm: psm.to_le(), bdaddr, cid: 0, bdaddr_type: 0 };
        let len = std::mem::size_of::<SockaddrL2>() as libc::socklen_t;
        // SAFETY: `sa` lives across the call and `len` is its size.
        let r = unsafe { libc::connect(self.0.as_raw_fd(), (&sa as *const SockaddrL2).cast(), len) };
        if r < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }

    /// Sends one packet without waiting: a full queue is an error, not a stall.
    pub fn send(&self, packet: &[u8]) -> io::Result<()> {
        // SAFETY: the buffer is valid for its length.
        let n = unsafe { libc::send(self.0.as_raw_fd(), packet.as_ptr().cast(), packet.len(), libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL) };
        if n < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }

    /// Waits for the next packet; `Ok(0)` when the channel closed.
    pub fn recv(&self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            // SAFETY: the buffer is valid and writable for its length.
            let n = unsafe { libc::recv(self.0.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
            if n >= 0 {
                return Ok(n as usize);
            }
            let err = io::Error::last_os_error();
            if err.kind() != io::ErrorKind::Interrupted {
                return Err(err);
            }
        }
    }

    /// Ends the channel: a `connect` or `recv` waiting on it returns.
    pub fn shut(&self) {
        // SAFETY: shutdown(2) on a descriptor this owns.
        unsafe { libc::shutdown(self.0.as_raw_fd(), libc::SHUT_RDWR) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_go_last_byte_first() {
        assert_eq!(bdaddr("02:FA:CE:00:00:01"), Some([0x01, 0x00, 0x00, 0xce, 0xfa, 0x02]));
        assert_eq!(bdaddr("02:FA:CE"), None);
        assert_eq!(bdaddr("zz:FA:CE:00:00:01"), None);
        assert_eq!(std::mem::size_of::<SockaddrL2>(), 14, "as the kernel's struct");
    }
}
