// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Терминал»: the terminals of the shown session's folder (its worktree,
//! when it has one), as tabs. Each is a `nova-keeper` session
//! ([`nova_term_view::Session`]) marked `brain:<folder>`, so the programs
//! outlive the window and NovaOS, foot windows leave them be, and the next
//! window finds them again. An agent opens a tab of its own the same way:
//! `nova-keeper new --owner brain:$PWD -- cargo test`.
//!
//! Nothing is asked while the pane is closed. Opening it, or the window
//! coming forward with it open, lists the folder's sessions once, on a
//! thread; a folder with no shell gets one. Output wakes the window
//! through each session's reader, once per batch.

use crate::words::chat as w;
use crate::{BrainApp, Waker};
use nova_term_view::{alacritty::Alacritty, Ending, Session, Source, Spot, State};
use std::{
    ffi::OsString,
    path::PathBuf,
    sync::mpsc::{self, Receiver},
};

/// The keeper the terminals run in, its sessions' folder, and what a new
/// tab runs (empty: the user's login shell).
#[derive(Debug, Clone)]
pub struct Keeper {
    pub exe: PathBuf,
    pub dir: PathBuf,
    pub shell: Vec<OsString>,
}

impl Default for Keeper {
    /// This build's `nova-keeper` (beside `nova-brain`) and the folder the
    /// foot terminals use (`$NOVA_KEEP_DIR`: the agent's desk has its own).
    fn default() -> Self {
        Self { exe: nova_launch::sibling("nova-keeper"), dir: nova_keep::dir(), shell: Vec::new() }
    }
}

/// A tab: one session and where its view is.
pub struct Tab {
    pub session: Session,
    /// What it runs, words joined; empty for a shell.
    pub command: String,
    /// The view's scroll from the top of the history, px; `bottom`: it
    /// follows new output.
    pub scroll: f32,
    pub bottom: bool,
    /// The bottom's scroll when last drawn: a view still there follows.
    pub last_max: f32,
    /// Text chosen with the mouse: from, to, in lines counted from the
    /// top of the history ([`Mark`]), so it stays on its text as
    /// output scrolls the screen.
    pub selection: Option<(Mark, Mark)>,
}

/// A cell counted from the top of the history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Mark {
    pub line: i64,
    pub col: u16,
}

impl Mark {
    /// The cell `spot` of a screen with `history` lines above it.
    pub fn at(spot: Spot, history: usize) -> Self {
        Self { line: spot.line as i64 + history as i64, col: spot.col }
    }

    /// Where it is on a screen with `history` lines above it now.
    pub fn spot(self, history: usize) -> Spot {
        Spot { line: (self.line - history as i64) as i32, col: self.col }
    }
}

impl Tab {
    fn new(session: Session, command: String) -> Self {
        Self { session, command, scroll: 0.0, bottom: true, last_max: 0.0, selection: None }
    }

    /// Its name on the tab: what the programs called it, the command, or
    /// what it is.
    pub fn label(&self) -> String {
        let title = self.session.screen().title().filter(|t| !t.trim().is_empty());
        title.or_else(|| (!self.command.is_empty()).then(|| self.command.clone())).unwrap_or_else(|| w::terminal().into())
    }

    /// The selected text.
    pub fn selected(&self) -> Option<String> {
        let (a, b) = self.selection?;
        let screen = self.session.screen();
        let history = screen.view().history;
        Some(screen.text(a.spot(history), b.spot(history))).filter(|t| !t.is_empty())
    }

    /// The tab is over and says why; None while it runs.
    pub fn ended(&self) -> Option<String> {
        match self.session.state() {
            State::Starting | State::Running => None,
            State::Ended(Ending::Exited(code)) => Some(w::process_exited(&code)),
            State::Ended(Ending::Taken) => Some(w::terminal_taken().into()),
            State::Ended(Ending::Lost(why)) => Some(w::terminal_lost(&why)),
        }
    }
}

type Listing = Result<Vec<nova_keep::SessionInfo>, String>;

#[derive(Default)]
pub struct Terminals {
    /// The folder whose terminals these are.
    folder: Option<String>,
    pub tabs: Vec<Tab>,
    pub active: usize,
    /// The pane's grid as last drawn: new sessions start at it.
    pub grid: (u16, u16),
    /// The folder's sessions, being asked of the keeper.
    listing: Option<Receiver<Listing>>,
    /// The folder has not been looked at yet: its first listing opens a
    /// shell if it has none.
    first: bool,
    /// The pane takes the whole column («Развернуть»).
    pub wide: bool,
    /// The pane has the keys.
    pub focused: bool,
    /// The cursor is drawn in this frame (it blinks while the pane has the
    /// keys; the window decides when).
    pub cursor_on: bool,
    /// The active tab's cursor blinks (the programs may ask it not to).
    pub blinking: bool,
    /// Where the screen was drawn last: the pointer's cell comes from it.
    pub geometry: Option<Geometry>,
    pub keeper: Keeper,
}

/// Where the active tab's screen is drawn, logical px.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Geometry {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// A cell's width and a line's height.
    pub cell: f32,
    pub line: f32,
    /// The rows are drawn this much higher (a scroll between lines).
    pub shift: f32,
    /// Lines of history, and how far the view is scrolled up into them.
    pub history: usize,
    pub offset: usize,
    /// The cursor's cell (column, row of the view), when it is on view.
    pub cursor: Option<(u16, u16)>,
}

impl Geometry {
    /// The cell under `pos`, clamped to the screen, as a mark in the history.
    pub fn mark(&self, pos: (f32, f32), cols: u16, rows: u16) -> Mark {
        let col = ((pos.0 - self.x) / self.cell).floor().clamp(0.0, cols.saturating_sub(1) as f32) as u16;
        let row = ((pos.1 - self.y + self.shift) / self.line).floor().clamp(0.0, rows.saturating_sub(1) as f32) as i32;
        Mark::at(Spot { line: row - self.offset as i32, col }, self.history)
    }

    /// The screen's cell (column, row) under `pos`, if it is on it.
    pub fn cell_at(&self, pos: (f32, f32)) -> Option<(u16, u16)> {
        let inside = pos.0 >= self.x && pos.1 >= self.y && pos.0 < self.x + self.w && pos.1 < self.y + self.h;
        inside.then(|| (((pos.0 - self.x) / self.cell) as u16, ((pos.1 - self.y + self.shift) / self.line) as u16))
    }
}

impl Terminals {
    pub fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    pub fn tab_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active)
    }

    /// The tabs' names, each its own: a second «Терминал» is «Терминал 2».
    pub fn labels(&self) -> Vec<String> {
        unique(self.tabs.iter().map(Tab::label).collect())
    }

    pub fn folder(&self) -> Option<&str> {
        self.folder.as_deref()
    }

    pub fn listing(&self) -> bool {
        self.listing.is_some()
    }

    fn owner(&self) -> String {
        format!("brain:{}", self.folder.as_deref().unwrap_or("/"))
    }

    fn size(&self) -> (u16, u16) {
        if self.grid.0 > 1 && self.grid.1 > 0 { self.grid } else { (80, 24) }
    }

    /// Show the terminals of `folder`: the ones shown so far are let go
    /// (they live on in the keeper) and the folder's are listed.
    fn show(&mut self, folder: String, wake: &Waker) {
        if self.folder.as_deref() == Some(folder.as_str()) {
            return;
        }
        self.tabs.clear();
        self.active = 0;
        self.folder = Some(folder);
        self.listing = None;
        self.first = true;
        self.list(wake);
    }

    /// Ask the keeper for the folder's sessions, unless that is under way.
    pub fn list(&mut self, wake: &Waker) {
        if self.listing.is_some() || self.folder.is_none() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let (dir, owner, wake) = (self.keeper.dir.clone(), self.owner(), wake.clone());
        let spawned = nova_jobs::spawn("nova-brain-terms", wake, move || {
            let found = nova_keep::sessions_in(&dir).into_iter().filter(|s| s.owner == owner).collect();
            let _ = tx.send(Ok(found));
        });
        match spawned {
            Ok(_) => self.listing = Some(rx),
            Err(e) => tracing::error!(%e, "cannot list the terminals"),
        }
    }

    /// A new tab running `argv` (a login shell when empty) in the folder.
    pub fn open(&mut self, argv: Vec<OsString>, wake: &Waker) {
        let Some(folder) = self.folder.clone() else { return };
        let command = words(&argv);
        // A host's folder: the terminal is `ssh -t` to it, from home here.
        let (cwd, argv) = match crate::remote::of(&folder) {
            Some(r) => {
                let words: Vec<String> = argv.iter().map(|a| a.to_string_lossy().into_owned()).collect();
                (std::env::var("HOME").unwrap_or_else(|_| "/".into()), r.terminal(&words).into_iter().map(OsString::from).collect())
            }
            None => (folder, argv),
        };
        let source = Source::Start { exe: self.keeper.exe.clone(), dir: self.keeper.dir.clone(), owner: self.owner(), cwd: cwd.into(), argv };
        self.attach(source, command, wake);
    }

    fn attach(&mut self, source: Source, command: String, wake: &Waker) {
        let (cols, rows) = self.size();
        match Session::open(source, Box::new(Alacritty::new(cols, rows)), cols, rows, wake.clone()) {
            Ok(session) => {
                self.tabs.push(Tab::new(session, command));
                self.active = self.tabs.len() - 1;
            }
            Err(e) => tracing::error!(%e, "cannot show a terminal"),
        }
    }

    /// Close tab `i`: its programs end, as when a terminal window closes.
    pub fn close(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        self.tabs.remove(i).session.kill();
        self.active = shown_after(self.active, &[i], self.tabs.len());
    }

    /// Take what came in: the listing, new output, tabs that ended.
    /// Whether there is something new to draw.
    pub fn pump(&mut self, wake: &Waker) -> bool {
        let mut changed = false;
        if let Some(found) = self.listing.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.listing = None;
            changed = true;
            match found {
                // A tab still starting has no id yet: the listing may hold
                // its session already, so it is left for the next one.
                Ok(found) if self.tabs.iter().all(|t| t.session.id().is_some()) => {
                    // New ones go after the tabs there are (in the keeper's
                    // order): the one shown stays shown.
                    for info in found {
                        if !self.tabs.iter().any(|t| t.session.id() == Some(info.id)) {
                            let active = self.active;
                            self.attach(Source::Attach { dir: self.keeper.dir.clone(), id: info.id }, info.command, wake);
                            self.active = if self.tabs.len() == 1 { 0 } else { active };
                        }
                    }
                    // The folder's first look: when its only terminals are an
                    // agent's commands, it still gets a shell of its own, as
                    // the pane promises. Later lookups leave a closed shell closed.
                    let shell = words(&self.keeper.shell);
                    if std::mem::take(&mut self.first) {
                        match self.tabs.iter().position(|t| t.command == shell) {
                            // The shell is what the pane shows first.
                            Some(i) => self.active = i,
                            None => self.open(self.keeper.shell.clone(), wake),
                        }
                    }
                }
                Ok(_) => {}
                Err(e) => tracing::warn!(%e, "cannot list the terminals"),
            }
        }
        // A shell that exits closes its tab, as a terminal window closes;
        // a command's tab stays, so its end can be read.
        let shell = words(&self.keeper.shell);
        let exited = |t: &Tab| t.command == shell && matches!(t.session.state(), State::Ended(Ending::Exited(_)));
        let gone: Vec<usize> = self.tabs.iter().enumerate().filter(|(_, t)| exited(t)).map(|(i, _)| i).collect();
        if !gone.is_empty() {
            let mut i = 0;
            self.tabs.retain(|_| {
                i += 1;
                !gone.contains(&(i - 1))
            });
            self.active = shown_after(self.active, &gone, self.tabs.len());
            changed = true;
        }
        for t in &self.tabs {
            changed |= t.session.take_dirty();
        }
        changed
    }
}

/// The shown tab's place once the tabs at `gone` (their places before,
/// ascending) are closed and `left` stay: the same tab when it stays,
/// else the one that took its place, or the last.
fn shown_after(active: usize, gone: &[usize], left: usize) -> usize {
    let before = gone.iter().filter(|&&i| i < active).count();
    (active - before).min(left.saturating_sub(1))
}

/// `names` with a number after a name that came before: «Терминал»,
/// «Терминал 2», «cargo test», «Терминал 3».
fn unique(names: Vec<String>) -> Vec<String> {
    names.iter().enumerate().map(|(i, n)| match names[..i].iter().filter(|m| *m == n).count() {
        0 => n.clone(),
        k => format!("{n} {}", k + 1),
    }).collect()
}

/// A command line as `nova-keeper` tells it: its words joined.
fn words(argv: &[OsString]) -> String {
    argv.iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" ")
}

impl BrainApp {
    /// The folder the shown session works in (a new chat: the one it will;
    /// a cloud session: the one it was started from).
    pub fn session_folder(&self) -> String {
        if let Some(t) = self.cloud_shown() {
            return t.folder.clone();
        }
        self.current_info().map_or_else(|| self.new_chat.cwd.clone(), |s| s.cwd.clone())
    }

    /// The pane is drawn: show the terminals of the session's folder.
    pub fn want_terminals(&mut self) {
        let folder = self.session_folder();
        self.terminals.show(folder, &self.wake);
    }

    /// The window came forward: tabs an agent opened meanwhile show up.
    pub fn relist_terminals(&mut self) {
        if self.layout.is_open(TERMINAL) {
            self.terminals.list(&self.wake);
        }
    }

    /// A new tab: `argv`, or a shell when empty.
    pub fn open_terminal(&mut self, argv: Vec<OsString>) {
        let argv = if argv.is_empty() { self.terminals.keeper.shell.clone() } else { argv };
        self.terminals.open(argv, &self.wake);
    }

    /// Take the tabs' news in, and what the cloud sessions' CLI said
    /// ([`crate::cloud`]: their links show in tabs).
    pub fn pump_terminals(&mut self) -> bool {
        self.terminals.pump(&self.wake) | self.take_cloud()
    }
}

/// The pane's id.
pub const TERMINAL: crate::layout::PaneId = crate::layout::PaneId("terminal");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_stay_on_their_text_as_the_history_grows() {
        let m = Mark::at(Spot { line: 20, col: 3 }, 100);
        assert_eq!(m, Mark { line: 120, col: 3 }, "with 100 lines of history, the screen's 20th is the 120th");
        assert_eq!(m.spot(130), Spot { line: -10, col: 3 }, "30 lines later it is up in the history");
    }

    #[test]
    fn the_pointer_lands_on_a_cell_of_the_history() {
        let g = Geometry { x: 10.0, y: 20.0, w: 80.0, h: 57.0, cell: 8.0, line: 19.0, shift: 0.0, history: 100, offset: 5, cursor: None };
        assert_eq!(g.cell_at((11.0, 21.0)), Some((0, 0)));
        assert_eq!(g.cell_at((9.0, 21.0)), None);
        // Row 1 of a view scrolled 5 lines up: line -4 of the screen, 96 from the top.
        assert_eq!(g.mark((30.0, 40.0), 10, 3), Mark { line: 96, col: 2 });
        assert_eq!(g.mark((500.0, 500.0), 10, 3), Mark { line: 97, col: 9 }, "past the edge: the last cell");
    }

    #[test]
    fn tabs_of_the_same_name_are_numbered() {
        let names = ["Терминал", "Терминал", "cargo test", "Терминал"].map(String::from).to_vec();
        assert_eq!(unique(names), ["Терминал", "Терминал 2", "cargo test", "Терминал 3"]);
    }

    #[test]
    fn closing_a_tab_before_the_shown_one_keeps_it_shown() {
        // #2272: of tabs 0 1 2 with 1 shown, closing 0 once showed what was 2.
        assert_eq!(shown_after(1, &[0], 2), 0, "the shown tab moved one place left");
        assert_eq!(shown_after(1, &[2], 2), 1, "a tab after it changes nothing");
        assert_eq!(shown_after(1, &[1], 2), 1, "the shown one closed: the next takes its place");
        assert_eq!(shown_after(2, &[2], 2), 1, "the last closed: the one before it");
        assert_eq!(shown_after(3, &[0, 2], 2), 1, "two shells before it exited at once");
        assert_eq!(shown_after(0, &[0], 0), 0, "the only tab");
    }

    #[test]
    fn an_owner_names_the_folder() {
        let t = Terminals { folder: Some("/srv/x".into()), ..Default::default() };
        assert_eq!(t.owner(), "brain:/srv/x");
        assert_eq!(Terminals::default().size(), (80, 24), "before the pane is drawn");
    }
}
