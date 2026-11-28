// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The remote desk `nova-remote attach` needs: a NovaOS of its own for
//! the client, `nova-comp --backend remote --linger`, beside the desktop
//! on the monitor and apart from it (its sockets are
//! `nova_ipc::REMOTE_WAYLAND`'s, #677). Started when none runs, in a
//! session of its own and without the environment of the shell it was
//! asked from, so it never reaches the desktop's Wayland, X or control
//! sockets; it ends by itself once no client and no window need it
//! (`nova-comp/src/backend/remote/linger.rs`).
//!
//! What nova-session sets up for the desktop on the monitor goes along,
//! since a server with only the remote desk has no such login: the
//! portals and NovaOS's own keyring window (`scripts/nova-portals`;
//! without it gcr's window asks for the keyring's password, and it takes
//! the desk's keyboard) and System Brain's agent service
//! (`scripts/nova-agentd`, a systemd user unit).
//!
//! Nothing is started when `nova-remote attach` runs inside another NovaOS
//! (a check's, a sandbox's: their `WAYLAND_DISPLAY`): that one is the
//! client's.

use std::{
    ffi::{OsStr, OsString},
    fs::File,
    os::{fd::AsRawFd, unix::process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

/// Variables that would tie the desk to the shell it was asked from: the
/// desktop's sockets when `nova-remote attach` runs in its terminal.
const DROP_ENV: &[&str] = &["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY", "XAUTHORITY", "NOVA_COMP_SOCKET", "NOVA_WAYLAND_SOCKET"];

/// The desk's log is started anew past this size: one session's start
/// and warnings, not a history.
const LOG_KEEP: u64 = 8 << 20;

/// Make sure the remote desk runs, starting it if it does not; waits until
/// it answers, for as long as it is alive ([`nova_ipc::wait_starting`]).
pub fn ensure(comp: &Path) -> Result<(), String> {
    if !wanted(std::env::var_os("WAYLAND_DISPLAY").as_deref()) {
        return Ok(());
    }
    let control = nova_ipc::socket_path_for(Some(OsStr::new(nova_ipc::REMOTE_WAYLAND)));
    if answers(&control) {
        return Ok(());
    }
    // One start at a time: a second attach waits for the first one's desk.
    let dir = control.parent().ok_or("the control socket has no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let gate = File::create(dir.join("remote-desk.lock")).map_err(|e| format!("the desk's start lock: {e}"))?;
    // SAFETY: flock on a descriptor this function owns; released with it.
    if unsafe { libc::flock(gate.as_raw_fd(), libc::LOCK_EX) } < 0 {
        return Err(format!("the desk's start lock: {}", std::io::Error::last_os_error()));
    }
    if answers(&control) {
        return Ok(());
    }
    let log_path = nova_paths::xdg::state_home().join("nova").join("remote").join("desk.log");
    let mut child = start(comp, &log_path)?;
    services(comp, &log_path);
    let alive = || match child.try_wait() {
        Ok(None) => Ok(()),
        Ok(Some(status)) => Err(format!("the remote desk ended ({status}); its log: {}", log_path.display())),
        Err(err) => Err(err.to_string()),
    };
    nova_ipc::wait_starting(&control, nova_ipc::START_PATIENCE, alive).map(drop).map_err(|e| format!("the remote desk did not start: {e}"))
}

/// Whether this attach is for the remote desk: asked over SSH (no
/// `WAYLAND_DISPLAY`) or from the desktop's terminal, not inside another
/// NovaOS, whose own feed is the client's then.
fn wanted(wayland: Option<&OsStr>) -> bool {
    nova_remote_feed::feed_for(wayland) == nova_remote_feed::socket_path(Some(OsStr::new(nova_ipc::REMOTE_WAYLAND)))
}

/// A desk answers on its control socket.
fn answers(control: &Path) -> bool {
    nova_ipc::Client::connect_to(control).and_then(|mut c| c.version()).is_ok()
}

/// Start the desk in a session of its own, its output appended to `log`.
fn start(comp: &Path, log: &Path) -> Result<Child, String> {
    if let Some(dir) = log.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let fresh = std::fs::metadata(log).is_ok_and(|m| m.len() > LOG_KEEP);
    let mut open = std::fs::OpenOptions::new();
    open.create(true);
    if fresh {
        open.write(true).truncate(true);
    } else {
        open.append(true);
    }
    let out = open.open(log).map_err(|e| format!("the desk's log: {e}"))?;
    let err = out.try_clone().map_err(|e| e.to_string())?;
    let mut command = Command::new(comp);
    command.args(args(root_of(comp).as_deref())).stdin(Stdio::null()).stdout(out).stderr(err);
    for var in DROP_ENV {
        command.env_remove(var);
    }
    // SAFETY: only setsid, async-signal-safe, between fork and exec.
    unsafe {
        command.pre_exec(|| if libc::setsid() < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
    }
    command.spawn().map_err(|e| format!("starting {}: {e}", comp.display()))
}

/// The NovaOS tree `comp` was built or installed in
/// (`ROOT/target/release/nova-comp`), when it has the session's files: the
/// desk opens the terminal, Claude and the browser as the desktop does
/// (`scripts/nova-session`).
fn root_of(comp: &Path) -> Option<PathBuf> {
    let root = comp.parent()?.parent()?.parent()?;
    root.join("design").join("tokens.json").is_file().then(|| root.to_path_buf())
}

/// Set up the portals and start System Brain's agent service unless it
/// runs. Without them the desk still works, only less of it: a failure
/// goes to the desk's log.
fn services(comp: &Path, log: &Path) {
    let Some(scripts) = root_of(comp).map(|root| root.join("scripts")) else {
        return;
    };
    let to_log = || std::fs::OpenOptions::new().append(true).open(log).map_or_else(|_| Stdio::null(), Stdio::from);
    for script in ["nova-portals", "nova-agentd"] {
        let _ = Command::new(scripts.join(script)).stdin(Stdio::null()).stdout(to_log()).stderr(to_log()).status();
    }
}

/// The desk's arguments, with the session's commands of tree `root`.
fn args(root: Option<&Path>) -> Vec<OsString> {
    let mut args: Vec<OsString> = ["--backend", "remote", "--linger"].map(OsString::from).into();
    if let Some(root) = root {
        let scripts = root.join("scripts");
        for (flag, path) in [
            ("--tokens", root.join("design").join("tokens.json")),
            ("--terminal", scripts.join("nova-term")),
            ("--claude", scripts.join("nova-claude")),
            ("--browser", scripts.join("nova-browser")),
        ] {
            args.push(flag.into());
            args.push(path.into());
        }
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desk_is_started_over_ssh_or_from_the_desktop_never_inside_another_novaos() {
        assert!(wanted(None), "over SSH");
        assert!(wanted(Some(OsStr::new(nova_ipc::DESKTOP_WAYLAND))), "from the desktop's terminal");
        assert!(!wanted(Some(OsStr::new("wayland-check-3"))), "a check's NovaOS is the client's");
    }

    #[test]
    fn the_desk_lingers_and_opens_programs_as_the_session_does() {
        assert_eq!(args(None), ["--backend", "remote", "--linger"]);
        let with = args(Some(Path::new("/usr/lib/novaos/current")));
        assert_eq!(with[3..5], [OsString::from("--tokens"), "/usr/lib/novaos/current/design/tokens.json".into()]);
        assert_eq!(with.last(), Some(&OsString::from("/usr/lib/novaos/current/scripts/nova-browser")));
    }

    #[test]
    fn the_tree_is_known_only_where_its_tokens_are() {
        assert_eq!(root_of(Path::new("/nonexistent/target/release/nova-comp")), None);
        let tokens = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../design/tokens.json");
        let here = tokens.parent().and_then(Path::parent).expect("the tree");
        let root = root_of(&here.join("target/release/nova-comp")).expect("this tree has design/tokens.json");
        assert!(root.join("scripts/nova-term").exists());
    }
}
