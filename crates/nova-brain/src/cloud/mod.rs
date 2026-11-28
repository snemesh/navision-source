// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Cloud sessions (Claude Code on the web) started from the Помощник. The
//! folder menu's «Облако claude.ai» makes the next new chat one
//! ([`Clouds::next`]): its first message starts it in a terminal tab of the
//! folder, as the CLI starts one only interactively ([`cli`]), and the
//! session's link is read off that tab. The sidebar lists them under
//! «Облако» ([`with_clouds`]); a press shows a session's page — what was
//! said from here, «Открыть на claude.ai», «Забрать сюда» (`--teleport` in
//! a tab) — and the composer tells it more, the CLI run on a thread. The
//! session's progress and answers are claude.ai's: the CLI tells none.
//! The list is the Помощник's own ([`store`]).

pub mod cli;
pub mod store;

use crate::tree::{Group, Side};
use crate::words::cloud as w;
use crate::BrainApp;
use cli::CloudCli;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

/// A cloud session started here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Task {
    /// Its own name here: when it was started, Unix ms.
    pub key: u64,
    /// `session_…`, once the CLI told it.
    #[serde(default)]
    pub session: Option<String>,
    pub title: String,
    /// The folder of the repository it was started from.
    pub folder: String,
    pub started: i64,
    /// What was said from here, the task first.
    #[serde(default)]
    pub said: Vec<Said>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Said {
    pub text: String,
    pub at: i64,
    #[serde(default)]
    pub sent: Sent,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sent {
    #[default]
    Sent,
    Sending,
    /// Why not, as the CLI or the terminal said.
    Failed(String),
}

/// Where a session is, as the page and the sidebar say it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Its CLI runs in a tab and has not shown the link yet.
    Starting,
    /// The CLI ended without a link: it did not start.
    Failed,
    /// It runs on claude.ai.
    Running,
}

impl Task {
    pub fn url(&self) -> Option<String> {
        self.session.as_deref().map(cli::url)
    }

    pub fn state(&self) -> State {
        match (&self.session, self.said.first().map(|s| &s.sent)) {
            (Some(_), _) => State::Running,
            (None, Some(Sent::Failed(_))) => State::Failed,
            (None, _) => State::Starting,
        }
    }

    /// Its state in words.
    pub fn said_state(&self) -> &'static str {
        match self.state() {
            State::Starting => w::starting(),
            State::Failed => w::not_started(),
            State::Running => w::running(),
        }
    }
}

/// A message the CLI has handed over, or not.
struct Told {
    key: u64,
    at: i64,
    result: Result<String, String>,
}

/// The Помощник's cloud sessions and what is under way with them.
pub struct Clouds {
    /// The newest first.
    pub tasks: Vec<Task>,
    /// The session whose page is shown, by key.
    pub open: Option<u64>,
    /// The next new chat starts in the cloud.
    pub next: bool,
    store: store::Store,
    cli: Arc<dyn CloudCli>,
    told: (Sender<Told>, Receiver<Told>),
    /// The tab each starting session's CLI runs in, by its command line.
    starting: Vec<(u64, String)>,
}

impl Default for Clouds {
    fn default() -> Self {
        Self::with(store::Store::default(), Arc::new(cli::Claude::default()))
    }
}

impl Clouds {
    pub fn with(store: store::Store, cli: Arc<dyn CloudCli>) -> Self {
        let mut c = Self { tasks: Vec::new(), open: None, next: false, store, cli, told: mpsc::channel(), starting: Vec::new() };
        c.load();
        c
    }

    /// What the store kept. A session the last window started and saw no
    /// link of is still looked for in its tab, which outlives windows.
    fn load(&mut self) {
        self.tasks = self.store.load();
        let starting = self.tasks.iter().filter(|t| t.state() == State::Starting);
        self.starting = starting.filter_map(|t| Some((t.key, words(&self.cli.start(&t.said.first()?.text))))).collect();
    }

    pub fn get(&self, key: u64) -> Option<&Task> {
        self.tasks.iter().find(|t| t.key == key)
    }

    fn get_mut(&mut self, key: u64) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|t| t.key == key)
    }

    fn keep(&self) {
        self.store.save(&self.tasks);
    }
}

/// The «Облако» group's head.
pub fn head() -> Group {
    Group { title: w::group().into(), detail: w::site().into(), project: None, remote: false }
}

/// Whether `g` is the «Облако» group.
pub fn is_head(g: &Group) -> bool {
    g.project.is_none() && g.title == w::group() && g.detail == w::site()
}

/// A task's title: its first line, as long as a row shows.
fn title_of(text: &str) -> String {
    const MOST: usize = 80;
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    match line.char_indices().nth(MOST) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line.to_string(),
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn words(argv: &[OsString]) -> String {
    argv.iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" ")
}

/// `lines` with the «Облако» group at their end, its sessions (those whose
/// title or folder has `query`, any case) as [`Side::Cloud`].
pub fn with_clouds(mut lines: Vec<Side>, clouds: &Clouds, query: &str) -> Vec<Side> {
    let q = query.trim().to_lowercase();
    let hit = |t: &Task| q.is_empty() || t.title.to_lowercase().contains(&q) || t.folder.to_lowercase().contains(&q);
    let rows: Vec<Side> = clouds.tasks.iter().filter(|t| hit(t)).map(|t| Side::Cloud(t.key)).collect();
    if !rows.is_empty() {
        lines.push(Side::Head(head()));
        lines.extend(rows);
    }
    lines
}

impl BrainApp {
    /// Keep the cloud sessions in `store` from now on, and take what it kept.
    pub fn keep_clouds(&mut self, store: store::Store) {
        self.cloud.store = store;
        self.cloud.load();
    }

    /// The cloud sessions, and what is under way with them.
    pub fn cloud(&self) -> &Clouds {
        &self.cloud
    }

    /// The cloud session whose page is shown.
    pub fn cloud_shown(&self) -> Option<&Task> {
        self.cloud.open.and_then(|k| self.cloud.get(k))
    }

    /// «Облако claude.ai» in the folder menu (`on`), or this computer: the
    /// cloud starts from a repository here, so a host's folder gives way.
    pub fn pick_cloud(&mut self, on: bool) {
        if self.current.is_some() {
            return;
        }
        if on {
            self.pick_host(None);
        }
        self.cloud.next = on;
    }

    /// Show the page of cloud session `key` in place of the chat and the
    /// other pages.
    pub fn open_cloud(&mut self, key: u64) {
        if self.cloud.get(key).is_none() {
            return;
        }
        self.profiles.hide();
        self.projects.close();
        self.close_kit();
        self.close_tasks_page();
        self.current = None;
        self.clear_transcript();
        self.cloud.open = Some(key);
    }

    /// Send's part in the cloud: with the next chat in the cloud, the
    /// draft starts a session; on a session's page, it tells it more. True
    /// when it took the draft.
    pub(crate) fn cloud_send(&mut self) -> bool {
        if self.current.is_some() || (self.cloud.open.is_none() && !self.cloud.next) {
            return false;
        }
        if self.composer.draft.is_blank() {
            return true;
        }
        match self.cloud.open {
            Some(key) => self.cloud_say(key),
            None => self.cloud_start(),
        }
        true
    }

    /// Start a session doing the draft, from the new chat's folder, in a
    /// terminal tab of it; show its page and the tab.
    fn cloud_start(&mut self) {
        let text = self.composer.draft.take();
        let at = now_ms();
        let key = (at.max(0) as u64).max(self.cloud.tasks.iter().map(|t| t.key + 1).max().unwrap_or(0));
        let folder = self.new_chat.cwd.clone();
        let said = vec![Said { text: text.clone(), at, sent: Sent::Sending }];
        self.cloud.tasks.insert(0, Task { key, session: None, title: title_of(&text), folder, started: at, said });
        self.cloud.next = false;
        self.cloud.keep();
        self.open_cloud(key);
        let argv = self.cloud.cli.start(&text);
        self.cloud.starting.push((key, words(&argv)));
        if !self.layout.is_open(crate::terminal::TERMINAL) {
            self.layout.toggle(crate::terminal::TERMINAL);
        }
        self.want_terminals();
        self.open_terminal(argv);
    }

    /// Tell session `key` the draft, on a thread.
    fn cloud_say(&mut self, key: u64) {
        let Some(task) = self.cloud.get(key) else { return };
        let Some(id) = task.session.clone() else {
            self.status = Some(w::wait_link().into());
            return;
        };
        let folder = task.folder.clone();
        let text = self.composer.draft.take();
        let at = now_ms();
        if let Some(t) = self.cloud.get_mut(key) {
            t.said.push(Said { text: text.clone(), at, sent: Sent::Sending });
        }
        let (cli, tx, wake) = (self.cloud.cli.clone(), self.cloud.told.0.clone(), self.wake.clone());
        let spawned = nova_jobs::spawn("nova-brain-cloud-say", wake, move || {
            let result = cli.say(&id, &text, &folder);
            let _ = tx.send(Told { key, at, result });
        });
        if let Err(err) = spawned {
            self.cloud_told(Told { key, at, result: Err(err.to_string()) });
        }
    }

    fn cloud_told(&mut self, told: Told) {
        let Some(t) = self.cloud.get_mut(told.key) else { return };
        if let Some(s) = t.said.iter_mut().find(|s| s.at == told.at && s.sent == Sent::Sending) {
            s.sent = told.result.map_or_else(Sent::Failed, |_| Sent::Sent);
        }
        self.cloud.keep();
    }

    /// «Забрать сюда»: the session in a terminal tab of its folder, with
    /// its branch and conversation (`--teleport`).
    pub fn cloud_teleport(&mut self, key: u64) {
        let Some(id) = self.cloud.get(key).and_then(|t| t.session.clone()) else { return };
        if !self.layout.is_open(crate::terminal::TERMINAL) {
            self.layout.toggle(crate::terminal::TERMINAL);
        }
        self.want_terminals();
        let argv = self.cloud.cli.teleport(&id);
        self.open_terminal(argv);
    }

    /// «Убрать из списка»: the session goes on on claude.ai.
    pub fn cloud_forget(&mut self, key: u64) {
        self.cloud.tasks.retain(|t| t.key != key);
        self.cloud.starting.retain(|(k, _)| *k != key);
        if self.cloud.open == Some(key) {
            self.cloud.open = None;
        }
        self.cloud.keep();
    }

    /// Take in what the CLI answered and the links the starting sessions'
    /// tabs show. Never waits; true when something changed.
    pub(crate) fn take_cloud(&mut self) -> bool {
        let mut changed = false;
        while let Ok(told) = self.cloud.told.1.try_recv() {
            self.cloud_told(told);
            changed = true;
        }
        let starting = std::mem::take(&mut self.cloud.starting);
        for (key, command) in starting {
            let Some(tab) = self.terminals.tabs.iter().find(|t| t.command == command) else {
                self.cloud.starting.push((key, command));
                continue;
            };
            let found = link_on(&**tab.session.screen());
            let ended = tab.ended();
            let Some(t) = self.cloud.get_mut(key) else { continue };
            match (found, ended) {
                (Some(id), _) => {
                    t.session = Some(id);
                    if let Some(first) = t.said.first_mut() {
                        first.sent = Sent::Sent;
                    }
                }
                (None, Some(why)) => {
                    if let Some(first) = t.said.first_mut() {
                        first.sent = Sent::Failed(why);
                    }
                }
                (None, None) => {
                    self.cloud.starting.push((key, command));
                    continue;
                }
            }
            self.cloud.keep();
            changed = true;
        }
        changed
    }
}

#[cfg(test)]
mod tests;

/// The session a tab's screen and history show, if they show one yet; a
/// link the narrow pane wrapped is read whole.
fn link_on(screen: &dyn nova_term_view::Screen) -> Option<String> {
    let (cols, rows) = screen.size();
    let from = nova_term_view::Spot { line: -(screen.history() as i32), col: 0 };
    let to = nova_term_view::Spot { line: i32::from(rows) - 1, col: cols.saturating_sub(1) };
    cli::session_in(&screen.text(from, to))
}
