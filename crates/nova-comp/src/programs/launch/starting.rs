// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Starts that have no window yet. Apps the user started from the dock: their
//! icon hops from the frame of the click on, as on macOS, until the app is
//! there; installed programs started from «Программы», the command bar or a
//! pin: the launch card ([`super::card`]), whose compositor side is here
//! (starting behind `nova-launch-tee`, reading its pipe, the card's buttons).
//! A dock start ends on what the app does, not on a guess:
//! - it shows a window with the activation token it was started with
//!   (`xdg-activation-v1`: NovaOS's own apps do so with their first frame,
//!   and a second launch of a single-window app with the running window);
//! - a new window of its app opens (apps that drop the token);
//! - its process exits without one (NovaOS's own apps: a crash on start, or
//!   a launch handed over to the window already open);
//! - or, for whatever never says, after [`START_TIMEOUT`].

use crate::frame::clock::Redraw;
use super::card::Pending;
use nova_launch::stages::Event;
use nova_shell_ui::LaunchAction;
use std::{
    io::Read,
    os::fd::{AsRawFd, OwnedFd},
    path::PathBuf,
    process::{Command, Stdio},
};
use crate::state::NovaState;
use nova_apps::DockEntry;
use nova_core::{OutputId, WindowId};
use smithay::reexports::calloop::{generic::Generic, Interest, Mode, PostAction, RegistrationToken};
use std::{
    ffi::OsString,
    time::{Duration, Instant},
};

/// How long a dock icon hops for an app that has not shown its window.
/// Only for apps that say nothing: NovaOS's own apps end their start
/// themselves (token, window or exit). Claude Desktop shows a window within
/// a second, within 5–8 s when its cookie store is slow to answer; past
/// this the hopping only stops — the app goes on starting and its window
/// comes forward when it shows (its launch token lives longer,
/// `LAUNCH_TOKEN_TTL`). Nobody sees an error: there is none.
pub const START_TIMEOUT: Duration = Duration::from_secs(15);

/// A dock app the user started that has no window yet: its icon bounces,
/// and more clicks on it wait for this one instead of starting copies.
#[derive(Debug, Clone, PartialEq)]
pub struct Starting {
    /// The dock entry whose icon hops.
    entry: DockEntry,
    /// The desktop it was started on: an output and its workspace.
    slot: (OutputId, usize),
    since: Instant,
    /// The newest window id at the click: the app's window comes after it.
    after: WindowId,
    /// The activation token the app was started with.
    token: String,
    /// The app's process, when its exit ends the start.
    pid: Option<u32>,
    /// The loop's source watching for that exit.
    exit: Option<RegistrationToken>,
}

impl Starting {
    pub fn entry(&self) -> &DockEntry {
        &self.entry
    }

    /// Its icon's place: the output and the dock slot.
    pub fn slot(&self) -> (OutputId, usize) {
        self.slot
    }

    pub fn since(&self) -> Instant {
        self.since
    }
}


/// Forget the starts that are over: a window of the app opened since the
/// click and has drawn (on any desktop: the user may have moved on meanwhile), or it took
/// longer than [`START_TIMEOUT`]. `windows`: id and app id of every window.
/// Returns the starts that ended, and why.
pub fn settle_starts(starting: &mut Vec<Starting>, windows: &[(WindowId, &str)], now: Instant) -> Vec<(Starting, &'static str)> {
    let mut ended = Vec::new();
    starting.retain(|s| {
        let why = if windows.iter().any(|&(id, app_id)| id > s.after && s.entry.claims(app_id)) {
            "window"
        } else if now.duration_since(s.since) >= START_TIMEOUT {
            "timeout"
        } else {
            return true;
        };
        ended.push((s.clone(), why));
        false
    });
    ended
}

impl NovaState {
    /// Start `argv` for the dock's `entry` on the desktop shown: its icon
    /// hops from this frame on until the app is there (see the module).
    /// `own`: one of NovaOS's apps, whose process exiting ends the start
    /// (another app's starter may hand off to a process of its own and exit);
    /// `scope`: when it gets its systemd scope ([`nova_launch::Scope`]).
    /// Returns the pid it started.
    pub(crate) fn launch_entry<S: AsRef<std::ffi::OsStr>>(&mut self, entry: DockEntry, argv: &[S], own: bool, scope: nova_launch::Scope) -> Option<u32> {
        let output = self.wm.desktop().active_output();
        let slot = (output, self.wm.desktop().active_workspace());
        let after = self.wm.desktop().all_windows().max().unwrap_or(WindowId(0));
        let token = self.protocols.launch_token();
        let env = nova_launch::Env { socket: Some(&self.socket_name), workspace: Some(slot.1 + 1), activation: Some(&token) };
        let cmd = argv.iter().map(|a| a.as_ref().to_string_lossy()).collect::<Vec<_>>().join(" ");
        let (pid, exit) = match nova_launch::launch_watched(argv, &env, scope) {
            Ok(started) => started,
            Err(err) => {
                tracing::warn!(%err, %cmd, "cannot spawn client");
                return None;
            }
        };
        tracing::info!(pid, %cmd, "spawned client");
        let exit = exit.filter(|_| own).and_then(|fd| self.watch_exit(pid, fd));
        let watched = exit.is_some().then_some(pid);
        let since = Instant::now();
        self.window_motion.launched(entry, after, &token, since);
        self.shell.starting_mut().push(Starting { entry, slot, since, after, token, pid: watched, exit });
        self.frame.redraw(Redraw::Apps);
        Some(pid)
    }

    /// The app started with `token` showed a window with it.
    pub(crate) fn start_shown(&mut self, token: &str) {
        self.end_starts(|s| s.token == token, "shown");
    }

    /// End the starts `done` picks, and stop watching their processes.
    fn end_starts(&mut self, done: impl Fn(&Starting) -> bool, why: &'static str) {
        let (ended, going): (Vec<_>, Vec<_>) = std::mem::take(self.shell.starting_mut()).into_iter().partition(|s| done(s));
        *self.shell.starting_mut() = going;
        self.unwatch(ended.into_iter().map(|s| (s, why)).collect());
    }

    /// Stop watching the processes of starts that ended, with a log line
    /// of why and how long each took from the click: the start as the user
    /// waited for it.
    pub(crate) fn unwatch(&mut self, ended: Vec<(Starting, &'static str)>) {
        for (s, why) in ended {
            let ms = s.since.elapsed().as_secs_f64() * 1000.0;
            tracing::info!(entry = ?s.entry, why, ms = format!("{ms:.1}"), "launch over");
            if matches!(why, "exited" | "timeout") {
                // No window came: one that comes later does not fly from the dock.
                self.window_motion.launch_over(&s.token);
            }
            if let Some(source) = s.exit {
                self.loop_handle.remove(source);
            }
            self.frame.redraw(Redraw::Apps);
        }
    }

    /// Have the loop end the start of `pid` when the process exits: `fd`
    /// (its pidfd) turns readable then. Nothing wakes the loop before.
    fn watch_exit(&mut self, pid: u32, fd: std::os::fd::OwnedFd) -> Option<RegistrationToken> {
        let source = Generic::new(fd, Interest::READ, Mode::Level);
        let inserted = self.loop_handle.insert_source(source, move |_, _, state: &mut NovaState| {
            // This source removes itself: the start forgets it first.
            for s in state.shell.starting_mut().iter_mut().filter(|s| s.pid == Some(pid)) {
                s.exit = None;
            }
            state.end_starts(|s| s.pid == Some(pid), "exited");
            Ok(PostAction::Remove)
        });
        match inserted {
            Ok(source) => Some(source),
            Err(err) => {
                tracing::warn!(error = %err.error, pid, "not watching the start's exit");
                None
            }
        }
    }
}

/// The longest line `nova-launch-tee` sends: steps are a few words each.
const LINE_MAX: usize = 64 << 10;

/// The log of `name`'s last start, for «Подробнее».
fn log_path(name: &str) -> PathBuf {
    let file: String = name.chars().map(|c| if c.is_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
    nova_paths::xdg::state_home().join("nova/launches").join(format!("{file}.log"))
}

impl NovaState {
    /// `name` was clicked: true when it is starting already, so nothing
    /// more is started and the card says so.
    pub(crate) fn launch_again(&mut self, name: &str) -> bool {
        let again = self.shell.launches_mut().again(name);
        if again {
            tracing::info!(name, "a second click on a program that is starting: nothing more started");
            self.frame.redraw(Redraw::Apps);
        }
        again
    }

    /// Start `exec` for the installed program `name` behind
    /// `nova-launch-tee`, its card ready to show; the pid (the tee's).
    /// Without the tee (an older install), the program starts as before.
    /// `workspace` (from 1) and `token` as [`nova_launch::Env`] takes them.
    pub(crate) fn launch_carded(&mut self, name: &str, exec: &[String], workspace: usize, token: &str) -> std::io::Result<u32> {
        let env = nova_launch::Env { socket: Some(&self.socket_name), workspace: Some(workspace), activation: Some(token) };
        let tee = nova_launch::sibling("nova-launch-tee");
        if !tee.is_absolute() {
            return nova_launch::launch(exec, &env);
        }
        let log = log_path(name);
        let (pid, _exit, events) = nova_launch::launch_teed(exec, &env, &tee, &log)?;
        let mut pending = Pending::new(name, pid, log, Instant::now());
        pending.events = self.read_launch(pid, events);
        self.shell.launches_mut().add(pending);
        Ok(pid)
    }

    /// Have the loop read what the tee of `pid` says, until its pipe ends.
    fn read_launch(&mut self, pid: u32, fd: OwnedFd) -> Option<RegistrationToken> {
        // SAFETY: fcntl on a descriptor this owns.
        unsafe {
            let flags = libc::fcntl(fd.as_raw_fd(), libc::F_GETFL);
            libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
        let mut lines = nova_child::Lines::new(LINE_MAX);
        let source = Generic::new(std::fs::File::from(fd), Interest::READ, Mode::Level);
        let inserted = self.loop_handle.insert_source(source, move |_, pipe, state: &mut NovaState| {
            let mut buf = [0u8; 4096];
            let mut events = Vec::new();
            // SAFETY: reading does not close the descriptor the source owns.
            let file = unsafe { pipe.get_mut() };
            let ended = loop {
                match file.read(&mut buf) {
                    Ok(0) => break true,
                    Ok(n) => {
                        let fed = lines.feed(&buf[..n], |l| events.extend(Event::decode(&String::from_utf8_lossy(l))));
                        if fed.is_err() {
                            tracing::warn!(pid, "launch: a line from nova-launch-tee too long, skipped");
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => break false,
                    Err(_) => break true,
                }
            };
            let now = Instant::now();
            let mut changed = false;
            for event in events {
                changed |= state.shell.launches_mut().heard(pid, event, now);
            }
            if ended {
                let gone = state.shell.launches_mut().gone(pid);
                changed |= !gone.is_empty();
                state.launches_over(gone, false);
                if let Some(p) = state.shell.launches_mut().pending.iter_mut().find(|p| p.pid == pid) {
                    p.events = None;
                }
            }
            if changed {
                state.frame.redraw(Redraw::Apps);
            }
            Ok(if ended { PostAction::Remove } else { PostAction::Continue })
        });
        match inserted {
            Ok(token) => Some(token),
            Err(err) => {
                tracing::warn!(error = %err.error, pid, "launch: not reading what the start says");
                None
            }
        }
    }

    /// Log the starts that ended and stop reading their pipes; `remove`:
    /// the pipe's source is still in the loop.
    fn launches_over(&mut self, ended: Vec<(Pending, &'static str)>, remove: bool) {
        for (p, why) in ended {
            let ms = p.since.elapsed().as_secs_f64() * 1000.0;
            tracing::info!(name = p.name, why, ms = format!("{ms:.1}"), steps = ?p.progress.steps, "launch card over");
            if let (true, Some(source)) = (remove, p.events) {
                self.loop_handle.remove(source);
            }
        }
    }

    /// After dispatch: a window of a starting program ends its start; the
    /// quiet and the failed ones end on their time; the card's seconds turn.
    pub fn launch_card_tick(&mut self, now: Instant) {
        if self.shell.launches().is_empty() {
            return;
        }
        let shown = |id| self.wm.window(id).is_some_and(crate::xwayland::drawn);
        let all: Vec<_> = self.wm.desktop().all_windows().filter(|&id| shown(id)).collect();
        let fresh: Vec<_> = all.into_iter().filter(|&id| self.shell.launches_mut().judge(id)).collect();
        let mut ended = Vec::new();
        if !fresh.is_empty() {
            // Read now, not at the start: systemd makes the scope a moment after the spawn.
            for pid in self.shell.launches().unknown_cgroups() {
                if let Some(cgroup) = own_scope(pid) {
                    self.shell.launches_mut().set_cgroup(pid, cgroup);
                }
            }
        }
        for id in fresh {
            let Some(pid) = self.window_pid(id) else { continue };
            let cgroup = crate::fs::procfs::cgroup(pid);
            ended.extend(self.shell.launches_mut().shown_by(&ancestors(pid), cgroup.as_deref()));
        }
        ended.extend(self.shell.launches_mut().settle(now));
        let changed = !ended.is_empty();
        self.launches_over(ended, true);
        if self.shell.launches_mut().turned(now) || changed {
            self.frame.redraw(Redraw::Apps);
        }
    }

    pub fn launch_card_next(&self, now: Instant) -> Option<Instant> {
        self.shell.launches().next(now)
    }

    /// A button of the card.
    pub fn launch_card_action(&mut self, action: LaunchAction) {
        let now = Instant::now();
        let Some(p) = self.shell.launches_mut().card_mut(now) else { return };
        match action {
            LaunchAction::Hide => {
                if p.failed() {
                    let pid = p.pid;
                    let ended = self.shell.launches_mut().take(|q| q.pid == pid, "closed");
                    self.launches_over(ended, true);
                } else {
                    p.hidden = true;
                }
            }
            LaunchAction::Details => {
                let log = p.log.clone();
                self.open_launch_log(log);
            }
            LaunchAction::Stop => {
                let pid = p.pid;
                stop(pid, own_scope(pid).as_deref());
                let ended = self.shell.launches_mut().take(|q| q.pid == pid, "stopped");
                self.launches_over(ended, true);
            }
        }
        self.frame.redraw(Redraw::Apps);
    }

    /// The start's output in the editor, as Files opens a text file.
    fn open_launch_log(&mut self, log: PathBuf) {
        let open = nova_launch::sibling("nova-open");
        let workspace = self.wm.desktop().active_workspace() + 1;
        let env = nova_launch::Env { socket: Some(&self.socket_name), workspace: Some(workspace), activation: None };
        if let Err(err) = nova_launch::launch(&[open.into_os_string(), log.into_os_string()], &env) {
            tracing::warn!(%err, "launch: cannot open the start's log");
            self.toast("Не удалось открыть журнал запуска");
        }
    }
}

/// `pid`'s cgroup when it is a scope of its own, not the compositor's
/// (without the user's systemd it stays in that).
fn own_scope(pid: u32) -> Option<String> {
    let cgroup = crate::fs::procfs::cgroup(pid)?;
    (crate::fs::procfs::cgroup(std::process::id()).as_ref() != Some(&cgroup)).then_some(cgroup)
}

/// `pid` and its ancestors up to init, nearest first.
fn ancestors(pid: u32) -> Vec<u32> {
    let mut chain = vec![pid];
    while let Some(parent) = crate::fs::procfs::parent_pid(&crate::fs::procfs::stat(*chain.last().unwrap_or(&1))) {
        // A cycle or a deep chain is no process tree: stop.
        if parent <= 1 || chain.contains(&parent) || chain.len() >= 64 {
            break;
        }
        chain.push(parent);
    }
    chain
}

/// End a program and all it started: its systemd scope, else its process
/// group (NovaOS starts each in a session of its own). Nobody waits for
/// `systemctl`: its failure is in its log line.
fn stop(pid: u32, cgroup: Option<&str>) {
    let scope = cgroup.and_then(|c| c.rsplit('/').next()).filter(|s| s.ends_with(".scope"));
    if let Some(scope) = scope {
        let mut command = Command::new("systemctl");
        command.args(["--user", "stop", "--no-block", scope]).stdin(Stdio::null()).stdout(Stdio::null());
        match nova_launch::spawn_reaped(&mut command) {
            Ok(_) => return tracing::info!(pid, scope, "launch: stopping the program's scope"),
            Err(err) => tracing::warn!(%err, scope, "launch: cannot ask systemd to stop the scope"),
        }
    }
    // SAFETY: a signal to the process group the program leads.
    unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGTERM) };
    tracing::info!(pid, "launch: ended the program's process group");
}

/// `argv` from the words of a command line ([`nova_launch::words`]).
pub fn argv_of(cmd: &str) -> Vec<OsString> {
    nova_launch::words(cmd).into_iter().map(OsString::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_ends_with_a_new_window_of_its_app_or_in_time() {
        let t0 = Instant::now();
        let start = |entry| Starting { entry, slot: (OutputId(1), 1), since: t0, after: WindowId(4), token: String::new(), pid: None, exit: None };
        let mut starting = vec![start(DockEntry::Claude), start(DockEntry::Terminal), start(DockEntry::Files)];
        let windows = [(WindowId(3), "com.anthropic.Claude"), (WindowId(5), "nova-brain")];
        assert!(settle_starts(&mut starting, &windows, t0 + Duration::from_secs(1)).is_empty());
        assert_eq!(starting.len(), 3, "an older Claude window and another app's new one end nothing");
        let windows = [(WindowId(3), "com.anthropic.Claude"), (WindowId(6), "com.anthropic.Claude"), (WindowId(7), "nova-files")];
        let ended = settle_starts(&mut starting, &windows, t0 + Duration::from_secs(1));
        assert_eq!(ended, vec![(start(DockEntry::Claude), "window"), (start(DockEntry::Files), "window")], "new windows of Claude and of Files end theirs");
        assert_eq!(starting, vec![start(DockEntry::Terminal)]);
        assert_eq!(settle_starts(&mut starting, &[], t0 + START_TIMEOUT), vec![(start(DockEntry::Terminal), "timeout")]);
        assert!(starting.is_empty(), "no window in time: the dock stops waiting");
    }

    #[test]
    fn command_lines_split_into_words() {
        assert_eq!(argv_of("nova-browser --new-window"), vec![OsString::from("nova-browser"), "--new-window".into()]);
    }
}
