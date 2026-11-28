// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Навыки» of «Настроить», beyond the list: a new skill made from a
//! template ([`make`]), a skill installed from a folder, an archive or a
//! git address ([`source`], [`stage`]), a skill removed to the trash, and
//! the catalogs searched for skills to install ([`catalog`]) with a skill's
//! `SKILL.md` and files looked at first. What comes from somebody else goes
//! through the gate ([`super::gate`]) before it is copied in.
//!
//! The window never waits: each piece of work is a job on a thread of its
//! own ([`jobs`]) that wakes the window with its outcome; a search asks
//! every catalog at once and shows each one's answer as it comes. Nothing
//! runs while nobody asked: no catalog is read before the first search
//! after the page opens, and all of it is dropped when the page closes.

pub mod catalog;
pub mod front;
pub mod jobs;
pub mod make;
pub mod net;
pub mod run;
pub mod source;
pub mod stage;
pub mod wire;
pub mod words;

use catalog::{Catalog, Entry, Preview};
use run::Cancel;
use stage::{Found, Stage};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, OnceLock};

/// Where a skill goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The chat's project: `<folder>/.claude/skills`.
    Project,
    /// The user's own: `~/.claude/skills`.
    Mine,
}

/// The form open under the search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Form {
    #[default]
    None,
    /// «Новый навык»: its name.
    New,
    /// «Установить навык»: where from.
    Install,
}

/// The job running, as the tab says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Busy {
    Creating(String),
    /// Fetching from a source, or a catalog's skill.
    Fetching(String),
    Installing(String),
    Removing(String),
    Looking(String),
}

/// What the last job came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    Created(String),
    Installed(String, Place),
    Removed(String),
    Failed(String),
}

/// The tab's state; all of it goes when the page closes.
pub struct Skills {
    pub form: Form,
    /// The query the catalogs were asked, and what they answered so far.
    pub query: String,
    pub results: Vec<Entry>,
    /// Each catalog's answer to `query` (`None`: not yet).
    answers: Vec<Option<Vec<Entry>>>,
    /// The catalogs that could not answer, and why.
    pub failed: Vec<(String, String)>,
    /// The skill looked at, once read.
    pub preview: Option<Preview>,
    /// A source with several skills: which to install, and where.
    pub choices: Vec<Found>,
    choice: Option<jobs::Fetch>,
    /// A skill whose «Удалить» asks to be confirmed: its file.
    pub removing: Option<PathBuf>,
    pub busy: Option<Busy>,
    pub said: Option<Said>,
    /// A skill made, for the window to open in the editor.
    open: Option<PathBuf>,
    /// The search's round: a late answer to an older query is dropped.
    round: u64,
    /// The job's number: a late outcome of a cancelled one is dropped.
    job: u64,
    cancel: Cancel,
    /// Stops what lives as long as the page: its searches, the token's question.
    page: Cancel,
    catalogs: Option<Arc<Vec<Box<dyn Catalog>>>>,
    token: Arc<OnceLock<Option<String>>>,
    stage: Option<Arc<Stage>>,
    tx: Sender<jobs::Done>,
    rx: Receiver<jobs::Done>,
    /// The net, the cache and the user's `.claude` (tests put their own).
    pub wiring: wire::Wiring,
}

impl Default for Skills {
    fn default() -> Self {
        let (tx, rx) = channel();
        Skills {
            form: Form::None,
            query: String::new(),
            results: Vec::new(),
            answers: Vec::new(),
            failed: Vec::new(),
            preview: None,
            choices: Vec::new(),
            choice: None,
            removing: None,
            busy: None,
            said: None,
            open: None,
            round: 0,
            job: 0,
            cancel: Cancel::default(),
            page: Cancel::default(),
            catalogs: None,
            token: Arc::default(),
            stage: None,
            tx,
            rx,
            wiring: wire::Wiring::default(),
        }
    }
}

impl Drop for Skills {
    fn drop(&mut self) {
        // What runs is for a page that is gone.
        self.cancel.cancel();
        self.page.cancel();
    }
}

impl Skills {
    /// The catalogs are being asked.
    pub fn searching(&self) -> bool {
        self.answers.iter().any(Option::is_none)
    }

    /// The created skill's file, once, for the editor.
    pub fn take_open(&mut self) -> Option<PathBuf> {
        self.open.take()
    }

    /// Open `form` (the one open closes when pressed again).
    pub fn toggle(&mut self, form: Form) {
        self.form = if self.form == form { Form::None } else { form };
        self.said = None;
    }

    /// Back from a preview or a choice to the list.
    pub fn back(&mut self) {
        self.preview = None;
        self.choices.clear();
        self.choice = None;
    }

    /// The preview's or a choice's install is waiting.
    pub fn choosing(&self) -> bool {
        !self.choices.is_empty()
    }

    /// The place a choice installs to.
    pub fn choice_place(&self) -> Option<Place> {
        self.choice.as_ref().map(|f| f.place)
    }

    /// «Отмена» of the job running: its program is killed, what it staged
    /// goes, and its outcome, if it still comes, is not taken.
    pub fn cancel(&mut self) {
        self.cancel.cancel();
        self.cancel = Cancel::default();
        self.job += 1;
        self.busy = None;
        self.stage = None;
        self.choices.clear();
        self.choice = None;
    }

    /// Merge the answers in so far.
    fn merge(&mut self) {
        let lists: Vec<Vec<Entry>> = self.answers.iter().map(|a| a.clone().unwrap_or_default()).collect();
        self.results = catalog::merge(&lists);
    }
}

#[cfg(test)]
mod tests;
