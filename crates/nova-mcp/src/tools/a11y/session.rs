// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which session bus a window's app is on. «Стол агента» runs its apps in
//! a D-Bus session of its own (`scripts/nova-test-session`, so that its
//! browser keeps its secrets apart), and with it an accessibility bus of
//! its own: the tools, on the user's buses, saw no tree in any window
//! there (#1574). The app's own environment says where its session is; a
//! window whose app is on another session than this server is read and
//! acted on through that session's buses.

/// The session bus of process `pid` when it is not this server's own:
/// its `DBUS_SESSION_BUS_ADDRESS`. `None`: the same bus, or nothing known
/// (another user's process, one gone), and the tools use their own.
pub fn foreign(pid: u32) -> Option<String> {
    let environ = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
    let theirs = session_in(&environ)?;
    let ours = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default();
    (!same(&theirs, &ours)).then_some(theirs)
}

/// `DBUS_SESSION_BUS_ADDRESS` in a process's environment block.
fn session_in(environ: &[u8]) -> Option<String> {
    environ
        .split(|b| *b == 0)
        .find_map(|v| v.strip_prefix(b"DBUS_SESSION_BUS_ADDRESS="))
        .map(|v| String::from_utf8_lossy(v).into_owned())
        .filter(|v| !v.is_empty())
}

/// Two addresses of one bus: the same path, whatever else they carry
/// (`guid=`, the order of keys).
fn same(a: &str, b: &str) -> bool {
    let path = |s: &str| s.split([',', ';']).find_map(|kv| kv.strip_prefix("unix:path=").or_else(|| kv.strip_prefix("path="))).map(String::from);
    match (path(a), path(b)) {
        (Some(x), Some(y)) => x == y,
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desks_own_session_is_told_apart_from_ours() {
        let environ = b"HOME=/home/u\0DBUS_SESSION_BUS_ADDRESS=unix:path=/tmp/dbus-Yc,guid=c2a\0WAYLAND_DISPLAY=wayland-nova\0";
        assert_eq!(session_in(environ).as_deref(), Some("unix:path=/tmp/dbus-Yc,guid=c2a"));
        assert_eq!(session_in(b"HOME=/x\0"), None);
        assert!(same("unix:path=/run/user/1000/bus", "unix:path=/run/user/1000/bus,guid=1"), "the guid is not the bus");
        assert!(!same("unix:path=/tmp/dbus-Yc,guid=c2a", "unix:path=/run/user/1000/bus"));
        // This test's own process is on our bus: nothing foreign.
        assert_eq!(foreign(std::process::id()), None);
    }
}
