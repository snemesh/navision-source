// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Launching apps so that they outlive the compositor: what the dock and
//! the shortcuts start, and the Wayland socket they find the desktop on.
//! Starting a process (systemd scope, process group, `NOVA_WORKSPACE`,
//! activation token) is `nova-launch`, shared with NovaOS's own apps; the
//! dock's icons hopping while their apps start is [`starting`].

pub mod card;
mod starting;

pub use starting::{argv_of, settle_starts, Starting, START_TIMEOUT};

use smithay::wayland::{
    compositor::with_states,
    shell::xdg::{ToplevelSurface, XdgToplevelSurfaceData},
};
use std::process::{Command, Stdio};

/// The command lines behind the names the dock, the shortcuts and
/// `--spawn` use.
pub struct Commands {
    /// "terminal" (dock, Alt+Enter, --spawn terminal).
    terminal: String,
    /// "claude" (dock); `scripts/nova-claude` gives every desktop its own
    /// Claude profile.
    claude: String,
    /// "browser" (dock); `scripts/nova-browser` starts Chrome with NovaOS's
    /// frame and theme.
    browser: String,
}

impl Commands {
    pub fn new(opts: &crate::Options) -> Self {
        Self::with(opts.terminal.clone(), opts.claude.clone(), opts.browser.clone())
    }

    pub fn with(terminal: String, claude: String, browser: String) -> Self {
        Self { terminal, claude, browser }
    }

    /// The command line for `cmd`: one of the names above, else `cmd` itself.
    pub fn resolve<'a>(&'a self, cmd: &'a str) -> &'a str {
        match cmd {
            "terminal" => self.terminal.as_str(),
            "claude" => self.claude.as_str(),
            "browser" => self.browser.as_str(),
            _ => cmd,
        }
    }
}

/// The Wayland socket name a compositor on `backend` keeps across restarts:
/// `NOVA_WAYLAND_SOCKET` (tests, a nested NovaOS), else the desktop's for
/// the monitor's session, the remote desk's for a Remote Navision server.
/// Any other (headless, winit) has none and takes a free name: started
/// beside the desktop, or between two of its sessions, it must not take
/// the desktop's socket and control socket (#677).
pub fn socket_name(backend: crate::BackendKind) -> Option<String> {
    fixed_name(std::env::var("NOVA_WAYLAND_SOCKET").ok(), backend)
}

fn fixed_name(asked: Option<String>, backend: crate::BackendKind) -> Option<String> {
    use crate::BackendKind::*;
    asked.filter(|s| !s.is_empty()).or_else(|| match backend {
        Udev => Some(nova_ipc::DESKTOP_WAYLAND.into()),
        Remote => Some(nova_ipc::REMOTE_WAYLAND.into()),
        Headless | Winit => None,
    })
}

pub use nova_launch::{spawn, spawn_argv, spawn_reaped};

/// Put `vars` (`NAME=value`) into the user's systemd and D-Bus activation
/// environment, for the apps those start rather than NovaOS: D-Bus-activated
/// ones (Telegram's `.desktop` says `DBusActivatable`), portals, autostart.
pub fn export_to_session(vars: &[String]) {
    if vars.is_empty() {
        return;
    }
    let mut command = Command::new("dbus-update-activation-environment");
    command.arg("--systemd").args(vars).stdin(Stdio::null()).stdout(Stdio::null());
    if let Err(err) = spawn_reaped(&mut command) {
        tracing::warn!(%err, ?vars, "cannot export to the session");
    }
}

/// What NovaOS starts its apps with ([`nova_launch::default_env`]), for the
/// apps the session starts too.
pub fn export_default_env() {
    let vars: Vec<String> = nova_launch::default_env().map(|(var, value)| format!("{var}={value}")).collect();
    export_to_session(&vars);
}

/// The user closes a terminal window: end its session too, as closing an
/// ordinary terminal would. Without this the session would linger detached and
/// come back after the next restart.
pub fn end_terminal_session(toplevel: &ToplevelSurface) {
    let app_id = with_states(toplevel.wl_surface(), |states| {
        states.data_map.get::<XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().app_id.clone())
    });
    let Some(session) = app_id.as_deref().and_then(terminal_session) else { return };
    let mut cmd = match session.strip_prefix("tmux-") {
        // A terminal from before nova-keeper, still in tmux.
        Some(name) => {
            let mut cmd = Command::new("tmux");
            cmd.args(["-L", "nova", "kill-session", "-t"]).arg(format!("={name}"));
            cmd
        }
        None => {
            let mut cmd = Command::new(keeper());
            cmd.arg("kill").arg(session);
            cmd
        }
    };
    if let Err(err) = spawn_reaped(cmd.stdin(Stdio::null())) {
        tracing::warn!(%err, session, "cannot end terminal session");
    }
}

/// `nova-keeper` of this build (next to the compositor), else `PATH`'s.
fn keeper() -> std::path::PathBuf {
    nova_launch::sibling("nova-keeper")
}

/// `nova-term-<session>` is the app id `scripts/nova-term` gives its windows.
pub(crate) fn terminal_session(app_id: &str) -> Option<&str> {
    app_id.strip_prefix("nova-term-").filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_monitors_session_takes_the_desktops_socket() {
        use crate::BackendKind::*;
        assert_eq!(fixed_name(None, Udev).as_deref(), Some("wayland-nova"));
        assert_eq!(fixed_name(None, Remote).as_deref(), Some("wayland-nova-remote"), "a remote desk has a name of its own (#677)");
        assert_eq!(fixed_name(None, Headless), None, "a free name: never the desktop's");
        assert_eq!(fixed_name(None, Winit), None);
        assert_eq!(fixed_name(Some("wayland-t".into()), Remote).as_deref(), Some("wayland-t"), "a test names its own");
        assert_eq!(fixed_name(Some(String::new()), Headless), None);
    }

    #[test]
    fn dock_names_resolve_to_their_commands() {
        let c = Commands { terminal: "foot".into(), claude: "nova-claude".into(), browser: "nova-browser --new-window".into() };
        assert_eq!(c.resolve("terminal"), "foot");
        assert_eq!(c.resolve("claude"), "nova-claude");
        assert_eq!(c.resolve("browser"), "nova-browser --new-window");
        assert_eq!(c.resolve("gimp --new"), "gimp --new", "anything else is a command line of its own");
    }

    #[test]
    fn terminal_app_ids() {
        assert_eq!(terminal_session("nova-term-3"), Some("3"));
        assert_eq!(terminal_session("nova-term-tmux-0"), Some("tmux-0"), "a terminal still in tmux");
        assert_eq!(terminal_session("nova-term-"), None);
        assert_eq!(terminal_session("foot"), None);
    }
}
