// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Стол агента»: the agent's own NovaOS in a window of the user's
//! (`nova_ipc::Request::AgentDesk`). This compositor starts it as an app
//! (`nova-comp --backend winit --agent-desk`), finds its window, closes it,
//! and tells where its sockets are. How the nested one runs is [`nested`],
//! which program it is [`exe`].
//!
//! Nothing here runs on its own: it acts on a request, and a desk that ends
//! (its window closed) is noticed at the next request.

pub mod exe;
pub mod home;
pub mod nested;
pub mod testing;

use crate::state::NovaState;
use nova_core::{Command, Rect, WindowId};
use nova_settings::testing::TestingModel;
use smithay::reexports::wayland_server::{protocol::wl_surface::WlSurface, Resource};
use nova_ipc::{DeskAction, DeskInfo};
use std::{ffi::OsStr, path::PathBuf, time::Instant};

/// The window's title among the user's windows.
pub const TITLE: &str = "Стол агента";
/// Its Wayland app id: how this compositor finds it.
pub const APP_ID: &str = "nova-agent-desk";
/// Share of the active monitor's work area the window takes by default.
const SHARE: f32 = 0.7;
/// Smallest size the desk opens at: a desktop with a dock and a window.
const MIN_SIZE: (u32, u32) = (800, 560);
/// Largest size asked for: twice a 4K monitor is a mistake.
const MAX_SIZE: (u32, u32) = (7680, 4320);

/// What this compositor remembers of the desk it started.
#[derive(Debug)]
pub struct AgentDesk {
    /// Design tokens the nested NovaOS draws with (this one's `--tokens`).
    tokens: PathBuf,
    /// The process it started, and when.
    started: Option<(u32, Instant)>,
    /// The size it was opened at, for its window when it maps (logical).
    size: Option<(u32, u32)>,
    testing_windows: std::collections::HashSet<WindowId>,
    accounts: Vec<String>,
    accounts_loading: bool,
}

impl AgentDesk {
    pub fn new(tokens: PathBuf) -> Self {
        Self { tokens, started: None, size: None, testing_windows: Default::default(), accounts: Vec::new(), accounts_loading: false }
    }
}

/// The frame of a window whose content is `size`, with a title bar of
/// `titlebar`, centred in work area `area` and kept inside it.
pub fn centred(size: (u32, u32), titlebar: f32, area: Rect) -> Rect {
    let w = (size.0 as f32).min(area.w);
    let h = (size.1 as f32 + titlebar).min(area.h);
    Rect::new(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h)
}

/// The window size for a request: what was asked (within limits), else
/// [`SHARE`] of the work area `area` (logical width, height).
pub fn size_for(asked: (Option<u32>, Option<u32>), area: (f32, f32)) -> (u32, u32) {
    let share = |v: f32, min: u32| ((v * SHARE).round() as u32).max(min);
    let w = asked.0.unwrap_or_else(|| share(area.0, MIN_SIZE.0)).clamp(MIN_SIZE.0, MAX_SIZE.0);
    let h = asked.1.unwrap_or_else(|| share(area.1, MIN_SIZE.1)).clamp(MIN_SIZE.1, MAX_SIZE.1);
    (w, h)
}

/// The command line that starts the desk.
pub fn argv(exe: &OsStr, size: (u32, u32), tokens: &OsStr, commands: &crate::programs::launch::Commands) -> Vec<std::ffi::OsString> {
    let mut argv: Vec<std::ffi::OsString> = vec![exe.into(), "--backend".into(), "winit".into(), "--agent-desk".into()];
    argv.extend(["--size".into(), format!("{}x{}", size.0, size.1).into(), "--tokens".into(), tokens.into()]);
    // The dock's apps start as on the user's desktop (the scripts keep
    // the agent desk's profiles apart, see `nested`).
    for (flag, cmd) in [("--terminal", "terminal"), ("--claude", "claude"), ("--browser", "browser")].map(|(f, c)| (f, commands.resolve(c))) {
        argv.extend([flag.into(), cmd.into()]);
    }
    argv
}

/// Whether `pid` is still a nested NovaOS (and not a new process that got
/// its number).
fn alive(pid: u32) -> bool {
    std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|cmd| cmd.split(|b| *b == 0).any(|arg| arg == b"--agent-desk"))
}

impl NovaState {
    /// Answer `nova_ipc::Request::AgentDesk`.
    pub fn agent_desk(&mut self, action: DeskAction, width: Option<u32>, height: Option<u32>) -> Result<DeskInfo, String> {
        match action {
            DeskAction::Status => {}
            DeskAction::Open => self.open_agent_desk((width, height))?,
            DeskAction::Close => self.close_agent_desk(),
        }
        Ok(self.agent_desk_info())
    }

    fn agent_desk_info(&mut self) -> DeskInfo {
        if self.agent_desk.started.is_some_and(|(pid, _)| !alive(pid)) {
            self.agent_desk.started = None;
        }
        let window = self.agent_desk_window();
        let pid = self.agent_desk.started.map(|(pid, _)| pid);
        DeskInfo {
            running: window.is_some() || pid.is_some(),
            window: window.map(|w| w.0),
            pid,
            wayland: nova_ipc::agent_desk_wayland(Some(&self.socket_name)),
            socket: nova_ipc::agent_desk_socket(Some(&self.socket_name)).to_string_lossy().into_owned(),
        }
    }

    /// The desk's window among this compositor's, the newest if several.
    fn agent_desk_window(&self) -> Option<WindowId> {
        self.wm.desktop().all_windows().filter(|&id| self.wm.app_id(id) == APP_ID).max()
    }

    /// Start the desk on the active desktop; one that runs comes forward.
    fn open_agent_desk(&mut self, asked: (Option<u32>, Option<u32>)) -> Result<(), String> {
        if let Some(id) = self.agent_desk_window() {
            let workspace = self.testing_workspace();
            self.exec(nova_core::Command::MoveToWorkspace { id, workspace });
            return Ok(());
        }
        if self.agent_desk.started.is_some_and(|(pid, _)| alive(pid)) {
            return Ok(());
        }
        let area = self.wm.desktop().config().work_area;
        let size = size_for(asked, (area.w, area.h));
        let own = std::env::current_exe().map_err(|e| format!("cannot find nova-comp: {e}"))?;
        let exe = exe::choose(&own).inspect_err(|e| tracing::warn!("agent desk: {e}"))?;
        if exe.moved.is_some() {
            tracing::warn!(own = %own.display(), exe = %exe.exe.display(), "agent desk: this release was removed, starting the installed one");
        }
        let argv: Vec<_> = argv(exe.exe.as_os_str(), size, self.agent_desk.tokens.as_os_str(), &self.launch).iter().map(|a| exe.arg(a)).collect();
        let argv: Vec<String> = argv.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        let proxy = nova_ipc::agent_desk_socket(Some(&self.socket_name));
        let argv = self.testing_argv(argv, &proxy)?;
        let workspace = self.testing_workspace() + 1;
        let env = nova_launch::Env { socket: Some(&self.socket_name), workspace: Some(workspace), activation: None };
        let pid = nova_launch::launch(&argv, &env).map_err(|e| format!("cannot start the agent desk: {e}"))?;
        tracing::info!(pid, w = size.0, h = size.1, "agent desk starting");
        self.agent_desk.started = Some((pid, Instant::now()));
        self.agent_desk.size = Some(size);
        Ok(())
    }

    /// A window of the desk maps (its first commit, before its first
    /// configure): it opens at the size asked for, centred, rather than
    /// at the size of any new window.
    pub fn agent_desk_mapped(&mut self, id: WindowId) {
        let Some(size) = self.agent_desk.size.take() else { return };
        let Some(w) = self.wm.desktop().window(id) else { return };
        let (output, framed) = (w.output, w.framed());
        let area = self.wm.desktop().output(output).map_or(self.wm.desktop().config().work_area, |o| o.config().work_area);
        let titlebar = crate::windows::decor::frame_size((0, 0), self.wm.decor(id, framed)).1;
        self.exec(nova_core::Command::ResizeTo { id, frame: centred(size, titlebar, area) });
    }

    /// Close the desk's window, as its close button does; one still
    /// starting (no window yet) is told to end.
    fn close_agent_desk(&mut self) {
        if let Some(id) = self.agent_desk_window() {
            self.exec(nova_core::Command::Close(id));
        } else if let Some((pid, _)) = self.agent_desk.started.filter(|(pid, _)| alive(*pid)) {
            // SAFETY: a plain signal to a process of ours, checked just above.
            unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        }
        self.agent_desk.started = None;
    }
}


impl NovaState {
    pub fn testing_model(&self) -> TestingModel {
        let chosen = &self.settings.testing().user;
        let own = std::env::var("USER").unwrap_or_default();
        let mut names = vec![format!("Моя учётная запись ({own})")];
        names.extend(self.agent_desk.accounts.iter().filter(|n| *n != &own).cloned());
        if !chosen.is_empty() && chosen != &own && !names.contains(chosen) { names.push(chosen.clone()); }
        let account = names.iter().position(|n| n == chosen).unwrap_or(0);
        TestingModel { workspace: self.settings.testing().workspace(), accounts: names, account }
    }

    /// Index of the agent's desktop: the user's desktop of the number chosen
    /// in Settings, added if missing. Desktops of their own («Мониторинг»)
    /// are not counted, so it is never one of them and keeps its place when
    /// one comes or goes.
    pub fn testing_workspace(&mut self) -> usize {
        let n = self.settings.testing().workspace();
        self.exec(Command::EnsureWorkspaces(n));
        let desktop = self.wm.desktop();
        desktop.user_workspace(n - 1).unwrap_or(desktop.workspace_count() - 1)
    }

    pub fn mark_testing_window(&mut self, id: WindowId) {
        self.agent_desk.testing_windows.insert(id);
    }

    pub fn forget_testing_window(&mut self, id: WindowId) {
        self.agent_desk.testing_windows.remove(&id);
    }

    pub fn is_testing_window(&self, id: WindowId) -> bool {
        self.agent_desk.testing_windows.contains(&id) || testing::app(self.wm.app_id(id))
    }

    pub fn place_testing_windows(&mut self) {
        let workspace = self.testing_workspace();
        let ids: Vec<_> = self.wm.desktop().all_windows().filter(|&id| self.is_testing_window(id)).collect();
        for id in ids { self.exec(Command::MoveToWorkspace { id, workspace }); }
    }

    /// Called before a toplevel exists, so opening a test cannot steal the keyboard even briefly.
    pub fn testing_surface(&self, surface: &WlSurface) -> bool {
        if std::env::var_os("NOVA_AGENT_DESK").is_some() { return false; }
        let Some(client) = surface.client() else { return false; };
        let Ok(creds) = self.dh.backend_handle().get_client_credentials(client.id()) else { return false; };
        let Ok(bytes) = std::fs::read(format!("/proc/{}/cmdline", creds.pid)) else { return false; };
        // A cross-account launcher opens the Wayland connection before changing uid.
        let args: Vec<String> = bytes.split(|b| *b == 0).filter(|s| !s.is_empty()).map(|s| String::from_utf8_lossy(s).into_owned()).collect();
        testing::command(&args) || args.iter().any(|a| a.ends_with("/nova-test-user")) && args.iter().any(|a| a == "--agent-desk" || a == "--stand")
    }

    pub fn place_testing_window(&mut self, id: WindowId) {
        if std::env::var_os("NOVA_AGENT_DESK").is_some() || !self.is_testing_window(id) { return; }
        let workspace = self.testing_workspace();
        self.exec(Command::MoveToWorkspace { id, workspace });
    }

    /// Wrap the compositor in the root broker's explicit account launcher when configured.
    pub fn testing_argv(&self, argv: Vec<String>, proxy: &std::path::Path) -> Result<Vec<String>, String> {
        let user = &self.settings.testing().user;
        let own = user.is_empty() || std::env::var("USER").as_ref() == Ok(user);
        if own {
            let helper = testing::script("nova-test-session", self.shell.tokens())?;
            let mut out = vec!["/usr/bin/python3".into(), "-I".into(), helper.to_string_lossy().into_owned(), "--".into()];
            out.extend(argv);
            return Ok(out);
        }
        let helper = testing::script("nova-test-user", self.shell.tokens())?;
        let sudo = nova_launch::beside("nova-sudo").ok_or("nova-sudo is not installed")?;
        // SAFETY: getuid has no preconditions and does not change the process.
        let uid = unsafe { libc::getuid() };
        let runtime = std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default());
        let mut out = vec![sudo.to_string_lossy().into_owned(),
            "/usr/bin/python3".into(), "-I".into(), helper.to_string_lossy().into_owned(),
            "--owner".into(), uid.to_string(), "--user".into(), user.clone(),
            "--outer".into(), runtime.join(&self.socket_name).to_string_lossy().into_owned(),
            "--display-socket".into(), nova_ipc::agent_dir_for(Some(&self.socket_name))
                .join(nova_ipc::AGENT_WAYLAND).to_string_lossy().into_owned(),
            "--proxy".into(), proxy.to_string_lossy().into_owned(),
            "--settings".into(), crate::settings::Settings::path().to_string_lossy().into_owned(), "--".into()];
        out.extend(argv); Ok(out)
    }
}

impl NovaState {
    /// The launch plan of a test command, before the caller applies its cage.
    pub fn testing_command(&self, command_line: &str) -> Option<Result<(Vec<String>, std::path::PathBuf), String>> {
        if std::env::var_os("NOVA_AGENT_DESK").is_some() { return None; }
        let argv = nova_launch::words(command_line);
        if !testing::command(&argv) { return None; }
        let proxy = if let Some(i) = argv.iter().position(|a| a == "--stand") {
            let Some(name) = argv.get(i + 1) else { return Some(Err("stand name is missing".into())); };
            nova_ipc::stand_socket(Some(&self.socket_name), name)
        } else { nova_ipc::agent_desk_socket(Some(&self.socket_name)) };
        Some(self.testing_argv(argv, &proxy).map(|argv| (argv, proxy)))
    }

    /// Trusted desktop requests (agents still use their normal spawn/cage path).
    pub fn spawn_testing(&mut self, command_line: &str) -> Option<Result<(), String>> {
        self.testing_command(command_line).map(|plan| plan.and_then(|(argv, _)| {
            let workspace = self.testing_workspace() + 1;
            let env = nova_launch::Env { socket: Some(&self.socket_name), workspace: Some(workspace), activation: None };
            nova_launch::launch(&argv, &env).map(|_| ()).map_err(|e| e.to_string())
        }))
    }
}

impl NovaState {
    pub fn check_testing_accounts(&mut self) {
        if self.agent_desk.accounts_loading { return; }
        self.agent_desk.accounts_loading = true;
        let (send, recv) = smithay::reexports::calloop::channel::channel();
        if let Err(error) = self.loop_handle.insert_source(recv, |event, _, state| {
            if let smithay::reexports::calloop::channel::Event::Msg(accounts) = event {
                state.agent_desk.accounts = accounts;
                state.agent_desk.accounts_loading = false;
                state.frame.redraw(crate::frame::clock::Redraw::Settings);
            }
        }) {
            self.agent_desk.accounts_loading = false;
            tracing::warn!(error = %error.error, "cannot watch testing accounts");
            return;
        }
        if let Err(error) = crate::fs::offload::run("nova-testing-accounts", move || { let _ = send.send(testing::accounts()); }) {
            self.agent_desk.accounts_loading = false;
            tracing::warn!(%error, "cannot read testing accounts");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desk_takes_most_of_the_work_area_unless_asked() {
        assert_eq!(size_for((None, None), (1896.0, 934.0)), (1327, 654));
        assert_eq!(size_for((Some(1600), Some(1000)), (1896.0, 934.0)), (1600, 1000), "asked: as asked");
        assert_eq!(size_for((Some(10), None), (1000.0, 600.0)), (800, 560), "never too small");
        assert_eq!(size_for((Some(100_000), Some(100_000)), (1000.0, 600.0)), MAX_SIZE);
    }

    #[test]
    fn the_desk_window_is_centred_in_the_work_area() {
        let area = Rect::new(12.0, 50.0, 1896.0, 934.0);
        assert_eq!(centred((1600, 800), 44.0, area), Rect::new(160.0, 95.0, 1600.0, 844.0));
        assert_eq!(centred((4000, 3000), 44.0, area), area, "never larger than the work area");
    }

    #[test]
    fn the_desk_starts_as_a_nested_novaos_with_the_dock_apps_of_this_one() {
        let commands = crate::programs::launch::Commands::with("/x/nova-term".into(), "nova-claude".into(), "nova-browser --new-window".into());
        let argv = argv(OsStr::new("/bin/nova-comp"), (1600, 1000), OsStr::new("/t.json"), &commands);
        let argv: Vec<&str> = argv.iter().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(&argv[..4], ["/bin/nova-comp", "--backend", "winit", "--agent-desk"]);
        assert!(argv.windows(2).any(|w| w == ["--size", "1600x1000"]));
        assert!(argv.windows(2).any(|w| w == ["--tokens", "/t.json"]));
        assert!(argv.windows(2).any(|w| w == ["--browser", "nova-browser --new-window"]), "a command line stays one argument");
    }

    #[test]
    fn only_a_nested_novaos_counts_as_alive() {
        assert!(!alive(std::process::id()), "this test is no agent desk");
        assert!(!alive(u32::MAX));
    }
}
