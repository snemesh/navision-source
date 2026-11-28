// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The power menu of the top bar: restart NovaOS, quit to the text console,
//! reboot or power off the computer.
//!
//! Restart and quit end the event loop. `scripts/nova-session` starts the
//! shell again when the compositor exits with the code it passed in
//! `--restart-exit`; any other exit returns to the console it was run from.
//! Reboot and power off go through logind (`systemctl`), which lets the user
//! of the active local session do them without a password.

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_shell_ui::PowerAction;
use smithay::{backend::session::libseat::LibSeatSession, reexports::calloop::channel};
use std::process::{Command, Stdio};

/// The login session NovaOS runs in, and how the power menu ends it.
pub struct Session {
    /// Seat session on a real TTY (VT switching).
    libseat: Option<LibSeatSession>,
    /// Our VT has the monitors and the input devices; the TTY backend
    /// clears it while another console has them.
    active: bool,
    /// Exit code that makes `nova-session` start NovaOS again, and whether
    /// the loop was stopped for that.
    restart_exit: Option<i32>,
    restart: bool,
    /// A restart that waits for the agents (`crate::agent::pending_restart`).
    pending: crate::agent::pending_restart::machine::Pending,
    /// The wake for an update's restart that waits for the user to be away.
    away_wake: Option<smithay::reexports::calloop::RegistrationToken>,
}

impl Session {
    /// No seat session until the TTY backend opens one.
    pub fn new(restart_exit: Option<i32>) -> Self {
        Self { libseat: None, active: true, restart_exit, restart: false, pending: Default::default(), away_wake: None }
    }

    /// The TTY backend opened the seat session.
    pub fn set_libseat(&mut self, seat: LibSeatSession) {
        self.libseat = Some(seat);
    }

    /// The seat session, to switch consoles; none but on a real TTY.
    pub fn libseat(&mut self) -> Option<&mut LibSeatSession> {
        self.libseat.as_mut()
    }

    /// Our VT has the monitors and the input devices.
    pub fn active(&self) -> bool {
        self.active
    }

    /// The TTY backend: another console took them (`false`) or gave them back.
    pub fn set_active(&mut self, active: bool) {
        self.active = active;
    }

    /// NovaOS runs under `nova-session`, which starts it again.
    pub fn can_restart(&self) -> bool {
        self.restart_exit.is_some()
    }

    /// The loop ends for a restart: what is pending is dropped.
    pub fn mark_restart(&mut self) {
        self.pending.cancel();
        self.restart = true;
    }

    /// A restart was asked for.
    pub fn restarting(&self) -> bool {
        self.restart
    }

    /// The exit code to end with: `nova-session`'s restart code once a
    /// restart was asked for.
    pub fn exit_code(&self) -> Option<i32> {
        self.restart.then_some(self.restart_exit).flatten()
    }

    /// The restart that waits for the agents.
    pub fn pending(&mut self) -> &mut crate::agent::pending_restart::machine::Pending {
        &mut self.pending
    }

    pub fn pending_armed(&self) -> bool {
        self.pending.armed()
    }

    /// The pending restart as it is, to look at.
    pub fn pending_now(&self) -> &crate::agent::pending_restart::machine::Pending {
        &self.pending
    }

    /// Where the wake for the user being away is kept while armed.
    pub fn away_wake(&mut self) -> &mut Option<smithay::reexports::calloop::RegistrationToken> {
        &mut self.away_wake
    }
}

pub struct PowerMenu {
    /// Full name, and `login@host` under it.
    name: String,
    account: String,
    /// The action waiting for confirmation.
    confirm: Option<PowerAction>,
    /// Why the last action failed.
    error: String,
    /// Claude Desktop's local sessions, which a restart stops; counted off
    /// the main thread as the menu opens.
    local_claude: usize,
    /// The programs a restart starts again (`reopen`), as the menu opened.
    reopen: Vec<String>,
}

impl PowerMenu {
    /// The action waiting for «Да», if any.
    pub fn confirm(&self) -> Option<PowerAction> {
        self.confirm
    }

    /// How many local Claude sessions a restart would cut.
    pub fn set_local_claude(&mut self, n: usize) {
        self.local_claude = n;
    }

    fn new() -> Self {
        let login = std::env::var("USER").unwrap_or_default();
        let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default().trim().to_owned();
        let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
        let name = full_name(&passwd, &login).unwrap_or_else(|| login.clone());
        let account = if host.is_empty() { login } else { format!("{login}@{host}") };
        Self { name, account, confirm: None, error: String::new(), local_claude: 0, reopen: Vec::new() }
    }
}

/// The GECOS name of `login` in the password database, if it has one.
fn full_name(passwd: &str, login: &str) -> Option<String> {
    passwd
        .lines()
        .map(|line| line.split(':').collect::<Vec<_>>())
        .find(|f| f.len() > 4 && f[0] == login)
        .map(|f| f[4].split(',').next().unwrap_or("").trim().to_owned())
        .filter(|name| !name.is_empty())
}

impl NovaState {
    pub fn open_power(&mut self) {
        self.close_control();
        self.close_pop();
        self.close_window_menu();
        let mut menu = PowerMenu::new();
        menu.reopen = self.reopen_names();
        *self.shell.power_mut() = Some(menu);
        self.ui_sound(nova_sound::Sound::Panel, 0);
        self.count_local_claude();
        self.frame.redraw(Redraw::Power);
    }

    /// What the power menu shows, while it is open.
    pub fn power_view(&self) -> Option<nova_shell_ui::PowerView<'_>> {
        let p = self.shell.power().as_ref()?;
        Some(nova_shell_ui::PowerView {
            name: &p.name,
            account: &p.account,
            can_restart: self.session.can_restart(),
            confirm: p.confirm,
            error: &p.error,
            pending: self.pending_restart_view(),
            pending_update: self.pending_update(),
            working: self.shell.agents().seen().working().unwrap_or(0),
            local_claude: p.local_claude,
            reopen: &p.reopen,
            quit_restarts: self.backend.as_ref().is_some_and(|b| b.quit_restarts()),
        })
    }

    pub fn close_power(&mut self) {
        if self.shell.power_mut().take().is_some() {
            self.frame.redraw(Redraw::Power);
        }
    }

    /// A menu item was clicked: ask to confirm it.
    pub fn pick_power(&mut self, action: PowerAction) {
        if let Some(menu) = self.shell.power_mut() {
            menu.confirm = Some(action);
            menu.error.clear();
            self.frame.redraw(Redraw::Power);
        }
    }

    pub fn confirm_power(&mut self) {
        let Some(action) = self.shell.power().as_ref().and_then(|m| m.confirm) else { return };
        tracing::info!(?action, "power menu");
        match action {
            PowerAction::RestartShell => self.restart_now(),
            PowerAction::RestartWhenIdle => {
                if let Some(menu) = self.shell.power_mut() {
                    menu.confirm = None;
                }
                if let Err(err) = self.arm_restart(crate::agent::pending_restart::machine::Kind::AfterAgents) {
                    if let Some(menu) = self.shell.power_mut() {
                        menu.error = err;
                    }
                }
                self.frame.redraw(Redraw::Power);
            }
            PowerAction::ExitToConsole => self.loop_signal.stop(),
            PowerAction::Reboot => self.systemctl("reboot"),
            PowerAction::PowerOff => self.systemctl("poweroff"),
        }
    }

    /// Ask logind to reboot, power off or sleep. `systemctl` waits on
    /// D-Bus, so it runs on a thread; a refusal comes back to the menu, or
    /// to the lock screen it was pressed on.
    pub(crate) fn systemctl(&mut self, verb: &'static str) {
        let (tx, rx) = channel::channel::<String>();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg(err) = event {
                tracing::warn!(%err, "power action refused");
                if state.lock.hides_desktop() {
                    state.lock_says(err.clone());
                }
                if let Some(menu) = state.shell.power_mut() {
                    menu.confirm = None;
                    menu.error = err;
                    state.frame.redraw(Redraw::Power);
                }
            }
        });
        if let Err(err) = inserted {
            tracing::warn!(error = %err.error, "cannot watch systemctl");
        }
        let spawned = nova_panic::spawn("systemctl", move || {
            // No password prompt: the compositor's stdin is the TTY under the desktop.
            let out = Command::new("systemctl").args(["--no-ask-password", verb]).stdin(Stdio::null()).output();
            let err = match out {
                Ok(o) if o.status.success() => return,
                Ok(o) => {
                    let text = String::from_utf8_lossy(&o.stderr).trim().to_owned();
                    if text.is_empty() { format!("systemctl {verb}: {}", o.status) } else { text }
                }
                Err(err) => format!("systemctl: {err}"),
            };
            let _ = tx.send(err);
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "no thread to run systemctl");
            if let Some(menu) = self.shell.power_mut() {
                menu.confirm = None;
                menu.error = format!("systemctl: {err}");
                self.frame.redraw(Redraw::Power);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::full_name;

    #[test]
    fn full_name_comes_from_gecos() {
        let passwd = "root:x:0:0:root:/root:/bin/bash\ndemo:x:1000:1000:developer developer,,,:/home/user:/bin/bash\nbot:x:1001:1001::/home/bot:/bin/sh\n";
        assert_eq!(full_name(passwd, "demo").as_deref(), Some("developer developer"));
        assert_eq!(full_name(passwd, "bot"), None, "empty GECOS falls back to the login");
        assert_eq!(full_name(passwd, "nobody"), None);
    }

    // T65: where the backend says quitting starts NovaOS again for the one
    // who connects next ([`crate::backend::Backend::quit_restarts`]), the
    // menu shows «Перезапустить стол», and confirming it still ends the
    // loop. `power_view` and `confirm_power` need the whole compositor's
    // state, so their paths are read as written.

    /// This file before its tests.
    fn code() -> &'static str {
        let text = include_str!("power.rs");
        text.split("#[cfg(test)]").next().unwrap_or(text)
    }

    /// The text of `code` from `from` up to the next `until` after it.
    fn part(from: &str, until: &str) -> &'static str {
        let code = code();
        let start = code.find(from).unwrap_or_else(|| panic!("{from:?} is not in session/power.rs"));
        let rest = &code[start..];
        let end = rest[from.len()..].find(until).map_or(rest.len(), |e| e + from.len());
        &rest[..end]
    }

    #[test]
    fn t65_the_menu_asks_the_backend_whether_quitting_restarts() {
        let view = part("pub fn power_view", "pub fn close_power");
        assert!(view.contains("quit_restarts()"), "what the menu says of quitting is the backend's to tell:\n{view}");
        assert!(!view.contains("quit_restarts: false"), "not a constant:\n{view}");
    }

    #[test]
    fn t65_confirming_it_still_ends_the_loop_and_says_so() {
        let confirm = part("pub fn confirm_power", "pub(crate) fn systemctl");
        assert!(confirm.contains("tracing::info!(?action, \"power menu\")"), "the choice is logged:\n{confirm}");
        let quit = part("PowerAction::ExitToConsole =>", "PowerAction::Reboot");
        assert!(quit.contains("loop_signal.stop()"), "the desk ends; the client brings a new one:\n{quit}");
    }
}
