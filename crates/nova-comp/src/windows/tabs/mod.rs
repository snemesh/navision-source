// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Tabs of terminal windows, as the compositor carries them out: ⌘T and
//! the «+» after the tabs start a terminal that comes in as a tab of the
//! window it was asked in, keys pick the next or the previous tab, and a
//! tab dragged along its bar or out of it ([`drag`]). Which windows are
//! tabs of which is the domain's ([`nova_core::Desktop::tabs`]); the title
//! bar draws them (`nova_shell_ui::tab_bar`).
//!
//! A new tab is known by its launch: the terminal is started with an
//! xdg-activation token of its own, and its window's process carries it
//! in its environment (`XDG_ACTIVATION_TOKEN`). The window joins its tabs
//! as it is named, before its first configure, so it never shows as a
//! window of its own.

pub(crate) mod drag;
pub(crate) mod drop;

use crate::state::NovaState;
use nova_core::{Command, WindowId};
use std::time::{Duration, Instant};

/// How long a terminal asked for as a tab may take to show its window. A
/// terminal starts in well under a second; on a loaded machine (a build,
/// a game) it may take a few. One later than this opens as a window of
/// its own: nothing is lost, and an old request never pulls in a window
/// started for something else.
const ASKED_FOR: Duration = Duration::from_secs(30);
/// Requests kept at most: a hand on ⌘T makes a few, never many.
const MAX_ASKED: usize = 16;

/// Tabs asked for whose window has not come yet.
#[derive(Default)]
pub struct TabAsks {
    /// The launch token, the window it is a tab of, when it was asked.
    asked: Vec<(String, WindowId, Instant)>,
}

impl TabAsks {
    fn ask(&mut self, token: String, of: WindowId, now: Instant) {
        self.asked.retain(|(_, _, at)| now.duration_since(*at) < ASKED_FOR);
        if self.asked.len() >= MAX_ASKED {
            self.asked.remove(0);
        }
        self.asked.push((token, of, now));
    }

    /// The window a launch with `token` is a tab of, once.
    fn take(&mut self, token: &str, now: Instant) -> Option<WindowId> {
        let i = self.asked.iter().position(|(t, _, at)| t == token && now.duration_since(*at) < ASKED_FOR)?;
        Some(self.asked.remove(i).1)
    }

    fn is_empty(&self) -> bool {
        self.asked.is_empty()
    }
}

/// `XDG_ACTIVATION_TOKEN` in a process's environment as `/proc` gives it
/// (`NAME=value` strings, each ended by a NUL).
fn token_in(environ: &[u8]) -> Option<&str> {
    environ.split(|b| *b == 0).find_map(|var| var.strip_prefix(b"XDG_ACTIVATION_TOKEN=")).and_then(|t| std::str::from_utf8(t).ok()).filter(|t| !t.is_empty())
}

impl NovaState {
    /// A new terminal as a tab of `of`'s window, in the folder its shell is in.
    pub fn new_tab(&mut self, of: WindowId) {
        let app_id = self.wm.app_id(of).to_owned();
        if !nova_apps::is_terminal(&app_id) {
            return;
        }
        let token = self.protocols.launch_token();
        self.tab_asks.ask(token.clone(), of, Instant::now());
        let mut argv = crate::programs::launch::argv_of(self.launch.resolve("terminal"));
        // NovaOS's own terminal opens in the folder of the tab it came from.
        let ours = argv.first().and_then(|p| std::path::Path::new(p).file_name()).is_some_and(|n| n == "nova-term");
        if let Some(session) = crate::programs::launch::terminal_session(&app_id).filter(|s| ours && !s.starts_with("tmux-")) {
            argv.extend(["--cwd-of".into(), session.into()]);
        }
        let workspace = self.wm.desktop().window(of).map_or(self.wm.desktop().active_workspace(), |w| w.workspace);
        nova_launch::spawn_argv(&argv, &self.socket_name, workspace + 1, Some(&token));
    }

    /// The next or the previous tab of `id`'s window, round the end.
    pub fn step_tab(&mut self, id: WindowId, next: bool) {
        let Some((ids, shown)) = self.wm.desktop().tabs(id) else { return };
        let n = ids.len();
        let Some(i) = ids.iter().position(|w| *w == shown) else { return };
        let to = ids[if next { (i + 1) % n } else { (i + n - 1) % n }];
        self.exec(Command::SelectTab(to));
    }

    /// Window `id` was named: a terminal asked for as a tab joins its tabs.
    /// Nothing is looked up while no tab is asked for.
    pub fn tab_window_named(&mut self, id: WindowId) {
        if self.tab_asks.is_empty() || !nova_apps::is_terminal(self.wm.app_id(id)) {
            return;
        }
        let Some(pid) = self.window_pid(id) else { return };
        // A few hundred bytes of a pseudo-file, read once per terminal opened.
        let Ok(environ) = std::fs::read(format!("/proc/{pid}/environ")) else { return };
        let Some(into) = token_in(&environ).and_then(|t| self.tab_asks.take(t, Instant::now())) else { return };
        if self.wm.desktop().window(into).is_some() {
            // Behind the tab shown until it has drawn: the frame never shows
            // a window with nothing in it, and a drop flies to its tab.
            let from = self.wm.desktop().tabs(into).map_or(into, |(_, shown)| shown);
            self.exec_still([Command::JoinTabsBehind { id, into }]);
            self.tab_drop_start(from, id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_taken_once_and_not_after_its_time() {
        let mut asks = TabAsks::default();
        let t0 = Instant::now();
        asks.ask("a".into(), WindowId(3), t0);
        assert_eq!(asks.take("b", t0), None);
        assert_eq!(asks.take("a", t0 + Duration::from_secs(1)), Some(WindowId(3)));
        assert_eq!(asks.take("a", t0), None, "once");
        asks.ask("c".into(), WindowId(4), t0);
        assert_eq!(asks.take("c", t0 + ASKED_FOR), None, "too late: a window of its own");
    }

    #[test]
    fn requests_are_few() {
        let mut asks = TabAsks::default();
        let t0 = Instant::now();
        for i in 0..MAX_ASKED + 5 {
            asks.ask(i.to_string(), WindowId(i as u64), t0);
        }
        assert_eq!(asks.asked.len(), MAX_ASKED);
        assert_eq!(asks.take("0", t0), None, "the oldest went");
        asks.ask("late".into(), WindowId(1), t0 + ASKED_FOR * 2);
        assert_eq!(asks.asked.len(), 1, "stale ones go when the next is asked");
    }

    #[test]
    fn the_token_is_read_from_the_environment() {
        assert_eq!(token_in(b"HOME=/home/me\0XDG_ACTIVATION_TOKEN=nova-7\0TERM=foot\0"), Some("nova-7"));
        assert_eq!(token_in(b"HOME=/home/me\0XDG_ACTIVATION_TOKEN=\0"), None);
        assert_eq!(token_in(b""), None);
    }
}
