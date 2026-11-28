// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Programs that do not come back after a restart of NovaOS by themselves —
//! GTK, Chrome and Electron, X11 apps — are started again by NovaOS, and
//! the layout snapshot puts their windows where they were (as macOS opens
//! an app's windows again; docs/adr/0004-foreign-windows-survive-restart.md).
//!
//! What counts: a program NovaOS itself started for the user (the dock's
//! browser, an installed app from the command bar or «Программы»), while it
//! has a window open. Programs started from a terminal or by an agent's
//! script are not started again, nor are terminals and Claude (they have
//! ways of their own) or NovaOS's own apps (they reconnect).
//!
//! A restart within one session only: the snapshot names the `nova-hold`
//! that wrote it, and a new login has another. A process that is gone is
//! started again at once; one that still lives is awaited on its pidfd — it
//! connects again (Qt 6), and nothing is done, or it ends, and it is
//! started. Nothing runs between: no timer, no polling.

pub mod launch;

use crate::state::NovaState;
use launch::{fate, Fate, How, Launch};
use smithay::reexports::calloop::{
    generic::Generic, Interest, Mode, PostAction, RegistrationToken,
};
use std::{
    collections::{BTreeSet, HashMap},
    sync::OnceLock,
};

#[derive(Default)]
pub struct Reopen {
    /// Programs this NovaOS started, or found living on from the last
    /// one, by pid.
    launched: HashMap<u32, Launch>,
    /// Which launch a window's process belongs to — the pid of itself or of
    /// the ancestor NovaOS started — looked up once per process.
    owners: HashMap<u32, Option<u32>>,
    /// Launches of the last run whose process still lives, and the watch on
    /// its end.
    awaiting: HashMap<u32, (Launch, RegistrationToken)>,
}

/// This session's `nova-hold`: its pid and start, `None` without one (a
/// NovaOS run by hand or in a check without it).
pub fn hold() -> Option<String> {
    static HOLD: OnceLock<Option<String>> = OnceLock::new();
    HOLD.get_or_init(|| {
        let pid: u32 = std::env::var("NOVA_HOLD_PID").ok()?.parse().ok()?;
        let start = crate::fs::procfs::start_time(&crate::fs::procfs::stat(pid))?;
        Some(format!("{pid}:{start}"))
    })
    .clone()
}

/// When process `pid` started, if it lives.
fn started(pid: u32) -> Option<u64> {
    crate::fs::procfs::start_time(&crate::fs::procfs::stat(pid))
}

impl NovaState {
    /// NovaOS started `pid` for the user as `how`, called `name`.
    pub fn reopen_launched(&mut self, pid: u32, name: &str, how: How, workspace: usize) {
        let Some(start) = started(pid) else { return };
        self.reopen.owners.retain(|_, owner| owner.is_some());
        self.reopen.launched.insert(pid, Launch { pid, start, name: name.to_owned(), how, workspace });
    }

    /// The launch process `pid` is of: itself, or the nearest ancestor
    /// NovaOS started (an app may run its window in a child).
    pub fn reopen_owner(&mut self, pid: u32) -> Option<u32> {
        if let Some(owner) = self.reopen.owners.get(&pid) {
            return *owner;
        }
        let me = std::process::id();
        let mut p = pid;
        let owner = loop {
            if self.reopen.launched.contains_key(&p) {
                break Some(p);
            }
            match crate::fs::procfs::parent_pid(&crate::fs::procfs::stat(p)) {
                Some(parent) if parent > 1 && parent != me && parent != p => p = parent,
                _ => break None,
            }
        };
        self.reopen.owners.insert(pid, owner);
        owner
    }

    /// The launches to keep in the snapshot: those with a window open now,
    /// and those of the last run still awaited. Launches with no window
    /// whose process is gone are forgotten.
    pub fn reopen_keep(&mut self) -> Vec<Launch> {
        let ids: Vec<_> = self.wm.windows().map(|(id, _)| id).collect();
        let pids: BTreeSet<u32> = ids.into_iter().filter_map(|id| self.window_pid(id)).collect();
        self.reopen.owners.retain(|pid, _| pids.contains(pid));
        let owners: BTreeSet<u32> = pids.into_iter().filter_map(|pid| self.reopen_owner(pid)).collect();
        self.reopen.launched.retain(|pid, l| owners.contains(pid) || started(*pid) == Some(l.start));
        let mut keep: Vec<Launch> = self.reopen.launched.values().filter(|l| owners.contains(&l.pid)).cloned().collect();
        keep.extend(self.reopen.awaiting.values().map(|(l, _)| l.clone()));
        keep.sort_by_key(|l| l.pid);
        keep
    }

    /// The names of the programs a restart now would start again.
    pub fn reopen_names(&mut self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for l in self.reopen_keep() {
            if !names.contains(&l.name) {
                names.push(l.name);
            }
        }
        names
    }

    /// At start: the launches the last NovaOS of this session kept (`hold`
    /// is whose they were).
    pub fn reopen_start(&mut self, hold: Option<String>, launches: Vec<Launch>) {
        if hold.is_none() || hold != self::hold() {
            if !launches.is_empty() {
                tracing::info!(n = launches.len(), "reopen: a new session, the last one's programs are not started again");
            }
            return;
        }
        for l in launches {
            match fate(&l, started(l.pid)) {
                Fate::Start => self.reopen_run(l),
                Fate::Await => self.reopen_await(l),
            }
        }
    }

    /// Wait for `l`'s process to end: its pidfd turns readable then.
    fn reopen_await(&mut self, l: Launch) {
        let pid = l.pid;
        let fd = match nova_launch::pidfd(pid) {
            Ok(fd) => fd,
            // Gone between the look and the descriptor.
            Err(_) => return self.reopen_run(l),
        };
        let inserted = self.loop_handle.insert_source(Generic::new(fd, Interest::READ, Mode::Level), move |_, _, state: &mut NovaState| {
            if let Some((l, _)) = state.reopen.awaiting.remove(&pid) {
                tracing::info!(pid, name = %l.name, "reopen: the program ended without coming back");
                state.reopen_run(l);
            }
            Ok(PostAction::Remove)
        });
        match inserted {
            Ok(token) => {
                tracing::info!(pid, name = %l.name, "reopen: still running, waiting for it to come back or end");
                self.reopen.awaiting.insert(pid, (l, token));
            }
            Err(err) => tracing::warn!(error = %err.error, pid, "reopen: cannot watch the program; not started again"),
        }
    }

    /// A client of process `pid` connected: a program awaited came back by
    /// itself, and is kept as it is.
    pub fn reopen_connected(&mut self, pid: u32) {
        if let Some((l, token)) = self.reopen.awaiting.remove(&pid) {
            self.loop_handle.remove(token);
            tracing::info!(pid, name = %l.name, "reopen: the program came back by itself");
            self.reopen.launched.insert(pid, l);
        }
    }

    /// Start `old` again; its windows' places in the snapshot are the new
    /// process's. No activation token: the windows must not pull the view.
    fn reopen_run(&mut self, old: Launch) {
        let browser = crate::programs::launch::argv_of(self.launch.resolve("browser")).into_iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>();
        let argv = old.how.argv(&browser);
        let env = nova_launch::Env { socket: Some(&self.socket_name), workspace: Some(old.workspace), activation: None };
        match nova_launch::launch(&argv, &env) {
            Ok(pid) => {
                tracing::info!(pid, old = old.pid, name = %old.name, cmd = %argv.join(" "), "reopen: started again");
                self.layout_new_pid(old.pid, pid);
                self.reopen_launched(pid, &old.name, old.how, old.workspace);
            }
            Err(err) => tracing::warn!(%err, name = %old.name, "reopen: cannot start the program again"),
        }
    }
}
