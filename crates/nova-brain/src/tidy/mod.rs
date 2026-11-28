// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Архивировать завершённые» and a review subtask: a small menu over the
//! sidebar that first shows what the service found — a project's finished
//! tasks and what archiving them frees — and archives them only when its
//! button is pressed. «Освободить место» (the disk's leftovers) is
//! [`crate::reclaim`]'s. Nothing runs in the background: the service is
//! asked when the menu opens (`nova-agentd`, `hub/finished.rs`). «Можно
//! закрывать?» of a chat is [`close`]'s.

use crate::io::Req;
use crate::project::Popup;
use crate::words::tidy as w;
use crate::BrainApp;
use nova_agent::finished::{Checked, Done};

/// How many finished tasks the menu names; the rest are counted.
const NAMED: usize = 5;

/// What the service found ([`nova_agent::wire::Message::Finished`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Found {
    /// Archived without losing anything.
    pub sessions: Vec<Done>,
    /// Resting for good but held back, each with why (an older service: none).
    pub kept: Vec<Checked>,
}

/// What the menu shows now.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) enum Stage {
    #[default]
    Idle,
    /// The service is looking.
    Reading,
    Archiving,
    Report(Vec<String>),
    /// A project's finished tasks, and those held back.
    Finished { sessions: Vec<Done>, kept: Vec<Checked> },
    /// Said, nothing more to press.
    Said(String),
}

/// The menu's state.
#[derive(Debug, Default)]
pub struct Tidy {
    pub(crate) stage: Stage,
    scan: u64,
}

/// What a row does when pressed.
#[derive(Debug, Clone, PartialEq)]
pub enum Press {
    /// Archive the finished tasks shown.
    Archive,
}

/// One row of the menu: its words and what pressing it does (`None`: only words).
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub text: String,
    pub press: Option<Press>,
}

impl Line {
    fn said(text: impl Into<String>) -> Line {
        Line { text: text.into(), press: None }
    }
}

/// The resting tasks held back, with why: a head, the first [`NAMED`], the rest counted.
fn kept_lines(kept: &[Checked], named: usize) -> Vec<Line> {
    if kept.is_empty() {
        return Vec::new();
    }
    let mut lines = vec![Line::said(w::kept_head(&w::tasks(kept.len())))];
    lines.extend(kept.iter().take(named).map(|k| Line::said(w::kept_row(&k.title, &w::why_kept(&k.verdict)))));
    if kept.len() > named {
        lines.push(Line::said(w::and_more(kept.len() - named)));
    }
    lines
}

/// The service's error in words: one that does not know the request is an old one.
pub(super) fn said(err: &str) -> String {
    if err.contains("unknown variant") || err.contains("bad request") {
        w::failed(w::old_service())
    } else {
        w::failed(err)
    }
}

impl BrainApp {
    /// «Архивировать завершённые…» of project `id` at `at`.
    pub fn tidy_finished(&mut self, id: &str, at: (f32, f32)) {
        self.tidy.stage = Stage::Reading;
        self.tidy.scan += 1;
        self.projects.popup = Some(Popup::Tidy { project: id.into(), at });
        self.ask(Req::Finished { project: id.into(), scan: self.tidy.scan });
    }

    /// A row pressed.
    pub fn tidy_press(&mut self, press: Press) {
        let (Press::Archive, Stage::Finished { sessions, .. }) = (press, &mut self.tidy.stage) else { return };
        let Some(Popup::Tidy { project, .. }) = &self.projects.popup else { return };
        if sessions.is_empty() { return; }
        let req = Req::ArchiveFinished { project: project.clone(), scan: self.tidy.scan, sessions: std::mem::take(sessions) };
        self.tidy.stage = Stage::Archiving;
        self.ask(req);
    }

    /// The menu's rows.
    pub fn tidy_lines(&self) -> Vec<Line> {
        self.tidy_lines_fitting(usize::MAX)
    }

    /// Keep both groups, their totals and the action within the available rows.
    pub fn tidy_lines_fitting(&self, rows: usize) -> Vec<Line> {
        let named = NAMED.min(rows.saturating_sub(5) / 2);
        match &self.tidy.stage {
            Stage::Archiving => vec![Line::said(w::archiving())],
            Stage::Report(lines) => lines.iter().cloned().map(Line::said).collect(),
            Stage::Idle => Vec::new(),
            Stage::Reading => vec![Line::said(w::reading())],
            Stage::Said(text) => vec![Line::said(text.clone())],
            Stage::Finished { sessions, kept } if sessions.is_empty() && kept.is_empty() => vec![Line::said(w::no_finished())],
            // Tasks rest, but each would lose work or cut it short: say so, not «none».
            Stage::Finished { sessions, kept } if sessions.is_empty() => {
                let mut lines = vec![Line::said(w::nothing_safe())];
                lines.extend(kept_lines(kept, named));
                lines
            }
            Stage::Finished { sessions, kept } => {
                let bytes = sessions.iter().fold(0_u64, |sum, s| sum.saturating_add(s.bytes));
                let mut lines = vec![Line::said(w::finished_head(&w::tasks(sessions.len()), &nova_words::size(bytes)))];
                lines.extend(sessions.iter().take(named).map(|s| Line::said(w::finished_row(&s.title, &nova_words::size(s.bytes)))));
                if sessions.len() > named {
                    lines.push(Line::said(w::and_more(sessions.len() - named)));
                }
                lines.push(Line { text: w::archive_all(&w::tasks(sessions.len())), press: Some(Press::Archive) });
                lines.extend(kept_lines(kept, named));
                lines
            }
        }
    }

    /// A project's finished tasks came.
    pub fn tidy_finished_read(&mut self, scan: u64, reply: Result<Found, String>) {
        if self.tidy.scan != scan || self.tidy.stage != Stage::Reading { return; }
        self.tidy.stage = match reply {
            Ok(Found { sessions, kept }) => Stage::Finished { sessions, kept },
            Err(err) => Stage::Said(said(&err)),
        };
    }

    pub(crate) fn tidy_archived(&mut self, scan: u64, lines: Vec<String>) {
        if self.tidy.scan == scan && self.tidy.stage == Stage::Archiving {
            self.tidy.stage = Stage::Report(lines);
        }
    }

    /// «Подзадача (ревизия)» of chat `id`: a subtask that only reads.
    pub fn review_chat(&mut self, id: u64) {
        self.ask(Req::Review { parent: id, task: w::review_task().to_string(), on: None });
    }

    /// The review subtask started (shown), or why not.
    pub(crate) fn review_started(&mut self, reply: Result<u64, String>) {
        match reply {
            Ok(id) => self.select(id),
            Err(err) => self.status = Some(err),
        }
    }
}

mod close;

#[cfg(test)]
mod tests;
