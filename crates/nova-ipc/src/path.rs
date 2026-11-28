// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the control socket is.
//!
//! Every compositor has its own, named after its Wayland socket: a second
//! instance (a headless test with its own `NOVA_WAYLAND_SOCKET`) never
//! takes over the desktop's, and a program started on a compositor
//! (`WAYLAND_DISPLAY` set by it) reaches that very compositor.

use std::{
    ffi::OsStr,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

/// Wayland socket of the NovaOS desktop, kept across restarts.
pub const DESKTOP_WAYLAND: &str = "wayland-nova";

/// Wayland socket of the NovaOS a Remote Navision client shows
/// (`nova-comp --backend remote`): a name of its own, so that a remote desk
/// beside the desktop never takes the desktop's socket, control socket or
/// agents' folder, and `nova-remoted` started over SSH finds it.
pub const REMOTE_WAYLAND: &str = "wayland-nova-remote";

/// The control socket of the compositor this process runs on:
/// `NOVA_COMP_SOCKET`, else the one of `WAYLAND_DISPLAY` (unset: the
/// desktop's, so `nova-ctl` over ssh reaches the monitor).
pub fn socket_path() -> PathBuf {
    socket_path_for(std::env::var_os("WAYLAND_DISPLAY").as_deref())
}

/// The control socket of the compositor on Wayland socket `wayland` (a
/// socket name or path, as in `WAYLAND_DISPLAY`); `NOVA_COMP_SOCKET`
/// overrides it.
pub fn socket_path_for(wayland: Option<&OsStr>) -> PathBuf {
    match std::env::var_os("NOVA_COMP_SOCKET").filter(|p| !p.is_empty()) {
        Some(path) => path.into(),
        None => socket_in(&runtime_dir(), wayland),
    }
}

/// `<runtime>/nova/comp.sock` for the desktop's Wayland socket,
/// `<runtime>/nova/comp-<name>.sock` for any other.
pub fn socket_in(runtime: &Path, wayland: Option<&OsStr>) -> PathBuf {
    let name = wayland
        .and_then(|w| Path::new(w).file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| DESKTOP_WAYLAND.into());
    let file = if name == DESKTOP_WAYLAND {
        "comp.sock".to_owned()
    } else {
        let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect();
        format!("comp-{name}.sock")
    };
    runtime.join("nova").join(file)
}

/// What agents in their sandbox reach of the compositor on Wayland socket
/// `wayland` (`docs/ROOT.md`, stage 2): only this folder of the runtime
/// folder is bound into the sandbox. In it the compositor serves
/// [`AGENT_CONTROL`], its control socket with what agents may not do
/// refused, and [`AGENT_WAYLAND`], a Wayland socket whose clients are
/// sandboxed (no screen capture, no lock, no other windows' handles).
/// `<runtime>/nova/agent` for the desktop, `<runtime>/nova/agent-<name>`
/// for any other compositor. An agent desk (`<outer>-agent`,
/// [`crate::agent_desk_wayland`]) has its folder inside the one of the
/// desktop it lives on, `<outer's>/desk`: agents sandboxed on that desktop
/// reach the desk they open, and one folder bound is enough.
pub fn agent_dir_in(runtime: &Path, wayland: Option<&OsStr>) -> PathBuf {
    let name = wayland.and_then(|w| Path::new(w).file_name()).and_then(OsStr::to_str);
    if let Some(outer) = name.and_then(|n| n.strip_suffix(crate::desk::DESK_SUFFIX)).filter(|o| !o.is_empty()) {
        return agent_dir_in(runtime, Some(OsStr::new(outer))).join(AGENT_DESK);
    }
    let control = socket_in(runtime, wayland);
    let stem = control.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let name = match stem.strip_prefix("comp") {
        Some(rest) => format!("agent{rest}"),
        None => "agent".into(),
    };
    runtime.join("nova").join(name)
}

/// [`agent_dir_in`] for the compositor this process runs on.
pub fn agent_dir() -> PathBuf {
    agent_dir_for(std::env::var_os("WAYLAND_DISPLAY").as_deref())
}

/// [`agent_dir_in`] for the compositor on Wayland socket `wayland`, in
/// this user's runtime folder.
pub fn agent_dir_for(wayland: Option<&OsStr>) -> PathBuf {
    agent_dir_in(&runtime_dir(), wayland)
}

/// The agents' control socket in [`agent_dir_in`].
pub const AGENT_CONTROL: &str = "comp.sock";
/// The agents' Wayland socket in [`agent_dir_in`] (`WAYLAND_DISPLAY` takes
/// it as a path).
pub const AGENT_WAYLAND: &str = "wayland";
/// The folder of an agent desk inside the one of its desktop.
const AGENT_DESK: &str = "desk";

/// `XDG_RUNTIME_DIR`, or a folder of our own in the temp folder without it
/// (as `nova-agentd` does).
pub(crate) fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join(format!("nova-{}", own_uid().map_or("user".into(), |u| u.to_string()))))
}

/// This process's user: `/proc/self` belongs to it.
pub(crate) fn own_uid() -> Option<u32> {
    std::fs::metadata("/proc/self").ok().map(|m| m.uid())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_compositor_has_its_own_socket() {
        let run = Path::new("/run/user/1000");
        let at = |w: Option<&str>| socket_in(run, w.map(OsStr::new));
        assert_eq!(at(Some("wayland-nova")), run.join("nova/comp.sock"));
        assert_eq!(at(None), run.join("nova/comp.sock"), "no WAYLAND_DISPLAY: the desktop");
        assert_eq!(at(Some("/run/user/1000/wayland-nova")), run.join("nova/comp.sock"), "a path names the same socket");
        assert_eq!(at(Some("wayland-ipc-test")), run.join("nova/comp-wayland-ipc-test.sock"));
        assert_eq!(at(Some("wayland-1")), run.join("nova/comp-wayland-1.sock"));
        assert_eq!(at(Some("odd name/../x y")), run.join("nova/comp-x_y.sock"), "never a path of its own");
    }

    #[test]
    fn agents_have_a_folder_per_compositor() {
        let run = Path::new("/run/user/1000");
        let at = |w: Option<&str>| agent_dir_in(run, w.map(OsStr::new));
        assert_eq!(at(Some("wayland-nova")), run.join("nova/agent"));
        assert_eq!(at(None), run.join("nova/agent"));
        assert_eq!(at(Some("wayland-1")), run.join("nova/agent-wayland-1"));
        assert_ne!(at(Some("wayland-1")), at(None));
    }

    #[test]
    fn an_agent_desk_has_its_folder_inside_its_desktops() {
        let run = Path::new("/run/user/1000");
        let at = |w: &str| agent_dir_in(run, Some(OsStr::new(w)));
        assert_eq!(at("wayland-nova-agent"), run.join("nova/agent/desk"));
        assert_eq!(at("wayland-1-agent"), run.join("nova/agent-wayland-1/desk"));
        assert_eq!(at("wayland-nova-agent-agent"), run.join("nova/agent/desk/desk"), "a desk on a desk");
        assert_eq!(at("/run/user/1000/wayland-nova-agent"), run.join("nova/agent/desk"), "a path names the same socket");
        assert_eq!(at("-agent"), run.join("nova/agent--agent"), "no desktop's name: a compositor of its own");
        assert_eq!(at("wayland-agents"), run.join("nova/agent-wayland-agents"));
    }
}
