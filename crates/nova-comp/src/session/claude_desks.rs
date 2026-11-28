// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which desktops had Claude open, so NovaOS opens it there again at start
//! (on the monitors, or with `--reopen-claude`).
//!
//! Claude Desktop cannot reconnect to a new compositor: its windows close
//! with NovaOS, while the agents of its SSH sessions keep running and wait
//! for it. Every desktop has a Claude profile of its own (`scripts/nova-claude`:
//! desktop N > 1 runs with `--user-data-dir=…/Claude-N`), so a window's
//! desktop is read from its process's command line: a window moved to another
//! desktop still reopens as the same profile. Closing Claude's window only
//! hides it (Claude stays in the tray), so a desktop counts while its process
//! lives, with a window or without one. The desktops are kept in
//! `$XDG_STATE_HOME/nova/claude.json`; at start Claude is launched on each,
//! and each window goes to its desktop when it shows.

use crate::state::NovaState;
use nova_core::{Command, WindowId};
use smithay::{reexports::wayland_server::Resource, wayland::shell::xdg::ToplevelSurface};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[derive(Debug, Default)]
pub struct ClaudeDesks {
    /// Open Claude windows: the desktop (index) of their profile, and their process.
    open: BTreeMap<WindowId, (usize, Option<i32>)>,
    /// Claude processes whose window closed while they went on (in the
    /// tray), and their desktop: Claude is still open there.
    hidden: BTreeMap<i32, usize>,
    /// Desktops Claude was launched on at start whose window has not shown yet.
    pending: BTreeSet<usize>,
    /// What the file holds, or is being written with.
    saved: BTreeSet<usize>,
    /// The file; without one nothing is read or written (headless runs, tests).
    path: Option<PathBuf>,
    /// Number of the last save, and of the last one written: saves run on a
    /// thread each, and an older one finishing late must not win.
    saves: u64,
    written: Arc<Mutex<u64>>,
}

impl ClaudeDesks {
    /// Claude Desktop has been opened in NovaOS: a window now, one in the
    /// tray, or desktops remembered from before.
    pub fn used(&self) -> bool {
        !self.open.is_empty() || !self.hidden.is_empty() || !self.saved.is_empty()
    }

    /// The desktops the previous run left in `path`.
    pub fn load(path: PathBuf) -> Self {
        let saved = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Self { saved, path: Some(path), ..Default::default() }
    }

    /// Desktops to launch Claude on now; their windows are awaited.
    pub fn reopen(&mut self) -> Vec<usize> {
        self.pending = self.saved.clone();
        self.pending.iter().copied().collect()
    }

    /// A Claude window of process `pid` showed; `desk` is its profile's
    /// desktop. Returns the desktop to move it to when Claude was reopened
    /// there at start.
    pub fn opened(&mut self, id: WindowId, desk: usize, pid: Option<i32>) -> Option<usize> {
        if self.open.insert(id, (desk, pid)).is_some() {
            return None;
        }
        if let Some(pid) = pid {
            self.hidden.remove(&pid);
        }
        let back = self.pending.remove(&desk).then_some(desk);
        self.save();
        back
    }

    /// A window closed (any window: only Claude's count). `alive` tells
    /// whether a process still runs its desktop's Claude: then the window
    /// was only hidden.
    pub fn closed(&mut self, id: WindowId, alive: impl Fn(i32, usize) -> bool) {
        let Some((desk, pid)) = self.open.remove(&id) else { return };
        if let Some(pid) = pid.filter(|&p| alive(p, desk)) {
            self.hidden.insert(pid, desk);
        }
        self.prune(alive);
        self.save();
    }

    /// Forget the hidden Claudes whose process has ended.
    fn prune(&mut self, alive: impl Fn(i32, usize) -> bool) {
        self.hidden.retain(|&pid, &mut desk| alive(pid, desk));
    }

    /// NovaOS ends: the list as it is now, written before the process exits
    /// (a save on a thread would not finish). Claude quit from the tray since
    /// its window closed is no longer counted.
    pub fn flush(&mut self, alive: impl Fn(i32, usize) -> bool) {
        self.prune(alive);
        let desks = self.desks();
        tracing::info!(?desks, "Claude's desktops for the next start");
        if desks == self.saved {
            return;
        }
        self.saved = desks.clone();
        let Some(path) = self.path.clone() else { return };
        let mut last = self.written.lock().unwrap_or_else(|e| e.into_inner());
        self.saves += 1;
        if let Err(err) = write(&path, &desks) {
            tracing::warn!(%err, path = %path.display(), "cannot save Claude's desktops");
        }
        *last = self.saves;
    }

    /// Desktops with a Claude window, hidden or still on its way.
    fn desks(&self) -> BTreeSet<usize> {
        self.open.values().map(|(d, _)| d).chain(&self.pending).chain(self.hidden.values()).copied().collect()
    }

    fn save(&mut self) {
        let desks = self.desks();
        if desks == self.saved {
            return;
        }
        self.saved = desks.clone();
        let Some(path) = self.path.clone() else { return };
        self.saves += 1;
        let (save, written) = (self.saves, self.written.clone());
        // The compositor does not wait on the disk.
        let spawned = nova_panic::spawn("save-claude-desks", move || {
            let mut last = written.lock().unwrap_or_else(|e| e.into_inner());
            if save < *last {
                return;
            }
            if let Err(err) = write(&path, &desks) {
                tracing::warn!(%err, path = %path.display(), "cannot save Claude's desktops");
            }
            *last = save;
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "no thread to save Claude's desktops");
        }
    }
}

fn write(path: &std::path::Path, desks: &BTreeSet<usize>) -> std::io::Result<()> {
    nova_paths::file::write_atomic(path, serde_json::to_string(desks).unwrap_or_default().as_bytes())
}

/// `$XDG_STATE_HOME/nova/claude.json`.
pub fn path() -> PathBuf {
    nova_paths::xdg::state_home().join("nova").join("claude.json")
}

/// The desktop (index) of the profile a Claude process runs: the usual
/// profile is desktop 1, `--user-data-dir=…/Claude-N` desktop N. Electron
/// rewrites its command line into one string, so arguments are split on
/// spaces too. None: unreadable, or a profile `nova-claude` did not make.
pub fn profile_desk(argv: &[OsString]) -> Option<usize> {
    let line = argv.iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return None;
    }
    let Some(dir) = line.split_whitespace().find_map(|a| a.strip_prefix("--user-data-dir=")) else { return Some(0) };
    let name = dir.trim_end_matches('/').rsplit('/').next()?;
    let n: usize = name.strip_prefix("Claude-")?.parse().ok()?;
    (n > 1).then(|| n - 1)
}

/// Process `pid` still runs the Claude of desktop `desk` (not an ended one,
/// nor another program that got its number).
pub fn runs_claude(pid: i32, desk: usize) -> bool {
    profile_desk(&crate::lock::cmdline(pid)) == Some(desk)
}

impl NovaState {
    /// Start Claude on every desktop it was open on when NovaOS last ended.
    /// No activation token: the windows must not pull the view to them.
    pub fn reopen_claude(&mut self) {
        let cmd = self.launch.resolve("claude");
        let desks = self.claude_desks.reopen();
        tracing::info!(?desks, "reopening Claude");
        for desk in desks {
            crate::programs::launch::spawn(cmd, &self.socket_name, desk + 1, None);
        }
    }

    /// A window got Claude's app id: remember its desktop, and put a window
    /// reopened at start on the desktop it belongs to.
    pub fn claude_window(&mut self, id: WindowId, surface: &ToplevelSurface) {
        let pid = surface.wl_surface().client().and_then(|c| c.get_credentials(&self.dh).ok()).map(|c| c.pid);
        let argv = pid.map(crate::lock::cmdline);
        let here = self.wm.desktop().window(id).map(|w| w.workspace).unwrap_or(0);
        let desk = argv.as_deref().and_then(profile_desk).unwrap_or(here);
        if let Some(workspace) = self.claude_desks.opened(id, desk, pid).filter(|&d| d != here) {
            self.exec(Command::MoveToWorkspace { id, workspace });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(parts: &[&str]) -> Vec<OsString> {
        parts.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_profile_names_the_desktop() {
        let cmd = "/usr/lib/claude-desktop/claude-desktop";
        assert_eq!(profile_desk(&argv(&[cmd, "--ozone-platform=wayland"])), Some(0), "the usual profile is desktop 1");
        assert_eq!(profile_desk(&argv(&[cmd, "--user-data-dir=/home/u/.config/Claude-2"])), Some(1));
        let rewritten = format!("{cmd} --ozone-platform=wayland --user-data-dir=/home/u/.config/Claude-3/");
        assert_eq!(profile_desk(&argv(&[&rewritten])), Some(2), "Electron's one-string command line");
        assert_eq!(profile_desk(&argv(&[cmd, "--user-data-dir=/tmp/claude-test"])), None, "not a desktop's profile");
        assert_eq!(profile_desk(&argv(&[cmd, "--user-data-dir=/x/Claude-1"])), None);
        assert_eq!(profile_desk(&[]), None, "process gone");
    }

    fn gone(_: i32, _: usize) -> bool {
        false
    }

    #[test]
    fn reopened_windows_go_back_once_and_the_list_follows_the_windows() {
        let mut d = ClaudeDesks { saved: [0, 2].into(), ..Default::default() };
        assert_eq!(d.reopen(), vec![0, 2]);
        assert_eq!(d.opened(WindowId(5), 2, None), Some(2), "Claude of desktop 3 goes there");
        assert_eq!(d.desks(), [0, 2].into(), "desktop 1's window is still on its way");
        assert_eq!(d.opened(WindowId(5), 2, None), None, "a window is placed once");
        assert_eq!(d.opened(WindowId(6), 0, None), Some(0));
        assert_eq!(d.opened(WindowId(7), 0, None), None, "a second window of a profile stays where it opened");
        d.closed(WindowId(6), gone);
        assert_eq!(d.desks(), [0, 2].into(), "desktop 1 still has a Claude window");
        d.closed(WindowId(7), gone);
        d.closed(WindowId(99), gone);
        assert_eq!(d.desks(), [2].into());
        assert_eq!(d.opened(WindowId(8), 1, None), None, "a window opened later stays put");
        assert_eq!(d.desks(), [1, 2].into());
    }

    #[test]
    fn claude_in_the_tray_is_still_open() {
        let running = std::cell::RefCell::new(BTreeSet::from([(40, 1), (30, 0)]));
        let alive = |pid, desk| running.borrow().contains(&(pid, desk));
        let mut d = ClaudeDesks::default();
        d.opened(WindowId(1), 1, Some(40));
        d.opened(WindowId(2), 0, Some(30));
        d.closed(WindowId(1), alive);
        d.closed(WindowId(2), alive);
        assert_eq!(d.desks(), [0, 1].into(), "both windows hid, both Claudes run");
        d.opened(WindowId(3), 1, Some(40));
        d.closed(WindowId(3), alive);
        assert_eq!(d.desks(), [0, 1].into(), "shown from the tray and hidden again");
        running.borrow_mut().remove(&(30, 0));
        d.flush(alive);
        assert_eq!(d.desks(), [1].into(), "Claude of desktop 1 was quit from the tray");
        assert_eq!(d.saved, [1].into());
        d.opened(WindowId(4), 2, Some(50));
        d.closed(WindowId(4), alive);
        assert_eq!(d.desks(), [1].into(), "a window whose process ended with it was quit");
    }

    #[test]
    fn the_file_keeps_the_last_save() {
        let dir = std::env::temp_dir().join(format!("nova-claude-desks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("nova/claude.json");
        let mut d = ClaudeDesks::load(path.clone());
        assert!(d.reopen().is_empty(), "no file: nothing to reopen");
        d.opened(WindowId(1), 1, None);
        d.opened(WindowId(2), 0, None);
        d.closed(WindowId(1), gone);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while *d.written.lock().unwrap() < d.saves && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[0]");
        assert_eq!(ClaudeDesks::load(path.clone()).reopen(), vec![0]);
        std::fs::write(&path, "not json").unwrap();
        assert!(ClaudeDesks::load(path).reopen().is_empty(), "a broken file reopens nothing");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
