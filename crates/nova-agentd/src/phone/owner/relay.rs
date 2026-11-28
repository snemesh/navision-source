// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Starting the opaque relay (`nova-phoned --relay`, docs/phone/b2-relay.md) for one listening address: the owner
//! binds the address itself — only 127.0.0.1 or one of the user's own networks, as the relay checks too — makes the
//! door (a socket pair), and starts the relay in its bubblewrap cage (the recipe the confinement checks proved: no
//! home, no buses, no network namespace of its own to bind in, no capabilities) with exactly two descriptors: the
//! listener as fd 3 and its end of the door as fd 4. The relay ends with the door; `kill_on_drop`-like ownership is
//! the `Relay` value's.
use std::{io, net::{SocketAddr, TcpListener}, os::{fd::{AsRawFd, RawFd}, unix::{net::UnixStream, process::CommandExt}},
    path::Path, process::{Child, Command, Stdio}};

/// The cage of the relay (scripts/phone_authority_fixture/cage.py's recipe).
const CAGE: &[&str] = &["--unshare-user", "--disable-userns", "--assert-userns-disabled", "--unshare-pid", "--unshare-net", "--unshare-ipc",
    "--unshare-uts", "--die-with-parent", "--new-session", "--cap-drop", "ALL", "--ro-bind", "/usr", "/usr", "--symlink", "usr/bin", "/bin",
    "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib64", "/lib64", "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--tmpfs", "/run",
    "--clearenv", "--setenv", "PATH", "/usr/bin", "--setenv", "HOME", "/tmp", "--chdir", "/tmp"];

/// The relay binary beside this one (both come with the same release).
#[cfg(feature = "phone-owner")]
pub(crate) fn binary() -> io::Result<std::path::PathBuf> {
    Ok(std::env::current_exe()?.parent().ok_or_else(|| io::Error::other("no folder of nova-agentd"))?.join("nova-phoned"))
}

/// A running relay and the owner's end of its door.
pub(crate) struct Relay { pub child: Child, pub door: UnixStream, pub address: SocketAddr }

impl Drop for Relay {
    fn drop(&mut self) {
        let _ = self.door.shutdown(std::net::Shutdown::Both);
        let _ = self.child.wait();
    }
}

/// Binds `address` and starts the relay on it in the cage.
pub(crate) fn start(relay: &Path, address: SocketAddr) -> io::Result<Relay> {
    let listener = TcpListener::bind(address)?;
    let address = listener.local_addr()?;
    let (door, theirs) = UnixStream::pair()?;
    let (listen_fd, door_fd) = (listener.as_raw_fd(), theirs.as_raw_fd());
    let mut command = Command::new(nova_cage::bwrap());
    command.args(CAGE).arg("--ro-bind").arg(relay).arg("/nova-phoned").arg("--")
        .args(["/nova-phoned", "--relay", "--listen-fd", "3", "--owner-fd", "4"])
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::inherit());
    // SAFETY: between fork and exec only async-signal-safe calls: dup2 onto 3 and 4 (clearing close-on-exec) of
    // descriptors this process holds open until `spawn` returns.
    unsafe { command.pre_exec(move || place(listen_fd, door_fd)); }
    let child = command.spawn()?;
    drop((listener, theirs));
    Ok(Relay { child, door, address })
}

/// `listen` → 3, `door` → 4, both inheritable; nothing else is passed: every descriptor above 4 is closed here, so a
/// descriptor the daemon leaked without close-on-exec never reaches the cage (the relay still refuses an undeclared
/// one at start: that check stays, this only keeps a leak elsewhere from turning phone access off, #1885).
fn place(listen: RawFd, door: RawFd) -> io::Result<()> {
    // Move `door` out of the way first if it sits on 3.
    let door = if door == 3 {
        // SAFETY: async-signal-safe; the result is checked.
        let moved = unsafe { libc::fcntl(door, libc::F_DUPFD_CLOEXEC, 5) };
        if moved < 0 { return Err(io::Error::last_os_error()); }
        moved
    } else { door };
    for (from, to) in [(listen, 3), (door, 4)] {
        // SAFETY: async-signal-safe; dup2 onto the same number keeps close-on-exec, so it is cleared below.
        if unsafe { libc::dup2(from, to) } < 0 { return Err(io::Error::last_os_error()); }
        // SAFETY: as above.
        if unsafe { libc::fcntl(to, libc::F_SETFD, 0) } < 0 { return Err(io::Error::last_os_error()); }
    }
    // SAFETY: close_range(2) is a plain syscall, async-signal-safe; 3 and 4 are below the range.
    if unsafe { libc::syscall(libc::SYS_close_range, 5u32, u32::MAX, 0u32) } < 0 { return Err(io::Error::last_os_error()); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The relay in its cage on 127.0.0.1, the owner on the door: a TCP connection arrives as `C id` + a stream.
    /// Needs the relay binary (`NOVA_PHONED`) and bubblewrap.
    #[test]
    #[ignore = "needs the nova-phoned binary and bwrap: NOVA_PHONED=… cargo test -- --ignored"]
    fn the_caged_relay_hands_a_connection_to_the_door() {
        let Ok(binary) = std::env::var("NOVA_PHONED") else { return };
        let relay = start(Path::new(&binary), "127.0.0.1:0".parse().unwrap()).unwrap();
        let _tcp = std::net::TcpStream::connect(relay.address).unwrap();
        let mut door = super::super::door::Door::new(relay.door.try_clone().unwrap());
        let (id, _stream) = door.next().unwrap().expect("a connection");
        assert!(id > 0);
    }

    /// As the service runs it: the daemon holds a descriptor without close-on-exec (#1885: the stop pipe of
    /// `main.rs`), and the relay must still start, listen and hand over a connection, the leak never reaching the cage.
    #[test]
    #[ignore = "needs the nova-phoned binary and bwrap: NOVA_PHONED=… cargo test -- --ignored"]
    fn a_leaked_descriptor_of_the_daemon_never_reaches_the_cage() {
        let Ok(binary) = std::env::var("NOVA_PHONED") else { return };
        let mut pipe = [0 as libc::c_int; 2];
        // SAFETY: a plain pipe, moved to high numbers without close-on-exec as the service held it (38, 39), so the
        // relay's own 3 and 4 do not cover it; all closed at the end.
        let leak = unsafe {
            assert_eq!(libc::pipe(pipe.as_mut_ptr()), 0);
            let high = [libc::fcntl(pipe[0], libc::F_DUPFD, 38), libc::fcntl(pipe[1], libc::F_DUPFD, 38)];
            libc::close(pipe[0]);
            libc::close(pipe[1]);
            assert!(high[0] >= 38 && high[1] >= 38);
            high
        };
        let relay = start(Path::new(&binary), "127.0.0.1:0".parse().unwrap()).unwrap();
        let _tcp = std::net::TcpStream::connect(relay.address).unwrap();
        let mut door = super::super::door::Door::new(relay.door.try_clone().unwrap());
        assert!(door.next().unwrap().is_some(), "the relay is up and serving despite the leak");
        // SAFETY: closing the two descriptors made above.
        unsafe { libc::close(leak[0]); libc::close(leak[1]); }
    }
}
