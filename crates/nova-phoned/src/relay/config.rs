// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The relay's command line and its inherited descriptors, checked before any
//! byte moves: a listener only on 127.0.0.1 or the user's own networks
//! ([`super::scope`]; switched on by the owner at P8), the owner's door as a unix stream socket, and no descriptor
//! beyond stdio and those two — an extra one is refused, not silently kept.

use std::{
    io,
    net::{SocketAddr, TcpListener},
    os::{
        fd::{FromRawFd, RawFd},
        unix::net::UnixStream,
    },
    time::Duration,
};

use super::admission::Limits;

/// Where connections come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listen {
    /// An inherited, already listening socket (the confined layout: the relay
    /// has no network namespace of its own to bind in).
    Fd(RawFd),
    /// Bind this address itself: 127.0.0.1 or an address of the user's own
    /// networks, never an unspecified one ([`nova_phone::scope::listen`]).
    Bind(SocketAddr),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Config {
    pub listen: Listen,
    pub owner: RawFd,
    pub limits: Limits,
    /// How long a record may wait for room on the door (`door::DOOR_SEND_LIMIT`).
    pub door_limit: Duration,
}

const USAGE: &str = "--relay (--listen-fd N | --listen ADDR:PORT) --owner-fd N \
    [--max-connections N] [--max-unauthenticated N] [--handshake-limit-secs N] [--door-limit-secs N]";

fn bad(what: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, format!("{what}; usage: nova-phoned {USAGE}"))
}

fn number<T: std::str::FromStr>(flag: &str, value: Option<&String>) -> io::Result<T> {
    value.and_then(|v| v.parse().ok()).ok_or_else(|| bad(format!("{flag} needs a number")))
}

/// A literal address: not a name, not `0.0.0.0`/`::`, not another loopback
/// alias, not a public address.
fn bind(value: Option<&String>) -> io::Result<SocketAddr> {
    match value.and_then(|v| v.parse::<SocketAddr>().ok()) {
        Some(addr) if nova_phone::scope::listen(&addr) => Ok(addr),
        _ => Err(bad("--listen takes only 127.0.0.1:PORT or an address of a private network or tailnet")),
    }
}

impl Config {
    pub fn parse(args: &[String]) -> io::Result<Self> {
        let (mut listen, mut owner, mut limits) = (None, None, Limits::default());
        let mut door_limit = super::door::DOOR_SEND_LIMIT;
        let mut it = args.iter();
        while let Some(flag) = it.next() {
            let value = it.next();
            match flag.as_str() {
                "--listen-fd" => listen = Some(Listen::Fd(number(flag, value)?)),
                "--listen" => listen = Some(Listen::Bind(bind(value)?)),
                "--owner-fd" => owner = Some(number(flag, value)?),
                "--max-connections" => limits.total = number(flag, value)?,
                "--max-unauthenticated" => limits.unauthenticated = number(flag, value)?,
                "--handshake-limit-secs" => limits.handshake = Duration::from_secs(number(flag, value)?),
                "--door-limit-secs" => door_limit = Duration::from_secs(number(flag, value)?),
                other => return Err(bad(format!("unknown argument {other}"))),
            }
        }
        let listen = listen.ok_or_else(|| bad("no listener"))?;
        let owner: RawFd = owner.ok_or_else(|| bad("no owner door"))?;
        if owner < 3 || matches!(listen, Listen::Fd(fd) if fd < 3 || fd == owner) {
            return Err(bad("descriptors must be distinct and above stdio"));
        }
        if limits.total == 0 || limits.unauthenticated == 0 || limits.handshake.is_zero() || door_limit.is_zero() {
            return Err(bad("limits must be above zero"));
        }
        Ok(Self { listen, owner, limits, door_limit })
    }

    /// The descriptors this configuration declares beyond stdio.
    pub fn declared(&self) -> Vec<RawFd> {
        let mut fds = vec![self.owner];
        if let Listen::Fd(fd) = self.listen {
            fds.push(fd);
        }
        fds
    }
}

/// The process's open descriptors, from `/proc/self/fd`.
fn open_descriptors() -> io::Result<Vec<RawFd>> {
    let numbers: Vec<RawFd> = std::fs::read_dir("/proc/self/fd")?
        .filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok())
        .collect();
    // The directory's own descriptor is closed by now: keep only live ones.
    // SAFETY: F_GETFD only asks whether a number is an open descriptor.
    Ok(numbers.into_iter().filter(|&fd| unsafe { libc::fcntl(fd, libc::F_GETFD) } >= 0).collect())
}

/// Refuse to start with any descriptor not declared: the relay's authority is
/// exactly its door, and an inherited extra (a key file, the Full socket) would
/// be authority it must not have.
pub fn only_declared(declared: &[RawFd]) -> io::Result<()> {
    let extra: Vec<RawFd> = open_descriptors()?.into_iter().filter(|fd| *fd > 2 && !declared.contains(fd)).collect();
    if extra.is_empty() { Ok(()) } else { Err(io::Error::other(format!("undeclared inherited descriptors {extra:?}"))) }
}

fn option(fd: RawFd, level: libc::c_int, name: libc::c_int) -> io::Result<libc::c_int> {
    let mut value: libc::c_int = 0;
    let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    // SAFETY: an int-sized option into an int; the kernel checks the descriptor.
    let r = unsafe { libc::getsockopt(fd, level, name, (&raw mut value).cast(), &mut len) };
    if r < 0 { Err(io::Error::last_os_error()) } else { Ok(value) }
}

fn cloexec(fd: RawFd) -> io::Result<()> {
    // SAFETY: setting a flag on a descriptor this process owns.
    if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Take the inherited door: it must be a unix stream socket.
pub fn owner_door(fd: RawFd) -> io::Result<UnixStream> {
    if option(fd, libc::SOL_SOCKET, libc::SO_DOMAIN)? != libc::AF_UNIX || option(fd, libc::SOL_SOCKET, libc::SO_TYPE)? != libc::SOCK_STREAM {
        return Err(io::Error::other(format!("descriptor {fd} is not a unix stream socket")));
    }
    cloexec(fd)?;
    // SAFETY: checked open socket, inherited for the relay alone; owned from here.
    Ok(unsafe { UnixStream::from_raw_fd(fd) })
}

/// Only a listening socket on an address [`nova_phone::scope::listen`] allows.
pub fn checked_listener(listener: TcpListener) -> io::Result<TcpListener> {
    match listener.local_addr()? {
        addr if nova_phone::scope::listen(&addr) => Ok(listener),
        other => Err(io::Error::other(format!("listener on {other} refused: only 127.0.0.1 or a private network"))),
    }
}

/// The listener the configuration names.
pub fn listener(listen: &Listen) -> io::Result<TcpListener> {
    let listener = match *listen {
        Listen::Bind(addr) => TcpListener::bind(addr)?,
        Listen::Fd(fd) => {
            if option(fd, libc::SOL_SOCKET, libc::SO_TYPE)? != libc::SOCK_STREAM || option(fd, libc::SOL_SOCKET, libc::SO_ACCEPTCONN)? != 1 {
                return Err(io::Error::other(format!("descriptor {fd} is not a listening stream socket")));
            }
            cloexec(fd)?;
            // SAFETY: checked listening socket, inherited for the relay alone.
            unsafe { TcpListener::from_raw_fd(fd) }
        }
    };
    checked_listener(listener)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::{AsRawFd, IntoRawFd};

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn parses_fd_and_loopback_forms_with_limits() {
        let c = Config::parse(&args("--listen-fd 3 --owner-fd 4 --max-connections 5 --max-unauthenticated 2 --handshake-limit-secs 7 --door-limit-secs 2")).unwrap();
        assert_eq!(c.door_limit, Duration::from_secs(2));
        assert_eq!(c.listen, Listen::Fd(3));
        assert_eq!((c.owner, c.limits.total, c.limits.unauthenticated, c.limits.handshake), (4, 5, 2, Duration::from_secs(7)));
        assert_eq!(c.declared(), vec![4, 3]);
        let c = Config::parse(&args("--listen 127.0.0.1:0 --owner-fd 3")).unwrap();
        assert_eq!((c.listen, c.limits, c.door_limit), (Listen::Bind("127.0.0.1:0".parse().unwrap()), Limits::default(), super::super::door::DOOR_SEND_LIMIT));
        assert_eq!(c.declared(), vec![3]);
    }

    #[test]
    fn refuses_unspecified_public_names_and_other_loopback() {
        let c = Config::parse(&args("--listen 192.168.77.42:47811 --owner-fd 3")).unwrap();
        assert_eq!(c.listen, Listen::Bind("192.168.77.42:47811".parse().unwrap()));
        for addr in ["0.0.0.0:1", "[::]:1", "127.0.0.2:1", "[::1]:1", "localhost:1", "8.8.8.8:1", "127.0.0.1"] {
            assert!(Config::parse(&args(&format!("--listen {addr} --owner-fd 3"))).is_err(), "{addr}");
        }
    }

    #[test]
    fn refuses_missing_shared_stdio_zero_and_unknown() {
        for bad in ["--owner-fd 3", "--listen-fd 3", "--listen-fd 3 --owner-fd 3", "--listen-fd 1 --owner-fd 3",
                    "--listen-fd 3 --owner-fd 0", "--listen-fd 3 --owner-fd 4 --max-connections 0",
                    "--listen-fd 3 --owner-fd 4 --handshake-limit-secs 0", "--listen-fd 3 --owner-fd 4 --door-limit-secs 0", "--listen-fd 3 --owner-fd 4 --public yes",
                    "--listen-fd 3 --owner-fd x", "--listen-fd 3 --owner-fd"] {
            assert!(Config::parse(&args(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn listener_on_another_loopback_alias_is_refused() {
        // 127.0.0.2 is loopback too, never reachable from outside: safe to bind here.
        let other = TcpListener::bind("127.0.0.2:0").unwrap();
        assert!(checked_listener(other).is_err());
        assert!(listener(&Listen::Bind("127.0.0.1:0".parse().unwrap())).is_ok());
    }

    #[test]
    fn inherited_listener_must_listen_and_door_must_be_a_unix_stream() {
        let listening = TcpListener::bind("127.0.0.1:0").unwrap().into_raw_fd();
        assert!(listener(&Listen::Fd(listening)).is_ok());
        let (a, _b) = UnixStream::pair().unwrap();
        assert!(listener(&Listen::Fd(a.as_raw_fd())).is_err(), "a unix socket is no listener");
        let file = std::fs::File::open("/proc/self/status").unwrap();
        assert!(owner_door(file.as_raw_fd()).is_err());
        let udp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        assert!(owner_door(udp.as_raw_fd()).is_err());
        let door = owner_door(a.into_raw_fd()).unwrap();
        drop(door);
    }

    #[test]
    fn undeclared_descriptors_are_named() {
        let extra = std::fs::File::open("/proc/self/status").unwrap();
        let err = only_declared(&[]).unwrap_err().to_string();
        assert!(err.contains(&extra.as_raw_fd().to_string()), "{err}");
    }
}
